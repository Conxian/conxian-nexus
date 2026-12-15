//! nexus-safety module implements the Sovereign Handoff safety protocol.
//!
//! It monitors the drift between the Nexus processed state and the Stacks L1
//! burn-block height, triggering a safety mode if the Nexus falls behind.

use crate::executor::canonical_bitvm::{StacksBitcoinHeightProvider, TrustedBitcoinHeightProvider};
use crate::state::NexusState;
use crate::storage::Storage;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::Row;
use std::sync::Arc;
use tokio::time::{self, Duration};

/// Monitors the health and sync status of the Nexus.
pub struct NexusSafety {
    storage: Arc<Storage>,
    state: Arc<NexusState>,
    max_drift: u64,
    rpc_url: String,
    gateway_url: Option<String>,
    http_client: Client,
    height_provider: StacksBitcoinHeightProvider,
}

pub async fn is_safety_mode_active(storage: &Storage) -> anyhow::Result<bool> {
    time::timeout(Duration::from_secs(5), read_safety_mode(storage)).await?
}

async fn read_safety_mode(storage: &Storage) -> anyhow::Result<bool> {
    let mut conn = storage
        .redis_client
        .get_multiplexed_async_connection()
        .await?;
    let raw = redis::cmd("GET")
        .arg("nexus:safety_mode")
        .query_async::<Option<String>>(&mut conn)
        .await?;
    decode_safety_mode(raw.as_deref())
}

/// A missing key is the observed cleared state. Read failures and malformed
/// values must never be converted into permission to execute.
pub fn decode_safety_mode(raw: Option<&str>) -> anyhow::Result<bool> {
    match raw
        .map(|value| value.trim().to_ascii_lowercase())
        .as_deref()
    {
        None | Some("0" | "false" | "no" | "off") => Ok(false),
        Some("1" | "true" | "yes" | "on") => Ok(true),
        Some(_) => anyhow::bail!("Invalid safety-mode state"),
    }
}

/// A state root is observed only when the tree holds at least one leaf; the
/// genesis root is all zeroes. Reporting a processed height while serving an
/// empty state tree would advertise a health the node cannot back.
pub fn state_is_observed(root: &str) -> bool {
    root.trim()
        .trim_start_matches("0x")
        .chars()
        .any(|digit| digit != '0')
}

fn validated_processed_burn_height(height: Option<i64>) -> anyhow::Result<u64> {
    match height {
        Some(height) if height > 0 => Ok(height as u64),
        _ => anyhow::bail!("No positive committed burn-block height is available"),
    }
}

impl NexusSafety {
    /// Default maximum allowed drift (in blocks) before safety mode is triggered.
    pub const MAX_DRIFT_BLOCKS: u64 = 2;

    /// Creates a new safety monitor with a default max drift of 2 blocks.
    pub fn new(
        storage: Arc<Storage>,
        state: Arc<NexusState>,
        rpc_url: String,
        gateway_url: Option<String>,
    ) -> Self {
        Self {
            storage,
            state,
            max_drift: Self::MAX_DRIFT_BLOCKS,
            height_provider: StacksBitcoinHeightProvider::new(rpc_url.clone()),
            rpc_url,
            gateway_url,
            http_client: Client::new(),
        }
    }

    /// Returns `true` when `delta` exceeds the allowed `max_drift` threshold.
    ///
    /// The threshold is strict: drift of exactly `max_drift` blocks is still
    /// considered healthy; only drift strictly greater than `max_drift`
    /// (i.e. `> 2` blocks under the default) triggers safety mode.
    pub fn drift_exceeded(delta: u64, max_drift: u64) -> bool {
        delta > max_drift
    }

    /// Gate startup before exposing APIs or starting background consumers.
    pub async fn initialize(&self) -> anyhow::Result<()> {
        // Start unavailable until a real committed observation is compared.
        // This also closes the fresh Redis/restart window before the first RPC.
        self.trigger_safety_mode(0).await
    }

