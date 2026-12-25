//! The canonical Groth16 domains are a cross-repository contract: these same strings
//! are `internal/engine/src/bitcoin/groth16_verifier.rs` in `Conxian/conxian-gateway`.
//! Both sides used to compute a proof digest under a different prefix, so the same
//! proof hashed differently across the boundary. Pinning the digests here means the
//! next edit to a domain string fails locally instead of producing proofs that a
//! sibling verifier cannot reproduce.

use conxian_nexus::executor::bitvm_groth16::VerificationKeyId;
use sha2::{Digest, Sha256};

/// `SHA256(domain || u32_be(payload_length) || payload)`, the framing both repositories use.
fn framed(domain: &str, payload: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(domain.as_bytes());
    hasher.update((payload.len() as u32).to_be_bytes());
    hasher.update(payload);
    hasher.finalize().into()
}

#[test]
fn proof_digest_uses_the_domain_gateway_verifies_under() {
    let proof = b"canonical groth16 proof bytes";
    let expected = framed("CONXIAN-GROTH16-PROOF-DIGEST-V1", proof);
    let actual = conxian_nexus::executor::canonical_bitvm::proof_digest(proof);
    assert_eq!(
        hex::encode(actual),
        hex::encode(expected),
        "proof digest domain drifted from CONXIAN-GROTH16-PROOF-DIGEST-V1; \
         conxian-gateway/internal/engine/src/bitcoin/groth16_verifier.rs must change with it"
    );
}

#[test]
fn verification_key_id_uses_the_domain_gateway_verifies_under() {
    let key = b"verification key bytes";
    let expected = framed("CONXIAN-GROTH16-VERIFICATION-KEY-ID-V1", key);
    let actual = VerificationKeyId::from_key_bytes(key).expect("key bytes are in range");
    assert_eq!(
        hex::encode(actual.0),
        hex::encode(expected),
        "verification key id domain drifted from CONXIAN-GROTH16-VERIFICATION-KEY-ID-V1"
    );
}

#[test]
fn receipt_identity_stays_nexus_local() {
    // The receipt id is this node's audit identity, not a shared contract: it is not
    // in Gateway's domain list, and changing it would rewrite stored audit ids.
    let statement = [1u8; 32];
    let digest = [2u8; 32];
    let mut payload = [0u8; 64];
    payload[..32].copy_from_slice(&statement);
    payload[32..].copy_from_slice(&digest);
    let expected = hex::encode(framed(
        "CONXIAN-NEXUS-CANONICAL-BITVM-RECEIPT-ID-V1",
        &payload,
    ));
    let actual = conxian_nexus::executor::canonical_bitvm::receipt_id(statement, digest);
    assert_eq!(actual, expected);
}
