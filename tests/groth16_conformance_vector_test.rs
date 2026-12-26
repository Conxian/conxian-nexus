//! Conformance test for the shared Groth16 state-transition vector.
//!
//! `vectors/groth16-state-transition-v1.json` is the cross-repository contract
//! between Nexus, Gateway and the enclave SDK. This test proves that Nexus
//! reproduces every digest in it and rejects every listed mutation, so a change
//! in either direction fails here before it can fail in production.

use conxian_nexus::executor::bitvm_groth16::{
    parse_gateway_envelope_json, statement_hash, CanonicalGroth16Error,
    CanonicalStateTransitionVerifier, Groth16Curve, NexusStateTransition, PublicInputLayout,
    TrustedVerificationKeyConfig, TrustedVerificationKeyRegistry, VerificationKeyId,
    GROTH16_SCHEMA_VERSION, NEXUS_STATE_TRANSITION_CIRCUIT_ID,
    NEXUS_STATE_TRANSITION_PUBLIC_INPUTS,
};
use conxian_nexus::executor::canonical_bitvm::{proof_digest, receipt_id};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::sync::Arc;

fn vector() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/vectors/groth16-state-transition-v1.json"
    );
    let raw = std::fs::read_to_string(path).expect("conformance vector is checked in");
    serde_json::from_str(&raw).expect("conformance vector is valid JSON")
}

fn decode_hex(value: &str) -> Vec<u8> {
    hex::decode(value.trim_start_matches("0x")).expect("vector hex decodes")
}

fn registry(vector: &Value) -> Arc<TrustedVerificationKeyRegistry> {
    let key_bytes = decode_hex(
        vector["positive"]["verification_key"]
            .as_str()
            .expect("verification key present"),
    );
    let id_bytes = decode_hex(
        vector["positive"]["verification_key_id"]
            .as_str()
            .expect("verification key id present"),
    );
    let verification_key_id =
        VerificationKeyId(id_bytes.try_into().expect("32-byte verification key id"));

    assert_eq!(
        verification_key_id,
        VerificationKeyId::from_key_bytes(&key_bytes).expect("key id derives"),
        "vector key id must be the domain-separated digest of the key bytes"
    );

    let mut registry = TrustedVerificationKeyRegistry::default();
    registry
        .register(TrustedVerificationKeyConfig {
            schema_version: GROTH16_SCHEMA_VERSION,
            curve: Groth16Curve::Bn254,
            circuit_id: vector["profile"]["circuit_id"]
                .as_str()
                .expect("circuit id")
                .to_owned(),
            verification_key_id,
            public_input_count: NEXUS_STATE_TRANSITION_PUBLIC_INPUTS,
            public_input_layout: PublicInputLayout::NexusStateTransitionV1,
            enabled: true,
            verification_key_bytes: key_bytes,
        })
        .expect("vector key registers");
    Arc::new(registry)
}

fn transition(vector: &Value) -> NexusStateTransition {
    NexusStateTransition {
        prev_state_root: decode_hex(
            vector["context"]["previous_state_root"]
                .as_str()
                .expect("previous root"),
        )
        .try_into()
        .expect("32-byte previous root"),
        next_state_root: decode_hex(
            vector["context"]["next_state_root"]
                .as_str()
                .expect("next root"),
        )
        .try_into()
        .expect("32-byte next root"),
    }
}

fn current_height(vector: &Value) -> u64 {
    vector["context"]["current_block_height"]
        .as_u64()
        .expect("current height")
}

fn classify(error: &CanonicalGroth16Error) -> &'static str {
    match error {
        CanonicalGroth16Error::StatementHashMismatch { .. } => "statement_rejected",
        CanonicalGroth16Error::PublicInputMismatch { .. }
        | CanonicalGroth16Error::PublicInputCount { .. }
        | CanonicalGroth16Error::NonCanonicalFieldElement => "public_inputs_rejected",
        CanonicalGroth16Error::VerificationKeyNotFound(_)
        | CanonicalGroth16Error::VerificationKeyIdMismatch { .. }
        | CanonicalGroth16Error::VerificationKeyAssociationMismatch
        | CanonicalGroth16Error::RegistryLayoutMismatch
        | CanonicalGroth16Error::VerificationKeyDisabled
        | CanonicalGroth16Error::InvalidVerificationKey(_) => "key_rejected",
        CanonicalGroth16Error::InvalidBlockContext(_)
        | CanonicalGroth16Error::ProofFromFuture { .. }
        | CanonicalGroth16Error::ProofExpired { .. }
        | CanonicalGroth16Error::InvalidCurrentBlockHeight => "block_context_rejected",
        CanonicalGroth16Error::InvalidProof
        | CanonicalGroth16Error::InvalidProofEncoding(_)
        | CanonicalGroth16Error::AllZeroProof
        | CanonicalGroth16Error::PairingVerification(_)
        | CanonicalGroth16Error::MalformedEnvelope(_) => "proof_rejected",
        _ => "other_rejected",
    }
}

fn flip_hex_byte(value: &str, index: usize) -> String {
    let mut bytes = decode_hex(value);
    bytes[index] ^= 0xFF;
    hex::encode(bytes)
}

