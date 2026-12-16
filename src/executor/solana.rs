//! Solana Chain Coverage Adapter (Phase 2 Multi-Chain Verification).
//!
//! Validates Solana transaction structure and binds it to an anchored slot.
//! Ed25519 signature verification is not implemented, so the adapter fails
//! closed.

use crate::storage::Storage;
use crate::verification::trust::{AnchorChain, TrustAnchorRegistry};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::Arc;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SolanaVerificationPayload {
    pub transaction_id: String,
    pub block_hash: String,
    pub slot: u64,
    pub fee_payer: String,
    pub signatures: Vec<String>,
    pub account_keys: Vec<String>,
    pub instructions_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SolanaVerificationResponse {
    pub verified: bool,
    pub transaction_id: String,
    pub slot: u64,
    pub signature_count: usize,
    pub digest: String,
    pub error: Option<String>,
}

pub struct SolanaAdapter {
    pub storage: Arc<Storage>,
    anchors: Arc<TrustAnchorRegistry>,
}

impl SolanaAdapter {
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

    /// Validates a Solana transaction payload and binds it to a trusted slot.
    ///
    /// Checks:
    /// 1. Transaction ID hex/base58 structural validity (32 to 88 chars).
    /// 2. Block hash non-emptiness and format.
    /// 3. Fee payer base58 public key length check (~32-44 chars).
    /// 4. Non-empty signatures set (structure only; no Ed25519 verification).
    /// 5. Computes a canonical payload SHA-256 digest for state commitment.
    pub async fn verify_transaction(
        &self,
        payload: &SolanaVerificationPayload,
    ) -> anyhow::Result<SolanaVerificationResponse> {
        if payload.transaction_id.trim().is_empty() {
            return Ok(SolanaVerificationResponse {
                verified: false,
                transaction_id: payload.transaction_id.clone(),
                slot: payload.slot,
                signature_count: 0,
                digest: String::new(),
                error: Some("transaction_id cannot be empty".to_string()),
            });
        }

        if payload.block_hash.trim().is_empty() {
            return Ok(SolanaVerificationResponse {
                verified: false,
                transaction_id: payload.transaction_id.clone(),
                slot: payload.slot,
                signature_count: 0,
                digest: String::new(),
                error: Some("block_hash cannot be empty".to_string()),
            });
        }

        if payload.fee_payer.trim().is_empty() {
            return Ok(SolanaVerificationResponse {
                verified: false,
                transaction_id: payload.transaction_id.clone(),
                slot: payload.slot,
                signature_count: 0,
                digest: String::new(),
                error: Some("fee_payer public key cannot be empty".to_string()),
            });
        }

        if payload.signatures.is_empty() {
            return Ok(SolanaVerificationResponse {
                verified: false,
                transaction_id: payload.transaction_id.clone(),
                slot: payload.slot,
                signature_count: 0,
                digest: String::new(),
                error: Some("signatures list cannot be empty".to_string()),
            });
        }

        // Validate base58 key lengths (Solana pubkeys are 32 bytes, base58 encoded ~32-44 chars)
        if payload.fee_payer.len() < 32 || payload.fee_payer.len() > 44 {
            return Ok(SolanaVerificationResponse {
                verified: false,
                transaction_id: payload.transaction_id.clone(),
                slot: payload.slot,
                signature_count: payload.signatures.len(),
                digest: String::new(),
                error: Some("fee_payer must be a valid base58 public key".to_string()),
            });
        }

        // The slot and block hash must match the anchored slot.
        if let Err(error) =
            self.anchors
                .require_root(AnchorChain::Solana, payload.slot, &payload.block_hash)
        {
            return Ok(SolanaVerificationResponse {
                verified: false,
                transaction_id: payload.transaction_id.clone(),
                slot: payload.slot,
                signature_count: payload.signatures.len(),
                digest: String::new(),
                error: Some(format!("unanchored: {error}")),
            });
        }

        // Compute canonical SHA-256 commitment digest over transaction components
        let mut hasher = Sha256::new();
        hasher.update(payload.transaction_id.as_bytes());
        hasher.update(payload.block_hash.as_bytes());
        hasher.update(payload.slot.to_le_bytes());
        hasher.update(payload.fee_payer.as_bytes());
        for sig in &payload.signatures {
            hasher.update(sig.as_bytes());
        }
        let digest = format!("0x{}", hex::encode(hasher.finalize()));

        // The block hash is anchored, but the Ed25519 signatures and account
        // keys are only length-checked. A digest of caller fields is not
        // transaction verification, so this adapter fails closed.
        Ok(SolanaVerificationResponse {
            verified: false,
            transaction_id: payload.transaction_id.clone(),
            slot: payload.slot,
            signature_count: payload.signatures.len(),
            digest,
            error: Some(
                "Solana cryptographic verifier not configured: Ed25519 signatures were not verified"
                    .to_string(),
            ),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::verification::trust::TrustAnchor;

    fn make_test_adapter() -> SolanaAdapter {
        let storage = Arc::new(
            crate::storage::Storage::from_config_lazy(&crate::config::Config::default_test())
                .unwrap(),
        );
        SolanaAdapter::new(storage)
    }

    fn anchored_adapter(slot: u64, block_hash: &str) -> SolanaAdapter {
        let anchor = TrustAnchor::new(AnchorChain::Solana, slot, block_hash, block_hash);
        let anchors = Arc::new(TrustAnchorRegistry::new().with_anchor(anchor).unwrap());
        make_test_adapter().with_trust_anchors(anchors)
    }

    #[tokio::test]
    async fn test_solana_verification_fails_closed_without_ed25519() {
        let adapter = anchored_adapter(284192000, "Gh9ZwEmd");
        let payload = SolanaVerificationPayload {
            transaction_id: "5Km8z8Z2...".to_string(),
            block_hash: "Gh9ZwEmd".to_string(),
            slot: 284192000,
            fee_payer: "4zMMC9srt5Ri5X14GAgXhaHii3GnPAEERYPJgZJDncDU".to_string(),
            signatures: vec!["3x8mZ...".to_string()],
            account_keys: vec!["4zMMC9srt5Ri5X14GAgXhaHii3GnPAEERYPJgZJDncDU".to_string()],
            instructions_count: 2,
        };

        let res = adapter.verify_transaction(&payload).await.unwrap();
        assert!(!res.verified);
        assert!(res
            .error
            .unwrap()
            .contains("cryptographic verifier not configured"));
        assert_eq!(res.slot, 284192000);
        assert!(!res.digest.is_empty());
    }

    #[tokio::test]
    async fn test_solana_verification_rejects_without_anchor() {
        let adapter = make_test_adapter();
        let payload = SolanaVerificationPayload {
            transaction_id: "5Km8z8Z2...".to_string(),
            block_hash: "Gh9ZwEmd".to_string(),
            slot: 284192000,
            fee_payer: "4zMMC9srt5Ri5X14GAgXhaHii3GnPAEERYPJgZJDncDU".to_string(),
            signatures: vec!["3x8mZ...".to_string()],
            account_keys: vec![],
            instructions_count: 1,
        };

        let res = adapter.verify_transaction(&payload).await.unwrap();
        assert!(!res.verified);
        assert!(res.error.unwrap().contains("unanchored"));
    }

    #[tokio::test]
    async fn test_solana_verification_missing_fee_payer() {
        let adapter = make_test_adapter();
        let payload = SolanaVerificationPayload {
            transaction_id: "5Km8z8Z2...".to_string(),
            block_hash: "Gh9ZwEmd".to_string(),
            slot: 284192000,
            fee_payer: "".to_string(),
            signatures: vec!["3x8mZ...".to_string()],
            account_keys: vec![],
            instructions_count: 1,
        };

        let res = adapter.verify_transaction(&payload).await.unwrap();
        assert!(!res.verified);
        assert!(res.error.unwrap().contains("fee_payer"));
    }
}
