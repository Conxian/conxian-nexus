//! Jubilee epoch state compaction: deterministic epoch roots + Bitcoin anchor.
//!
//! A thin, deterministic layer over `lib_conxian_core::jubilee::merkle` (RFC
//! 6962 domain separation + promotion). It is additive to [`super::NexusState`]'s
//! legacy in-memory Merkle/MMR tree: the epoch root never overwrites
//! `state_root`, and the header chain preserves audit continuity after
//! intermediate leaves are pruned.

use lib_conxian_core::jubilee::merkle::{
    epoch_empty_root, epoch_leaf_hash, merkle_proof_v1, merkle_root_v1, verify_inclusion_v1,
    EpochId, InclusionProof,
};
use serde::{Deserialize, Serialize};

/// Domain tag for the minimal on-chain anchor payload.
pub const ANCHOR_TAG: &[u8] = b"CONXIAN-JUBILEE-ANCHOR/v1";

/// Canonical sealed header for one epoch, chaining to the previous root.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EpochHeader {
    pub epoch: EpochId,
    pub epoch_root: [u8; 32],
    pub prev_epoch_root: [u8; 32],
    pub leaf_count: u64,
    pub bitcoin_height_hint: u64,
}

/// Minimal on-chain anchor payload: a data commitment, never raw data or PII.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EpochCommitment {
    pub epoch: EpochId,
    pub epoch_root: [u8; 32],
    pub bitcoin_height_hint: u64,
}

impl EpochCommitment {
    /// Deterministic anchor bytes: tag + epoch + 32-byte root. Nothing else.
    pub fn anchor_bytes(&self) -> Vec<u8> {
        let mut buf = Vec::with_capacity(ANCHOR_TAG.len() + 8 + 32);
        buf.extend_from_slice(ANCHOR_TAG);
        buf.extend_from_slice(&self.epoch.to_be_bytes());
        buf.extend_from_slice(&self.epoch_root);
        buf
    }
}

/// An append-only journal of canonical leaf digests and sealed epoch headers.
#[derive(Debug, Clone, Default)]
pub struct EpochJournal {
    epoch: EpochId,
    leaves: Vec<[u8; 32]>,
    headers: Vec<EpochHeader>,
}

impl EpochJournal {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn epoch(&self) -> EpochId {
        self.epoch
    }

    pub fn leaf_count(&self) -> u64 {
        self.leaves.len() as u64
    }

    pub fn headers(&self) -> &[EpochHeader] {
        &self.headers
    }

    pub fn latest_header(&self) -> Option<&EpochHeader> {
        self.headers.last()
    }

    /// Append a settled routing observation and return its domain-separated leaf
    /// hash. The leaf is bound to the current epoch, so it cannot be replayed
    /// into a later epoch.
    pub fn append(&mut self, observation_bytes: &[u8]) -> [u8; 32] {
        let leaf = epoch_leaf_hash(self.epoch, observation_bytes);
        self.leaves.push(leaf);
        leaf
    }

    /// Seal the current epoch: compute the canonical root, chain it to the
    /// previous root, prune the leaves, and advance the epoch index.
    pub fn seal(&mut self, bitcoin_height_hint: u64) -> EpochHeader {
        let prev_epoch_root = self
            .headers
            .last()
            .map(|h| h.epoch_root)
            .unwrap_or_else(|| epoch_empty_root(0));
        let epoch_root = if self.leaves.is_empty() {
            epoch_empty_root(self.epoch)
        } else {
            merkle_root_v1(&self.leaves)
        };
        let header = EpochHeader {
            epoch: self.epoch,
            epoch_root,
            prev_epoch_root,
            leaf_count: self.leaves.len() as u64,
            bitcoin_height_hint,
        };
        self.headers.push(header.clone());
        self.leaves.clear();
        self.epoch += 1;
        header
    }

    pub fn anchor_commitment(&self, header: &EpochHeader) -> EpochCommitment {
        EpochCommitment {
            epoch: header.epoch,
            epoch_root: header.epoch_root,
            bitcoin_height_hint: header.bitcoin_height_hint,
        }
    }

    /// Build an inclusion proof for a leaf still present in the open epoch.
    pub fn proof(&self, leaf: &[u8; 32]) -> Option<InclusionProof> {
        let index = self.leaves.iter().position(|l| l == leaf)?;
        merkle_proof_v1(self.epoch, &self.leaves, index)
    }

    /// Statelessly verify an inclusion proof against its epoch.
    pub fn verify(&self, proof: &InclusionProof, epoch: EpochId) -> bool {
        verify_inclusion_v1(proof, epoch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lib_conxian_core::jubilee::merkle::node_hash;

    fn leaf(epoch: EpochId, bytes: &[u8]) -> [u8; 32] {
        epoch_leaf_hash(epoch, bytes)
    }

    #[test]
    fn empty_seal_uses_tagged_empty_root() {
        let mut j = EpochJournal::new();
        let h = j.seal(800_000);
        assert_eq!(h.epoch, 0);
        assert_eq!(h.epoch_root, epoch_empty_root(0));
        assert_eq!(h.prev_epoch_root, epoch_empty_root(0));
        assert_eq!(h.leaf_count, 0);
    }

    #[test]
    fn headers_chain_previous_root() {
        let mut j = EpochJournal::new();
        j.append(b"a");
        let h0 = j.seal(100);
        j.append(b"b");
        let h1 = j.seal(101);
        assert_eq!(h1.epoch, 1);
        assert_eq!(h1.prev_epoch_root, h0.epoch_root);
    }

    #[test]
    fn odd_leaf_is_promoted() {
        // Three leaves -> root = H(H(a,b), c) with promotion, matching the spec.
        let a = leaf(0, b"a");
        let b = leaf(0, b"b");
        let c = leaf(0, b"c");
        assert_eq!(merkle_root_v1(&[a, b, c]), node_hash(node_hash(a, b), c));
    }

    #[test]
    fn leaf_is_epoch_bound() {
        assert_ne!(leaf(0, b"x"), leaf(1, b"x"));
    }

    #[test]
    fn proof_verifies_in_open_epoch() {
        let mut j = EpochJournal::new();
        let a = j.append(b"a");
        let _b = j.append(b"b");
        let _c = j.append(b"c");
        let proof = j.proof(&a).unwrap();
        assert!(j.verify(&proof, 0));
        assert!(!j.verify(&proof, 1));
    }

    #[test]
    fn anchor_payload_is_minimal() {
        let mut j = EpochJournal::new();
        j.append(b"settled-routing-state");
        let h = j.seal(812_345);
        let c = j.anchor_commitment(&h);
        let bytes = c.anchor_bytes();
        assert_eq!(bytes.len(), ANCHOR_TAG.len() + 8 + 32);
        assert_eq!(&bytes[..ANCHOR_TAG.len()], ANCHOR_TAG);
        assert_eq!(
            &bytes[ANCHOR_TAG.len()..ANCHOR_TAG.len() + 8],
            &h.epoch.to_be_bytes()
        );
        assert_eq!(&bytes[ANCHOR_TAG.len() + 8..], &h.epoch_root);
    }
}
