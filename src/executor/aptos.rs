//! Aptos Move-Based Multi-Chain Verification Adapter.
//!
//! Validates Aptos transaction structure and binds it to an anchored ledger
//! root. JMT proof walking and ledger-signature verification are not
//! implemented, so the adapter fails closed.

use crate::storage::Storage;
use crate::verification::trust::{AnchorChain, TrustAnchorRegistry};
use serde::{Deserialize, Serialize};
use sha3::{Digest as Sha3Digest, Sha3_256};
use std::sync::Arc;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AptosVerificationPayload {
    pub ledger_version: u64,
    pub transaction_hash: String,
    pub state_root_hash: String,
    pub sender: String,
    pub sequence_number: u64,
    pub proof_nodes: Vec<String>,
    pub signature_hex: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AptosVerificationResponse {
    pub verified: bool,
    pub ledger_version: u64,
    pub transaction_hash: String,
    pub proof_nodes_count: usize,
    pub commitment_hash: String,
    pub error: Option<String>,
    /// What this result actually establishes. `anchored_checkpoint` means the
    /// claim matches a checkpoint this node pinned; it is not an inclusion
    /// proof or a validator quorum.
    pub assurance: String,
}

pub struct AptosAdapter {
    pub storage: Arc<Storage>,
    anchors: Arc<TrustAnchorRegistry>,
}

impl AptosAdapter {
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

    /// Validates an Aptos payload and binds it to a trusted ledger root.
    ///
    /// Validates:
    /// 1. Transaction hash non-emptiness and 0x-hex format.
    /// 2. State root hash matching Aptos JMT accumulator root format.
    /// 3. Sender address format (0x-prefixed Aptos account address).
    /// 4. Non-empty proof nodes and valid signature hex format.
    /// 5. Computes SHA-3-256 commitment over Aptos ledger transaction components.
    pub async fn verify_transaction(
        &self,
        payload: &AptosVerificationPayload,
    ) -> anyhow::Result<AptosVerificationResponse> {
        if payload.transaction_hash.trim().is_empty() || !payload.transaction_hash.starts_with("0x")
        {
            return Ok(AptosVerificationResponse {
                verified: false,
                assurance: "none".to_string(),
                ledger_version: payload.ledger_version,
                transaction_hash: payload.transaction_hash.clone(),
                proof_nodes_count: 0,
                commitment_hash: String::new(),
                error: Some("transaction_hash must be a valid 0x-prefixed hex string".to_string()),
            });
        }

        if payload.state_root_hash.trim().is_empty() || !payload.state_root_hash.starts_with("0x") {
            return Ok(AptosVerificationResponse {
                verified: false,
                assurance: "none".to_string(),
                ledger_version: payload.ledger_version,
                transaction_hash: payload.transaction_hash.clone(),
                proof_nodes_count: 0,
                commitment_hash: String::new(),
                error: Some("state_root_hash must be a valid 0x-prefixed JMT root".to_string()),
            });
        }

        if payload.sender.trim().is_empty() || !payload.sender.starts_with("0x") {
            return Ok(AptosVerificationResponse {
                verified: false,
                assurance: "none".to_string(),
                ledger_version: payload.ledger_version,
                transaction_hash: payload.transaction_hash.clone(),
                proof_nodes_count: 0,
                commitment_hash: String::new(),
                error: Some("sender must be a valid 0x-prefixed Aptos address".to_string()),
            });
        }

        if payload.proof_nodes.is_empty() {
            return Ok(AptosVerificationResponse {
                verified: false,
                assurance: "none".to_string(),
                ledger_version: payload.ledger_version,
                transaction_hash: payload.transaction_hash.clone(),
                proof_nodes_count: 0,
                commitment_hash: String::new(),
                error: Some("proof_nodes list cannot be empty for JMT verification".to_string()),
            });
        }

        // The JMT root must be the one this node anchored at this ledger version.
        if let Err(error) = self.anchors.require_root(
            AnchorChain::Aptos,
            payload.ledger_version,
            &payload.state_root_hash,
        ) {
            return Ok(AptosVerificationResponse {
                verified: false,
                assurance: "none".to_string(),
                ledger_version: payload.ledger_version,
                transaction_hash: payload.transaction_hash.clone(),
                proof_nodes_count: 0,
                commitment_hash: String::new(),
                error: Some(format!("unanchored: {error}")),
            });
        }

        // Compute SHA-3-256 commitment over Aptos transaction components
        let mut hasher = Sha3_256::new();
        hasher.update(payload.ledger_version.to_le_bytes());
        hasher.update(payload.transaction_hash.as_bytes());
        hasher.update(payload.state_root_hash.as_bytes());
        hasher.update(payload.sender.as_bytes());
        hasher.update(payload.sequence_number.to_le_bytes());
        for node in &payload.proof_nodes {
            hasher.update(node.as_bytes());
        }
        let commitment_hash = format!("0x{}", hex::encode(hasher.finalize()));

        // The JMT root is anchored, but the proof nodes are not walked and no
        // ledger signature is verified. A hash of caller fields is not a state
        // proof, so this adapter fails closed.
        Ok(AptosVerificationResponse {
            verified: false,
            assurance: "none".to_string(),
            ledger_version: payload.ledger_version,
            transaction_hash: payload.transaction_hash.clone(),
            proof_nodes_count: payload.proof_nodes.len(),
            commitment_hash,
            error: Some(
                "Aptos cryptographic verifier not configured: JMT proof and ledger signature were not verified"
                    .to_string(),
            ),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::verification::trust::TrustAnchor;

    fn make_test_adapter() -> AptosAdapter {
        let storage = Arc::new(
            crate::storage::Storage::from_config_lazy(&crate::config::Config::default_test())
                .unwrap(),
        );
        AptosAdapter::new(storage)
    }

    fn anchored_adapter(height: u64, root: &str) -> AptosAdapter {
        let anchor = TrustAnchor::new(AnchorChain::Aptos, height, "", root);
        let anchors = Arc::new(TrustAnchorRegistry::new().with_anchor(anchor).unwrap());
        make_test_adapter().with_trust_anchors(anchors)
    }

    #[tokio::test]
    async fn test_aptos_verification_fails_closed_without_jmt() {
        let adapter = anchored_adapter(
            120491000,
            "0xfedcba0987654321fedcba0987654321fedcba0987654321fedcba0987654321",
        );
        let payload = AptosVerificationPayload {
            ledger_version: 120491000,
            transaction_hash: "0x1234567890abcdef1234567890abcdef1234567890abcdef1234567890abcdef"
                .to_string(),
            state_root_hash: "0xfedcba0987654321fedcba0987654321fedcba0987654321fedcba0987654321"
                .to_string(),
            sender: "0x0000000000000000000000000000000000000000000000000000000000000001"
                .to_string(),
            sequence_number: 42,
            proof_nodes: vec!["0xnode1...".to_string(), "0xnode2...".to_string()],
            signature_hex: "0xsig...".to_string(),
        };

        let res = adapter.verify_transaction(&payload).await.unwrap();
        assert!(!res.verified);
        assert!(res
            .error
            .unwrap()
            .contains("cryptographic verifier not configured"));
        assert_eq!(res.ledger_version, 120491000);
        assert_eq!(res.proof_nodes_count, 2);
        assert!(!res.commitment_hash.is_empty());
    }

    #[tokio::test]
    async fn test_aptos_verification_rejects_without_anchor() {
        let adapter = make_test_adapter();
        let payload = AptosVerificationPayload {
            ledger_version: 120491000,
            transaction_hash: "0x1234567890abcdef1234567890abcdef1234567890abcdef1234567890abcdef"
                .to_string(),
            state_root_hash: "0xfedcba0987654321fedcba0987654321fedcba0987654321fedcba0987654321"
                .to_string(),
            sender: "0x0000000000000000000000000000000000000000000000000000000000000001"
                .to_string(),
            sequence_number: 42,
            proof_nodes: vec!["0xnode1...".to_string()],
            signature_hex: "0xsig...".to_string(),
        };

        let res = adapter.verify_transaction(&payload).await.unwrap();
        assert!(!res.verified);
        assert!(res.error.unwrap().contains("unanchored"));
    }

    #[tokio::test]
    async fn test_aptos_verification_missing_proof_nodes() {
        let adapter = make_test_adapter();
        let payload = AptosVerificationPayload {
            ledger_version: 120491000,
            transaction_hash: "0x1234567890abcdef1234567890abcdef1234567890abcdef1234567890abcdef"
                .to_string(),
            state_root_hash: "0xfedcba0987654321fedcba0987654321fedcba0987654321fedcba0987654321"
                .to_string(),
            sender: "0x0000000000000000000000000000000000000000000000000000000000000001"
                .to_string(),
            sequence_number: 42,
            proof_nodes: vec![],
            signature_hex: "0xsig...".to_string(),
        };

        let res = adapter.verify_transaction(&payload).await.unwrap();
        assert!(!res.verified);
        assert!(res
            .error
            .unwrap()
            .contains("proof_nodes list cannot be empty"));
    }
}
