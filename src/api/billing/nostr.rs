//! [CON-473] PoC: Nostr relay + collector bridge for Nexus telemetry.
//! Publishes and consumes signed telemetry events from a Nostr relay.
//! Updated for nostr-sdk v0.45.0.

use crate::storage::Storage;
use anyhow::{anyhow, Context};
use futures_util::StreamExt;
use hmac::{Hmac, KeyInit, Mac};
use nostr_sdk::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::sync::Arc;

type HmacSha256 = Hmac<Sha256>;

const TELEMETRY_EVENT_KIND: u16 = 26001;
const HEALTH_EVENT_KIND: u16 = 26002;
const MAX_EVENT_AGE_SECONDS: u64 = 3600;
const TELEMETRY_SCHEMA_V2: &str = "nexus_telemetry_v2";
const TENANT_REF_DOMAIN: &str = "conxian-nexus:telemetry-tenant:v1:";

#[derive(Debug, PartialEq)]
enum BridgeAction {
    Bridge,
    IgnoreDuplicate,
    RejectInvalidApiKey,
}

fn telemetry_event_kind() -> Kind {
    Kind::from(TELEMETRY_EVENT_KIND)
}

fn health_event_kind() -> Kind {
    Kind::from(HEALTH_EVENT_KIND)
}

fn is_telemetry_kind(kind: Kind) -> bool {
    kind == telemetry_event_kind()
}

fn is_event_fresh(created_at: Timestamp, now: u64) -> bool {
    let created = created_at.as_secs();
    created <= now.saturating_add(MAX_EVENT_AGE_SECONDS)
        && created.saturating_add(MAX_EVENT_AGE_SECONDS) >= now
}

/// Stable, one-way tenant reference published in place of the API key.
///
/// Relays are world-readable and events are permanently replicated, so the raw
/// credential must never leave the server. The collector resolves this
/// reference back to a key through the server-side `apikey_ref:<ref>` index.
pub fn tenant_ref_for_api_key(api_key: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(TENANT_REF_DOMAIN.as_bytes());
    hasher.update(api_key.as_bytes());
    hex::encode(hasher.finalize())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TelemetryEventPayload {
    pub schema: String,
    pub tenant_ref: String,
    pub signature_hash: String,
    pub timestamp: i64,
    pub hmac: String,
}

fn parse_telemetry_payload(content: &str) -> anyhow::Result<TelemetryEventPayload> {
    let payload: TelemetryEventPayload = serde_json::from_str(content)?;
    if payload.schema != TELEMETRY_SCHEMA_V2 {
        return Err(anyhow!(
            "Unsupported telemetry schema (raw-key v1 events are rejected): {}",
            payload.schema
        ));
    }
    if payload.tenant_ref.len() != 64 || !payload.tenant_ref.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(anyhow!("Malformed tenant_ref in telemetry event"));
    }
    Ok(payload)
}

/// Verify that the event was produced by a holder of the tenant's API secret.
fn verify_telemetry_hmac(
    secret: &str,
    signature_hash: &str,
    timestamp: i64,
    hmac_hex: &str,
) -> bool {
    let Ok(received) = hex::decode(hmac_hex) else {
        return false;
    };
    let Ok(mut mac) = HmacSha256::new_from_slice(secret.as_bytes()) else {
        return false;
    };
    mac.update(format!("{}:{}", signature_hash, timestamp).as_bytes());
    mac.verify_slice(&received).is_ok()
}

fn dedup_key_for_telemetry(tenant_ref: &str, hmac: &str) -> String {
    // Deduplicate on the authenticated payload, not the relay event id: a
    // re-signed copy of the same event gets a new id but the same HMAC.
    format!("nostr_dedup:{}:{}", tenant_ref, hmac)
}

fn determine_bridge_action(is_new: bool, api_key_exists: bool) -> BridgeAction {
    if !is_new {
        BridgeAction::IgnoreDuplicate
    } else if !api_key_exists {
        BridgeAction::RejectInvalidApiKey
    } else {
        BridgeAction::Bridge
    }
}

pub struct NostrTelemetry {
    client: Client,
    keys: Keys,
    pubkey_bech32: String,
}

impl NostrTelemetry {
    pub async fn new(secret_key: &str, relays: Vec<String>) -> anyhow::Result<Self> {
        let keys = Keys::parse(secret_key).context("Failed to parse Nostr secret key")?;
        let pubkey_bech32 = keys
            .public_key()
            .to_bech32()
            .context("Failed to encode pubkey")?;

        let client = Client::new();
        for relay in relays {
            client.add_relay(relay).await?;
        }
        client.connect().await;

        Ok(Self {
            client,
            keys,
            pubkey_bech32,
        })
    }

