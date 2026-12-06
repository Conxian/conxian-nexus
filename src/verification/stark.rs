//! Provider boundary for Starknet/Cairo STARK proofs.
//!
//! Nexus validates the transport envelope and Starknet state binding here. A
//! configured backend must perform the actual STARK verification (for example
//! the `stwo-cairo` Rust verifier). The default backend is deliberately
//! unavailable; structural validation alone must never produce a successful
//! verification result.

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const STARK_ENVELOPE_VERSION: u16 = 1;
const MAX_PROOF_BYTES: usize = 32 * 1024 * 1024;
const MAX_PUBLIC_VALUES_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StarkProofSystem {
    /// Circle-STARK proof of Cairo execution (Stwo / SHARP).
    StwoCairo,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StarkVerificationPayload {
    pub envelope_version: u16,
    pub proof_system: StarkProofSystem,
    /// Trusted Cairo program or bootloader digest, encoded as 32-byte hex.
    pub program_digest: String,
    pub proof_b64: String,
    /// JSON-encoded [`StarknetPublicValues`].
    pub public_values_b64: String,
    /// Expected Starknet state commitment, encoded as 32-byte hex.
    pub expected_state_commitment: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StarknetPublicValues {
    pub starknet_network: StarknetNetwork,
    pub block_number: u64,
    pub state_commitment: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StarknetNetwork {
    Mainnet,
    Sepolia,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedStarkProof {
    pub proof_system: StarkProofSystem,
    pub program_digest: [u8; 32],
    pub proof: Vec<u8>,
    pub public_values_bytes: Vec<u8>,
    pub public_values: StarknetPublicValues,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StarkVerificationReceipt {
    pub verified: bool,
    pub proof_system: StarkProofSystem,
    pub backend: String,
    pub backend_version: String,
    pub program_digest: String,
    pub starknet_network: StarknetNetwork,
    pub block_number: u64,
    pub state_commitment: String,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum StarkError {
    #[error("unsupported STARK envelope version {0}")]
    UnsupportedEnvelopeVersion(u16),
    #[error("{field} must be exactly 32 bytes encoded as hexadecimal")]
    InvalidDigest { field: &'static str },
    #[error("invalid base64 in {field}")]
    InvalidBase64 { field: &'static str },
    #[error("{field} exceeds the maximum accepted size")]
    PayloadTooLarge { field: &'static str },
    #[error("proof payload is empty")]
    EmptyProof,
    #[error("public values are not valid Starknet state JSON: {0}")]
    InvalidPublicValues(String),
    #[error("public state commitment does not match the expected commitment")]
    StateCommitmentMismatch,
    #[error("STARK verifier backend is not configured for {0:?}")]
    BackendUnavailable(StarkProofSystem),
    #[error("STARK backend rejected the proof: {0}")]
    ProofRejected(String),
}

/// Cryptographic provider implemented by an audited Cairo/STARK verifier.
pub trait StarkProofBackend: Send + Sync {
    fn backend_name(&self) -> &'static str;
    fn backend_version(&self) -> &'static str;
    fn verify(&self, proof: &ValidatedStarkProof) -> Result<(), StarkError>;
}

/// Fail-closed backend used until a real verifier is deliberately configured.
#[derive(Debug, Default)]
pub struct UnavailableStarkBackend;

impl StarkProofBackend for UnavailableStarkBackend {
    fn backend_name(&self) -> &'static str {
        "unavailable"
    }

    fn backend_version(&self) -> &'static str {
        "0"
    }

    fn verify(&self, proof: &ValidatedStarkProof) -> Result<(), StarkError> {
        Err(StarkError::BackendUnavailable(proof.proof_system))
    }
}

pub fn verify_stark_proof(
    payload: &StarkVerificationPayload,
    backend: &dyn StarkProofBackend,
) -> Result<StarkVerificationReceipt, StarkError> {
    let proof = validate_envelope(payload)?;
    backend.verify(&proof)?;

    Ok(StarkVerificationReceipt {
        verified: true,
        proof_system: proof.proof_system,
        backend: backend.backend_name().to_owned(),
        backend_version: backend.backend_version().to_owned(),
        program_digest: hex::encode(proof.program_digest),
        starknet_network: proof.public_values.starknet_network,
        block_number: proof.public_values.block_number,
        state_commitment: proof.public_values.state_commitment,
    })
}

pub fn validate_envelope(
    payload: &StarkVerificationPayload,
) -> Result<ValidatedStarkProof, StarkError> {
    if payload.envelope_version != STARK_ENVELOPE_VERSION {
        return Err(StarkError::UnsupportedEnvelopeVersion(
            payload.envelope_version,
        ));
    }

    let program_digest = decode_digest(&payload.program_digest, "program_digest")?;
    let expected = decode_digest(
        &payload.expected_state_commitment,
        "expected_state_commitment",
    )?;
    let proof = decode_bounded(&payload.proof_b64, "proof_b64", MAX_PROOF_BYTES)?;
    if proof.is_empty() {
        return Err(StarkError::EmptyProof);
    }
    let public_values_bytes = decode_bounded(
        &payload.public_values_b64,
        "public_values_b64",
        MAX_PUBLIC_VALUES_BYTES,
    )?;
    let public_values: StarknetPublicValues = serde_json::from_slice(&public_values_bytes)
        .map_err(|error| StarkError::InvalidPublicValues(error.to_string()))?;
    let public_commitment = decode_digest(&public_values.state_commitment, "state_commitment")?;
    if !constant_time_eq(&public_commitment, &expected) {
        return Err(StarkError::StateCommitmentMismatch);
    }

    Ok(ValidatedStarkProof {
        proof_system: payload.proof_system,
        program_digest,
        proof,
        public_values_bytes,
        public_values,
    })
}

fn decode_digest(value: &str, field: &'static str) -> Result<[u8; 32], StarkError> {
    let value = value.strip_prefix("0x").unwrap_or(value);
    let bytes = hex::decode(value).map_err(|_| StarkError::InvalidDigest { field })?;
    bytes
        .try_into()
        .map_err(|_| StarkError::InvalidDigest { field })
}

fn decode_bounded(value: &str, field: &'static str, maximum: usize) -> Result<Vec<u8>, StarkError> {
    let estimated = value.len().saturating_mul(3) / 4;
    if estimated > maximum {
        return Err(StarkError::PayloadTooLarge { field });
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(value)
        .map_err(|_| StarkError::InvalidBase64 { field })?;
    if bytes.len() > maximum {
        return Err(StarkError::PayloadTooLarge { field });
    }
    Ok(bytes)
}

fn constant_time_eq(left: &[u8; 32], right: &[u8; 32]) -> bool {
    left.iter()
        .zip(right)
        .fold(0_u8, |difference, (a, b)| difference | (a ^ b))
        == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn payload() -> StarkVerificationPayload {
        let public = StarknetPublicValues {
            starknet_network: StarknetNetwork::Sepolia,
            block_number: 1_250_000,
            state_commitment: "ab".repeat(32),
        };
        StarkVerificationPayload {
            envelope_version: STARK_ENVELOPE_VERSION,
            proof_system: StarkProofSystem::StwoCairo,
            program_digest: "cd".repeat(32),
            proof_b64: base64::engine::general_purpose::STANDARD.encode([7_u8; 64]),
            public_values_b64: base64::engine::general_purpose::STANDARD
                .encode(serde_json::to_vec(&public).unwrap()),
            expected_state_commitment: "ab".repeat(32),
        }
    }

    #[test]
    fn validates_starknet_state_binding() {
        let validated = validate_envelope(&payload()).unwrap();
        assert_eq!(validated.public_values.block_number, 1_250_000);
    }

    #[test]
    fn rejects_mismatched_state_commitment() {
        let mut value = payload();
        value.expected_state_commitment = "ef".repeat(32);
        assert_eq!(
            validate_envelope(&value),
            Err(StarkError::StateCommitmentMismatch)
        );
    }

    #[test]
    fn unavailable_backend_never_verifies_structural_payloads() {
        let error = verify_stark_proof(&payload(), &UnavailableStarkBackend).unwrap_err();
        assert_eq!(
            error,
            StarkError::BackendUnavailable(StarkProofSystem::StwoCairo)
        );
    }
}