fn apply_mutation(envelope: &mut Value, mutation: &Value) {
    let target = mutation["target"].as_str().expect("mutation target");
    let operation = &mutation["operation"];
    let kind = operation["kind"].as_str().expect("mutation kind");

    let slot = match target {
        "block_context.network" => envelope["block_context"]["network"].take(),
        "block_context.block_height" => envelope["block_context"]["block_height"].take(),
        other => envelope[other].take(),
    };

    let mutated = match (kind, &slot) {
        ("flip_byte", Value::String(current)) => Value::String(flip_hex_byte(
            current,
            operation["index"].as_u64().unwrap() as usize,
        )),
        ("append_byte", Value::String(current)) => Value::String(format!(
            "{current}{}",
            operation["value"].as_str().expect("appended byte")
        )),
        ("swap", Value::Array(items)) => {
            let mut items = items.clone();
            let first = operation["first"].as_u64().unwrap() as usize;
            let second = operation["second"].as_u64().unwrap() as usize;
            items.swap(first, second);
            Value::Array(items)
        }
        ("set", _) => operation["value"].clone(),
        (other, _) => panic!("unsupported mutation kind {other}"),
    };

    match target {
        "block_context.network" => envelope["block_context"]["network"] = mutated,
        "block_context.block_height" => envelope["block_context"]["block_height"] = mutated,
        other => envelope[other] = mutated,
    }
}

#[test]
fn profile_matches_the_compiled_contract() {
    let vector = vector();
    assert_eq!(
        vector["profile"]["circuit_id"].as_str().unwrap(),
        NEXUS_STATE_TRANSITION_CIRCUIT_ID
    );
    assert_eq!(
        vector["profile"]["public_input_count"].as_u64().unwrap(),
        NEXUS_STATE_TRANSITION_PUBLIC_INPUTS as u64
    );
    assert_eq!(vector["profile"]["curve"].as_str().unwrap(), "bn254");
    assert_eq!(vector["profile"]["schema_version"].as_u64().unwrap(), 1);
    assert_eq!(
        vector["profile"]["public_input_layout"].as_str().unwrap(),
        "nexus-state-transition-v1"
    );
}

#[test]
fn positive_vector_reproduces_every_published_digest() {
    let vector = vector();
    let envelope = parse_gateway_envelope_json(vector["positive"]["envelope"].clone())
        .expect("vector envelope parses");
    let verifier = CanonicalStateTransitionVerifier::new(registry(&vector));

    let receipt = verifier
        .verify(&transition(&vector), &envelope, current_height(&vector))
        .expect("positive vector verifies");

    let expected = &vector["positive"]["expected"];
    assert_eq!(
        hex::encode(receipt.statement_hash),
        expected["statement_hash"].as_str().unwrap()
    );
    assert_eq!(
        hex::encode(receipt.verification_key_id.0),
        expected["verification_key_id"].as_str().unwrap()
    );
    assert_eq!(
        hex::encode(proof_digest(&envelope.proof)),
        expected["proof_digest"].as_str().unwrap()
    );
    assert_eq!(
        receipt_id(receipt.statement_hash, proof_digest(&envelope.proof)),
        expected["receipt_id"].as_str().unwrap()
    );
}

/// The proof digest must use the shared Groth16 contract domain, not a
/// repository-scoped one, so receipts compose with Gateway (conxian-nexus#972).
#[test]
fn proof_digest_uses_the_shared_contract_domain() {
    let vector = vector();
    let envelope = parse_gateway_envelope_json(vector["positive"]["envelope"].clone())
        .expect("vector envelope parses");

    let mut hasher = Sha256::new();
    hasher.update(b"CONXIAN-GROTH16-PROOF-DIGEST-V1");
    hasher.update((envelope.proof.len() as u32).to_be_bytes());
    hasher.update(&envelope.proof);
    let shared: [u8; 32] = hasher.finalize().into();

    assert_eq!(
        proof_digest(&envelope.proof),
        shared,
        "proof digest must match Gateway's CONXIAN-GROTH16-PROOF-DIGEST-V1 framing"
    );
}

#[test]
fn every_negative_vector_is_rejected_with_its_declared_class() {
    let vector = vector();
    let verifier = CanonicalStateTransitionVerifier::new(registry(&vector));
    let negatives = vector["negative"].as_array().expect("negative vectors");
    assert!(
        negatives.len() >= 6,
        "the vector set must keep mutation coverage"
    );

    for mutation in negatives {
        let name = mutation["name"].as_str().expect("mutation name");
        let expected_class = mutation["expect"].as_str().expect("expected class");
        let mut envelope_doc = vector["positive"]["envelope"].clone();
        apply_mutation(&mut envelope_doc, mutation);

        let mut envelope = match parse_gateway_envelope_json(envelope_doc) {
            Ok(envelope) => envelope,
            Err(error) => {
                assert_eq!(
                    classify(&error),
                    expected_class,
                    "mutation {name} rejected during parsing with {error}"
                );
                continue;
            }
        };

        // A negative vector must isolate one defect, so the statement integrity
        // check is re-satisfied unless the vector tests that check itself.
        if mutation["restate"].as_bool().unwrap_or(false) {
            envelope.statement_hash = statement_hash(&envelope).expect("mutated statement hashes");
        }

        let error = verifier
            .verify(&transition(&vector), &envelope, current_height(&vector))
            .expect_err(&format!("mutation {name} must be rejected"));
        assert_eq!(
            classify(&error),
            expected_class,
            "mutation {name} produced {error}"
        );
    }
}
