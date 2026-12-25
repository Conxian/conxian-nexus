//! BitVM3 dispute surfaces.
//!
//! Two distinct, deliberately separated surfaces live here:
//!
//! * [`Bitvm3Verifier::verify_core_dispute`] implements the on-chain check that
//!   BitVM3-core actually performs: the `Assert` output is a Taproot output
//!   whose disprove leaf is `Hashlock(H(L*))`, where `L*` is the garbled output
//!   label that decodes to `false`. A challenger publishes `L*` and spends that
//!   leaf. Verification is therefore a *preimage* check against a hashlock the
//!   node has anchored from the operator's `Assert` transaction, never against
//!   a value supplied in the request. This surface can return
//!   `authoritative = true`.
//! * [`Bitvm3Verifier::verify_fraud_proof`] is the earlier gate/wire-label
//!   observation surface. It recomputes a gate entry digest from
//!   caller-supplied wire *values* and compares it with a gate table anchored
//!   by a commitment that is itself derived from the payload. It is useful for
//!   inspecting a circuit graph, but it proves nothing: it cannot establish that
//!   the operator's committed circuit is the agreed function, nor that the
//!   supplied wire values are the operator's. It always reports
//!   `authoritative = false` and `evidence_class = "observation-only"`.
//!
//! Garbled-circuit evaluation itself happens off-chain, in the challenger. No
//! on-chain artefact carries a full circuit, so this module never claims to
//! have evaluated one.

use crate::verification::trust::{AnchorChain, TrustAnchorRegistry};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use thiserror::Error;

/// Evidence class of a verdict that is derived from caller-supplied structure.
pub const EVIDENCE_OBSERVATION_ONLY: &str = "observation-only";
/// Evidence class of a verdict bound to an anchored `Assert` output hashlock.
pub const EVIDENCE_CORE_HASHLOCK: &str = "bitvm3-core-hashlock";
/// Length of a garbled wire label in the BitVM3-core construction.
pub const BITVM3_WIRE_LABEL_BYTES: usize = 32;

/// Supported logic gate types for BitVM3 garbled circuit evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Bitvm3GateType {
    And,
    Xor,
    Nand,
}

/// Wire label commitment in a garbled circuit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireLabel {
    pub wire_id: u32,
    pub label: String,
    pub value: bool,
}

/// Commitment for a specific garbled gate within a circuit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateCommitment {
    pub gate_id: u32,
    pub gate_type: Bitvm3GateType,
    pub garbled_table_hashes: Vec<String>,
}

/// Dispute assertion asserting a specific gate equivocation or miscomputation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisputeAssertion {
    pub disputed_gate_id: u32,
    pub input_labels: Vec<WireLabel>,
    pub claimed_output_label: WireLabel,
    pub expected_output_digest: String,
}

/// Payload for verifying a BitVM3 garbled-circuit fraud proof dispute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bitvm3VerificationPayload {
    pub circuit_id: String,
    pub challenge_nonce: String,
    pub gate_commitments: Vec<GateCommitment>,
    pub dispute: DisputeAssertion,
}

/// Response returned after evaluating a BitVM3 fraud proof.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bitvm3VerificationResponse {
    pub is_valid_fraud_proof: bool,
    /// Always `false` for this surface. Consumers must not treat the verdict as
    /// evidence of operator fraud.
    pub authoritative: bool,
    /// Always [`EVIDENCE_OBSERVATION_ONLY`].
    pub evidence_class: String,
    pub circuit_id: String,
    pub disputed_gate_id: u32,
    pub proof_digest: String,
    pub message: String,
}

/// Request to open a BitVM3-core disprove leaf.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bitvm3CoreDisputeRequest {
    /// Identifier the node anchored from the operator's `Assert` transaction.
    /// Typically the `Assert` txid.
    pub assert_anchor_id: String,
    /// The revealed false-output wire label `L*`, 32 bytes of lowercase hex.
    pub revealed_false_output_label: String,
}

/// Verdict for a BitVM3-core disprove leaf.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bitvm3CoreDisputeResponse {
    /// True when the revealed label opens the anchored hashlock.
    pub fraud_proven: bool,
    /// True: the verdict is bound to a value that came from the chain, not the request.
    pub authoritative: bool,
    /// Always [`EVIDENCE_CORE_HASHLOCK`].
    pub evidence_class: String,
    pub assert_anchor_id: String,
    /// `SHA256(L*)` in lowercase hex, recomputed from the revealed label.
    pub hashlock: String,
}

