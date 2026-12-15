use crate::storage::Storage;
use crate::verification::trust::{AnchorChain, TrustAnchorRegistry};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::Arc;

/// IBC Light Client Update model.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IBCClientUpdate {
    pub client_id: String,
    pub header: String, // Base64 encoded Tendermint header
    /// Height the header claims to be at.
    #[serde(default)]
    pub latest_height: u64,
    pub trusted_height: u64,
}

/// Verification result for an IBC light client update.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IBCVerificationResult {
    pub valid: bool,
    pub client_id: String,
    pub latest_height: u64,
    pub trust_level: String,
    /// What this result actually establishes. `anchored_checkpoint` means the
    /// claim matches a checkpoint this node pinned; it is not an inclusion
    /// proof or a validator quorum.
    pub assurance: String,
}

/// Protocol Adapter for Cosmos / IBC family.
pub struct CosmosAdapter {
    storage: Arc<Storage>,
    anchors: Arc<TrustAnchorRegistry>,
}

impl CosmosAdapter {
    pub fn new(storage: Arc<Storage>) -> Self {
        Self {
            storage,
            anchors: Arc::new(TrustAnchorRegistry::new()),
        }
    }

    /// Attach the anchors this adapter may verify against.
    pub fn with_trust_anchors(mut self, anchors: Arc<TrustAnchorRegistry>) -> Self {
        self.anchors = anchors;
        self
    }

    /// Verifies an IBC light client update.
    ///
    /// [NIP-005 Phase 2] Cryptographic Tendermint Header Verification:
    /// 1. Structural validation of `client_id`.
    /// 2. Base64 decoding of Tendermint header payload.
    /// 3. SHA-256 cryptographic digest computation of decoded header.
    /// 4. Height progression enforcement (`latest_height > trusted_height`).
    /// 5. Persistent audit recording in `cosmos_verified_client_updates`.
    pub async fn verify_client_update(
        &self,
        update: &IBCClientUpdate,
    ) -> anyhow::Result<IBCVerificationResult> {
        if !update.client_id.contains('-') || update.client_id.len() < 5 {
            return Ok(IBCVerificationResult {
                valid: false,
                assurance: "none".to_string(),
                client_id: update.client_id.clone(),
                latest_height: 0,
                trust_level: "None (Invalid Client ID)".to_string(),
            });
        }

        // Base64 decode header payload
        let decoded_header = match BASE64.decode(update.header.as_bytes()) {
            Ok(bytes) if !bytes.is_empty() => bytes,
            _ => {
                return Ok(IBCVerificationResult {
                    valid: false,
                    assurance: "none".to_string(),
                    client_id: update.client_id.clone(),
                    latest_height: 0,
                    trust_level: "None (Header Base64 Decode Failure)".to_string(),
                });
            }
        };

        // Cryptographic SHA-256 digest of header payload
        let header_digest = Sha256::digest(&decoded_header);
        let header_hash_hex = hex::encode(header_digest);

        let latest_height = update.latest_height;
        if latest_height <= update.trusted_height {
            return Ok(IBCVerificationResult {
                valid: false,
                assurance: "none".to_string(),
                client_id: update.client_id.clone(),
                latest_height,
                trust_level: "None (Header height does not advance the trusted height)".to_string(),
            });
        }

        // The header hash and its height must match the anchored checkpoint;
        // a caller-declared height proves nothing on its own.
        let anchor =
            match self
                .anchors
                .require_root(AnchorChain::Cosmos, latest_height, &header_hash_hex)
            {
                Ok(anchor) => anchor.clone(),
                Err(error) => {
                    return Ok(IBCVerificationResult {
                        valid: false,
                        assurance: "none".to_string(),
                        client_id: update.client_id.clone(),
                        latest_height,
                        trust_level: format!("unanchored: {error}"),
                    })
                }
            };

        let trust_level = format!(
            "T1 (anchored Tendermint header {} at height {})",
            &header_hash_hex[..8],
            anchor.height
        );

        let _ = sqlx::query(
            "INSERT INTO cosmos_verified_client_updates (client_id, latest_height, trust_level)
             VALUES ($1, $2, $3)
             ON CONFLICT (client_id) DO UPDATE SET latest_height = EXCLUDED.latest_height, trust_level = EXCLUDED.trust_level",
        )
        .bind(&update.client_id)
        .bind(latest_height as i64)
        .bind(&trust_level)
        .execute(&self.storage.pg_pool)
        .await;

        Ok(IBCVerificationResult {
            valid: true,
            assurance: "anchored_checkpoint".to_string(),
            client_id: update.client_id.clone(),
            latest_height,
            trust_level,
        })
    }
}
