//! The MMR state-transition circuit must reproduce [`NexusState`]/[`MMRFoundation`]
//! semantics exactly, and must reject any witness that does not.
//!
//! These tests run the constraint system directly (`is_satisfied`), which needs
//! no trusted setup and therefore belongs in the default test run. The Groth16
//! end-to-end test is separate and gated, because a real setup over a SHA-256
//! circuit is minutes of CPU.

use ark_bn254::Fr;
use ark_relations::gr1cs::{ConstraintSynthesizer, ConstraintSystem};
use conxian_nexus::executor::bitvm_groth16::{BitcoinBlockContext, BitcoinNetwork};
use conxian_nexus::state::MMRFoundation;
use conxian_nexus::verification::state_transition_circuit::{
    commitment_for, root_from_limbs, MmrStateTransitionCircuit, StateTransitionCircuitError,
};

fn context() -> BitcoinBlockContext {
    BitcoinBlockContext {
        network: BitcoinNetwork::Regtest,
        block_height: 840_000,
        block_hash: [0x33; 32],
        max_valid_height: Some(840_144),
    }
}

fn leaf(seed: u8) -> [u8; 32] {
    [seed; 32]
}

/// Build the previous MMR state by appending `seeds`, then return the
/// circuit that appends `batch`.
fn instance(seeds: &[u8], batch: &[u8]) -> MmrStateTransitionCircuit {
    let mut mmr = MMRFoundation::new();
    for seed in seeds {
        mmr.add_leaf(&leaf(*seed));
    }
    let leaves: Vec<[u8; 32]> = batch.iter().map(|seed| leaf(*seed)).collect();
    MmrStateTransitionCircuit::from_mmr(mmr.size as u64, mmr.peaks.clone(), leaves, context())
        .expect("instance assembles")
}

fn satisfied(circuit: MmrStateTransitionCircuit) -> bool {
    let cs = ConstraintSystem::<Fr>::new_ref();
    circuit
        .generate_constraints(cs.clone())
        .expect("constraints generate");
    let result = cs.is_satisfied().expect("satisfaction is computable");
    if !result {
        eprintln!(
            "unsatisfied: {:?} of {} constraints",
            cs.which_is_unsatisfied(),
            cs.num_constraints()
        );
    }
    result
}

#[test]
fn circuit_roots_match_the_native_mmr() {
    let circuit = instance(&[1, 2, 3], &[4, 5]);

    let mut native = MMRFoundation::new();
    for seed in [1u8, 2, 3] {
        native.add_leaf(&leaf(seed));
    }
    let expected_prev = native.get_root();
    for seed in [4u8, 5] {
        native.add_leaf(&leaf(seed));
    }
    let expected_next = native.get_root();

    let inputs = circuit.public_inputs();
    let (prev, next, commitment) = circuit.roots();
    assert_eq!(
        format!("0x{}", hex::encode(prev)),
        expected_prev,
        "circuit must reuse the native previous root"
    );
    assert_eq!(
        format!("0x{}", hex::encode(next)),
        expected_next,
        "circuit must reuse the native next root"
    );
    // The root also has to be reconstructible from the two published limbs.
    assert_eq!(
        root_from_limbs(&inputs[0], &inputs[1]),
        prev,
        "previous-root limbs must reconstruct the root"
    );
    assert_eq!(
        root_from_limbs(&inputs[2], &inputs[3]),
        next,
        "next-root limbs must reconstruct the root"
    );
    assert_eq!(commitment, commitment_for(circuit.leaves()));
}

#[test]
fn an_honest_witness_satisfies_the_constraint_system() {
    let circuit = instance(&[1, 2, 3], &[4, 5]);
    let cs = ConstraintSystem::<Fr>::new_ref();
    circuit
        .generate_constraints(cs.clone())
        .expect("constraints generate");
    assert!(
        cs.is_satisfied().expect("satisfaction"),
        "an honest MMR append must satisfy the circuit"
    );
}

#[test]
fn a_tampered_leaf_breaks_the_constraint_system() {
    let circuit = instance(&[1, 2, 3], &[4, 5]).with_tampered_leaves(vec![leaf(4), leaf(9)]);
    assert!(
        !satisfied(circuit),
        "swapping a committed leaf must break the append and commitment constraints"
    );
}

#[test]
fn tampered_previous_peaks_break_the_constraint_system() {
    let mut circuit = instance(&[1, 2, 3], &[4, 5]);
    let mut mmr = MMRFoundation::new();
    for seed in [1u8, 2, 3] {
        mmr.add_leaf(&leaf(seed));
    }
    let mut peaks = mmr.peaks.clone();
    peaks[0][0] ^= 0xFF;
    circuit = circuit.with_tampered_peaks(peaks);
    assert!(
        !satisfied(circuit),
        "previous peaks that no longer fold to the declared root must be rejected"
    );
}

#[test]
fn a_forged_next_root_breaks_the_constraint_system() {
    let mut circuit = instance(&[1, 2, 3], &[4, 5]);
    let mut inputs = *circuit.public_inputs();
    inputs[3][31] ^= 0xFF;
    circuit = circuit.with_public_inputs(inputs);
    assert!(
        !satisfied(circuit),
        "a next root the witness does not produce must be rejected"
    );
}