    /// Runs the heartbeat monitor loop.
    pub async fn run_heartbeat(&self) -> anyhow::Result<()> {
        let mut interval = time::interval(Duration::from_secs(10));
        let gateway_note = self
            .gateway_url
            .as_deref()
            .unwrap_or("(disabled; set GATEWAY_URL to enable)");
        tracing::info!(
            "Starting NexusSafety heartbeat (max_drift: {} blocks, RPC: {}, Gateway: {})...",
            self.max_drift,
            self.rpc_url,
            gateway_note
        );

        loop {
            interval.tick().await;
            if let Err(e) = self.check_health().await {
                tracing::error!("Safety heartbeat error: {}", e);
                // A failed observation must not leave a previously healthy
                // Redis flag authorizing requests indefinitely. A failure to
                // write the flag (e.g. Redis down) must not terminate this loop,
                // or the node keeps serving and later reads a missing key as
                // healthy; retry on the next tick instead.
                if let Err(trigger_err) = self.trigger_safety_mode(0).await {
                    tracing::error!(
                        "Failed to engage safety mode after heartbeat error: {}",
                        trigger_err
                    );
                }
            }

            if self.gateway_url.is_some() {
                if let Err(e) = self.ingest_gateway_telemetry().await {
                    tracing::error!("Gateway telemetry ingestion error: {}", e);
                }
            }
        }
    }

    /// Ingests telemetry from the Gateway and triggers safety mode if failure rates spike.
    async fn ingest_gateway_telemetry(&self) -> anyhow::Result<()> {
        let gateway_url = match self.gateway_url.as_deref() {
            Some(url) => url,
            None => return Ok(()),
        };

        let url = format!("{}/api/v1/state", gateway_url);
        let resp = self.http_client.get(&url).send().await?;

        if !resp.status().is_success() {
            tracing::warn!("Failed to fetch Gateway state: {}", resp.status());
            return Ok(());
        }

        let json: Value = resp.json().await?;

        let success_count = json["metrics"]["verification_success"]
            .as_u64()
            .unwrap_or(0);
        let failure_count = json["metrics"]["verification_failure"]
            .as_u64()
            .unwrap_or(0);

        // Define a simple circuit breaker logic based on failures
        let total_verifications = success_count + failure_count;

        if total_verifications > 100 {
            let failure_rate = (failure_count as f64) / (total_verifications as f64);
            // If more than 10% of verifications are failing, trigger an infrastructure-level safety alert
            if failure_rate > 0.10 {
                tracing::error!(
                    "Gateway Circuit Breaker Triggered! Failure Rate: {:.2}% (Success: {}, Failures: {})",
                    failure_rate * 100.0,
                    success_count,
                    failure_count
                );

                // We reuse the existing safety mode broadcast but flag it as a telemetry alert
                self.trigger_safety_mode(999).await?; // 999 is a synthetic drift indicating a telemetry fault
            }
        }

        Ok(())
    }

    /// Checks the health by comparing local processed height with external L1 height.
    #[tracing::instrument(skip(self))]
    /// Seed the state tree from persisted observations when it is still empty.
    /// A node with no committed burn blocks stays unobserved and therefore
    /// unhealthy; a node whose ingestion has not run yet (for example right
    /// after a restart) recovers without waiting for the ingest loop.
    async fn ensure_state_observed(&self) -> anyhow::Result<bool> {
        if state_is_observed(&self.state.get_state_root()) {
            return Ok(true);
        }
        let leaves = crate::sync::chain_ingest::committed_burn_hashes(&self.storage).await?;
        if leaves.is_empty() {
            return Ok(false);
        }
        self.state.set_initial_leaves(leaves);
        Ok(state_is_observed(&self.state.get_state_root()))
    }

