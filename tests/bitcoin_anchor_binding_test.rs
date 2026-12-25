//! Bitcoin anchor binding: the statement must name one real block and nothing else.
//!
//! The constants below are the verified mainnet facts of block 853871 — the block
//! that confirms the BitVMX SNARK-verifier execution transaction
//! `75eb2ad4f22263440fc4ceb61c51b0bb77721661dbfbec961358520b04107ec3`. Using a
//! recorded block keeps these tests offline while still binding to reality: if
//! the anchoring code stops discriminating between a real header and a
//! fabricated one, these tests fail.

use ark_bn254::{Bn254, Fr};
use ark_crypto_primitives::snark::{CircuitSpecificSetupSNARK, SNARK};
use ark_ff::PrimeField;
use ark_groth16::Groth16;
use ark_relations::{
    gr1cs::{ConstraintSynthesizer, ConstraintSystemRef, SynthesisError, Variable},
    lc,
};
use ark_serialize::CanonicalSerialize;
use ark_std::rand::SeedableRng;
use conxian_nexus::executor::bitvm_groth16::{
    derive_public_inputs, statement_hash, BitcoinBlockContext, BitcoinNetwork,
    CanonicalGroth16Error, CanonicalStateTransitionVerifier, GatewayGroth16Envelope, Groth16Curve,
    NexusStateTransition, PublicInputLayout, TrustedVerificationKeyConfig,
    TrustedVerificationKeyRegistry, VerificationKeyId, GROTH16_SCHEMA_VERSION,
    NEXUS_STATE_TRANSITION_CIRCUIT_ID, NEXUS_STATE_TRANSITION_PUBLIC_INPUTS,
};
use std::sync::Arc;

/// Mainnet block 853871 (2024-07-25T06:51:10Z, 3812 transactions).
const MAINNET_ANCHOR_HEIGHT: u64 = 853_871;
const MAINNET_ANCHOR_HASH: &str =
    "00000000000000000002f0325c03e3e29e80a7d92524b607ff359abbedad0bcd";
/// Six confirmations later.
const MAINNET_CURRENT_HEIGHT: u64 = 853_877;

#[derive(Clone)]
struct PublicInputEqualityCircuit {
    values: [Fr; NEXUS_STATE_TRANSITION_PUBLIC_INPUTS],
}

impl ConstraintSynthesizer<Fr> for PublicInputEqualityCircuit {
    fn generate_constraints(self, cs: ConstraintSystemRef<Fr>) -> Result<(), SynthesisError> {
        for value in self.values {
            let public = cs.new_input_variable(|| Ok(value))?;
            let witness = cs.new_witness_variable(|| Ok(value))?;
            cs.enforce_r1cs_constraint(|| lc![public], || lc![Variable::One], || lc![witness])?;
        }
        Ok(())
    }
}

fn decode_hex32(value: &str) -> [u8; 32] {
    hex::decode(value)
        .expect("hex")
        .try_into()
        .expect("32 bytes")
}

struct Anchored {
    transition: NexusStateTransition,
    envelope: GatewayGroth16Envelope,
    verifier: CanonicalStateTransitionVerifier,
}

fn anchored_at(context: BitcoinBlockContext) -> Anchored {
    let transition = NexusStateTransition {
        prev_state_root: decode_hex32(
            "1111111111111111111111111111111112121212121212121212121212121212",
        ),
        next_state_root: decode_hex32(
            "2121212121212121212121212121212122222222222222222222222222222222",
        ),
    };
    let witness_commitment = [0x44u8; 32];
    let public_inputs = derive_public_inputs(&transition, &context, witness_commitment)
        .expect("inputs")
        .to_vec();
    let values: [Fr; NEXUS_STATE_TRANSITION_PUBLIC_INPUTS] = public_inputs
        .iter()
        .map(|value| Fr::from_be_bytes_mod_order(value.as_bytes()))
        .collect::<Vec<_>>()
        .try_into()
        .expect("twelve inputs");

    let mut rng = ark_std::rand::rngs::StdRng::seed_from_u64(0xA11CE);
    let (pk, vk) = Groth16::<Bn254>::setup(
        PublicInputEqualityCircuit {
            values: [Fr::from(0u64); NEXUS_STATE_TRANSITION_PUBLIC_INPUTS],
        },
        &mut rng,
    )
    .expect("setup");
    let proof = Groth16::<Bn254>::prove(&pk, PublicInputEqualityCircuit { values }, &mut rng)
        .expect("prove");

    let mut vk_bytes = Vec::new();
    vk.serialize_compressed(&mut vk_bytes).expect("vk");
    let verification_key_id = VerificationKeyId::from_key_bytes(&vk_bytes).expect("vk id");
    let mut proof_bytes = Vec::new();
    proof.serialize_compressed(&mut proof_bytes).expect("proof");

    let mut envelope = GatewayGroth16Envelope {
        schema_version: GROTH16_SCHEMA_VERSION,
        curve: Groth16Curve::Bn254,
        circuit_id: NEXUS_STATE_TRANSITION_CIRCUIT_ID.to_owned(),
        verification_key_id,
        public_inputs,
        witness_commitment,
        block_context: context,
        proof: proof_bytes,
        statement_hash: [0; 32],
    };
    envelope.statement_hash = statement_hash(&envelope).expect("statement hash");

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

    Anchored {
        transition,
        envelope,
        verifier: CanonicalStateTransitionVerifier::new(Arc::new(registry)),
    }
}