    pub async fn track_signature_nostr(
        &self,
        api_key: &str,
        signature_hash: &str,
        timestamp: i64,
        hmac: &str,
    ) -> anyhow::Result<EventId> {
        let content = TelemetryEventPayload {
            schema: TELEMETRY_SCHEMA_V2.to_string(),
            tenant_ref: tenant_ref_for_api_key(api_key),
            signature_hash: signature_hash.to_string(),
            timestamp,
            hmac: hmac.to_string(),
        };
        let body = serde_json::to_string(&content)
            .context("Failed to serialise Nostr telemetry payload")?;

        // Updated for nostr-sdk v0.45: EventBuilder::new takes kind and content;
        // sign explicitly with `finalize`, then send the signed event.
        let builder = EventBuilder::new(telemetry_event_kind(), body);
        let event = builder.finalize(&self.keys)?;
        let event_id = event.id;
        self.client.send_event(&event).await?;

        tracing::info!(
            "Published telemetry to Nostr. EventId: {:?}, PubKey: {}",
            event_id,
            self.pubkey_bech32
        );
        Ok(event_id)
    }

    /// [NEXUS-04] Sovereign Health Reporting via Nostr.
    /// Periodically reports Nexus health status to decentralized relays.
    pub async fn report_health_nostr(
        &self,
        status: &str,
        processed_height: u64,
        state_root: &str,
    ) -> anyhow::Result<EventId> {
        let content = json!({
            "status": status,
            "processed_height": processed_height,
            "state_root": state_root,
            "timestamp": Timestamp::now().as_secs(),
            "kind": "nexus_health_v1"
        })
        .to_string();

        // Updated for nostr-sdk v0.45: sign explicitly then send the signed event.
        let builder = EventBuilder::new(health_event_kind(), content);
        let event = builder.finalize(&self.keys)?;
        let event_id = event.id;
        self.client.send_event(&event).await?;

        tracing::info!(
            "Reported health to Nostr. EventId: {:?}, Status: {}",
            event_id,
            status
        );
        Ok(event_id)
    }

    pub async fn shutdown(&self) -> anyhow::Result<()> {
        self.client.shutdown().await;
        Ok(())
    }
}

/// [CON-473] Nostr Collector Bridge.
/// Subscribes to telemetry events and writes them to Redis.
pub struct NostrCollector {
    client: Client,
    storage: Arc<Storage>,
}

impl NostrCollector {
    pub async fn new(relays: Vec<String>, storage: Arc<Storage>) -> anyhow::Result<Self> {
        let client = Client::default();
        for relay in relays {
            client.add_relay(relay).await?;
        }
        client.connect().await;

        Ok(Self { client, storage })
    }

    pub async fn run(&self) -> anyhow::Result<()> {
        let filter = Filter::new().kind(telemetry_event_kind());
        // nostr-sdk v0.45 subscribe expects a single target (Filter)
        self.client.subscribe(filter).await?;

        tracing::info!("Nostr Collector started, listening for telemetry events (Kind 26001)...");

        let mut notifications = self.client.notifications();
        while let Some(notification) = notifications.next().await {
            if let ClientNotification::Event { event, .. } = notification {
                if is_telemetry_kind(event.kind) {
                    if let Err(e) = self.handle_telemetry_event(*event).await {
                        tracing::error!("Failed to handle Nostr telemetry event: {}", e);
                    }
                }
            }
        }

        Ok(())
    }