    async fn check_health(&self) -> anyhow::Result<()> {
        if !self.ensure_state_observed().await? {
            anyhow::bail!("Nexus state tree has no committed observations");
        }
        let current_burn_height = self.get_external_burn_height().await?;
        let processed_height = self.get_processed_height().await?;

        let delta = Self::calculate_drift(current_burn_height, processed_height);

        if Self::drift_exceeded(delta, self.max_drift) {
            tracing::error!(
                "Sovereign Handoff Triggered! Delta: {} blocks (L1: {}, Local: {})",
                delta,
                current_burn_height,
                processed_height
            );
            self.trigger_safety_mode(delta).await?;
        } else {
            tracing::debug!("Nexus health check passed. Drift: {} blocks", delta);
            self.clear_safety_mode_if_needed(delta).await?;
        }

        Ok(())
    }

    pub fn calculate_drift(current: u64, processed: u64) -> u64 {
        current.saturating_sub(processed)
    }

    async fn get_external_burn_height(&self) -> anyhow::Result<u64> {
        // The API's Stacks height is not a Bitcoin burn height. Reuse the
        // canonical /v2/info provider rather than comparing different chains.
        Ok(self.height_provider.current_height().await?)
    }

    async fn get_processed_height(&self) -> anyhow::Result<u64> {
        let row = sqlx::query(
            "SELECT MAX(height) as max_height FROM stacks_blocks WHERE type = 'burn_block' AND state = 'hard'",
        )
            .fetch_one(&self.storage.pg_pool)
            .await?;

        let max_height: Option<i64> = row.get("max_height");
        validated_processed_burn_height(max_height)
    }

    /// Triggers Safety Mode and broadcasts it via Redis.
    async fn trigger_safety_mode(&self, delta: u64) -> anyhow::Result<()> {
        let mut conn = self
            .storage
            .redis_client
            .get_multiplexed_async_connection()
            .await?;

        redis::pipe()
            .atomic()
            .cmd("SET")
            .arg("nexus:safety_mode")
            .arg(true)
            .cmd("SET")
            .arg("nexus:drift")
            .arg(delta)
            .cmd("PUBLISH")
            .arg("nexus:events")
            .arg("safety_mode_triggered")
            .query_async::<()>(&mut conn)
            .await?;

        Ok(())
    }

    async fn clear_safety_mode_if_needed(&self, _delta: u64) -> anyhow::Result<()> {
        let mut conn = self
            .storage
            .redis_client
            .get_multiplexed_async_connection()
            .await?;
        let raw = redis::cmd("GET")
            .arg("nexus:safety_mode")
            .query_async::<Option<String>>(&mut conn)
            .await?;
        let is_safety_mode = decode_safety_mode(raw.as_deref())?;

        if is_safety_mode {
            tracing::info!("System recovered. Clearing Safety Mode.");
            redis::pipe()
                .atomic()
                .cmd("DEL")
                .arg("nexus:safety_mode")
                .cmd("DEL")
                .arg("nexus:drift")
                .cmd("PUBLISH")
                .arg("nexus:events")
                .arg("safety_mode_cleared")
                .query_async::<()>(&mut conn)
                .await?;
        }
        Ok(())
    }