fn mainnet_context() -> BitcoinBlockContext {
    BitcoinBlockContext {
        network: BitcoinNetwork::Mainnet,
        block_height: MAINNET_ANCHOR_HEIGHT,
        block_hash: decode_hex32(MAINNET_ANCHOR_HASH),
        max_valid_height: Some(MAINNET_ANCHOR_HEIGHT + 144),
    }
}

#[test]
fn proof_over_a_recorded_mainnet_block_verifies() {
    let anchored = anchored_at(mainnet_context());
    let receipt = anchored
        .verifier
        .verify(
            &anchored.transition,
            &anchored.envelope,
            MAINNET_CURRENT_HEIGHT,
        )
        .expect("recorded mainnet anchor verifies");
    assert_eq!(receipt.statement_hash, anchored.envelope.statement_hash);
}

#[test]
fn a_different_block_hash_at_the_same_height_is_rejected() {
    let anchored = anchored_at(mainnet_context());
    let mut forged = anchored.envelope.clone();
    // Same height, different header: a reorg, or a fabricated anchor.
    forged.block_context.block_hash = [0xAB; 32];
    forged.statement_hash = statement_hash(&forged).expect("restated");

    let error = anchored
        .verifier
        .verify(&anchored.transition, &forged, MAINNET_CURRENT_HEIGHT)
        .expect_err("a swapped block hash must not verify");
    assert!(
        matches!(error, CanonicalGroth16Error::PublicInputMismatch { .. }),
        "unexpected error: {error}"
    );
}

#[test]
fn an_anchor_above_the_trusted_tip_is_rejected() {
    let anchored = anchored_at(mainnet_context());
    let error = anchored
        .verifier
        .verify(
            &anchored.transition,
            &anchored.envelope,
            MAINNET_ANCHOR_HEIGHT - 1,
        )
        .expect_err("future anchor must not verify");
    assert!(
        matches!(error, CanonicalGroth16Error::ProofFromFuture { .. }),
        "unexpected error: {error}"
    );
}

#[test]
fn an_expired_statement_is_rejected() {
    let anchored = anchored_at(mainnet_context());
    let expiry = mainnet_context().max_valid_height.expect("expiry set");
    let error = anchored
        .verifier
        .verify(&anchored.transition, &anchored.envelope, expiry + 1)
        .expect_err("expired statement must not verify");
    assert!(
        matches!(error, CanonicalGroth16Error::ProofExpired { .. }),
        "unexpected error: {error}"
    );
}

#[test]
fn the_anchor_network_is_bound_into_the_statement() {
    let anchored = anchored_at(mainnet_context());
    let mut testnet_claim = anchored.envelope.clone();
    testnet_claim.block_context.network = BitcoinNetwork::Testnet;
    testnet_claim.statement_hash = statement_hash(&testnet_claim).expect("restated");

    let error = anchored
        .verifier
        .verify(&anchored.transition, &testnet_claim, MAINNET_CURRENT_HEIGHT)
        .expect_err("a mainnet proof relabelled as testnet must not verify");
    assert!(
        matches!(error, CanonicalGroth16Error::PublicInputMismatch { .. }),
        "unexpected error: {error}"
    );
}