    async fn handle_telemetry_event(&self, event: Event) -> anyhow::Result<()> {
        let event_id = event.id.to_hex();

        // 1. Verify freshness (e.g., not older than 1 hour)
        let now = Timestamp::now().as_secs();
        if !is_event_fresh(event.created_at, now) {
            tracing::warn!("Nostr Collector: ignoring stale event: {}", event_id);
            return Ok(());
        }

        let payload = parse_telemetry_payload(&event.content)?;
        let tenant_ref = payload.tenant_ref.clone();

        let now = Timestamp::now().as_secs() as i64;
        if (now - payload.timestamp).abs() > MAX_EVENT_AGE_SECONDS as i64 {
            tracing::warn!(
                "Nostr Collector: ignoring telemetry with stale payload timestamp: {}",
                event_id
            );
            return Ok(());
        }

        tracing::debug!(
            "Nostr Collector: processing event {} for tenant {}",
            event_id,
            tenant_ref
        );

        let mut conn = self
            .storage
            .redis_client
            .get_multiplexed_async_connection()
            .await?;

        // Resolve the published tenant reference back to a key server-side.
        let api_key: Option<String> = redis::cmd("GET")
            .arg(format!("apikey_ref:{}", tenant_ref))
            .query_async(&mut conn)
            .await?;
        let Some(api_key) = api_key else {
            return Err(anyhow!(
                "Unknown tenant_ref in Nostr telemetry: {}",
                tenant_ref
            ));
        };

        // Only the holder of the API secret can produce a valid HMAC, so a
        // public relay cannot inject usage for a tenant it does not control.
        let secret: Option<String> = redis::cmd("HGET")
            .arg(format!("apikey:{}", api_key))
            .arg("secret")
            .query_async(&mut conn)
            .await?;
        let Some(secret) = secret else {
            return Err(anyhow!("Missing secret for tenant {}", tenant_ref));
        };
        if !verify_telemetry_hmac(
            &secret,
            &payload.signature_hash,
            payload.timestamp,
            &payload.hmac,
        ) {
            return Err(anyhow!("Invalid telemetry HMAC for tenant {}", tenant_ref));
        }

        // 2. Deduplication check using Redis
        let dedup_key = dedup_key_for_telemetry(&tenant_ref, &payload.hmac);
        let is_new: bool = redis::cmd("SET")
            .arg(&dedup_key)
            .arg(1)
            .arg("NX")
            .arg("EX")
            .arg(86400) // Keep dedup for 24h
            .query_async::<Option<String>>(&mut conn)
            .await
            .map(|result| result.is_some())
            .unwrap_or(false);

        if determine_bridge_action(is_new, true) == BridgeAction::IgnoreDuplicate {
            tracing::debug!("Nostr Collector: duplicate event ignored: {}", event_id);
            return Ok(());
        }

        let redis_key = format!("apikey:{}", api_key);

        // 3. Check if API Key exists
        let exists: bool = redis::cmd("EXISTS")
            .arg(&redis_key)
            .query_async::<bool>(&mut conn)
            .await?;
        match determine_bridge_action(true, exists) {
            BridgeAction::Bridge => {}
            BridgeAction::IgnoreDuplicate => unreachable!("is_new is true in this branch"),
            BridgeAction::RejectInvalidApiKey => {
                return Err(anyhow!(
                    "Invalid tenant reference in Nostr telemetry: {}",
                    tenant_ref
                ));
            }
        }

        // 4. Increment usage
        let _: u64 = redis::cmd("HINCRBY")
            .arg(&redis_key)
            .arg("usage")
            .arg(1)
            .query_async::<u64>(&mut conn)
            .await
            .unwrap_or(0);

        tracing::info!(
            "Nostr Collector: Successfully bridged telemetry for tenant {} (Event: {})",
            tenant_ref,
            event_id
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_telemetry_kind_filters_expected_kind() {
        assert!(is_telemetry_kind(telemetry_event_kind()));
        assert!(!is_telemetry_kind(Kind::from(42)));
    }

    #[test]
    fn test_is_event_fresh_within_window() {
        let now = 1_000_000;
        let created_at = Timestamp::from(now - 100);
        assert!(is_event_fresh(created_at, now));
    }

    #[test]
    fn test_is_event_fresh_rejects_stale_event() {
        let now = 1_000_000;
        let created_at = Timestamp::from(now - (MAX_EVENT_AGE_SECONDS + 1));
        assert!(!is_event_fresh(created_at, now));
    }

    #[test]
    fn test_parse_telemetry_payload_accepts_v2() {
        let api_key = concat!("cxl_", "secret_value");
        let payload = TelemetryEventPayload {
            schema: TELEMETRY_SCHEMA_V2.to_string(),
            tenant_ref: tenant_ref_for_api_key(api_key),
            signature_hash: "abc".to_string(),
            timestamp: 1_700_000_000,
            hmac: "deadbeef".to_string(),
        };
        let content = serde_json::to_string(&payload).expect("payload serialises");
        let parsed = parse_telemetry_payload(&content).expect("v2 payload should parse");
        assert_eq!(parsed, payload);
    }

    #[test]
    fn test_published_payload_never_contains_the_api_key() {
        let api_key = concat!("cxl_live_", "credential_must_not_leak");
        let payload = TelemetryEventPayload {
            schema: TELEMETRY_SCHEMA_V2.to_string(),
            tenant_ref: tenant_ref_for_api_key(api_key),
            signature_hash: "abc".to_string(),
            timestamp: 1_700_000_000,
            hmac: "deadbeef".to_string(),
        };
        let content = serde_json::to_string(&payload).expect("payload serialises");
        assert!(
            !content.contains(api_key),
            "raw API key must never be published"
        );
        assert!(
            !content.contains("api_key"),
            "the field name must not imply a credential"
        );
        assert!(content.contains(&tenant_ref_for_api_key(api_key)));
    }

    #[test]
    fn test_tenant_ref_is_deterministic_and_distinct() {
        let a = tenant_ref_for_api_key("cxl_a");
        let b = tenant_ref_for_api_key("cxl_b");
        assert_eq!(a, tenant_ref_for_api_key("cxl_a"));
        assert_ne!(a, b);
        assert_eq!(a.len(), 64);
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn test_parse_telemetry_payload_rejects_legacy_raw_key_event() {
        let content = r#"{"api_key":"cxl_valid","signature_hash":"abc","timestamp":1,"hmac":"00"}"#;
        let err = parse_telemetry_payload(content).expect_err("v1 payload must be rejected");
        assert!(
            err.to_string().to_lowercase().contains("schema")
                || err.to_string().contains("missing field")
        );
    }

    #[test]
    fn test_parse_telemetry_payload_rejects_malformed_tenant_ref() {
        let content = format!(
            r#"{{"schema":"{}","tenant_ref":"not-hex","signature_hash":"abc","timestamp":1,"hmac":"00"}}"#,
            TELEMETRY_SCHEMA_V2
        );
        let err = parse_telemetry_payload(&content).expect_err("bad tenant_ref must error");
        assert!(err.to_string().contains("tenant_ref"));
    }

    #[test]
    fn test_parse_telemetry_payload_rejects_invalid_json() {
        let err = parse_telemetry_payload("{not-json}").expect_err("invalid JSON should error");
        assert!(!err.to_string().is_empty());
    }

    #[test]
    fn test_verify_telemetry_hmac_accepts_matching_signature() {
        let secret = uuid::Uuid::new_v4().to_string();
        let signature_hash = "abc123";
        let timestamp = 1_700_000_000;
        let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(format!("{}:{}", signature_hash, timestamp).as_bytes());
        let hmac_hex = hex::encode(mac.finalize().into_bytes());
        assert!(verify_telemetry_hmac(
            &secret,
            signature_hash,
            timestamp,
            &hmac_hex
        ));
    }

    #[test]
    fn test_verify_telemetry_hmac_rejects_tampering() {
        let secret = uuid::Uuid::new_v4().to_string();
        let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(b"abc123:1700000000");
        let hmac_hex = hex::encode(mac.finalize().into_bytes());
        assert!(!verify_telemetry_hmac(
            &secret,
            "tampered",
            1_700_000_000,
            &hmac_hex
        ));
        assert!(!verify_telemetry_hmac(
            &secret,
            "abc123",
            1_700_000_001,
            &hmac_hex
        ));
        assert!(!verify_telemetry_hmac(
            &secret,
            "abc123",
            1_700_000_000,
            "zz"
        ));
    }

    #[test]
    fn test_dedup_key_for_telemetry_is_stable() {
        assert_eq!(
            dedup_key_for_telemetry("tenant", "hmac"),
            "nostr_dedup:tenant:hmac".to_string()
        );
    }

    #[test]
    fn freshness_rejects_old_and_far_future_events() {
        let now = 1_700_000_000u64;
        assert!(is_event_fresh(Timestamp::from(now), now));
        assert!(!is_event_fresh(
            Timestamp::from(now - MAX_EVENT_AGE_SECONDS - 1),
            now
        ));
        assert!(!is_event_fresh(
            Timestamp::from(now + MAX_EVENT_AGE_SECONDS + 1),
            now
        ));
    }

    #[test]
    fn test_determine_bridge_action_variants() {
        assert_eq!(
            determine_bridge_action(false, true),
            BridgeAction::IgnoreDuplicate
        );
        assert_eq!(
            determine_bridge_action(true, false),
            BridgeAction::RejectInvalidApiKey
        );
        assert_eq!(determine_bridge_action(true, true), BridgeAction::Bridge);
    }
}
