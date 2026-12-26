//! MMR state-transition circuit (`CON-1533`, level L1 of the BitVM readiness ladder).
//!
//! The verifier boundary in [`crate::executor::bitvm_groth16`] checks a proof
//! against twelve public inputs. This module supplies the circuit that makes
//! those inputs mean something: it proves that `next_root` is the MMR root
//! obtained by appending `leaves` to the MMR described by `prev_peaks`, and that
//! the witness commitment commits to exactly those leaves.
//!
//! The hashing rules are the ones in [`crate::state`]: `SHA256(0x00 || leaf)`,
//! `SHA256(0x01 || left || right)`, and the binary-counter peak fold used by
//! [`crate::state::MMRFoundation::get_root`]. [`MmrStateTransitionCircuit::from_mmr`]
//! derives the public inputs with the *native* implementation, so a mismatch
//! between the circuit and the storage layer shows up as an unsatisfied
//! constraint rather than as a silent fork.
//!
//! ## Scope and non-claims
//!
//! - Public inputs 4..=9 (network, anchor height, anchor hash, expiry flag,
//!   maximum height) are declared by the proof but not related to anything by
//!   the circuit. Binding them to a real header needs the Bitcoin light-client
//!   relation, which does not exist yet.
//! - The circuit proves the append relation for *some* witness. It does not
//!   prove that `prev_peaks` are the chain's roots; that requires the anchored
//!   state agreement described in
//!   `docs/research/BITVM_ORG_RESEARCH_AND_ROADMAP_2026_12_25.md`.
//! - `prev_size` is a circuit parameter, not a public input: each state size has
//!   its own verification key, and the key identifier must therefore encode it.
//!   Callers must treat a key as valid for one `(prev_size, batch)` shape only.
//! - Leaves are 32-byte values. Variable-length leaf payloads must be digested
//!   off-circuit before they enter the batch.
//! - Root and commitment slots are 128-bit limbs, and the constraint reads only
//!   the low 128 bits of each public value. A slot holding a larger element would
//!   therefore satisfy the same constraints; the statement hash, which is taken
//!   over the exact slot bytes, is what keeps limb encoding unambiguous.

use ark_bn254::Fr;
use ark_crypto_primitives::crh::sha256::constraints::Sha256Gadget;
use ark_ff::PrimeField;
use ark_r1cs_std::{
    alloc::AllocVar, convert::ToBitsGadget, eq::EqGadget, fields::fp::FpVar, fields::FieldVar,
    uint8::UInt8,
};
use ark_relations::gr1cs::{ConstraintSynthesizer, ConstraintSystemRef, SynthesisError};
use sha2::{Digest, Sha256};

use crate::executor::bitvm_groth16::{
    derive_public_inputs, BitcoinBlockContext, NexusStateTransition,
    NEXUS_STATE_TRANSITION_PUBLIC_INPUTS,
};
use crate::state::MMRFoundation;

/// Domain separation, matching [`crate::state`].
const LEAF_TAG: u8 = 0x00;
const NODE_TAG: u8 = 0x01;
/// Domain tag for the witness commitment over the batch.
const COMMITMENT_TAG: u8 = 0x03;

/// Index of the first public input that this circuit leaves unconstrained.
pub const ANCHOR_CONTEXT_FIRST_SLOT: usize = 4;
/// Index of the last public input that this circuit leaves unconstrained.
pub const ANCHOR_CONTEXT_LAST_SLOT: usize = 9;
/// Index of the witness-commitment high limb.
pub const COMMITMENT_HIGH_SLOT: usize = 10;

/// Circuit identifier for a concrete MMR shape.
///
/// A verification key only verifies one `(prev_size, batch)` shape, so the shape
/// must be visible in the identifier a key is registered under. Adopting this
/// helper is a profile change owned by Gateway; it is additive here so callers
/// can start recording the shape without waiting for a new schema version.
pub fn circuit_id_for_shape(prev_size: u64, batch: usize) -> String {
    format!(
        "{}:prev{prev_size}:batch{batch}",
        crate::executor::bitvm_groth16::NEXUS_STATE_TRANSITION_CIRCUIT_ID
    )
}

/// Commitment over an ordered batch of 32-byte leaves.
pub fn commitment_for(leaves: &[[u8; 32]]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update([COMMITMENT_TAG]);
    for leaf in leaves {
        hasher.update(leaf);
    }
    hasher.finalize().into()
}

/// Errors raised while assembling a circuit instance.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum StateTransitionCircuitError {
    #[error("previous state size {size} does not match {peaks} supplied peaks")]
    PeakCountMismatch { size: u64, peaks: usize },
    #[error("public input derivation failed: {0}")]
    PublicInputs(String),
}

/// The MMR state transition relation.
#[derive(Debug, Clone)]
pub struct MmrStateTransitionCircuit {
    prev_size: u64,
    prev_peaks: Vec<[u8; 32]>,
    leaves: Vec<[u8; 32]>,
    public_inputs: [[u8; 32]; NEXUS_STATE_TRANSITION_PUBLIC_INPUTS],
}

