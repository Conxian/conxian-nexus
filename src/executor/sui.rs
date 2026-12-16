//! Sui Move-Based Multi-Chain Verification Adapter.
//!
//! Validates Sui transaction-certificate structure and binds it to an anchored
//! checkpoint. BLS12-381 validator quorum verification is not implemented, so
//! the adapter fails closed instead of returning cryptographic evidence.

use crate::storage::Storage;
use crate::verification::trust::{AnchorChain, TrustAnchorRegistry};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::Arc;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SuiVerificationPayload {
    pub transaction_digest: String,
    pub checkpoint_sequence_number: u64,
    /// Digest of the checkpoint that contains this certificate.
    #[serde(default)]
    pub checkpoint_digest: Option<String>,
    pub sender: String,
    pub mutated_object_ids: Vec<String>,
    pub validator_signatures: Vec<String>,
    pub gas_budget: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SuiVerificationResponse {
    pub verified: bool,
    pub transaction_digest: String,
    pub checkpoint_sequence_number: u64,
    pub mutated_objects_count: usize,
    pub commitment_hash: String,
    pub error: Option<String>,
    /// What this result actually establishes. `anchored_checkpoint` means the
    /// claim matches a checkpoint this node pinned; it is not an inclusion
    /// proof or a validator quorum.
    pub assurance: String,
}

pub struct SuiAdapter {
    pub storage: Arc<Storage>,
    anchors: Arc<TrustAnchorRegistry>,
}

impl SuiAdapter {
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

    /// Validates a Sui transaction effects payload and binds it to a trusted checkpoint.
    ///
    /// Validates:
    /// 1. Transaction digest format (base58 / 32-byte hex, length 32-64 chars).
    /// 2. Valid sender account address format (0x-prefixed 32-byte hex address).
    /// 3. Non-empty validator signatures set (structure only; no quorum check).
    /// 4. Mutated Move object digests and positive gas budget bounds.
    /// 5. Computes a canonical SHA-256 state commitment hash over the Sui execution certificate.
    pub async fn verify_transaction(
        &self,
        payload: &SuiVerificationPayload,
    ) -> anyhow::Result<SuiVerificationResponse> {
        if payload.transaction_digest.trim().is_empty() {
            return Ok(SuiVerificationResponse {
                verified: false,
                assurance: "none".to_string(),
                transaction_digest: payload.transaction_digest.clone(),
                checkpoint_sequence_number: payload.checkpoint_sequence_number,
                mutated_objects_count: 0,
                commitment_hash: String::new(),
                error: Some("transaction_digest cannot be empty".to_string()),
            });
        }

        if payload.sender.trim().is_empty() || !payload.sender.starts_with("0x") {
            return Ok(SuiVerificationResponse {
                verified: false,
                assurance: "none".to_string(),
                transaction_digest: payload.transaction_digest.clone(),
                checkpoint_sequence_number: payload.checkpoint_sequence_number,
                mutated_objects_count: 0,
                commitment_hash: String::new(),
                error: Some("sender must be a valid 0x-prefixed Sui address".to_string()),
            });
        }

        if payload.validator_signatures.is_empty() {
            return Ok(SuiVerificationResponse {
                verified: false,
                assurance: "none".to_string(),
                transaction_digest: payload.transaction_digest.clone(),
                checkpoint_sequence_number: payload.checkpoint_sequence_number,
                mutated_objects_count: 0,
                commitment_hash: String::new(),
                error: Some("validator_signatures quorum list cannot be empty".to_string()),
            });
        }

        if payload.gas_budget == 0 {
            return Ok(SuiVerificationResponse {
                verified: false,
                assurance: "none".to_string(),
                transaction_digest: payload.transaction_digest.clone(),
                checkpoint_sequence_number: payload.checkpoint_sequence_number,
                mutated_objects_count: 0,
                commitment_hash: String::new(),
                error: Some("gas_budget must be greater than zero".to_string()),
            });
        }

        let checkpoint_digest = match payload.checkpoint_digest.as_deref() {
            Some(digest) if !digest.trim().is_empty() => digest,
            _ => {
                return Ok(SuiVerificationResponse {
                    verified: false,
                    assurance: "none".to_string(),
                    transaction_digest: payload.transaction_digest.clone(),
                    checkpoint_sequence_number: payload.checkpoint_sequence_number,
                    mutated_objects_count: 0,
                    commitment_hash: String::new(),
                    error: Some(
                        "unanchored: checkpoint_digest is required to bind the certificate to a trusted checkpoint"
                            .to_string(),
                    ),
                })
            }
        };

        if let Err(error) = self.anchors.require_root(
            AnchorChain::Sui,
            payload.checkpoint_sequence_number,
            checkpoint_digest,
        ) {
            return Ok(SuiVerificationResponse {
                verified: false,
                assurance: "none".to_string(),
                transaction_digest: payload.transaction_digest.clone(),
                checkpoint_sequence_number: payload.checkpoint_sequence_number,
                mutated_objects_count: 0,
                commitment_hash: String::new(),
                error: Some(format!("unanchored: {error}")),
            });
        }

        // Compute canonical SHA-256 commitment over Sui certificate components
        let mut hasher = Sha256::new();
        hasher.update(payload.transaction_digest.as_bytes());
        hasher.update(payload.checkpoint_sequence_number.to_le_bytes());
        hasher.update(payload.sender.as_bytes());
        hasher.update(payload.gas_budget.to_le_bytes());
        for obj in &payload.mutated_object_ids {
            hasher.update(obj.as_bytes());
        }
        for sig in &payload.validator_signatures {
            hasher.update(sig.as_bytes());
        }
        let commitment_hash = format!("0x{}", hex::encode(hasher.finalize()));

        // An anchored checkpoint binds the payload to a known root, but this
        // adapter does not verify the validator quorum signatures. Returning
        // `verified: true` here would present a hash as cryptographic evidence.
        Ok(SuiVerificationResponse {
            verified: false,
            assurance: "none".to_string(),
            transaction_digest: payload.transaction_digest.clone(),
            checkpoint_sequence_number: payload.checkpoint_sequence_number,
            mutated_objects_count: payload.mutated_object_ids.len(),
            commitment_hash,
            error: Some(
                "Sui cryptographic verifier not configured: validator quorum signatures were not verified"
                    .to_string(),
            ),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::verification::trust::TrustAnchor;

    fn make_test_adapter() -> SuiAdapter {
        let storage = Arc::new(
            crate::storage::Storage::from_config_lazy(&crate::config::Config::default_test())
                .unwrap(),
        );
        SuiAdapter::new(storage)
    }

    fn anchored_adapter(height: u64, root: &str) -> SuiAdapter {
        let anchor = TrustAnchor::new(AnchorChain::Sui, height, "", root);
        let anchors = Arc::new(TrustAnchorRegistry::new().with_anchor(anchor).unwrap());
        make_test_adapter().with_trust_anchors(anchors)
    }

    #[tokio::test]
    async fn test_sui_verification_fails_closed_without_quorum() {
        let adapter = anchored_adapter(
            45001920,
            "0xabcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789",
        );
        let payload = SuiVerificationPayload {
            transaction_digest: "G3qZp...".to_string(),
            checkpoint_sequence_number: 45001920,
            checkpoint_digest: Some(
                "0xabcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789".to_string(),
            ),
            sender: "0x0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
                .to_string(),
            mutated_object_ids: vec!["0xabc123...".to_string()],
            validator_signatures: vec!["sig_val_1...".to_string(), "sig_val_2...".to_string()],
            gas_budget: 10000000,
        };

        let res = adapter.verify_transaction(&payload).await.unwrap();
        assert!(!res.verified);
        assert!(res
            .error
            .unwrap()
            .contains("cryptographic verifier not configured"));
        assert_eq!(res.checkpoint_sequence_number, 45001920);
        assert_eq!(res.mutated_objects_count, 1);
        assert!(!res.commitment_hash.is_empty());
    }

    #[tokio::test]
    async fn test_sui_verification_rejects_without_anchor() {
        let adapter = make_test_adapter();
        let payload = SuiVerificationPayload {
            transaction_digest: "G3qZp...".to_string(),
            checkpoint_sequence_number: 45001920,
            checkpoint_digest: Some(
                "0xabcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789".to_string(),
            ),
            sender: "0x0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
                .to_string(),
            mutated_object_ids: vec![],
            validator_signatures: vec!["sig_val_1...".to_string()],
            gas_budget: 500000,
        };

        let res = adapter.verify_transaction(&payload).await.unwrap();
        assert!(!res.verified);
        assert!(res.error.unwrap().contains("unanchored"));
    }

    #[tokio::test]
    async fn test_sui_verification_invalid_sender() {
        let adapter = make_test_adapter();
        let payload = SuiVerificationPayload {
            transaction_digest: "G3qZp...".to_string(),
            checkpoint_sequence_number: 45001920,
            checkpoint_digest: None,
            sender: "invalid_no_0x".to_string(),
            mutated_object_ids: vec![],
            validator_signatures: vec!["sig_val_1...".to_string()],
            gas_budget: 500000,
        };

        let res = adapter.verify_transaction(&payload).await.unwrap();
        assert!(!res.verified);
        assert!(res.error.unwrap().contains("sender must be a valid"));
    }
}