/// Errors during BitVM3 fraud proof verification.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum Bitvm3VerificationError {
    #[error("Circuit ID cannot be empty")]
    EmptyCircuitId,
    #[error("Gate commitments cannot be empty")]
    EmptyGateCommitments,
    #[error("Invalid challenge nonce length")]
    InvalidChallengeNonce,
    #[error("Disputed gate {0} not found in circuit commitments")]
    GateNotFound(u32),
    #[error("Insufficient input wire labels for gate evaluation (requires at least 2)")]
    InsufficientInputLabels,
    #[error("Malformed wire label or digest hex")]
    MalformedHex,
    #[error("Garbled table entry hash mismatch for gate {0}")]
    GarbledTableHashMismatch(u32),
    #[error("No fraud detected: claimed output matches valid gate computation")]
    NoFraudDetected,
    #[error("Duplicate gate commitment for gate {0}")]
    DuplicateGate(u32),
    #[error("unanchored: {0}")]
    Unanchored(String),
    #[error("false-output wire label must be exactly {expected} bytes of hex, found {found}")]
    InvalidDisputeLabel { expected: usize, found: usize },
    #[error("assert anchor identifier cannot be empty")]
    EmptyAssertAnchorId,
}

/// BitVM3 garbled-circuit fraud proof verifier.
#[derive(Debug, Clone, Default)]
pub struct Bitvm3Verifier {
    anchors: Arc<TrustAnchorRegistry>,
}

impl Bitvm3Verifier {
    pub fn new() -> Self {
        Self::default()
    }

    /// Attach the anchors this verifier may dispute against.
    pub fn with_trust_anchors(mut self, anchors: Arc<TrustAnchorRegistry>) -> Self {
        self.anchors = anchors;
        self
    }

    /// Verifies a BitVM3 garbled-circuit fraud proof dispute payload.
    pub fn verify_fraud_proof(
        &self,
        payload: &Bitvm3VerificationPayload,
    ) -> Result<Bitvm3VerificationResponse, Bitvm3VerificationError> {
        if payload.circuit_id.trim().is_empty() {
            return Err(Bitvm3VerificationError::EmptyCircuitId);
        }
        if payload.gate_commitments.is_empty() {
            return Err(Bitvm3VerificationError::EmptyGateCommitments);
        }

        let challenge_nonce_bytes = hex::decode(&payload.challenge_nonce)
            .map_err(|_| Bitvm3VerificationError::MalformedHex)?;
        if challenge_nonce_bytes.len() != 32 {
            return Err(Bitvm3VerificationError::InvalidChallengeNonce);
        }

        // The gate table must be the one committed for this circuit. A caller
        // that supplies both the circuit and the dispute proves nothing.
        let commitment = circuit_commitment(&payload.circuit_id, &payload.gate_commitments)?;
        if let Err(error) =
            self.anchors
                .require_block(AnchorChain::BitVm3, &payload.circuit_id, &commitment)
        {
            return Err(Bitvm3VerificationError::Unanchored(error.to_string()));
        }

        let dispute = &payload.dispute;
        let gate = payload
            .gate_commitments
            .iter()
            .find(|g| g.gate_id == dispute.disputed_gate_id)
            .ok_or(Bitvm3VerificationError::GateNotFound(
                dispute.disputed_gate_id,
            ))?;

        if dispute.input_labels.len() < 2 {
            return Err(Bitvm3VerificationError::InsufficientInputLabels);
        }

        // 1. Evaluate expected logic gate output
        let in0 = dispute.input_labels[0].value;
        let in1 = dispute.input_labels[1].value;
        let expected_bool = match gate.gate_type {
            Bitvm3GateType::And => in0 && in1,
            Bitvm3GateType::Xor => in0 ^ in1,
            Bitvm3GateType::Nand => !(in0 && in1),
        };

        // 2. Decode wire labels for entry hash derivation
        let label0_bytes = hex::decode(&dispute.input_labels[0].label)
            .map_err(|_| Bitvm3VerificationError::MalformedHex)?;
        let label1_bytes = hex::decode(&dispute.input_labels[1].label)
            .map_err(|_| Bitvm3VerificationError::MalformedHex)?;
        let claimed_output_bytes = hex::decode(&dispute.claimed_output_label.label)
            .map_err(|_| Bitvm3VerificationError::MalformedHex)?;

        // 3. Compute garbled table entry hash: SHA256(gate_id || challenge_nonce || label0 || label1 || claimed_output_label)
        let mut hasher = Sha256::new();
        hasher.update(gate.gate_id.to_be_bytes());
        hasher.update(&challenge_nonce_bytes);
        hasher.update(&label0_bytes);
        hasher.update(&label1_bytes);
        hasher.update(&claimed_output_bytes);
        let entry_hash = hex::encode(hasher.finalize());

        // 4. Check if entry_hash exists in the gate's garbled_table_hashes
        if !gate
            .garbled_table_hashes
            .iter()
            .any(|h| h.eq_ignore_ascii_case(&entry_hash))
        {
            return Err(Bitvm3VerificationError::GarbledTableHashMismatch(
                gate.gate_id,
            ));
        }

        // 5. Check for fraud: if claimed_output_label.value != expected_bool OR claimed_output_label.label != expected_output_digest
        let value_mismatch = dispute.claimed_output_label.value != expected_bool;
        let label_mismatch = !dispute
            .claimed_output_label
            .label
            .eq_ignore_ascii_case(&dispute.expected_output_digest);

        let is_valid_fraud_proof = value_mismatch || label_mismatch;

        if !is_valid_fraud_proof {
            return Err(Bitvm3VerificationError::NoFraudDetected);
        }

        // Compute overall proof digest
        let mut proof_hasher = Sha256::new();
        proof_hasher.update(payload.circuit_id.as_bytes());
        proof_hasher.update(gate.gate_id.to_be_bytes());
        proof_hasher.update(&challenge_nonce_bytes);
        proof_hasher.update(entry_hash.as_bytes());
        let proof_digest = hex::encode(proof_hasher.finalize());

        Ok(Bitvm3VerificationResponse {
            is_valid_fraud_proof: true,
            authoritative: false,
            evidence_class: EVIDENCE_OBSERVATION_ONLY.to_string(),
            circuit_id: payload.circuit_id.clone(),
            disputed_gate_id: gate.gate_id,
            proof_digest,
            message: format!(
                "observation-only: gate {} inconsistency in circuit {} (value_mismatch={}, label_mismatch={}); wire values are caller-supplied and this is not fraud evidence",
                gate.gate_id, payload.circuit_id, value_mismatch, label_mismatch
            ),
        })
    }