#[test]
fn a_forged_commitment_breaks_the_constraint_system() {
    let mut circuit = instance(&[1, 2, 3], &[4, 5]);
    let mut inputs = *circuit.public_inputs();
    inputs[10][31] ^= 0xFF;
    circuit = circuit.with_public_inputs(inputs);
    assert!(
        !satisfied(circuit),
        "a witness commitment the batch does not produce must be rejected"
    );
}

#[test]
fn peak_count_must_match_the_previous_size() {
    let error = MmrStateTransitionCircuit::from_mmr(3, vec![[0u8; 32]], vec![], context())
        .expect_err("3 leaves have two peaks");
    assert_eq!(
        error,
        StateTransitionCircuitError::PeakCountMismatch { size: 3, peaks: 1 }
    );
    assert!(error.is_shape_error());
}

#[test]
fn appending_to_an_empty_state_uses_the_documented_zero_root() {
    let circuit = MmrStateTransitionCircuit::from_mmr(0, vec![], vec![leaf(1)], context())
        .expect("genesis append assembles");
    let inputs = circuit.public_inputs();
    assert_eq!(inputs[0], [0u8; 32], "previous root high limb is zero");
    assert_eq!(inputs[1], [0u8; 32], "previous root low limb is zero");
    assert!(
        satisfied(circuit),
        "a genesis append must satisfy the circuit"
    );
}

// ── Gadget-level diagnostics ────────────────────────────────────────────────
// These pin the two primitives the circuit composes, so a failure points at the
// gadget wiring instead of at the MMR relation.

mod gadget {
    use super::*;
    use ark_crypto_primitives::crh::sha256::constraints::Sha256Gadget;
    use ark_ff::PrimeField;
    use ark_r1cs_std::{
        alloc::AllocVar, convert::ToBitsGadget, eq::EqGadget, fields::fp::FpVar, uint8::UInt8,
    };
    use ark_relations::gr1cs::{ConstraintSystem, ConstraintSystemRef, SynthesisError};
    use sha2::{Digest, Sha256};

    fn witness_bytes(
        cs: ConstraintSystemRef<Fr>,
        bytes: &[u8],
    ) -> Result<Vec<UInt8<Fr>>, SynthesisError> {
        bytes
            .iter()
            .map(|byte| UInt8::new_witness(ark_relations::ns!(cs.clone(), "b"), || Ok(*byte)))
            .collect()
    }

    #[test]
    fn sha256_gadget_matches_native_sha256() {
        let message: Vec<u8> = std::iter::once(0u8).chain([7u8; 32]).collect();
        let native: [u8; 32] = Sha256::digest(&message).into();

        let cs = ConstraintSystem::<Fr>::new_ref();
        let input = witness_bytes(cs.clone(), &message).unwrap();
        let digest = Sha256Gadget::<Fr>::digest(&input).unwrap().0;
        let expected = witness_bytes(cs.clone(), &native).unwrap();
        for (actual, expected) in digest.iter().zip(expected.iter()) {
            actual.enforce_equal(expected).unwrap();
        }
        assert!(
            cs.is_satisfied().unwrap(),
            "the SHA-256 gadget must reproduce native SHA-256"
        );
    }

    #[test]
    fn public_limb_reconstructs_its_big_endian_bytes() {
        let mut limb = [0u8; 32];
        limb[16..].copy_from_slice(&[
            0xAB, 0xCD, 0x01, 0x23, 0x45, 0x67, 0x89, 0xEF, 0xFE, 0xDC, 0xBA, 0x98, 0x76, 0x54,
            0x32, 0x10,
        ]);

        let cs = ConstraintSystem::<Fr>::new_ref();
        let public = FpVar::new_input(ark_relations::ns!(cs.clone(), "limb"), || {
            Ok(Fr::from_be_bytes_mod_order(&limb))
        })
        .unwrap();
        let bits = public.to_bits_le().unwrap();
        let mut little_endian = Vec::new();
        for index in 0..16 {
            little_endian.push(UInt8::from_bits_le(&bits[index * 8..index * 8 + 8]));
        }
        little_endian.reverse();

        let expected = witness_bytes(cs.clone(), &limb[16..]).unwrap();
        for (actual, expected) in little_endian.iter().zip(expected.iter()) {
            actual.enforce_equal(expected).unwrap();
        }
        assert!(
            cs.is_satisfied().unwrap(),
            "limb bit decomposition must match the published bytes"
        );
    }
}

#[test]
fn each_shape_gets_its_own_circuit_identifier() {
    use conxian_nexus::verification::state_transition_circuit::circuit_id_for_shape;

    let a = circuit_id_for_shape(3, 1);
    let b = circuit_id_for_shape(3, 2);
    let c = circuit_id_for_shape(7, 1);
    assert_ne!(a, b, "batch length must be visible in the identifier");
    assert_ne!(a, c, "previous size must be visible in the identifier");
    assert!(a.starts_with("conxian-nexus-state-transition-bn254-v1"));

    let circuit = instance(&[1, 2, 3], &[4, 5]);
    assert_eq!(circuit.circuit_id(), circuit_id_for_shape(3, 2));
}
