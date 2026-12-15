//! Trust anchors for external-chain verification.
//!
//! Every claim an adapter makes about another chain must be checked against a
//! value this node already trusts. A root, height, or block hash supplied in a
//! request is data to be proven, never the proof itself.
//!
//! Anchors are configured with [`TRUST_ANCHORS_ENV`] as a JSON array:
//!
//! ```json
//! [{"chain":"evm","height":19000000,"block_id":"0xabc...","state_root":"0xdef..."}]
//! ```
//!
//! A missing or mismatched anchor is a verification failure, not an error:
//! adapters return `valid: false` with `unanchored: ...` and never fall back to
//! caller-supplied values.

use serde::{Deserialize, Serialize};
use std::fmt;
use thiserror::Error;

pub const TRUST_ANCHORS_ENV: &str = "NEXUS_TRUST_ANCHORS";

/// Chains whose external claims are anchored by Nexus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnchorChain {
    Evm,
    Stacks,
    Sui,
    Aptos,
    Cosmos,
    Solana,
    /// Bitcoin block hashes the node has itself validated.
    Bitcoin,
    #[serde(rename = "bitvm3")]
    BitVm3,
    #[serde(rename = "groth16")]
    Groth16,
    Covenant,
}

impl AnchorChain {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Evm => "evm",
            Self::Stacks => "stacks",
            Self::Sui => "sui",
            Self::Aptos => "aptos",
            Self::Cosmos => "cosmos",
            Self::Solana => "solana",
            Self::Bitcoin => "bitcoin",
            Self::BitVm3 => "bitvm3",
            Self::Groth16 => "groth16",
            Self::Covenant => "covenant",
        }
    }
}

impl fmt::Display for AnchorChain {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Where an anchor came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnchorSource {
    /// Operator configuration (`NEXUS_TRUST_ANCHORS`).
    OperatorConfig,
    /// The node's own ingested, validated chain state.
    LocalChainState,
}

fn default_source() -> AnchorSource {
    AnchorSource::OperatorConfig
}

/// A value the node already trusts, and the claim it is allowed to settle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustAnchor {
    pub chain: AnchorChain,
    pub height: u64,
    /// Block, checkpoint, or client identifier this anchor belongs to.
    #[serde(default)]
    pub block_id: String,
    /// The anchored root: receipts root, state root, tx-merkle root, header hash.
    pub state_root: String,
    #[serde(default = "default_source")]
    pub source: AnchorSource,
}