    /// Verify a BitVM3-core disprove leaf.
    ///
    /// The node must have anchored, from the operator's `Assert` transaction,
    /// the hashlock of the false-output label under `assert_anchor_id`
    /// ([`AnchorChain::BitVm3`]). A disclosed label whose `SHA256` digest equals
    /// that anchored hashlock is the witness that spends the disprove leaf, so
    /// the operator cannot take the timeout path: fraud is proven.
    ///
    /// This is the only BitVM3 check in this module whose verdict is derived
    /// from an on-chain value rather than from the request body.
    ///
    /// Note: the digest algorithm must match the opcode in the concrete `Assert`
    /// script (`OP_SHA256` here). A deployment using `OP_HASH256` must anchor
    /// the double-SHA256 digest instead; the anchored value is authoritative,
    /// so mismatch fails closed rather than being retried.
    pub fn verify_core_dispute(
        &self,
        request: &Bitvm3CoreDisputeRequest,
    ) -> Result<Bitvm3CoreDisputeResponse, Bitvm3VerificationError> {
        if request.assert_anchor_id.trim().is_empty() {
            return Err(Bitvm3VerificationError::EmptyAssertAnchorId);
        }
        let label = hex::decode(&request.revealed_false_output_label)
            .map_err(|_| Bitvm3VerificationError::MalformedHex)?;
        if label.len() != BITVM3_WIRE_LABEL_BYTES {
            return Err(Bitvm3VerificationError::InvalidDisputeLabel {
                expected: BITVM3_WIRE_LABEL_BYTES,
                found: label.len(),
            });
        }

        let hashlock = hex::encode(Sha256::digest(&label));
        self.anchors
            .require_block(AnchorChain::BitVm3, &request.assert_anchor_id, &hashlock)
            .map_err(|error| Bitvm3VerificationError::Unanchored(error.to_string()))?;

        Ok(Bitvm3CoreDisputeResponse {
            fraud_proven: true,
            authoritative: true,
            evidence_class: EVIDENCE_CORE_HASHLOCK.to_string(),
            assert_anchor_id: request.assert_anchor_id.clone(),
            hashlock,
        })
    }
}

