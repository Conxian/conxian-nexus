use sha2::Digest;
pub mod bip110;
pub mod chain_ingest;

use crate::state::NexusState;
use crate::storage::kwil::{KwilAdapter, KwilMmrNodeCommitment};
use crate::storage::tableland::TablelandAdapter;
use crate::storage::Storage;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;
use tokio_tungstenite::connect_async;

#[derive(Debug, Serialize, Deserialize)]
pub struct BurnBlockData {
    pub hash: String,
    pub height: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MicroblockData {
    pub hash: String,
    pub height: u64,
    pub parent_hash: String,
    pub tx_ids: Vec<String>,
}

/// Interval between canonical chain ingestion passes.
const INGEST_INTERVAL: Duration = Duration::from_secs(30);

/// A WebSocket handshake sent to a plain HTTP endpoint is answered with a 2xx
/// status, which tungstenite surfaces as `HTTP error: 200 OK`. That message
/// names the transport, not the cause, so check the scheme up front.
pub fn validate_websocket_url(url: &str) -> Result<(), String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("STACKS_NODE_WS_URL is empty; a ws:// or wss:// URL is required".to_string());
    }
    if trimmed.starts_with("ws://") || trimmed.starts_with("wss://") {
        return Ok(());
    }
    Err(format!(
        "STACKS_NODE_WS_URL must use ws:// or wss:// (got '{trimmed}'); an HTTP endpoint answers the \
         WebSocket handshake with a 2xx status, which appears as 'HTTP error: 200 OK'"
    ))
}

pub struct NexusSync {
    pub storage: Arc<Storage>,
    pub state_tracker: Arc<NexusState>,
    pub tableland: Arc<TablelandAdapter>,
    pub kwil: Option<Arc<KwilAdapter>>,
    pub rpc_url: String,
    pub ws_url: String,
    pub ingestor: chain_ingest::ChainIngestor,
}

impl NexusSync {
    pub fn new(
        storage: Arc<Storage>,
        state_tracker: Arc<NexusState>,
        tableland: Arc<TablelandAdapter>,
        kwil: Option<Arc<KwilAdapter>>,
        rpc_url: String,
        ws_url: String,
    ) -> Self {
        let ingestor = chain_ingest::ChainIngestor::new(
            storage.clone(),
            state_tracker.clone(),
            rpc_url.clone(),
        );
        Self {
            storage,
            state_tracker,
            tableland,
            kwil,
            rpc_url,
            ws_url,
            ingestor,
        }
    }

    /// One-time catch-up so the safety monitor has a committed observation
    /// before the heartbeat starts. A transient failure is logged and left to
    /// the periodic loop; it must not fabricate processed height.
    pub async fn load_initial_state(&self) -> anyhow::Result<()> {
        match self.ingestor.ingest_tip().await {
            Ok(count) => tracing::info!(blocks = count, "Initial chain catch-up complete"),
            Err(error) => tracing::warn!("Initial chain catch-up deferred: {error}"),
        }
        // Restore the state commitment from persisted observations so a restart
        // never serves the genesis root while reporting a processed height.
        match self.ingestor.refresh_state().await {
            Ok(leaves) => tracing::info!(leaves, "Nexus state seeded from committed burn blocks"),
            Err(error) => tracing::warn!("Nexus state seeding deferred: {error}"),
        }
        Ok(())
    }