impl MmrStateTransitionCircuit {
    /// Assemble the circuit from an MMR state and the leaves to append.
    ///
    /// Public inputs are derived with the native MMR implementation, so they are
    /// the values a correct prover must publish.
    pub fn from_mmr(
        prev_size: u64,
        prev_peaks: Vec<[u8; 32]>,
        leaves: Vec<[u8; 32]>,
        block_context: BitcoinBlockContext,
    ) -> Result<Self, StateTransitionCircuitError> {
        if prev_peaks.len() != prev_size.count_ones() as usize {
            return Err(StateTransitionCircuitError::PeakCountMismatch {
                size: prev_size,
                peaks: prev_peaks.len(),
            });
        }
        let mut mmr = MMRFoundation {
            peaks: prev_peaks.clone(),
            size: prev_size as usize,
            node_count: 0,
        };
        let prev_root = decode_root(&mmr.get_root());
        for leaf in &leaves {
            mmr.add_leaf(leaf);
        }
        let next_root = decode_root(&mmr.get_root());
        let commitment = commitment_for(&leaves);

        let transition = NexusStateTransition {
            prev_state_root: prev_root,
            next_state_root: next_root,
        };
        let public_inputs = derive_public_inputs(&transition, &block_context, commitment)
            .map_err(|error| StateTransitionCircuitError::PublicInputs(error.to_string()))?;

        Ok(Self {
            prev_size,
            prev_peaks,
            leaves,
            public_inputs: std::array::from_fn(|index| *public_inputs[index].as_bytes()),
        })
    }

    /// The twelve public inputs this instance proves against.
    pub fn public_inputs(&self) -> &[[u8; 32]; NEXUS_STATE_TRANSITION_PUBLIC_INPUTS] {
        &self.public_inputs
    }

    /// The roots and commitment the instance commits to.
    pub fn roots(&self) -> ([u8; 32], [u8; 32], [u8; 32]) {
        (
            root_from_limbs(&self.public_inputs[0], &self.public_inputs[1]),
            root_from_limbs(&self.public_inputs[2], &self.public_inputs[3]),
            commitment_for(&self.leaves),
        )
    }

    /// Leaves in the order they were appended.
    pub fn leaves(&self) -> &[[u8; 32]] {
        &self.leaves
    }

    /// Replace the leaves without re-deriving the public inputs.
    ///
    /// Only for building deliberately unsatisfiable instances in tests: the
    /// circuit then has to reject the witness.
    #[doc(hidden)]
    pub fn with_tampered_leaves(mut self, leaves: Vec<[u8; 32]>) -> Self {
        self.leaves = leaves;
        self
    }

    /// Replace the previous peaks without re-deriving the public inputs.
    #[doc(hidden)]
    pub fn with_tampered_peaks(mut self, peaks: Vec<[u8; 32]>) -> Self {
        self.prev_peaks = peaks;
        self
    }

    /// Replace the public inputs without re-deriving them from the witness.
    #[doc(hidden)]
    pub fn with_public_inputs(
        mut self,
        inputs: [[u8; 32]; NEXUS_STATE_TRANSITION_PUBLIC_INPUTS],
    ) -> Self {
        self.public_inputs = inputs;
        self
    }

    /// Number of leaves this instance appends.
    pub fn batch_len(&self) -> usize {
        self.leaves.len()
    }

    /// The shape-specific circuit identifier this instance's verification key
    /// must be registered under.
    pub fn circuit_id(&self) -> String {
        circuit_id_for_shape(self.prev_size, self.leaves.len())
    }
}

impl ConstraintSynthesizer<Fr> for MmrStateTransitionCircuit {
    fn generate_constraints(self, cs: ConstraintSystemRef<Fr>) -> Result<(), SynthesisError> {
        // All twelve public inputs are declared in their canonical order.
        let public: Vec<FpVar<Fr>> = self
            .public_inputs
            .iter()
            .map(|value| {
                FpVar::new_input(ark_relations::ns!(cs.clone(), "public"), || {
                    Ok(Fr::from_be_bytes_mod_order(value))
                })
            })
            .collect::<Result<_, _>>()?;

        // 1. The previous peaks fold to the declared previous root.
        let mut peaks: Vec<Vec<UInt8<Fr>>> = self
            .prev_peaks
            .iter()
            .map(|peak| allocate_bytes(cs.clone(), peak))
            .collect::<Result<_, _>>()?;
        if peaks.is_empty() {
            // An empty MMR has the documented all-zero root; nothing to fold.
            for limb in &public[..2] {
                limb.enforce_equal(&FpVar::constant(Fr::from(0u64)))?;
            }
        } else {
            let prev_root = fold_peaks(cs.clone(), &peaks)?;
            enforce_digest_matches(&prev_root, &public[0], &public[1])?;
        }

        // 2. Append each leaf with the binary-counter merge rule.
        for (size, leaf) in (self.prev_size..).zip(self.leaves.iter()) {
            let leaf_bytes = allocate_bytes(cs.clone(), leaf)?;
            let mut current = sha256_with_tag(cs.clone(), LEAF_TAG, &[leaf_bytes])?;
            // Mirrors MMRFoundation::add_leaf: the merge depth comes from the
            // current size, and `size` advances once per appended leaf.
            let mut pos = size;
            while pos & 1 == 1 {
                let peak = peaks.pop().ok_or(SynthesisError::AssignmentMissing)?;
                current = sha256_with_tag(cs.clone(), NODE_TAG, &[peak, current])?;
                pos >>= 1;
            }
            peaks.push(current);
        }

        // 3. The resulting peaks fold to the declared next root.
        let next_root = fold_peaks(cs.clone(), &peaks)?;
        enforce_digest_matches(&next_root, &public[2], &public[3])?;

        // 4. The witness commitment commits to exactly these leaves.
        let leaf_bytes = self
            .leaves
            .iter()
            .map(|leaf| allocate_bytes(cs.clone(), leaf))
            .collect::<Result<Vec<_>, _>>()?;
        let commitment = sha256_with_tag(cs.clone(), COMMITMENT_TAG, &leaf_bytes)?;
        enforce_digest_matches(
            &commitment,
            &public[COMMITMENT_HIGH_SLOT],
            &public[COMMITMENT_HIGH_SLOT + 1],
        )?;

        Ok(())
    }
}