impl TrustAnchor {
    pub fn new(
        chain: AnchorChain,
        height: u64,
        block_id: impl Into<String>,
        state_root: impl Into<String>,
    ) -> Self {
        Self {
            chain,
            height,
            block_id: normalize(&block_id.into()),
            state_root: normalize(&state_root.into()),
            source: AnchorSource::OperatorConfig,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TrustError {
    #[error("no trust anchor configured for chain {0}")]
    NotConfigured(AnchorChain),
    #[error("no trust anchor for chain {chain} at height {height}")]
    HeightMismatch { chain: AnchorChain, height: u64 },
    #[error("state root does not match the trust anchor for chain {chain}")]
    RootMismatch { chain: AnchorChain },
    #[error("block id does not match the trust anchor for chain {chain}")]
    BlockMismatch { chain: AnchorChain },
    #[error("invalid trust anchor configuration: {0}")]
    InvalidConfig(String),
}

/// Anchors known to this node, keyed by chain.
#[derive(Debug, Clone, Default)]
pub struct TrustAnchorRegistry {
    anchors: Vec<TrustAnchor>,
}

impl TrustAnchorRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.anchors.is_empty()
    }

    pub fn len(&self) -> usize {
        self.anchors.len()
    }

    pub fn from_json(raw: &str) -> Result<Self, TrustError> {
        let parsed: Vec<TrustAnchor> = serde_json::from_str(raw)
            .map_err(|e| TrustError::InvalidConfig(format!("malformed JSON: {e}")))?;
        let mut registry = Self::new();
        for anchor in parsed {
            registry.insert(anchor)?;
        }
        Ok(registry)
    }

    /// Load anchors from [`TRUST_ANCHORS_ENV`]. An unset or empty variable
    /// yields an empty registry, which makes every adapter fail closed.
    pub fn from_env() -> Result<Self, TrustError> {
        match std::env::var(TRUST_ANCHORS_ENV) {
            Ok(raw) if !raw.trim().is_empty() => Self::from_json(&raw),
            _ => Ok(Self::new()),
        }
    }

    pub fn insert(&mut self, anchor: TrustAnchor) -> Result<(), TrustError> {
        let anchor = TrustAnchor {
            block_id: normalize(&anchor.block_id),
            state_root: normalize(&anchor.state_root),
            ..anchor
        };
        if anchor.state_root.is_empty() {
            return Err(TrustError::InvalidConfig(format!(
                "anchor for {} has an empty state root",
                anchor.chain
            )));
        }
        if !anchor.block_id.is_empty()
            && self
                .anchors
                .iter()
                .any(|a| a.chain == anchor.chain && a.block_id == anchor.block_id)
        {
            return Err(TrustError::InvalidConfig(format!(
                "duplicate anchor for {} block {}",
                anchor.chain, anchor.block_id
            )));
        }
        self.anchors.push(anchor);
        Ok(())
    }

    pub fn with_anchor(mut self, anchor: TrustAnchor) -> Result<Self, TrustError> {
        self.insert(anchor)?;
        Ok(self)
    }

    pub fn require_height(
        &self,
        chain: AnchorChain,
        height: u64,
    ) -> Result<&TrustAnchor, TrustError> {
        self.anchors
            .iter()
            .find(|a| a.chain == chain && a.height == height)
            .ok_or_else(|| self.missing(chain, Some(height)))
    }

    pub fn require_root(
        &self,
        chain: AnchorChain,
        height: u64,
        state_root: &str,
    ) -> Result<&TrustAnchor, TrustError> {
        let anchor = self.require_height(chain, height)?;
        if anchor.state_root != normalize(state_root) {
            return Err(TrustError::RootMismatch { chain });
        }
        Ok(anchor)
    }

    pub fn require_block(
        &self,
        chain: AnchorChain,
        block_id: &str,
        state_root: &str,
    ) -> Result<&TrustAnchor, TrustError> {
        let wanted = normalize(block_id);
        if wanted.is_empty() {
            return Err(self.missing(chain, None));
        }
        let anchor = self
            .anchors
            .iter()
            .find(|a| a.chain == chain && a.block_id == wanted)
            .ok_or(TrustError::BlockMismatch { chain })?;
        if anchor.state_root != normalize(state_root) {
            return Err(TrustError::RootMismatch { chain });
        }
        Ok(anchor)
    }

    pub fn require_block_at(
        &self,
        chain: AnchorChain,
        height: u64,
        block_id: &str,
        state_root: &str,
    ) -> Result<&TrustAnchor, TrustError> {
        let anchor = self.require_block(chain, block_id, state_root)?;
        if anchor.height != height {
            return Err(TrustError::HeightMismatch { chain, height });
        }
        Ok(anchor)
    }

    fn missing(&self, chain: AnchorChain, height: Option<u64>) -> TrustError {
        match height {
            Some(height) if self.anchors.iter().any(|a| a.chain == chain) => {
                TrustError::HeightMismatch { chain, height }
            }
            _ => TrustError::NotConfigured(chain),
        }
    }
}

/// Normalise identifiers for comparison: strip a `0x` prefix and lowercase
/// hexadecimal values. Base58 identifiers are kept verbatim.
fn normalize(value: &str) -> String {
    let trimmed = value.trim();
    let stripped = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    if !stripped.is_empty() && stripped.chars().all(|c| c.is_ascii_hexdigit()) {
        stripped.to_ascii_lowercase()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn evm_anchor() -> TrustAnchor {
        TrustAnchor::new(AnchorChain::Evm, 19_000_000, "0xABC", "0xDEF")
    }

    #[test]
    fn parses_and_normalises_json() {
        let registry = TrustAnchorRegistry::from_json(
            r#"[{"chain":"evm","height":19000000,"block_id":"0xABC","state_root":"0xDEF"}]"#,
        )
        .unwrap();
        let anchor = registry
            .require_height(AnchorChain::Evm, 19_000_000)
            .unwrap();
        assert_eq!(anchor.block_id, "abc");
        assert_eq!(anchor.state_root, "def");
        assert_eq!(anchor.source, AnchorSource::OperatorConfig);
    }

    #[test]
    fn matches_regardless_of_prefix_and_case() {
        let registry = TrustAnchorRegistry::new()
            .with_anchor(evm_anchor())
            .unwrap();
        assert!(registry
            .require_block(AnchorChain::Evm, "0xabc", "def")
            .is_ok());
        assert!(registry
            .require_block_at(AnchorChain::Evm, 19_000_000, "abc", "0xDEF")
            .is_ok());
    }

    #[test]
    fn rejects_root_mismatch() {
        let registry = TrustAnchorRegistry::new()
            .with_anchor(evm_anchor())
            .unwrap();
        assert_eq!(
            registry
                .require_block(AnchorChain::Evm, "abc", "0x123")
                .unwrap_err(),
            TrustError::RootMismatch {
                chain: AnchorChain::Evm
            }
        );
    }

    #[test]
    fn rejects_block_mismatch() {
        let registry = TrustAnchorRegistry::new()
            .with_anchor(evm_anchor())
            .unwrap();
        assert_eq!(
            registry
                .require_block(AnchorChain::Evm, "0x999", "def")
                .unwrap_err(),
            TrustError::BlockMismatch {
                chain: AnchorChain::Evm
            }
        );
    }

    #[test]
    fn rejects_height_mismatch() {
        let registry = TrustAnchorRegistry::new()
            .with_anchor(evm_anchor())
            .unwrap();
        assert_eq!(
            registry
                .require_root(AnchorChain::Evm, 1, "def")
                .unwrap_err(),
            TrustError::HeightMismatch {
                chain: AnchorChain::Evm,
                height: 1
            }
        );
    }

    #[test]
    fn empty_registry_is_not_configured() {
        let registry = TrustAnchorRegistry::new();
        assert!(registry.is_empty());
        assert_eq!(
            registry.require_height(AnchorChain::Solana, 1).unwrap_err(),
            TrustError::NotConfigured(AnchorChain::Solana)
        );
    }

    #[test]
    fn rejects_duplicate_block_anchor() {
        let mut registry = TrustAnchorRegistry::new();
        registry.insert(evm_anchor()).unwrap();
        let duplicate = TrustAnchor::new(AnchorChain::Evm, 19_000_001, "0xabc", "0x111");
        assert!(matches!(
            registry.insert(duplicate),
            Err(TrustError::InvalidConfig(_))
        ));
    }

    #[test]
    fn rejects_empty_state_root() {
        let mut registry = TrustAnchorRegistry::new();
        let anchor = TrustAnchor::new(AnchorChain::Evm, 1, "0xabc", "");
        assert!(matches!(
            registry.insert(anchor),
            Err(TrustError::InvalidConfig(_))
        ));
    }

    #[test]
    fn rejects_malformed_json() {
        assert!(matches!(
            TrustAnchorRegistry::from_json("{not-json}"),
            Err(TrustError::InvalidConfig(_))
        ));
    }

    #[test]
    fn base58_identifiers_are_case_sensitive() {
        let anchor = TrustAnchor::new(AnchorChain::Solana, 1, "Gh9ZwEmd", "Gh9ZwEmd");
        let registry = TrustAnchorRegistry::new().with_anchor(anchor).unwrap();
        assert!(registry
            .require_block(AnchorChain::Solana, "Gh9ZwEmd", "Gh9ZwEmd")
            .is_ok());
        assert_eq!(
            registry
                .require_block(AnchorChain::Solana, "gh9zwemd", "Gh9ZwEmd")
                .unwrap_err(),
            TrustError::BlockMismatch {
                chain: AnchorChain::Solana
            }
        );
    }
}
