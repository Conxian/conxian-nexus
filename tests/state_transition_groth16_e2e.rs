//! End-to-end: a Groth16 proof over the *real* MMR state-transition circuit is
//! accepted by the production verifier boundary, and every mutation of it is not.
//!
//! This is the only test that runs a trusted setup for the transition relation,
//! which costs minutes of CPU and hundreds of megabytes of RAM. Enable it with:
//!
//! ```text
//! NEXUS_BITVM_E2E=1 cargo test --test state_transition_groth16_e2e --release
//! ```
//!
//! Run it in release: proving is 10-50x slower in a debug build.

use ark_bn254::Bn254;
use ark_crypto_primitives::snark::{CircuitSpecificSetupSNARK, SNARK};
use ark_groth16::Groth16;
use ark_serialize::CanonicalSerialize;
use ark_std::rand::SeedableRng;
use conxian_nexus::executor::bitvm_groth16::{
    statement_hash, BitcoinBlockContext, BitcoinNetwork, CanonicalGroth16Error,
    CanonicalStateTransitionVerifier, GatewayGroth16Envelope, Groth16Curve, NexusStateTransition,
    PublicInputLayout, TrustedVerificationKeyConfig, TrustedVerificationKeyRegistry,
    VerificationKeyId, GROTH16_SCHEMA_VERSION, NEXUS_STATE_TRANSITION_CIRCUIT_ID,
    NEXUS_STATE_TRANSITION_PUBLIC_INPUTS,
};
use conxian_nexus::state::MMRFoundation;
use conxian_nexus::verification::state_transition_circuit::{
    root_from_limbs, MmrStateTransitionCircuit,
};
use std::sync::Arc;

const CURRENT_HEIGHT: u64 = 840_010;

fn enabled() -> bool {
    std::env::var("NEXUS_BITVM_E2E").is_ok()
}

fn context() -> BitcoinBlockContext {
    BitcoinBlockContext {
        network: BitcoinNetwork::Regtest,
        block_height: 840_000,
        block_hash: [0x33; 32],
        max_valid_height: Some(840_144),
    }
}

fn circuit() -> MmrStateTransitionCircuit {
    let mut mmr = MMRFoundation::new();
    for seed in [1u8, 2, 3] {
        mmr.add_leaf(&[seed; 32]);
    }
    MmrStateTransitionCircuit::from_mmr(
        mmr.size as u64,
        mmr.peaks.clone(),
        vec![[4u8; 32]],
        context(),
    )
    .expect("circuit assembles")
}

fn verified(
    circuit: MmrStateTransitionCircuit,
) -> (
    CanonicalStateTransitionVerifier,
    GatewayGroth16Envelope,
    NexusStateTransition,
) {
    let inputs = *circuit.public_inputs();
    let (prev_root, next_root, commitment) = circuit.roots();
    let transition = NexusStateTransition {
        prev_state_root: prev_root,
        next_state_root: next_root,
    };

    let mut rng = ark_std::rand::rngs::StdRng::seed_from_u64(0xE2E);
    let (pk, vk) = Groth16::<Bn254>::setup(circuit.clone(), &mut rng).expect("setup");
    let proof = Groth16::<Bn254>::prove(&pk, circuit, &mut rng).expect("prove");

    let mut vk_bytes = Vec::new();
    vk.serialize_compressed(&mut vk_bytes).expect("vk");
    let verification_key_id = VerificationKeyId::from_key_bytes(&vk_bytes).expect("vk id");
    let mut proof_bytes = Vec::new();
    proof.serialize_compressed(&mut proof_bytes).expect("proof");
    assert_eq!(proof_bytes.len(), 128);

    let mut registry = TrustedVerificationKeyRegistry::default();
    registry
        .register(TrustedVerificationKeyConfig {
            schema_version: GROTH16_SCHEMA_VERSION,
            curve: Groth16Curve::Bn254,
            circuit_id: NEXUS_STATE_TRANSITION_CIRCUIT_ID.to_owned(),
            verification_key_id,
            public_input_count: NEXUS_STATE_TRANSITION_PUBLIC_INPUTS,
            public_input_layout: PublicInputLayout::NexusStateTransitionV1,
            enabled: true,
            verification_key_bytes: vk_bytes,
        })
        .expect("registry");

    let mut envelope = GatewayGroth16Envelope {
        schema_version: GROTH16_SCHEMA_VERSION,
        curve: Groth16Curve::Bn254,
        circuit_id: NEXUS_STATE_TRANSITION_CIRCUIT_ID.to_owned(),
        verification_key_id,
        public_inputs: inputs
            .iter()
            .map(|slot| {
                conxian_nexus::executor::bitvm_groth16::FieldElement::from_bytes(*slot)
                    .expect("canonical slot")
            })
            .collect(),
        witness_commitment: commitment,
        block_context: context(),
        proof: proof_bytes,
        statement_hash: [0; 32],
    };
    envelope.statement_hash = statement_hash(&envelope).expect("statement hash");

    (
        CanonicalStateTransitionVerifier::new(Arc::new(registry)),
        envelope,
        transition,
    )
}

#[test]
fn real_state_transition_proof_is_accepted_by_the_production_verifier() {
    if !enabled() {
        eprintln!("skipping: set NEXUS_BITVM_E2E=1 to run the trusted-setup end-to-end test");
        return;
    }

    let (verifier, envelope, transition) = verified(circuit());
    let receipt = verifier
        .verify(&transition, &envelope, CURRENT_HEIGHT)
        .expect("a proof over the real transition relation must verify");
    assert_eq!(receipt.statement_hash, envelope.statement_hash);

    // The published limbs reconstruct the roots the circuit committed to.
    let prev = root_from_limbs(
        envelope.public_inputs[0].as_bytes(),
        envelope.public_inputs[1].as_bytes(),
    );
    assert_eq!(prev, transition.prev_state_root);
}

#[test]
fn a_proof_over_the_real_circuit_is_rejected_when_the_statement_moves() {
    if !enabled() {
        eprintln!("skipping: set NEXUS_BITVM_E2E=1 to run the trusted-setup end-to-end test");
        return;
    }

    let (verifier, envelope, transition) = verified(circuit());

    // A different next root is a different statement for the same proof.
    let mut forged = transition;
    forged.next_state_root[0] ^= 0xFF;
    let error = verifier
        .verify(&forged, &envelope, CURRENT_HEIGHT)
        .expect_err("a moved root must not verify");
    assert!(
        matches!(error, CanonicalGroth16Error::PublicInputMismatch { .. }),
        "unexpected error: {error}"
    );
}