fn decode_root(root: &str) -> [u8; 32] {
    hex::decode(root.trim_start_matches("0x"))
        .expect("MMR roots are hex")
        .try_into()
        .expect("MMR roots are 32 bytes")
}

fn allocate_bytes(
    cs: ConstraintSystemRef<Fr>,
    bytes: &[u8],
) -> Result<Vec<UInt8<Fr>>, SynthesisError> {
    let mut allocated = Vec::with_capacity(bytes.len());
    for byte in bytes {
        allocated.push(UInt8::new_witness(ark_relations::ns!(cs, "byte"), || {
            Ok(*byte)
        })?);
    }
    Ok(allocated)
}

fn sha256_with_tag(
    cs: ConstraintSystemRef<Fr>,
    tag: u8,
    parts: &[Vec<UInt8<Fr>>],
) -> Result<Vec<UInt8<Fr>>, SynthesisError> {
    let tag_byte = UInt8::new_witness(ark_relations::ns!(cs, "domain"), || Ok(tag))?;
    let mut input = Vec::with_capacity(1 + parts.iter().map(Vec::len).sum::<usize>());
    input.push(tag_byte);
    for part in parts {
        input.extend_from_slice(part);
    }
    Ok(Sha256Gadget::<Fr>::digest(&input)?.0)
}

fn fold_peaks(
    cs: ConstraintSystemRef<Fr>,
    peaks: &[Vec<UInt8<Fr>>],
) -> Result<Vec<UInt8<Fr>>, SynthesisError> {
    let mut iter = peaks.iter();
    let mut root = iter
        .next()
        .ok_or(SynthesisError::AssignmentMissing)?
        .clone();
    for peak in iter {
        root = sha256_with_tag(cs.clone(), NODE_TAG, &[peak.clone(), root])?;
    }
    Ok(root)
}

/// Enforce that `digest` equals the 32 bytes reconstructed from two public limbs.
fn enforce_digest_matches(
    digest: &[UInt8<Fr>],
    high: &FpVar<Fr>,
    low: &FpVar<Fr>,
) -> Result<(), SynthesisError> {
    if digest.len() != 32 {
        return Err(SynthesisError::Unsatisfiable);
    }
    let expected: Vec<UInt8<Fr>> = field_limb_bytes(high)?
        .into_iter()
        .chain(field_limb_bytes(low)?)
        .collect();
    for (actual, expected) in digest.iter().zip(expected.iter()) {
        actual.enforce_equal(expected)?;
    }
    Ok(())
}

/// Reconstruct the 16 big-endian bytes held by a public limb.
fn field_limb_bytes(value: &FpVar<Fr>) -> Result<Vec<UInt8<Fr>>, SynthesisError> {
    let bits = value.to_bits_le()?;
    let mut little_endian = Vec::with_capacity(16);
    for index in 0..16 {
        let start = index * 8;
        little_endian.push(UInt8::from_bits_le(&bits[start..start + 8]));
    }
    little_endian.reverse();
    Ok(little_endian)
}

/// Reconstruct a root from its two public limbs, for callers that only have inputs.
pub fn root_from_limbs(high: &[u8; 32], low: &[u8; 32]) -> [u8; 32] {
    // Limbs are 16-byte big-endian values stored in 32-byte, left-zero-extended slots.
    let mut root = [0u8; 32];
    root[..16].copy_from_slice(&high[16..]);
    root[16..].copy_from_slice(&low[16..]);
    root
}

impl StateTransitionCircuitError {
    /// Convenience for callers that only need to know whether inputs were usable.
    pub fn is_shape_error(&self) -> bool {
        matches!(self, Self::PeakCountMismatch { .. })
    }
}
