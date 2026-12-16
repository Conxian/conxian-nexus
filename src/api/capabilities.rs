//! Registered observation components. Registration does not establish live support.
use crate::api::rest::AppState;
use axum::{extract::State, http::header, Json};
use lib_conxian_core::capability::CHAIN_TAXONOMY_VERSION;
use lib_conxian_core::control_model::{chain_family_for, Chain, ALL_CHAINS};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Render an enum's `snake_case` serde name (the wire identity), if any.
fn snake(value: &impl serde::Serialize) -> Option<String> {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
}

/// Resolve a runtime adapter id to a Core taxonomy chain, when one exists.
fn chain_for_adapter_id(adapter_id: &str) -> Option<Chain> {
    ALL_CHAINS
        .iter()
        .find(|chain| snake(chain).as_deref() == Some(adapter_id))
        .cloned()
}

/// Runtime configuration that decides whether an adapter can actually observe.
/// Only endpoints the service reads are listed; an adapter without one stays
/// `not_configured` no matter what the SDK registry advertises (Nexus #418).
#[derive(Debug, Clone, Copy, Default)]
pub struct ObservationRuntimeConfig {
    pub stacks_rpc_configured: bool,
}

impl ObservationRuntimeConfig {
    pub fn from_env() -> Self {
        fn set(key: &str) -> bool {
            std::env::var(key)
                .map(|value| !value.trim().is_empty())
                .unwrap_or(false)
        }
        Self {
            stacks_rpc_configured: set("STACKS_NODE_RPC_URL"),
        }
    }