/// Canonical commitment over a circuit's gate table (NEXUS-BITVM3-CIRCUIT-V1).
///
/// Gates are ordered by `gate_id`; each entry commits the gate id, its type,
/// and every garbled-table hash as length-prefixed bytes.
pub fn circuit_commitment(
    circuit_id: &str,
    gates: &[GateCommitment],
) -> Result<String, Bitvm3VerificationError> {
    let mut ordered: Vec<&GateCommitment> = gates.iter().collect();
    ordered.sort_by_key(|gate| gate.gate_id);
    for pair in ordered.windows(2) {
        if pair[0].gate_id == pair[1].gate_id {
            return Err(Bitvm3VerificationError::DuplicateGate(pair[0].gate_id));
        }
    }

    let mut hasher = Sha256::new();
    hasher.update(b"nexus-bitvm3-circuit-v1");
    hasher.update(circuit_id.as_bytes());
    for gate in ordered {
        hasher.update(gate.gate_id.to_be_bytes());
        hasher.update([match gate.gate_type {
            Bitvm3GateType::And => 1u8,
            Bitvm3GateType::Xor => 2u8,
            Bitvm3GateType::Nand => 3u8,
        }]);
        hasher.update((gate.garbled_table_hashes.len() as u64).to_be_bytes());
        for hash in &gate.garbled_table_hashes {
            let bytes = hex::decode(hash).map_err(|_| Bitvm3VerificationError::MalformedHex)?;
            hasher.update((bytes.len() as u64).to_be_bytes());
            hasher.update(&bytes);
        }
    }
    Ok(hex::encode(hasher.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::verification::trust::TrustAnchor;

    fn anchored(payload: &Bitvm3VerificationPayload) -> Bitvm3Verifier {
        let commitment = circuit_commitment(&payload.circuit_id, &payload.gate_commitments)
            .expect("test payload commits");
        let anchor = TrustAnchor::new(AnchorChain::BitVm3, 1, &payload.circuit_id, commitment);
        Bitvm3Verifier::new().with_trust_anchors(Arc::new(
            TrustAnchorRegistry::new().with_anchor(anchor).unwrap(),
        ))
    }

    fn sample_nonce_hex() -> String {
        hex::encode([7u8; 32])
    }

    fn sample_digest_hex(byte: u8) -> String {
        hex::encode([byte; 32])
    }

    fn compute_entry_hash(
        gate_id: u32,
        nonce_hex: &str,
        l0_hex: &str,
        l1_hex: &str,
        out_hex: &str,
    ) -> String {
        let nonce_bytes = hex::decode(nonce_hex).unwrap();
        let l0 = hex::decode(l0_hex).unwrap();
        let l1 = hex::decode(l1_hex).unwrap();
        let out = hex::decode(out_hex).unwrap();

        let mut hasher = Sha256::new();
        hasher.update(gate_id.to_be_bytes());
        hasher.update(&nonce_bytes);
        hasher.update(&l0);
        hasher.update(&l1);
        hasher.update(&out);
        hex::encode(hasher.finalize())
    }

    #[test]
    fn test_bitvm3_fraud_proof_success_value_mismatch() {
        let gate_id = 42;
        let nonce = sample_nonce_hex();
        let l0 = sample_digest_hex(1);
        let l1 = sample_digest_hex(2);
        let claimed_out_label = sample_digest_hex(3);
        let expected_correct_digest = sample_digest_hex(4);

        let entry_hash = compute_entry_hash(gate_id, &nonce, &l0, &l1, &claimed_out_label);

        let payload = Bitvm3VerificationPayload {
            circuit_id: "bitvm3-circuit-alpha".to_string(),
            challenge_nonce: nonce,
            gate_commitments: vec![GateCommitment {
                gate_id,
                gate_type: Bitvm3GateType::And,
                garbled_table_hashes: vec![entry_hash],
            }],
            dispute: DisputeAssertion {
                disputed_gate_id: gate_id,
                input_labels: vec![
                    WireLabel {
                        wire_id: 1,
                        label: l0,
                        value: true,
                    },
                    WireLabel {
                        wire_id: 2,
                        label: l1,
                        value: true,
                    },
                ],
                claimed_output_label: WireLabel {
                    wire_id: 3,
                    label: claimed_out_label,
                    value: false, // AND(true, true) is true, but claimed false => Fraud!
                },
                expected_output_digest: expected_correct_digest,
            },
        };

        let res = anchored(&payload).verify_fraud_proof(&payload).unwrap();
        assert!(res.is_valid_fraud_proof);
        assert_eq!(res.disputed_gate_id, 42);
        assert_eq!(res.circuit_id, "bitvm3-circuit-alpha");
    }

    #[test]
    fn test_bitvm3_rejects_empty_circuit() {
        let payload = Bitvm3VerificationPayload {
            circuit_id: "".to_string(),
            challenge_nonce: sample_nonce_hex(),
            gate_commitments: vec![],
            dispute: DisputeAssertion {
                disputed_gate_id: 1,
                input_labels: vec![],
                claimed_output_label: WireLabel {
                    wire_id: 3,
                    label: sample_digest_hex(1),
                    value: true,
                },
                expected_output_digest: sample_digest_hex(1),
            },
        };

        let err = anchored(&payload).verify_fraud_proof(&payload).unwrap_err();
        assert_eq!(err, Bitvm3VerificationError::EmptyCircuitId);
    }

    #[test]
    fn test_bitvm3_rejects_unanchored_circuit() {
        let gate_id = 7;
        let nonce = sample_nonce_hex();
        let l0 = sample_digest_hex(1);
        let l1 = sample_digest_hex(2);
        let out = sample_digest_hex(3);
        let entry_hash = compute_entry_hash(gate_id, &nonce, &l0, &l1, &out);
        let payload = Bitvm3VerificationPayload {
            circuit_id: "unanchored-circuit".to_string(),
            challenge_nonce: nonce,
            gate_commitments: vec![GateCommitment {
                gate_id,
                gate_type: Bitvm3GateType::Xor,
                garbled_table_hashes: vec![entry_hash],
            }],
            dispute: DisputeAssertion {
                disputed_gate_id: gate_id,
                input_labels: vec![
                    WireLabel {
                        wire_id: 1,
                        label: l0,
                        value: true,
                    },
                    WireLabel {
                        wire_id: 2,
                        label: l1,
                        value: false,
                    },
                ],
                claimed_output_label: WireLabel {
                    wire_id: 3,
                    label: out,
                    value: true,
                },
                expected_output_digest: sample_digest_hex(4),
            },
        };

        let err = Bitvm3Verifier::new()
            .verify_fraud_proof(&payload)
            .unwrap_err();
        assert!(matches!(err, Bitvm3VerificationError::Unanchored(_)));
    }

    #[test]
    fn test_bitvm3_rejects_missing_gate() {
        let payload = Bitvm3VerificationPayload {
            circuit_id: "circuit-1".to_string(),
            challenge_nonce: sample_nonce_hex(),
            gate_commitments: vec![GateCommitment {
                gate_id: 10,
                gate_type: Bitvm3GateType::Xor,
                garbled_table_hashes: vec![sample_digest_hex(9)],
            }],
            dispute: DisputeAssertion {
                disputed_gate_id: 99, // missing
                input_labels: vec![
                    WireLabel {
                        wire_id: 1,
                        label: sample_digest_hex(1),
                        value: true,
                    },
                    WireLabel {
                        wire_id: 2,
                        label: sample_digest_hex(2),
                        value: false,
                    },
                ],
                claimed_output_label: WireLabel {
                    wire_id: 3,
                    label: sample_digest_hex(3),
                    value: true,
                },
                expected_output_digest: sample_digest_hex(3),
            },
        };

        let err = anchored(&payload).verify_fraud_proof(&payload).unwrap_err();
        assert_eq!(err, Bitvm3VerificationError::GateNotFound(99));
    }

    fn core_anchored(assert_id: &str, label: &[u8; 32]) -> Bitvm3Verifier {
        let hashlock = hex::encode(Sha256::digest(label));
        let anchor = TrustAnchor::new(AnchorChain::BitVm3, 1, assert_id, &hashlock);
        Bitvm3Verifier::new().with_trust_anchors(Arc::new(
            TrustAnchorRegistry::new().with_anchor(anchor).unwrap(),
        ))
    }

    #[test]
    fn test_bitvm3_core_dispute_opens_anchored_hashlock() {
        let label = [0xA5u8; 32];
        let request = Bitvm3CoreDisputeRequest {
            assert_anchor_id: "assert-txid-1".to_string(),
            revealed_false_output_label: hex::encode(label),
        };

        let verdict = core_anchored("assert-txid-1", &label)
            .verify_core_dispute(&request)
            .expect("anchored label opens the disprove leaf");

        assert!(verdict.fraud_proven);
        assert!(verdict.authoritative);
        assert_eq!(verdict.evidence_class, EVIDENCE_CORE_HASHLOCK);
        assert_eq!(verdict.hashlock, hex::encode(Sha256::digest(label)));
        assert_eq!(verdict.assert_anchor_id, "assert-txid-1");
    }

    #[test]
    fn test_bitvm3_core_dispute_rejects_wrong_label() {
        let anchored_label = [0xA5u8; 32];
        let request = Bitvm3CoreDisputeRequest {
            assert_anchor_id: "assert-txid-1".to_string(),
            revealed_false_output_label: hex::encode([0x5Au8; 32]),
        };

        let err = core_anchored("assert-txid-1", &anchored_label)
            .verify_core_dispute(&request)
            .unwrap_err();
        assert!(matches!(err, Bitvm3VerificationError::Unanchored(_)));
    }

    #[test]
    fn test_bitvm3_core_dispute_rejects_unanchored_assert() {
        let label = [0x11u8; 32];
        let request = Bitvm3CoreDisputeRequest {
            assert_anchor_id: "some-other-assert".to_string(),
            revealed_false_output_label: hex::encode(label),
        };

        let err = core_anchored("assert-txid-1", &label)
            .verify_core_dispute(&request)
            .unwrap_err();
        assert!(matches!(err, Bitvm3VerificationError::Unanchored(_)));
    }

    #[test]
    fn test_bitvm3_core_dispute_rejects_short_label() {
        let request = Bitvm3CoreDisputeRequest {
            assert_anchor_id: "assert-txid-1".to_string(),
            revealed_false_output_label: hex::encode([0x11u8; 31]),
        };

        let err = core_anchored("assert-txid-1", &[0x11u8; 32])
            .verify_core_dispute(&request)
            .unwrap_err();
        assert_eq!(
            err,
            Bitvm3VerificationError::InvalidDisputeLabel {
                expected: 32,
                found: 31
            }
        );
    }

    #[test]
    fn test_bitvm3_core_dispute_rejects_empty_anchor_id() {
        let request = Bitvm3CoreDisputeRequest {
            assert_anchor_id: "   ".to_string(),
            revealed_false_output_label: hex::encode([0x11u8; 32]),
        };

        let err = core_anchored("assert-txid-1", &[0x11u8; 32])
            .verify_core_dispute(&request)
            .unwrap_err();
        assert_eq!(err, Bitvm3VerificationError::EmptyAssertAnchorId);
    }

    #[test]
    fn test_bitvm3_observation_verdict_is_never_authoritative() {
        let gate_id = 42;
        let nonce = sample_nonce_hex();
        let l0 = sample_digest_hex(1);
        let l1 = sample_digest_hex(2);
        let claimed_out_label = sample_digest_hex(3);
        let entry_hash = compute_entry_hash(gate_id, &nonce, &l0, &l1, &claimed_out_label);

        let payload = Bitvm3VerificationPayload {
            circuit_id: "bitvm3-circuit-alpha".to_string(),
            challenge_nonce: nonce,
            gate_commitments: vec![GateCommitment {
                gate_id,
                gate_type: Bitvm3GateType::And,
                garbled_table_hashes: vec![entry_hash],
            }],
            dispute: DisputeAssertion {
                disputed_gate_id: gate_id,
                input_labels: vec![
                    WireLabel {
                        wire_id: 1,
                        label: l0,
                        value: true,
                    },
                    WireLabel {
                        wire_id: 2,
                        label: l1,
                        value: true,
                    },
                ],
                claimed_output_label: WireLabel {
                    wire_id: 3,
                    label: claimed_out_label,
                    value: false,
                },
                expected_output_digest: sample_digest_hex(4),
            },
        };

        let verdict = anchored(&payload).verify_fraud_proof(&payload).unwrap();
        assert!(!verdict.authoritative);
        assert_eq!(verdict.evidence_class, EVIDENCE_OBSERVATION_ONLY);
    }
}