    /// Provides status and proof for "Direct Withdrawal Tenure".
    pub async fn get_direct_exit_status(&self, user_address: &str) -> anyhow::Result<String> {
        let mut conn = self
            .storage
            .redis_client
            .get_multiplexed_async_connection()
            .await?;
        let raw = redis::cmd("GET")
            .arg("nexus:safety_mode")
            .query_async::<Option<String>>(&mut conn)
            .await?;
        let is_safety_mode = decode_safety_mode(raw.as_deref())?;

        if is_safety_mode {
            Ok(format!(
                "User {}: Eligible for Direct Withdrawal (Safety Mode Active)",
                user_address
            ))
        } else {
            Ok(format!(
                "User {}: System healthy, use standard exit paths",
                user_address
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_state_tree_is_not_a_healthy_observation() {
        assert!(!state_is_observed(&NexusState::new().get_state_root()));
        assert!(!state_is_observed("0x0"));
        assert!(!state_is_observed(""));
        assert!(state_is_observed(
            "0x0000000000000000000000000000000000000000000000000000000000000001"
        ));
    }

    #[test]
    fn malformed_safety_mode_values_are_never_cleared() {
        assert!(decode_safety_mode(Some("maybe")).is_err());
        assert!(decode_safety_mode(Some("2")).is_err());
    }

    #[test]
    fn processed_burn_height_requires_a_positive_committed_observation() {
        for height in [None, Some(-1), Some(0)] {
            assert!(validated_processed_burn_height(height).is_err());
        }
        assert_eq!(
            validated_processed_burn_height(Some(973055)).unwrap(),
            973055
        );
    }

    #[test]
    fn safety_mode_accepts_observed_cleared_and_legacy_boolean_states() {
        assert!(!decode_safety_mode(None).unwrap());
        for value in ["0", "false", "no", "off"] {
            assert!(!decode_safety_mode(Some(value)).unwrap());
        }
        for value in ["1", "true", "yes", "on", " TRUE "] {
            assert!(decode_safety_mode(Some(value)).unwrap());
        }
    }

    #[test]
    fn malformed_safety_state_cannot_authorize_execution() {
        for value in ["", "unknown", "2", "healthy", "-1"] {
            assert!(decode_safety_mode(Some(value)).is_err());
        }
    }

    #[test]
    fn test_calculate_drift() {
        assert_eq!(NexusSafety::calculate_drift(100, 98), 2);
        assert_eq!(NexusSafety::calculate_drift(100, 102), 0);
        assert_eq!(NexusSafety::calculate_drift(100, 100), 0);
        // Never underflow when the local height is ahead of the L1 tip.
        assert_eq!(NexusSafety::calculate_drift(0, 5), 0);
        assert_eq!(NexusSafety::calculate_drift(2, 200), 0);
    }

    #[test]
    fn test_drift_threshold_at_default_max_drift() {
        // Healthy: drift within or exactly at the 2-block threshold.
        assert!(!NexusSafety::drift_exceeded(
            0,
            NexusSafety::MAX_DRIFT_BLOCKS
        ));
        assert!(!NexusSafety::drift_exceeded(
            1,
            NexusSafety::MAX_DRIFT_BLOCKS
        ));
        assert!(!NexusSafety::drift_exceeded(
            2,
            NexusSafety::MAX_DRIFT_BLOCKS
        ));
        // Triggered: drift strictly greater than 2 blocks.
        assert!(NexusSafety::drift_exceeded(
            3,
            NexusSafety::MAX_DRIFT_BLOCKS
        ));
        assert!(NexusSafety::drift_exceeded(
            4,
            NexusSafety::MAX_DRIFT_BLOCKS
        ));
        assert!(NexusSafety::drift_exceeded(
            10,
            NexusSafety::MAX_DRIFT_BLOCKS
        ));
        assert!(NexusSafety::drift_exceeded(
            999,
            NexusSafety::MAX_DRIFT_BLOCKS
        ));
    }

    #[test]
    fn test_drift_threshold_respects_custom_max_drift() {
        assert!(!NexusSafety::drift_exceeded(5, 5));
        assert!(NexusSafety::drift_exceeded(6, 5));
        assert!(NexusSafety::drift_exceeded(1, 0));
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnterpriseTelemetryAlert {
    pub feed_name: String,
    pub uncommitted_count: u64,
    pub last_processed_timestamp: i64,
}

impl NexusSafety {
    pub async fn check_enterprise_feed_drift(&self) -> anyhow::Result<()> {
        let max_uncommitted_threshold = 500u64;

        let row = sqlx::query(
            "SELECT COUNT(*) as cnt FROM enterprise_pos_settlement_commitments WHERE created_at < NOW() - INTERVAL '15 minutes'"
        )
        .fetch_one(&self.storage.pg_pool)
        .await?;

        let uncommitted: i64 = row.get("cnt");
        if (uncommitted as u64) > max_uncommitted_threshold {
            tracing::error!(
                "Enterprise POS Settlement Feed Drift Detected! Uncommitted count: {}",
                uncommitted
            );
            self.trigger_safety_mode(uncommitted as u64).await?;
        }

        Ok(())
    }
}
