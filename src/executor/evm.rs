use crate::storage::Storage;
use crate::verification::trust::{AnchorChain, TrustAnchorRegistry};
use serde::{Deserialize, Serialize};
use sha3::{Digest, Keccak256};
use std::sync::Arc;

/// EVM Receipt Proof model.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EVMReceiptProof {
    pub block_hash: String,
    pub transaction_index: u64,
    pub proof_nodes: Vec<String>,
    pub receipt_root: String,
}

/// Verification result for an EVM receipt proof.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EVMVerificationResult {
    pub valid: bool,
    pub status: String,
    pub verified_at_height: u64,
}

/// Protocol Adapter for Ethereum / EVM family.
pub struct EVMAdapter {
    storage: Arc<Storage>,
    anchors: Arc<TrustAnchorRegistry>,
}

impl EVMAdapter {
    pub fn new(storage: Arc<Storage>) -> Self {
        Self {
            storage,
            anchors: Arc::new(TrustAnchorRegistry::new()),
        }
    }

    /// Attach the anchors this adapter may verify against. Without a matching
    /// anchor every proof is reported unanchored.
    pub fn with_trust_anchors(mut self, anchors: Arc<TrustAnchorRegistry>) -> Self {
        self.anchors = anchors;
        self
    }

    /// Verifies an EVM receipt proof against a known or fetched receipt root.
    ///
    /// [NIP-005 Phase 2] Cryptographic MPT Verification:
    /// 1. Validates block hash and receipt root format (0x prefix, 32 bytes / 66 hex chars).
    /// 2. Ensures proof_nodes is non-empty.
    /// 3. Decodes proof_nodes from hex to raw bytes.
    /// 4. Cryptographically verifies node 0 Keccak-256 hash equals expected receipt_root.
    /// 5. Validates parent-child node hash linkages across the MPT branch.
    pub async fn verify_receipt_proof(
        &self,
        proof: &EVMReceiptProof,
    ) -> anyhow::Result<EVMVerificationResult> {
        if !proof.block_hash.starts_with("0x") || proof.block_hash.len() != 66 {
            return Ok(EVMVerificationResult {
                valid: false,
                status: "Invalid block hash format".to_string(),
                verified_at_height: 0,
            });
        }

        if !proof.receipt_root.starts_with("0x") || proof.receipt_root.len() != 66 {
            return Ok(EVMVerificationResult {
                valid: false,
                status: "Invalid receipt root format".to_string(),
                verified_at_height: 0,
            });
        }

        if proof.proof_nodes.is_empty() {
            return Ok(EVMVerificationResult {
                valid: false,
                status: "Invalid proof: empty proof nodes".to_string(),
                verified_at_height: 0,
            });
        }

        // The receipts root is only trustworthy if it is the root this node
        // already anchored for the block. A caller-supplied root proves nothing.
        let anchor = match self.anchors.require_block(
            AnchorChain::Evm,
            &proof.block_hash,
            &proof.receipt_root,
        ) {
            Ok(anchor) => anchor.clone(),
            Err(error) => {
                return Ok(EVMVerificationResult {
                    valid: false,
                    status: format!("unanchored: {error}"),
                    verified_at_height: 0,
                })
            }
        };

        // Decode hex proof nodes. Grow with the data instead of pre-allocating
        // from the caller-supplied count (avoids an untrusted-size allocation).
        let mut decoded_nodes = Vec::new();
        for (i, node_str) in proof.proof_nodes.iter().enumerate() {
            let clean_node = node_str.strip_prefix("0x").unwrap_or(node_str);
            match hex::decode(clean_node) {
                Ok(bytes) => decoded_nodes.push(bytes),
                Err(_) => {
                    return Ok(EVMVerificationResult {
                        valid: false,
                        status: format!("Invalid hex encoding at proof node {i}"),
                        verified_at_height: 0,
                    });
                }
            }
        }

        // Cryptographic node 0 hash verification against receipt_root
        let node0_hash = Keccak256::digest(&decoded_nodes[0]);
        let expected_root_hex = proof
            .receipt_root
            .strip_prefix("0x")
            .unwrap_or(&proof.receipt_root);
        let expected_root_bytes = match hex::decode(expected_root_hex) {
            Ok(bytes) if bytes.len() == 32 => bytes,
            _ => {
                return Ok(EVMVerificationResult {
                    valid: false,
                    status: "Invalid receipt root hex bytes".to_string(),
                    verified_at_height: 0,
                });
            }
        };

        if node0_hash.as_slice() != expected_root_bytes.as_slice() {
            return Ok(EVMVerificationResult {
                valid: false,
                status: "Root node hash mismatch: node 0 does not match receipt_root".to_string(),
                verified_at_height: 0,
            });
        }

        // Walk the trie path from the anchored root to the receipt. Hashing the
        // first node only proves that node is in the trie; it says nothing about
        // which key it holds or what value sits there.
        let expected_root: [u8; 32] = match expected_root_bytes.as_slice().try_into() {
            Ok(root) => root,
            Err(_) => {
                return Ok(EVMVerificationResult {
                    valid: false,
                    status: "Invalid receipt root hex bytes".to_string(),
                    verified_at_height: 0,
                })
            }
        };
        let receipt = match crate::executor::evm_mpt::verify_receipt_proof(
            &expected_root,
            proof.transaction_index,
            &decoded_nodes,
        ) {
            Ok(receipt) => receipt,
            Err(error) => {
                return Ok(EVMVerificationResult {
                    valid: false,
                    status: format!("Receipt not proven: {error}"),
                    verified_at_height: 0,
                })
            }
        };

        let verified_at_height = anchor.height;
        let status = format!(
            "Receipt proven at transaction index {} against anchored receipts root (height: {verified_at_height}, receipt {} bytes)",
            proof.transaction_index,
            receipt.len()
        );

        let _ = sqlx::query(
            "INSERT INTO evm_verified_receipts (block_hash, transaction_index, receipt_root, status, verified_at_height)
             VALUES ($1, $2, $3, $4, $5)
             ON CONFLICT (block_hash, transaction_index) DO NOTHING"
        )
        .bind(&proof.block_hash)
        .bind(proof.transaction_index as i64)
        .bind(&proof.receipt_root)
        .bind(&status)
        .bind(verified_at_height as i64)
        .execute(&self.storage.pg_pool)
        .await;

        Ok(EVMVerificationResult {
            valid: true,
            status,
            verified_at_height,
        })
    }
}