    /// `configured` means an endpoint exists for this adapter. It is not a
    /// health or production-support claim.
    pub fn state_for(&self, adapter_id: &str) -> &'static str {
        match adapter_id {
            "stacks" if self.stacks_rpc_configured => "configured",
            _ => "not_configured",
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ObservationAdapterRegistration {
    pub adapter_id: String,
    pub runtime_state: String,
    pub health: String,
    pub production_support: String,
    pub qualified_operations: Vec<String>,
    /// Operation classes this observer supports. Nexus observes chains; adapters
    /// with no Core taxonomy binding are reported `unavailable` rather than
    /// inferred observable (Nexus #418).
    pub operation_classes: Vec<String>,
    /// Bound Core taxonomy identity, when the adapter id maps to a known chain.
    pub chain: Option<String>,
    pub family: Option<String>,
    /// Structural evidence; registration is not a support claim.
    pub evidence: CapabilityEvidence,
    /// Nexus observes and verifies; it never takes custody of user funds.
    pub no_custody: bool,
}

/// Structural evidence for one advertised observer. Every field is
/// `not_evidenced` unless a producer has recorded independent evidence.
#[derive(Debug, Serialize, Deserialize)]
pub struct CapabilityEvidence {
    pub api: String,
    pub implementation: String,
    pub integration: String,
    pub independent_review: String,
    pub production_support: String,
    pub references: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ObservationDiscoveryManifest {
    pub schema_version: u32,
    pub manifest_kind: String,
    pub repository: String,
    pub trust_root: String,
    pub scope: String,
    pub native_conxian_token: bool,
    /// Version of the Core chain taxonomy this manifest is bound to.
    pub taxonomy_version: String,
    pub adapters: Vec<ObservationAdapterRegistration>,
}

/// Classify an adapter's operation classes without inferring live support.
fn classify(adapter_id: &str) -> (Vec<String>, Option<String>, Option<String>) {
    match chain_for_adapter_id(adapter_id) {
        Some(chain) => {
            let family = chain_family_for(&chain);
            (
                vec!["observe".to_string(), "verify".to_string()],
                snake(&chain),
                snake(&family),
            )
        }
        None => (vec!["unavailable".to_string()], None, None),
    }
}

/// Unclaimed structural evidence. Registration and a mounted route are not
/// evidence, so every producer fact stays `not_evidenced`.
fn unclaimed_evidence() -> CapabilityEvidence {
    CapabilityEvidence {
        api: "not_evidenced".into(),
        implementation: "not_evidenced".into(),
        integration: "not_evidenced".into(),
        independent_review: "not_evidenced".into(),
        production_support: "not_evidenced".into(),
        references: vec!["GET /api/capabilities".into()],
    }
}

fn registration<T>(
    adapter_id: &str,
    _component: &T,
    runtime: &ObservationRuntimeConfig,
) -> ObservationAdapterRegistration {
    let (operation_classes, chain, family) = classify(adapter_id);
    ObservationAdapterRegistration {
        adapter_id: adapter_id.into(),
        runtime_state: runtime.state_for(adapter_id).into(),
        health: "not-observed".into(),
        production_support: "not-evidenced".into(),
        qualified_operations: Vec::new(),
        operation_classes,
        chain,
        family,
        evidence: unclaimed_evidence(),
        no_custody: true,
    }
}

pub fn registered_observation_adapters(state: &AppState) -> ObservationDiscoveryManifest {
    registered_observation_adapters_with(state, ObservationRuntimeConfig::from_env())
}

pub fn registered_observation_adapters_with(
    state: &AppState,
    runtime: ObservationRuntimeConfig,
) -> ObservationDiscoveryManifest {
    // These references bind discovery to actual typed components in AppState.
    // Runtime state comes from configuration only; nothing is probed here.
    let adapters = vec![
        registration("bitcoin", &state.nexus_state, &runtime),
        registration("aptos", &state.executor.aptos_adapter, &runtime),
        registration("cosmos", &state.executor.cosmos_adapter, &runtime),
        registration("evm", &state.executor.evm_adapter, &runtime),
        registration("fedimint", &state.executor.fedimint_adapter, &runtime),
        registration("lightning", &state.executor.lightning_adapter, &runtime),
        registration("rgb", &state.executor.rgb_adapter, &runtime),
        registration("solana", &state.executor.solana_adapter, &runtime),
        registration("stacks", &state.executor.stacks_adapter, &runtime),
        registration("sui", &state.executor.sui_adapter, &runtime),
    ];
    observation_discovery(adapters)
}

/// Chains with a configured endpoint. Everything else is registered but not
/// observable, so it must never be presented as active support.
pub fn configured_chains(manifest: &ObservationDiscoveryManifest) -> Vec<String> {
    manifest
        .adapters
        .iter()
        .filter(|adapter| adapter.runtime_state == "configured")
        .filter_map(|adapter| adapter.chain.clone())
        .collect()
}

fn observation_discovery(
    mut adapters: Vec<ObservationAdapterRegistration>,
) -> ObservationDiscoveryManifest {
    let mut seen = BTreeSet::new();
    adapters.retain(|a| seen.insert(a.adapter_id.clone()));
    adapters.sort_by(|a, b| a.adapter_id.cmp(&b.adapter_id));
    ObservationDiscoveryManifest {
        schema_version: 1,
        manifest_kind: "adapter_registration".into(),
        repository: "Conxian/conxian-nexus".into(),
        trust_root: "bitcoin-l1".into(),
        scope: "universal-chain".into(),
        native_conxian_token: false,
        taxonomy_version: CHAIN_TAXONOMY_VERSION.into(),
        adapters,
    }
}

pub async fn get_capabilities(State(state): State<AppState>) -> impl axum::response::IntoResponse {
    (
        [(header::CACHE_CONTROL, "no-store")],
        Json(registered_observation_adapters(&state)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registrations_are_sorted_without_qualified_operations() {
        let manifest = observation_discovery(vec![
            registration("evm", &(), &ObservationRuntimeConfig::default()),
            registration("bitcoin", &(), &ObservationRuntimeConfig::default()),
            registration("evm", &(), &ObservationRuntimeConfig::default()),
        ]);
        assert_eq!(
            manifest
                .adapters
                .iter()
                .map(|a| a.adapter_id.as_str())
                .collect::<Vec<_>>(),
            ["bitcoin", "evm"]
        );
        assert!(manifest
            .adapters
            .iter()
            .all(|a| a.runtime_state == "not_configured"
                && a.health == "not-observed"
                && a.production_support == "not-evidenced"
                && a.qualified_operations.is_empty()));
    }

    #[test]
    fn empty_discovery_does_not_infer_sdk_connections() {
        assert!(observation_discovery(Vec::new()).adapters.is_empty());
    }

    #[test]
    fn manifest_is_bound_to_the_core_taxonomy_version() {
        let manifest = observation_discovery(Vec::new());
        assert_eq!(manifest.taxonomy_version, CHAIN_TAXONOMY_VERSION);
    }

    #[test]
    fn known_chain_adapter_is_bound_to_taxonomy() {
        let manifest = observation_discovery(vec![registration(
            "bitcoin",
            &(),
            &ObservationRuntimeConfig::default(),
        )]);
        let bitcoin = &manifest.adapters[0];
        assert_eq!(bitcoin.chain.as_deref(), Some("bitcoin"));
        assert!(bitcoin.family.is_some());
        assert_eq!(bitcoin.operation_classes, ["observe", "verify"]);
    }

    #[test]
    fn registration_never_claims_evidence_or_custody() {
        let manifest = observation_discovery(vec![registration(
            "bitcoin",
            &(),
            &ObservationRuntimeConfig::default(),
        )]);
        let adapter = &manifest.adapters[0];
        assert_eq!(adapter.evidence.api, "not_evidenced");
        assert_eq!(adapter.evidence.production_support, "not_evidenced");
        assert!(adapter.no_custody);
    }

    #[test]
    fn unbound_protocol_adapters_are_reported_unavailable() {
        // Fedimint has no Core taxonomy chain binding, so it must be reported
        // unavailable rather than inferred observable. RGB and Lightning are
        // taxonomy chains and are therefore bound.
        let fedimint = &observation_discovery(vec![registration(
            "fedimint",
            &(),
            &ObservationRuntimeConfig::default(),
        )])
        .adapters[0];
        assert_eq!(fedimint.operation_classes, ["unavailable"]);
        assert!(fedimint.chain.is_none());
        assert!(fedimint.family.is_none());

        for bound in ["rgb", "lightning"] {
            let adapter = &observation_discovery(vec![registration(
                bound,
                &(),
                &ObservationRuntimeConfig::default(),
            )])
            .adapters[0];
            assert_eq!(adapter.operation_classes, ["observe", "verify"]);
            assert!(adapter.chain.is_some());
        }
    }

    #[test]
    fn configured_adapter_reports_configured_and_stays_unproven() {
        let runtime = ObservationRuntimeConfig {
            stacks_rpc_configured: true,
        };
        let manifest = observation_discovery(vec![registration("stacks", &(), &runtime)]);
        assert_eq!(manifest.adapters[0].runtime_state, "configured");
        assert_eq!(configured_chains(&manifest), ["stacks"]);
        // Configured is not a production claim.
        assert_eq!(manifest.adapters[0].production_support, "not-evidenced");
        assert_eq!(manifest.adapters[0].evidence.integration, "not_evidenced");
    }

    #[test]
    fn unconfigured_adapters_are_never_presented_as_observable() {
        let runtime = ObservationRuntimeConfig::default();
        let manifest = observation_discovery(vec![
            registration("stacks", &(), &runtime),
            registration("evm", &(), &runtime),
            registration("bitcoin", &(), &runtime),
        ]);
        assert!(configured_chains(&manifest).is_empty());
        assert!(manifest
            .adapters
            .iter()
            .all(|adapter| adapter.runtime_state == "not_configured"));
    }

    #[test]
    fn configuration_is_the_only_input_to_runtime_state() {
        let off = ObservationRuntimeConfig::default();
        let on = ObservationRuntimeConfig {
            stacks_rpc_configured: true,
        };
        assert_eq!(off.state_for("stacks"), "not_configured");
        assert_eq!(on.state_for("stacks"), "configured");
        // An adapter with no endpoint stays unconfigured however the flag is set.
        for adapter in ["evm", "bitcoin", "cosmos", "sui", "fedimint"] {
            assert_eq!(on.state_for(adapter), "not_configured");
        }
    }

    #[test]
    fn every_registered_adapter_is_either_bound_or_explicitly_unavailable() {
        let adapters = [
            "bitcoin",
            "aptos",
            "cosmos",
            "evm",
            "fedimint",
            "lightning",
            "rgb",
            "solana",
            "stacks",
            "sui",
        ];
        let manifest = observation_discovery(
            adapters
                .iter()
                .map(|id| registration(id, &(), &ObservationRuntimeConfig::default()))
                .collect(),
        );
        assert_eq!(manifest.adapters.len(), adapters.len());
        for adapter in &manifest.adapters {
            if adapter.operation_classes == ["unavailable"] {
                assert!(adapter.chain.is_none());
            } else {
                assert_eq!(adapter.operation_classes, ["observe", "verify"]);
                assert!(adapter.chain.is_some());
                assert!(adapter.family.is_some());
            }
            assert!(adapter.qualified_operations.is_empty());
            assert_eq!(adapter.production_support, "not-evidenced");
        }
    }
}