    pub async fn run(&self) -> anyhow::Result<()> {
        // Canonical REST catch-up drives committed observations; the WebSocket
        // reader is a best-effort latency hint. A dropped WebSocket or transient
        // connect error must not take the node down (main.rs `select!` treats
        // this task completing as a shutdown trigger), so reconnect on backoff.
        let ingestor = self.ingestor.clone();
        tokio::spawn(async move {
            if let Err(e) = ingestor.run(INGEST_INTERVAL).await {
                tracing::error!("Chain ingestion loop failed: {e}");
            }
        });
        loop {
            match self.run_once().await {
                Ok(()) => {
                    tracing::warn!(url = %self.ws_url, "Sync WebSocket closed; reconnecting in 5s")
                }
                Err(e) => match validate_websocket_url(&self.ws_url) {
                    Err(reason) => tracing::error!("{reason}"),
                    Ok(()) => tracing::warn!(
                        url = %self.ws_url,
                        error = %e,
                        "Sync WebSocket error; reconnecting in 5s"
                    ),
                },
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    }

    async fn run_once(&self) -> anyhow::Result<()> {
        let url_str = self.ws_url.clone();
        let (ws_stream, _) = connect_async(&url_str).await?;
        let (mut _write, mut read) = ws_stream.split();

        while let Some(msg) = read.next().await {
            let msg = msg?;
            if msg.is_text() {
                // The REST catch-up owns committed persistence; the socket only
                // signals new activity.
            }
        }
        Ok(())
    }

    pub async fn process_microblock(&self, data: MicroblockData) -> anyhow::Result<()> {
        let added_nodes = self.state_tracker.update_state_batch(&data.tx_ids);
        let root = self.state_tracker.get_state_root();

        self.persist_root_to_redis(&root).await?;

        if let Some(kwil) = &self.kwil {
            let mmr_commitments: Vec<KwilMmrNodeCommitment> = added_nodes
                .iter()
                .map(|(pos, hash)| KwilMmrNodeCommitment {
                    pos: *pos,
                    hash: hex::encode(hash),
                    block_height: data.height,
                })
                .collect();

            for node in mmr_commitments {
                let _ = kwil.persist_mmr_node(node).await;
            }
        }
        Ok(())
    }

    pub async fn persist_root_to_redis(&self, root: &str) -> anyhow::Result<()> {
        let mut conn = self
            .storage
            .redis_client
            .get_multiplexed_async_connection()
            .await?;
        let _: () = redis::cmd("SET")
            .arg("nexus:state_root")
            .arg(root)
            .query_async::<()>(&mut conn)
            .await?;
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PosSettlementEvent {
    pub commitment_id: String,
    pub merchant_id: String,
    pub terminal_id: String,
    pub transaction_count: u64,
    pub total_amount: f64,
    pub currency: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SupplyProvenanceEvent {
    pub po_number: String,
    pub document_hash: String,
    pub supplier_id: String,
    pub buyer_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SmeEscrowSyncEvent {
    pub invoice_id: String,
    pub ubl_version: String,
    pub escrow_contract_address: String,
    pub chain_family: String,
    pub escrow_status: String,
    pub amount: f64,
    pub currency: String,
    pub l1_finality_height: u64,
}

impl NexusSync {
    pub async fn ingest_pos_settlement(
        &self,
        event: PosSettlementEvent,
    ) -> anyhow::Result<(u64, String)> {
        let payload = format!(
            "pos:{}:{}:{}:{}:{}",
            event.commitment_id,
            event.merchant_id,
            event.terminal_id,
            event.total_amount,
            event.currency
        );
        let added_nodes = self.state_tracker.update_state_batch(&[payload]);
        let root = self.state_tracker.get_state_root();
        self.persist_root_to_redis(&root).await?;

        let pos = added_nodes.first().map(|(p, _)| *p).unwrap_or(0);

        sqlx::query(
            "INSERT INTO enterprise_pos_settlement_commitments
             (commitment_id, merchant_id, terminal_id, transaction_count, total_amount, currency, mmr_pos, mmr_root)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
             ON CONFLICT (commitment_id) DO UPDATE SET mmr_root = EXCLUDED.mmr_root"
        )
        .bind(&event.commitment_id)
        .bind(&event.merchant_id)
        .bind(&event.terminal_id)
        .bind(event.transaction_count as i64)
        .bind(event.total_amount)
        .bind(&event.currency)
        .bind(pos as i64)
        .bind(&root)
        .execute(&self.storage.pg_pool)
        .await?;

        Ok((pos, root))
    }

    pub async fn ingest_supply_provenance(
        &self,
        event: SupplyProvenanceEvent,
    ) -> anyhow::Result<(u64, String)> {
        let payload = format!(
            "supply:{}:{}:{}",
            event.po_number, event.document_hash, event.supplier_id
        );
        let added_nodes = self.state_tracker.update_state_batch(&[payload]);
        let root = self.state_tracker.get_state_root();
        self.persist_root_to_redis(&root).await?;

        let pos = added_nodes.first().map(|(p, _)| *p).unwrap_or(0);

        sqlx::query(
            "INSERT INTO enterprise_supply_provenance_hashes
             (po_number, document_hash, supplier_id, buyer_id, mmr_pos, mmr_root)
             VALUES ($1, $2, $3, $4, $5, $6)
             ON CONFLICT (po_number) DO UPDATE SET mmr_root = EXCLUDED.mmr_root",
        )
        .bind(&event.po_number)
        .bind(&event.document_hash)
        .bind(&event.supplier_id)
        .bind(&event.buyer_id)
        .bind(pos as i64)
        .bind(&root)
        .execute(&self.storage.pg_pool)
        .await?;

        Ok((pos, root))
    }

    pub async fn sync_sme_escrow(&self, event: SmeEscrowSyncEvent) -> anyhow::Result<String> {
        // Validate the chain family against the canonical control model before
        // committing any state. Unknown families are rejected fail-closed so an
        // unverified chain cannot silently pollute the observation root.
        let chain_family = crate::verification::parse_chain_family(&event.chain_family)
            .ok_or_else(|| anyhow::anyhow!("unknown chain family: {}", event.chain_family))?;

        match crate::verification::risk_profile_for_family(chain_family.clone()) {
            Ok(Some(profile)) => {
                if let Some(band) = crate::verification::risk_band(profile) {
                    tracing::debug!(
                        chain_family = %event.chain_family,
                        risk_band = band,
                        "SME escrow sync classified under canonical risk profile"
                    );
                }
            }
            Ok(None) => {}
            Err(error) => tracing::warn!(%error, "risk profile lookup unavailable"),
        }

        let state_commitment = format!(
            "0x{}",
            hex::encode(sha2::Sha256::digest(
                format!(
                    "{}:{}:{}",
                    event.invoice_id, event.escrow_status, event.l1_finality_height
                )
                .as_bytes()
            ))
        );

        sqlx::query(
            "INSERT INTO enterprise_sme_escrow_sync
             (invoice_id, ubl_version, escrow_contract_address, chain_family, escrow_status, amount, currency, l1_finality_height, offchain_state_commitment)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
             ON CONFLICT (invoice_id) DO UPDATE SET
                 escrow_status = EXCLUDED.escrow_status,
                 l1_finality_height = EXCLUDED.l1_finality_height,
                 offchain_state_commitment = EXCLUDED.offchain_state_commitment"
        )
        .bind(&event.invoice_id)
        .bind(&event.ubl_version)
        .bind(&event.escrow_contract_address)
        .bind(&event.chain_family)
        .bind(&event.escrow_status)
        .bind(event.amount)
        .bind(&event.currency)
        .bind(event.l1_finality_height as i64)
        .bind(&state_commitment)
        .execute(&self.storage.pg_pool)
        .await?;

        Ok(state_commitment)
    }
}

#[cfg(test)]
mod websocket_url_tests {
    use super::validate_websocket_url;

    #[test]
    fn accepts_ws_and_wss() {
        assert!(validate_websocket_url("ws://127.0.0.1:3999").is_ok());
        assert!(validate_websocket_url("wss://api.mainnet.hiro.so/extended/v1/ws").is_ok());
        assert!(validate_websocket_url("  wss://example.test/ws  ").is_ok());
    }

    #[test]
    fn rejects_http_endpoints_and_names_the_cause() {
        let reason = validate_websocket_url("https://api.mainnet.hiro.so/extended/v1/ws")
            .expect_err("an HTTP URL cannot carry a WebSocket handshake");
        assert!(reason.contains("ws:// or wss://"));
        assert!(reason.contains("HTTP error: 200 OK"));
    }

    #[test]
    fn rejects_an_empty_url() {
        assert!(validate_websocket_url("   ").is_err());
    }
}
