//! Emit the deterministic Groth16 state-transition conformance vector.
//!
//! ```text
//! cargo run --example generate_bitvm_groth16_fixture > vectors/groth16-state-transition-v1.json
//! ```
//!
//! The vector is the shared artefact between this repository, `conxian-gateway`
//! and `conxius-enclave-sdk`: one envelope, one verification key, and the
//! statement/proof/receipt digests that every implementation must reproduce
//! byte-for-byte. Regenerating it requires the same Arkworks versions and the
//! same deterministic seed; a diff in the output is a contract change, not
//! noise.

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
    CanonicalStateTransitionVerifier, GatewayGroth16Envelope, Groth16Curve, NexusStateTransition,
    PublicInputLayout, TrustedVerificationKeyConfig, TrustedVerificationKeyRegistry,
    VerificationKeyId, GROTH16_SCHEMA_VERSION, NEXUS_STATE_TRANSITION_CIRCUIT_ID,
    NEXUS_STATE_TRANSITION_PUBLIC_INPUTS,
};
use conxian_nexus::executor::canonical_bitvm::{proof_digest, receipt_id};
use serde_json::json;
use std::sync::Arc;

const DETERMINISTIC_SEED: u64 = 0x169;
const ANCHOR_HEIGHT: u64 = 840_000;
const CURRENT_HEIGHT: u64 = 840_010;

/// Fixture-only circuit: each public input equals a private witness copy. It
/// exercises the verifier boundary; it does not constrain a state transition.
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

fn hex(bytes: &[u8]) -> String {
    hex::encode(bytes)
}

fn main() {
    let mut prev_state_root = [0x11; 32];
    prev_state_root[16..].fill(0x12);
    let mut next_state_root = [0x21; 32];
    next_state_root[16..].fill(0x22);
    let transition = NexusStateTransition {
        prev_state_root,
        next_state_root,
    };
    let block_context = BitcoinBlockContext {
        network: BitcoinNetwork::Regtest,
        block_height: ANCHOR_HEIGHT,
        block_hash: [0x33; 32],
        max_valid_height: Some(840_144),
    };
    let witness_commitment = [0x44; 32];
    let public_inputs = derive_public_inputs(&transition, &block_context, witness_commitment)
        .expect("fixture inputs")
        .to_vec();
    let values: [Fr; NEXUS_STATE_TRANSITION_PUBLIC_INPUTS] = public_inputs
        .iter()
        .map(|value| Fr::from_be_bytes_mod_order(value.as_bytes()))
        .collect::<Vec<_>>()
        .try_into()
        .expect("twelve inputs");

    let mut rng = ark_std::rand::rngs::StdRng::seed_from_u64(DETERMINISTIC_SEED);
    let setup_circuit = PublicInputEqualityCircuit {
        values: [Fr::from(0u64); NEXUS_STATE_TRANSITION_PUBLIC_INPUTS],
    };
    let (pk, vk) = Groth16::<Bn254>::setup(setup_circuit, &mut rng).expect("setup");
    let proof = Groth16::<Bn254>::prove(&pk, PublicInputEqualityCircuit { values }, &mut rng)
        .expect("prove");

    let mut vk_bytes = Vec::new();
    vk.serialize_compressed(&mut vk_bytes).expect("vk encoding");
    let verification_key_id = VerificationKeyId::from_key_bytes(&vk_bytes).expect("vk id");
    let mut proof_bytes = Vec::new();
    proof
        .serialize_compressed(&mut proof_bytes)
        .expect("proof encoding");
    assert_eq!(proof_bytes.len(), 128, "canonical proof is 128 bytes");

    let mut envelope = GatewayGroth16Envelope {
        schema_version: GROTH16_SCHEMA_VERSION,
        curve: Groth16Curve::Bn254,
        circuit_id: NEXUS_STATE_TRANSITION_CIRCUIT_ID.to_owned(),
        verification_key_id,
        public_inputs: public_inputs.clone(),
        witness_commitment,
        block_context,
        proof: proof_bytes.clone(),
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
            verification_key_bytes: vk_bytes.clone(),
        })
        .expect("registry accepts the vector key");
    CanonicalStateTransitionVerifier::new(Arc::new(registry))
        .verify(&transition, &envelope, CURRENT_HEIGHT)
        .expect("generated vector must verify before it is published");

    let digest = proof_digest(&proof_bytes);

    let vector = json!({
        "profile": {
            "name": "groth16-state-transition-v1",
            "schema_version": GROTH16_SCHEMA_VERSION,
            "curve": "bn254",
            "circuit_id": NEXUS_STATE_TRANSITION_CIRCUIT_ID,
            "public_input_count": NEXUS_STATE_TRANSITION_PUBLIC_INPUTS,
            "public_input_layout": "nexus-state-transition-v1",
            "proof_bytes": 128,
            "framing": "SHA256(domain || u32_be(payload_length) || payload)",
            "generator": "cargo run --example generate_bitvm_groth16_fixture",
            "deterministic_seed": DETERMINISTIC_SEED,
            "arkworks": ["ark-groth16 0.6.0", "ark-bn254 0.6.0", "ark-serialize 0.6.0"],
            "circuit": "PublicInputEqualityCircuit (fixture; no state-transition constraints)"
        },
        "context": {
            "current_block_height": CURRENT_HEIGHT,
            "previous_state_root": format!("0x{}", hex(&prev_state_root)),
            "next_state_root": format!("0x{}", hex(&next_state_root))
        },
        "positive": {
            "verification_key_id": hex(&verification_key_id.0),
            "verification_key": hex(&vk_bytes),
            "envelope": {
                "schema_version": GROTH16_SCHEMA_VERSION,
                "curve": "bn254",
                "circuit_id": NEXUS_STATE_TRANSITION_CIRCUIT_ID,
                "verification_key_id": hex(&verification_key_id.0),
                "public_inputs": public_inputs
                    .iter()
                    .map(|value| hex(value.as_bytes()))
                    .collect::<Vec<_>>(),
                "witness_commitment": hex(&witness_commitment),
                "block_context": {
                    "network": "regtest",
                    "block_height": ANCHOR_HEIGHT,
                    "block_hash": hex(&[0x33u8; 32]),
                    "max_valid_height": 840_144,
                },
                "proof": hex(&proof_bytes),
                "statement_hash": hex(&envelope.statement_hash),
            },
            "expected": {
                "statement_hash": hex(&envelope.statement_hash),
                "proof_digest": hex(&digest),
                "receipt_id": receipt_id(envelope.statement_hash, digest),
                "verification_key_id": hex(&verification_key_id.0)
            }
        },
        "negative": [
            {
                "name": "mutated_proof_byte",
                "target": "proof",
                "operation": { "kind": "flip_byte", "index": 17 },
                "restate": true,
                "expect": "proof_rejected"
            },
            {
                "name": "trailing_proof_byte",
                "target": "proof",
                "operation": { "kind": "append_byte", "value": "00" },
                "restate": true,
                "expect": "proof_rejected"
            },
            {
                "name": "reordered_public_inputs",
                "target": "public_inputs",
                "operation": { "kind": "swap", "first": 0, "second": 1 },
                "restate": true,
                "expect": "public_inputs_rejected"
            },
            {
                "name": "mutated_witness_commitment",
                "target": "witness_commitment",
                "operation": { "kind": "flip_byte", "index": 0 },
                "restate": true,
                "expect": "public_inputs_rejected"
            },
            {
                "name": "unknown_verification_key",
                "target": "verification_key_id",
                "operation": { "kind": "set", "value": "11".repeat(32) },
                "restate": true,
                "expect": "key_rejected"
            },
            {
                "name": "mutated_statement_hash",
                "target": "statement_hash",
                "operation": { "kind": "flip_byte", "index": 0 },
                "expect": "statement_rejected"
            },
            {
                "name": "wrong_network",
                "target": "block_context.network",
                "operation": { "kind": "set", "value": "mainnet" },
                "restate": true,
                "expect": "public_inputs_rejected"
            },
            {
                "name": "anchor_above_current_height",
                "target": "block_context.block_height",
                "operation": { "kind": "set", "value": CURRENT_HEIGHT + 1 },
                "restate": true,
                "expect": "block_context_rejected"
            }
        ]
    });

    println!(
        "{}",
        serde_json::to_string_pretty(&vector).expect("vector serializes")
    );
}
