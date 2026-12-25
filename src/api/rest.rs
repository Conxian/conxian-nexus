use crate::api::analytics::analytics_routes;
use crate::api::auth::{require_tier, TierGuard};
use crate::api::billing::billing_routes;
use crate::api::billing::nostr::NostrTelemetry;
use crate::api::billing::SubscriptionTier;
use crate::api::canonical_bitvm::{canonical_bitvm_routes, legacy_bitvm_unavailable};
use crate::api::dlc::dlc_routes;
use crate::api::erp::erp_routes;
use crate::api::identity::identity_routes;
use crate::api::services::services_routes;
use crate::api::settlement::settlement_routes;
use crate::api::zkml::zkml_routes;
use crate::config::Config;
use crate::executor::{ExecutionRequest, NexusExecutor};
use crate::oracle::OracleService;
use crate::state::NexusState;
use crate::storage::kwil::KwilAdapter;
use crate::storage::tableland::TablelandAdapter;
use crate::storage::Storage;
use axum::{
    body::Body,
    extract::{Query, State},
    http::{
        header::{self, CONTENT_TYPE},
        HeaderValue, Method, StatusCode,
    },
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use prometheus::Encoder;
use prometheus::{opts, register_int_gauge, IntGauge};
use serde::{Deserialize, Serialize};
#[cfg(test)]
use std::collections::HashSet;
use std::sync::Arc;
use tokio::net::TcpListener;

lazy_static::lazy_static! {
    static ref TX_COUNT: IntGauge = register_int_gauge!(opts!(
        "nexus_transactions_total",
        "Total number of transactions processed by Nexus Glass Node"
    ))
    .unwrap();

    static ref REBALANCE_COUNT: IntGauge = register_int_gauge!(opts!(
        "nexus_rebalances_total",
        "Total number of rebalances executed"
    ))
    .unwrap();
}

#[derive(Clone)]
pub struct AppState {
    pub storage: Arc<Storage>,
    pub nexus_state: Arc<NexusState>,
    pub executor: Arc<NexusExecutor>,
    pub oracle: Option<Arc<OracleService>>,
    pub tableland: Arc<TablelandAdapter>,
    pub kwil: Option<Arc<KwilAdapter>>,
    pub nostr: Option<Arc<NostrTelemetry>>,
    pub gateway_url: Option<reqwest::Url>,
    pub http_client: reqwest::Client,
    pub config: Arc<Config>,
}

#[derive(Deserialize, Debug)]
pub struct ProofParams {
    pub key: String,
}

#[derive(Serialize)]
pub struct ProofResponse {
    pub root: String,
    pub proof: String,
}

#[derive(Deserialize, Debug)]
pub struct MMRProofParams {
    pub index: Option<u64>,
    pub tx_id: Option<String>,
}

#[derive(Deserialize)]
pub struct RGBContractParams {
    pub contract_id: String,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct HealthResponse {
    pub status: String,
    pub version: String,
    pub safety_mode: Option<bool>,
    /// Runtime identity asserted for the status surface's verification check.
    pub service: String,
}

/// Proof manifest for the narrow proof surface (Issue #149)
#[derive(Serialize, Deserialize)]
pub struct ProofManifest {
    pub health: HealthStatus,
    pub proof_routes: ProofRoutes,
    pub state_root: Option<String>,
    pub mmr_info: MmrInfo,
    pub service: ServiceMetadata,
}

#[derive(Serialize, Deserialize)]
pub struct HealthStatus {
    pub status: String,
    pub version: String,
    pub safety_mode: Option<bool>,
    pub uptime_seconds: Option<u64>,
}

#[derive(Serialize, Deserialize)]
pub struct ProofRoutes {
    /// GET /v1/proof - Get proof for a specific key
    pub proof_endpoint: String,
    /// GET /v1/mmr-proof - Get MMR inclusion proof
    pub mmr_proof_endpoint: String,
    /// GET /health - Service health check
    pub health_endpoint: String,
    /// POST /v1/submit - Submit transaction
    pub submit_endpoint: String,
}

#[derive(Serialize, Deserialize)]
pub struct MmrInfo {
    /// Current number of leaves in the MMR tree
    pub leaf_count: Option<usize>,
    /// Current MMR peaks
    pub peaks: Vec<String>,
    /// Whether MMR is initialized
    pub initialized: bool,
}

#[derive(Serialize, Deserialize)]
pub struct ServiceMetadata {
    pub version: String,
    pub proof_surface_version: String,
    pub supported_chains: Vec<String>,
    #[serde(default)]
    pub supported_chains_semantics: String,
    #[serde(default)]
    pub adapter_discovery: Option<crate::api::capabilities::ObservationDiscoveryManifest>,
}

#[allow(clippy::too_many_arguments)]
pub fn app_router(
    storage: Arc<Storage>,
    nexus_state: Arc<NexusState>,
    executor: Arc<NexusExecutor>,
    oracle: Option<Arc<OracleService>>,
    tableland: Arc<TablelandAdapter>,
    kwil: Option<Arc<KwilAdapter>>,
    nostr: Option<Arc<NostrTelemetry>>,
    config: Arc<Config>,
) -> Router {
    init_prometheus_metrics();

    let gateway_url = config
        .gateway_url
        .as_ref()
        .and_then(|s| match reqwest::Url::parse(s) {
            Ok(base) => Some(base),
            Err(err) => {
                tracing::error!(url = %s, error = %err, "Invalid GATEWAY_URL in config");
                None
            }
        });

    let state = AppState {
        storage,
        nexus_state,
        executor,
        oracle,
        tableland,
        kwil,
        nostr,
        gateway_url,
        http_client: reqwest::Client::new(),
        config,
    };

    // Security: CORS is same-origin unless explicit browser origins are
    // configured. Non-browser clients (no Origin header) are unaffected.
    let cors = build_cors_layer(&state.config.cors_allowed_origins);

    // Security: Rate limiting via concurrency limiter (prevents overload)
    let rate_limit = tower::limit::ConcurrencyLimitLayer::new(100);

    // Security: Compression for responses (gzip)
    let compression = tower_http::compression::CompressionLayer::new();

    // Paid features: DLC is Pro+, ZKML and canonical BitVM are Enterprise-only.
    // The guard rejects unauthenticated or under-entitled callers before the
    // handler parses the body (code-scanning alert #66).
    let dlc_guard = TierGuard {
        required: SubscriptionTier::Pro,
    };
    let enterprise_guard = TierGuard {
        required: SubscriptionTier::Enterprise,
    };

    Router::new()
        .route("/health", get(health_handler))
        .route("/live", get(health_check))
        .route("/metrics", get(prometheus_metrics_handler))
        .route("/v1/proof", get(get_proof))
        .route("/v1/proof/manifest", get(get_proof_manifest)) // Narrow proof surface
        .route(
            "/v1/capabilities",
            get(crate::api::capabilities::get_capabilities),
        )
        .route("/v1/submit", post(submit_transaction))
        .route("/v1/status", get(health_handler))
        .route("/v1/mmr-proof", get(get_mmr_proof))
        .nest("/v1/analytics", analytics_routes())
        .nest("/v1/billing", billing_routes())
        .nest(
            "/v1/zkml",
            zkml_routes().layer(axum::middleware::from_fn_with_state(
                (state.clone(), enterprise_guard),
                require_tier,
            )),
        )
        .nest("/admin/v1", crate::api::admin::admin_routes(state.clone()))
        .nest("/v1/settlement", settlement_routes())
        .nest("/v1/identity", identity_routes())
        .nest(
            "/v1/dlc",
            dlc_routes().layer(axum::middleware::from_fn_with_state(
                (state.clone(), dlc_guard),
                require_tier,
            )),
        )
        .nest("/v1/erp", erp_routes())
        .nest("/v1/services", services_routes())
        .nest("/v1/bitvm2", bitvm_routes(state.clone()))
        .nest("/v1/evm", evm_routes())
        .nest("/v1/cosmos", cosmos_routes())
        .nest("/v1/stacks", stacks_routes())
        .nest("/v1/rgb", rgb_routes())
        .nest("/v1/verify", verify_routes())
        .layer(cors)
        .layer(rate_limit)
        .layer(compression)
        .layer(axum::middleware::from_fn(
            crate::api::security::apply_security_headers,
        ))
        .layer(tower_http::trace::TraceLayer::new_for_http())
        .with_state(state)
}

pub fn bitvm_routes(state: AppState) -> Router<AppState> {
    // The deprecated /verify-state-root route stays reachable (it only returns
    // 501); the canonical verifier is an Enterprise feature.
    let canonical = canonical_bitvm_routes().layer(axum::middleware::from_fn_with_state(
        (
            state,
            TierGuard {
                required: SubscriptionTier::Enterprise,
            },
        ),
        require_tier,
    ));
    Router::new()
        .route(
            "/verify-state-root",
            post(|| async { legacy_bitvm_unavailable() }),
        )
        .merge(canonical)
}

pub fn evm_routes() -> Router<AppState> {
    Router::new().route("/verify-receipt", post(verify_evm_receipt))
}

pub fn cosmos_routes() -> Router<AppState> {
    Router::new().route("/verify-ibc", post(verify_cosmos_ibc))
}

pub fn stacks_routes() -> Router<AppState> {
    Router::new().route("/verify-tx", post(verify_stacks_tx))
}

pub fn rgb_routes() -> Router<AppState> {
    Router::new().route("/contract", get(get_rgb_contract))
}

async fn get_rgb_contract(
    State(state): State<AppState>,
    Query(params): Query<RGBContractParams>,
) -> impl IntoResponse {
    match state
        .executor
        .rgb_adapter
        .lookup_contract(&params.contract_id)
        .await
    {
        Ok(Some(metadata)) => (StatusCode::OK, Json(metadata)).into_response(),
        Ok(None) => (StatusCode::NOT_FOUND, "Contract not found").into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

async fn verify_evm_receipt(
    State(state): State<AppState>,
    Json(payload): Json<crate::executor::evm::EVMReceiptProof>,
) -> impl IntoResponse {
    match state
        .executor
        .evm_adapter
        .verify_receipt_proof(&payload)
        .await
    {
        Ok(res) => (StatusCode::OK, Json(res)).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

async fn verify_cosmos_ibc(
    State(state): State<AppState>,
    Json(payload): Json<crate::executor::cosmos::IBCClientUpdate>,
) -> impl IntoResponse {
    match state
        .executor
        .cosmos_adapter
        .verify_client_update(&payload)
        .await
    {
        Ok(res) => (StatusCode::OK, Json(res)).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

async fn verify_stacks_tx(
    State(state): State<AppState>,
    Json(payload): Json<crate::executor::stacks::StacksTransaction>,
) -> impl IntoResponse {
    match state
        .executor
        .stacks_adapter
        .verify_transaction(&payload)
        .await
    {
        Ok(res) => (StatusCode::OK, Json(res)).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn start_rest_server(
    storage: Arc<Storage>,
    nexus_state: Arc<NexusState>,
    executor: Arc<NexusExecutor>,
    oracle: Option<Arc<OracleService>>,
    tableland: Arc<TablelandAdapter>,
    kwil: Option<Arc<KwilAdapter>>,
    nostr: Option<Arc<NostrTelemetry>>,
    port: u16,
    config: Arc<Config>,
) -> anyhow::Result<()> {
    let bind_addr = config.bind_addr.clone();
    let allow_cleartext_bind = config.allow_cleartext_bind;
    if !crate::config::is_loopback_host(&bind_addr) && !allow_cleartext_bind {
        anyhow::bail!(
            "refusing to expose the cleartext REST listener on {bind_addr}; terminate TLS at a proxy or set NEXUS_ALLOW_CLEARTEXT_BIND=1"
        );
    }
    if !crate::config::is_loopback_host(&bind_addr) {
        tracing::warn!(
            bind_addr = %bind_addr,
            "REST listener is cleartext on a non-loopback interface; ensure a TLS-terminating proxy is in front of it"
        );
    }
    let app = app_router(
        storage,
        nexus_state,
        executor,
        oracle,
        tableland,
        kwil,
        nostr,
        config,
    );

    let addr = crate::config::socket_addr(&bind_addr, port);
    let listener = TcpListener::bind(&addr).await?;
    tracing::info!("REST API server listening on {}", addr);
    axum::serve(listener, app).await?;

    Ok(())
}

pub async fn health_check() -> impl IntoResponse {
    (StatusCode::OK, "OK")
}

const PROMETHEUS_CONTENT_TYPE: &str = "text/plain; version=0.0.4";

fn metrics_response(encoded: prometheus::Result<Vec<u8>>) -> Response {
    match encoded {
        Ok(buffer) => Response::builder()
            .status(StatusCode::OK)
            .header(CONTENT_TYPE, PROMETHEUS_CONTENT_TYPE)
            .body(Body::from(buffer))
            .expect("valid Prometheus metrics response"),
        Err(error) => {
            tracing::error!(error = %error, "failed to encode Prometheus metrics");
            (StatusCode::INTERNAL_SERVER_ERROR, "metrics encoding failed").into_response()
        }
    }
}

/// Returns the Nexus transaction and rebalance counters in the text exposition
/// format.
///
/// The endpoint is unauthenticated, so it exposes only process-wide counters:
/// no transaction IDs, hashes, addresses, peers or payloads.
async fn prometheus_metrics_handler() -> Response {
    let mut buffer = Vec::new();
    let encoded = prometheus::TextEncoder::new()
        .encode(&prometheus::gather(), &mut buffer)
        .map(|()| buffer);
    metrics_response(encoded)
}

#[tracing::instrument(skip(state))]
async fn get_proof(
    State(state): State<AppState>,
    Query(params): Query<ProofParams>,
) -> impl IntoResponse {
    let (root, proof) = state.nexus_state.generate_proof(&params.key);
    (
        StatusCode::OK,
        Json(serde_json::json!({ "root": root, "proof": proof })),
    )
        .into_response()
}

#[tracing::instrument(skip(state))]
async fn get_mmr_proof(
    State(state): State<AppState>,
    Query(params): Query<MMRProofParams>,
) -> impl IntoResponse {
    let leaf_index = if let Some(idx) = params.index {
        Some(idx as usize)
    } else if let Some(tx_id) = params.tx_id {
        if !tx_id.starts_with("0x") || tx_id.len() != 66 {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": "Invalid tx_id format"})),
            )
                .into_response();
        }
        state.nexus_state.get_leaf_index(&tx_id)
    } else {
        None
    };

    match leaf_index {
        Some(idx) => {
            if let Some(leaf) = state.nexus_state.get_leaf_by_index(idx) {
                if let Some((pos, _)) = state.nexus_state.get_mmr_proof_metadata(idx) {
                    let proof = state.nexus_state.assemble_mmr_proof(leaf, pos, vec![]);
                    return (StatusCode::OK, Json(proof)).into_response();
                }
            }
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error": "Failed to generate MMR proof"})),
            )
                .into_response()
        }
        None => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": "Leaf not found"})),
        )
            .into_response(),
    }
}

#[tracing::instrument(skip(state, _credential))]
async fn submit_transaction(
    State(state): State<AppState>,
    _credential: crate::api::auth::ApiWriteCredential,
    Json(request): Json<ExecutionRequest>,
) -> impl IntoResponse {
    match state.executor.submit(request).await {
        Ok(tx_id) => {
            TX_COUNT.inc();
            (
                StatusCode::ACCEPTED,
                Json(serde_json::json!({ "tx_id": tx_id })),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

async fn health_handler(State(state): State<AppState>) -> impl IntoResponse {
    observed_health(&state.storage).await
}

async fn bounded_health_observation(
    observation: impl std::future::Future<Output = anyhow::Result<bool>>,
) -> (StatusCode, Json<HealthResponse>) {
    let result = tokio::time::timeout(std::time::Duration::from_secs(2), observation)
        .await
        .unwrap_or_else(|_| Err(anyhow::anyhow!("health observation timed out")));
    safety_health_response(result)
}

async fn observed_health(storage: &Storage) -> (StatusCode, Json<HealthResponse>) {
    bounded_health_observation(async {
        sqlx::query("SELECT 1").execute(&storage.pg_pool).await?;
        crate::safety::is_safety_mode_active(storage).await
    })
    .await
}

fn safety_health_response(result: anyhow::Result<bool>) -> (StatusCode, Json<HealthResponse>) {
    let (code, status, safety_mode) = match result {
        Ok(false) => (StatusCode::OK, "ok", Some(false)),
        Ok(true) => (StatusCode::SERVICE_UNAVAILABLE, "safety-mode", Some(true)),
        Err(_) => (StatusCode::SERVICE_UNAVAILABLE, "unavailable", None),
    };
    (
        code,
        Json(HealthResponse {
            status: status.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            safety_mode,
            service: "conxian-nexus".into(),
        }),
    )
}

/// Proof manifest handler for the narrow proof surface (Issue #149)
async fn get_proof_manifest(State(state): State<AppState>) -> impl IntoResponse {
    let (health_code, Json(health)) = observed_health(&state.storage).await;

    // Get MMR information from nexus state using the public get_mmr_state method
    let (mmr_peaks_raw, mmr_leaf_count) = state.nexus_state.get_mmr_state();
    let mmr_peaks = mmr_peaks_raw.iter().map(hex::encode).collect::<Vec<_>>();

    // Get state root
    let state_root = {
        let (root, _) = state.nexus_state.generate_proof("state_root");
        if root.is_empty() {
            None
        } else {
            Some(root)
        }
    };

    (
        health_code,
        Json(ProofManifest {
            health: HealthStatus {
                status: health.status,
                version: health.version,
                safety_mode: health.safety_mode,
                uptime_seconds: None,
            },
            proof_routes: ProofRoutes {
                proof_endpoint: "/v1/proof?key=<key>".to_string(),
                mmr_proof_endpoint: "/v1/mmr-proof?index=<n>".to_string(),
                health_endpoint: "/health".to_string(),
                submit_endpoint: "/v1/submit".to_string(),
            },
            state_root,
            mmr_info: MmrInfo {
                leaf_count: Some(mmr_leaf_count),
                peaks: mmr_peaks,
                initialized: true,
            },
            service: {
                // Derived from configuration, never a literal list: an adapter
                // with no endpoint is registered but not observable (Nexus #418).
                let discovery = crate::api::capabilities::registered_observation_adapters(&state);
                let supported_chains = crate::api::capabilities::configured_chains(&discovery);
                ServiceMetadata {
                    version: env!("CARGO_PKG_VERSION").to_string(),
                    proof_surface_version: "1.0.0".to_string(),
                    supported_chains_semantics: "configured-adapters-not-production-support".into(),
                    adapter_discovery: Some(discovery),
                    supported_chains,
                }
            },
        }),
    )
}

fn init_prometheus_metrics() {
    let _ = &*TX_COUNT;
    let _ = &*REBALANCE_COUNT;
}

fn build_cors_layer(origins: &[String]) -> tower_http::cors::CorsLayer {
    let mut cors = tower_http::cors::CorsLayer::new()
        .allow_methods([Method::GET, Method::POST, Method::OPTIONS])
        .allow_headers([
            header::CONTENT_TYPE,
            header::AUTHORIZATION,
            header::HeaderName::from_static("x-api-key"),
        ])
        .max_age(std::time::Duration::from_secs(86400));
    let configured: Vec<HeaderValue> = origins
        .iter()
        .filter_map(|origin| match HeaderValue::from_str(origin) {
            Ok(value) => Some(value),
            Err(_) => {
                tracing::error!(origin = %origin, "Ignoring invalid NEXUS_CORS_ALLOWED_ORIGINS entry");
                None
            }
        })
        .collect();
    if !configured.is_empty() {
        cors = cors.allow_origin(configured);
    }
    cors
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::executor::rgb::RGBRolloutMode;
    use crate::storage::tableland::TablelandAdapter;
    use crate::verification::trust::{AnchorChain, TrustAnchor, TrustAnchorRegistry};
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use serde_json::Value;
    use tower::ServiceExt;

    pub(crate) async fn test_router_with_state(
        enabled: bool,
        rgb_mode: RGBRolloutMode,
        known_contracts: HashSet<String>,
    ) -> axum::Router {
        let anchors = TrustAnchorRegistry::new()
            .with_anchor(TrustAnchor::new(
                AnchorChain::Sui,
                45_001_920,
                "",
                "0xabcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789",
            ))
            .unwrap()
            .with_anchor(TrustAnchor::new(
                AnchorChain::Aptos,
                120_491_000,
                "",
                "0xfedcba0987654321fedcba0987654321fedcba0987654321fedcba0987654321",
            ))
            .unwrap();
        test_router_with_anchors(anchors, enabled, rgb_mode, known_contracts).await
    }

    pub(crate) async fn test_router_with_anchors(
        anchors: TrustAnchorRegistry,
        enabled: bool,
        rgb_mode: RGBRolloutMode,
        known_contracts: HashSet<String>,
    ) -> axum::Router {
        let mut config = Config::default_test();
        config.experimental_apis_enabled = enabled;
        build_test_router(anchors, config, rgb_mode, known_contracts).await
    }

    pub(crate) async fn test_router_with_config(config: Config) -> axum::Router {
        build_test_router(
            TrustAnchorRegistry::new(),
            config,
            RGBRolloutMode::Disabled,
            HashSet::new(),
        )
        .await
    }

    async fn build_test_router(
        anchors: TrustAnchorRegistry,
        mut config: Config,
        rgb_mode: RGBRolloutMode,
        known_contracts: HashSet<String>,
    ) -> axum::Router {
        // These tests intentionally have no safety-state backend, even when CI
        // provides a separate Redis service on its default port.
        config.redis_url = "redis://127.0.0.1:1/".into();
        let config = Arc::new(config);
        let storage = Arc::new(Storage::from_config_lazy(&config).unwrap());
        let nexus_state = Arc::new(NexusState::new());
        let executor = Arc::new(
            NexusExecutor::new(storage.clone(), rgb_mode, known_contracts)
                .with_trust_anchors(Arc::new(anchors)),
        );
        let tableland = Arc::new(TablelandAdapter::new(
            storage.clone(),
            config.tableland_base_url.clone(),
        ));

        app_router(
            storage,
            nexus_state,
            executor,
            None,
            tableland,
            None,
            None,
            config,
        )
    }

    #[tokio::test]
    async fn start_rest_server_refuses_non_loopback_cleartext_bind() {
        let mut config = Config::default_test();
        config.redis_url = "redis://127.0.0.1:1/".into();
        config.bind_addr = "0.0.0.0".into();
        config.allow_cleartext_bind = false;
        let config = Arc::new(config);
        let storage = Arc::new(Storage::from_config_lazy(&config).unwrap());
        let nexus_state = Arc::new(NexusState::new());
        let executor = Arc::new(NexusExecutor::new(
            storage.clone(),
            RGBRolloutMode::Disabled,
            HashSet::new(),
        ));
        let tableland = Arc::new(TablelandAdapter::new(
            storage.clone(),
            config.tableland_base_url.clone(),
        ));

        let error = start_rest_server(
            storage,
            nexus_state,
            executor,
            None,
            tableland,
            None,
            None,
            0,
            config,
        )
        .await
        .expect_err("non-loopback cleartext bind must fail closed");
        assert!(error.to_string().contains("refusing"));
    }

    #[tokio::test]
    async fn test_health_check() {
        let app = test_router_with_state(true, RGBRolloutMode::Disabled, HashSet::new()).await;

        let response = app
            .oneshot(
                Request::builder()
                    .uri("/health")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let res: HealthResponse = serde_json::from_slice(&body).unwrap();
        assert_eq!(res.status, "unavailable");
        assert_eq!(res.safety_mode, None);
    }

    #[test]
    fn health_distinguishes_observed_safe_active_and_unavailable_states() {
        let (code, Json(health)) = safety_health_response(Ok(false));
        assert_eq!(code, StatusCode::OK);
        assert_eq!(health.safety_mode, Some(false));
        let (code, Json(health)) = safety_health_response(Ok(true));
        assert_eq!(code, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(health.safety_mode, Some(true));
        let (code, Json(health)) =
            safety_health_response(Err(anyhow::anyhow!("private backend detail")));
        assert_eq!(code, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(health.safety_mode, None);
        assert!(!serde_json::to_string(&health)
            .unwrap()
            .contains("private backend detail"));
    }

    #[tokio::test]
    async fn liveness_does_not_require_backend_availability() {
        let app = test_router_with_state(true, RGBRolloutMode::Disabled, HashSet::new()).await;
        let response = app
            .oneshot(Request::builder().uri("/live").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn health_observation_has_a_deadline_and_redacts_errors() {
        let start = std::time::Instant::now();
        let (code, Json(health)) = bounded_health_observation(std::future::pending()).await;
        assert_eq!(code, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(health.status, "unavailable");
        assert!(start.elapsed() < std::time::Duration::from_secs(4));
        let (code, Json(health)) = bounded_health_observation(async {
            Err(anyhow::anyhow!("private backend URL and credential"))
        })
        .await;
        assert_eq!(code, StatusCode::SERVICE_UNAVAILABLE);
        assert!(!serde_json::to_string(&health).unwrap().contains("private"));
    }

    #[tokio::test]
    async fn test_metrics_endpoint_exposes_nexus_counters() {
        let app = test_router_with_state(true, RGBRolloutMode::Disabled, HashSet::new()).await;

        let response = app
            .oneshot(
                Request::builder()
                    .uri("/metrics")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        let content_type = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .expect("Prometheus content type should be present");
        assert_eq!(content_type, PROMETHEUS_CONTENT_TYPE);

        let body = response.into_body().collect().await.unwrap().to_bytes();
        let body = String::from_utf8(body.to_vec()).unwrap();
        // These gauges are process-global, so endpoint tests assert series presence, not values.
        assert!(body.contains("nexus_transactions_total"));
        assert!(body.contains("nexus_rebalances_total"));
        // A closed proposal must never reappear as a metric or policy surface.
        assert!(!body.contains("nexus_bip110"));
    }

    #[test]
    fn metrics_encoding_failure_returns_internal_server_error() {
        let response = metrics_response(Err(prometheus::Error::Msg(
            "test encoding failure".to_string(),
        )));
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    }

    /// Test for Issue #149: Narrow proof surface manifest endpoint
    #[tokio::test]
    async fn test_proof_manifest_returns_narrow_surface() {
        let app = test_router_with_state(true, RGBRolloutMode::Disabled, HashSet::new()).await;

        let response = app
            .oneshot(
                Request::builder()
                    .uri("/v1/proof/manifest")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let manifest: ProofManifest = serde_json::from_slice(&body).unwrap();

        // Verify health status
        assert_eq!(manifest.health.status, "unavailable");
        assert_eq!(manifest.health.safety_mode, None);
        assert_eq!(manifest.health.version, env!("CARGO_PKG_VERSION"));

        // Verify proof routes are documented
        assert!(!manifest.proof_routes.proof_endpoint.is_empty());
        assert!(!manifest.proof_routes.mmr_proof_endpoint.is_empty());
        assert!(!manifest.proof_routes.health_endpoint.is_empty());

        // Verify MMR info is present
        assert!(manifest.mmr_info.initialized);
        // When no transactions have been processed, MMR should be empty
        assert_eq!(manifest.mmr_info.leaf_count, Some(0));

        // Verify service metadata. supported_chains is derived from runtime
        // configuration, so it may be empty and must never contain an adapter
        // that is registered but unconfigured (Nexus #418).
        assert_eq!(manifest.service.proof_surface_version, "1.0.0");
        let discovery = manifest.service.adapter_discovery.as_ref().unwrap();
        let configured = crate::api::capabilities::configured_chains(discovery);
        assert_eq!(manifest.service.supported_chains, configured);
        for chain in &manifest.service.supported_chains {
            assert!(discovery.adapters.iter().any(|adapter| {
                adapter.chain.as_deref() == Some(chain.as_str())
                    && adapter.runtime_state == "configured"
            }));
        }
        assert!(!manifest
            .service
            .supported_chains
            .contains(&"evm".to_string()));
    }

    fn valid_rgb_contract_id() -> &'static str {
        "rgb:test123456_nia_long_enough_id_for_validation"
    }

    fn valid_tx_id() -> String {
        format!("0x{}", "a".repeat(64))
    }

    #[tokio::test]
    async fn test_rgb_contract_lookup_shadow_mode_returns_ok() {
        let app = test_router_with_state(true, RGBRolloutMode::Shadow, HashSet::new()).await;
        let uri = format!("/v1/rgb/contract?contract_id={}", valid_rgb_contract_id());

        let response = app
            .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let payload: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            payload.get("contract_id").and_then(Value::as_str),
            Some(valid_rgb_contract_id())
        );
    }

    #[tokio::test]
    async fn test_rgb_contract_lookup_missing_returns_not_found() {
        let app = test_router_with_state(true, RGBRolloutMode::Active, HashSet::new()).await;
        let uri = format!("/v1/rgb/contract?contract_id={}", valid_rgb_contract_id());

        let response = app
            .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(body.as_ref(), b"Contract not found");
    }

    #[tokio::test]
    async fn test_rgb_contract_lookup_disabled_returns_internal_server_error() {
        let app = test_router_with_state(true, RGBRolloutMode::Disabled, HashSet::new()).await;
        let uri = format!("/v1/rgb/contract?contract_id={}", valid_rgb_contract_id());

        let response = app
            .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let body_text = String::from_utf8(body.to_vec()).unwrap();
        assert!(body_text.contains("RGB adapter is disabled"));
    }

    #[tokio::test]
    async fn test_mmr_proof_rejects_invalid_tx_id_format() {
        let app = test_router_with_state(true, RGBRolloutMode::Disabled, HashSet::new()).await;

        let response = app
            .oneshot(
                Request::builder()
                    .uri("/v1/mmr-proof?tx_id=not_hex_prefixed")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn test_mmr_proof_returns_not_found_for_missing_tx_id() {
        let app = test_router_with_state(true, RGBRolloutMode::Disabled, HashSet::new()).await;

        let response = app
            .oneshot(
                Request::builder()
                    .uri(format!("/v1/mmr-proof?tx_id={}", valid_tx_id()))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn test_mmr_proof_returns_internal_error_for_missing_leaf_index() {
        let app = test_router_with_state(true, RGBRolloutMode::Disabled, HashSet::new()).await;

        let response = app
            .oneshot(
                Request::builder()
                    .uri("/v1/mmr-proof?index=0")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    }

    #[tokio::test]
    async fn test_mmr_proof_returns_ok_for_existing_leaf_index() {
        let mut config = Config::default_test();
        config.experimental_apis_enabled = true;
        let config = Arc::new(config);
        let storage = Arc::new(Storage::from_config_lazy(&config).unwrap());
        let nexus_state = Arc::new(NexusState::new());
        let tx_id = valid_tx_id();
        nexus_state.update_state(&tx_id, 100);

        let executor = Arc::new(NexusExecutor::new(
            storage.clone(),
            RGBRolloutMode::Disabled,
            HashSet::new(),
        ));
        let tableland = Arc::new(TablelandAdapter::new(
            storage.clone(),
            config.tableland_base_url.clone(),
        ));

        let app = app_router(
            storage,
            nexus_state,
            executor,
            None,
            tableland,
            None,
            None,
            config,
        );

        let response = app
            .oneshot(
                Request::builder()
                    .uri("/v1/mmr-proof?index=0")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let payload: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            payload.get("leaf").and_then(Value::as_str),
            Some(tx_id.as_str())
        );
        assert_eq!(payload.get("pos").and_then(Value::as_u64), Some(0));
    }

    #[tokio::test]
    async fn test_security_headers_middleware() {
        let app = test_router_with_state(true, RGBRolloutMode::Disabled, HashSet::new()).await;

        let response = app
            .oneshot(
                Request::builder()
                    .uri("/health")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);

        let headers = response.headers();
        assert_eq!(headers.get("X-Frame-Options").unwrap(), "DENY");
        assert_eq!(headers.get("X-Content-Type-Options").unwrap(), "nosniff");
        assert_eq!(headers.get("X-XSS-Protection").unwrap(), "0");
        assert_eq!(
            headers.get("Referrer-Policy").unwrap(),
            "strict-origin-when-cross-origin"
        );
        assert_eq!(
            headers.get("Strict-Transport-Security").unwrap(),
            "max-age=31536000; includeSubDomains; preload"
        );
    }

    #[test]
    fn cors_layer_defaults_to_same_origin() {
        let _ = build_cors_layer(&[]);
    }

    #[test]
    fn cors_layer_accepts_configured_origins() {
        let _ = build_cors_layer(&["https://app.conxian.org".to_string()]);
    }

    #[test]
    fn cors_layer_ignores_invalid_origins() {
        let _ = build_cors_layer(&[
            "not a header value".to_string(),
            "https://app.conxian.org".to_string(),
        ]);
    }
}

pub fn verify_routes() -> Router<AppState> {
    Router::new()
        .route("/zkcp", post(verify_zkcp))
        .route("/zkm", post(verify_zkm))
        .route("/op-cat", post(verify_op_cat))
        .route("/frost", post(verify_frost))
        .route("/sui", post(verify_sui))
        .route("/aptos", post(verify_aptos))
        .route("/bitvm3", post(verify_bitvm3))
        .route("/bitvm3/disprove", post(verify_bitvm3_disprove))
        .route("/proof-envelope", post(verify_proof_envelope))
}

async fn verify_sui(
    State(state): State<AppState>,
    Json(payload): Json<crate::executor::sui::SuiVerificationPayload>,
) -> impl IntoResponse {
    match state
        .executor
        .sui_adapter
        .verify_transaction(&payload)
        .await
    {
        Ok(res) => {
            if res.verified {
                (StatusCode::OK, Json(res)).into_response()
            } else {
                (StatusCode::BAD_REQUEST, Json(res)).into_response()
            }
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string(), "verified": false })),
        )
            .into_response(),
    }
}

async fn verify_bitvm3(
    State(state): State<AppState>,
    Json(payload): Json<crate::executor::bitvm3::Bitvm3VerificationPayload>,
) -> impl IntoResponse {
    match state.executor.bitvm3_verifier.verify_fraud_proof(&payload) {
        Ok(res) => (StatusCode::OK, Json(res)).into_response(),
        Err(err) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(serde_json::json!({
                "error": {
                    "code": "bitvm3_verification_rejected",
                    "message": err.to_string(),
                }
            })),
        )
            .into_response(),
    }
}

/// BitVM3-core disprove leaf: the revealed false-output wire label must open the
/// hashlock this node anchored from the operator's `Assert` transaction.
async fn verify_bitvm3_disprove(
    State(state): State<AppState>,
    Json(request): Json<crate::executor::bitvm3::Bitvm3CoreDisputeRequest>,
) -> impl IntoResponse {
    use crate::executor::bitvm3::Bitvm3VerificationError;

    match state.executor.verify_bitvm3_core_dispute(&request) {
        Ok(verdict) => (StatusCode::OK, Json(verdict)).into_response(),
        Err(err) => {
            let status = match err {
                Bitvm3VerificationError::EmptyAssertAnchorId
                | Bitvm3VerificationError::InvalidDisputeLabel { .. }
                | Bitvm3VerificationError::MalformedHex => StatusCode::BAD_REQUEST,
                _ => StatusCode::UNPROCESSABLE_ENTITY,
            };
            (
                status,
                Json(serde_json::json!({
                    "error": {
                        "code": "bitvm3_dispute_rejected",
                        "message": err.to_string(),
                    }
                })),
            )
                .into_response()
        }
    }
}

async fn verify_aptos(
    State(state): State<AppState>,
    Json(payload): Json<crate::executor::aptos::AptosVerificationPayload>,
) -> impl IntoResponse {
    match state
        .executor
        .aptos_adapter
        .verify_transaction(&payload)
        .await
    {
        Ok(res) => {
            if res.verified {
                (StatusCode::OK, Json(res)).into_response()
            } else {
                (StatusCode::BAD_REQUEST, Json(res)).into_response()
            }
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string(), "verified": false })),
        )
            .into_response(),
    }
}

async fn verify_frost(
    Json(payload): Json<crate::verification::FrostVerificationPayload>,
) -> impl IntoResponse {
    let verifier = crate::verification::FrostVerifier::new();
    match verifier.verify_signature(&payload) {
        Ok(res) => (StatusCode::OK, Json(res)).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e.to_string(), "is_valid": false })),
        )
            .into_response(),
    }
}

async fn verify_zkcp(
    State(state): State<AppState>,
    Json(payload): Json<crate::verification::ZkcpProofPayload>,
) -> impl IntoResponse {
    // The verifying key must come from configuration. Deserializing it from the
    // request let any caller pair their own key with their own proof and get
    // `valid: true`.
    let Some(configured_key) = state.config.zkcp_verifying_key.as_deref() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({
                "valid": false,
                "error": "zkcp_verifier_unavailable",
                "message": "ZKCP verification is unavailable until ZKCP_VERIFYING_KEY is configured",
            })),
        )
            .into_response();
    };
    let trusted_key = match hex::decode(configured_key.trim().trim_start_matches("0x")) {
        Ok(key) if !key.is_empty() => key,
        _ => {
            tracing::error!("ZKCP_VERIFYING_KEY is not valid hex");
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "valid": false, "error": "misconfigured" })),
            )
                .into_response();
        }
    };

    let verifier = crate::verification::ZkcpVerifier::new();
    match verifier.verify_proof(&trusted_key, &payload) {
        Ok(true) => (
            StatusCode::OK,
            Json(serde_json::json!({ "valid": true, "circuit_id": payload.circuit_id })),
        )
            .into_response(),
        // A well-formed but unverifiable proof is a rejection, not a success.
        // 200 + `valid:false` let status-only callers treat a forgery as valid.
        Ok(false) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(serde_json::json!({ "valid": false, "circuit_id": payload.circuit_id })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e.to_string(), "valid": false })),
        )
            .into_response(),
    }
}

/// Wire format for `POST /v1/verify/zkm`.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZkmVerifyPayload {
    /// Ziren Groth16 proof, hex-encoded, including the 4-byte selector.
    pub proof: String,
    /// Guest public values, hex-encoded.
    pub public_inputs: String,
    /// Program vkey hash (`vk.bytes32()`), hex-encoded, 32 bytes.
    pub vkey_hash: String,
}

async fn verify_zkm(Json(payload): Json<ZkmVerifyPayload>) -> impl IntoResponse {
    let (proof, public_inputs, vkey_hash) = match (
        hex::decode(payload.proof.trim()),
        hex::decode(payload.public_inputs.trim()),
        hex::decode(payload.vkey_hash.trim()),
    ) {
        (Ok(p), Ok(pi), Ok(vh)) => (p, pi, vh),
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({
                    "error": "proof, public_inputs and vkey_hash must be hex-encoded",
                    "valid": false,
                })),
            )
                .into_response()
        }
    };

    match crate::verification::verify_ziren_groth16(
        &proof,
        &public_inputs,
        &vkey_hash,
        crate::verification::ZIREN_V2_GROTH16_VK,
    ) {
        Ok(()) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "valid": true,
                "backend": "ziren-groth16-bn254",
                "backend_version": "v2.0.0",
            })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(serde_json::json!({ "error": e.to_string(), "valid": false })),
        )
            .into_response(),
    }
}

async fn verify_op_cat(
    State(state): State<AppState>,
    Json(payload): Json<crate::verification::OpCatCovenantPayload>,
) -> impl IntoResponse {
    let verifier = crate::verification::OpCatCovenantVerifier::new()
        .with_trust_anchors(state.executor.trust_anchors());
    match verifier.verify_covenant(&payload) {
        Ok(valid) => (
            StatusCode::OK,
            Json(serde_json::json!({ "valid": valid, "domain_id": payload.domain_id })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e.to_string(), "valid": false })),
        )
            .into_response(),
    }
}

async fn verify_proof_envelope(
    State(state): State<AppState>,
    Json(payload): Json<crate::verification::ProofEnvelopePayload>,
) -> impl IntoResponse {
    let verifier = crate::verification::ProofEnvelopeVerifier::new()
        .with_trust_anchors(state.executor.trust_anchors());
    match verifier.verify_envelope(&payload) {
        Ok(res) => (StatusCode::OK, Json(res)).into_response(),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": err.to_string(),
                "status": "rejected"
            })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod verify_endpoint_tests {
    use super::tests::{test_router_with_anchors, test_router_with_config, test_router_with_state};
    use crate::config::Config;
    use crate::executor::rgb::RGBRolloutMode;
    use crate::verification::trust::{AnchorChain, TrustAnchor, TrustAnchorRegistry};
    use axum::http::{Request, StatusCode};
    use sha2::Digest;
    use std::collections::HashSet;
    use tower::ServiceExt;

    #[tokio::test]
    async fn test_verify_zkcp_endpoint_fails_closed_without_a_configured_key() {
        let app = test_router_with_state(true, RGBRolloutMode::Disabled, HashSet::new()).await;
        let payload = crate::verification::ZkcpProofPayload {
            circuit_id: "invalid_circuit".to_string(),
            hash_commitment: "00".repeat(32),
            verifying_key_bytes: vec![1, 2, 3],
            proof_bytes: vec![1, 2, 3],
            public_inputs: vec![],
        };

        let req = Request::builder()
            .method("POST")
            .uri("/v1/verify/zkcp")
            .header("content-type", "application/json")
            .body(axum::body::Body::from(
                serde_json::to_vec(&payload).unwrap(),
            ))
            .unwrap();

        let response = app.oneshot(req).await.unwrap();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    }

    #[tokio::test]
    async fn test_verify_zkcp_endpoint_bad_request() {
        let mut config = Config::default_test();
        config.zkcp_verifying_key = Some("0102030405".to_string());
        let app = test_router_with_config(config).await;
        let payload = crate::verification::ZkcpProofPayload {
            circuit_id: "invalid_circuit".to_string(),
            hash_commitment: "00".repeat(32),
            verifying_key_bytes: vec![1, 2, 3],
            proof_bytes: vec![1, 2, 3],
            public_inputs: vec![],
        };

        let req = Request::builder()
            .method("POST")
            .uri("/v1/verify/zkcp")
            .header("content-type", "application/json")
            .body(axum::body::Body::from(
                serde_json::to_vec(&payload).unwrap(),
            ))
            .unwrap();

        let response = app.oneshot(req).await.unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn test_verify_op_cat_endpoint_success() {
        let elem1 = "01020304";
        let elem2 = "05060708";
        let target = "5120";
        let mut hasher = sha2::Sha256::new();
        hasher.update(hex::decode(elem1).unwrap());
        hasher.update(hex::decode(elem2).unwrap());
        hasher.update(hex::decode(target).unwrap());
        let expected_hash = hex::encode(hasher.finalize());

        let anchors = TrustAnchorRegistry::new()
            .with_anchor(TrustAnchor::new(
                AnchorChain::Covenant,
                1,
                target,
                &expected_hash,
            ))
            .unwrap();
        let app =
            test_router_with_anchors(anchors, true, RGBRolloutMode::Disabled, HashSet::new()).await;

        let payload = crate::verification::OpCatCovenantPayload {
            domain_id: crate::verification::OP_CAT_COVENANT_ID.to_string(),
            stack: vec![elem1.to_string(), elem2.to_string()],
            expected_state_hash: expected_hash,
            recursion_depth: 1,
            target_script_pubkey: Some(target.to_string()),
        };

        let req = Request::builder()
            .method("POST")
            .uri("/v1/verify/op-cat")
            .header("content-type", "application/json")
            .body(axum::body::Body::from(
                serde_json::to_vec(&payload).unwrap(),
            ))
            .unwrap();

        let response = app.oneshot(req).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn test_verify_frost_endpoint_success() {
        use k256::schnorr::SigningKey;
        let app = test_router_with_state(true, RGBRolloutMode::Disabled, HashSet::new()).await;

        let signing_key = SigningKey::from_bytes(&[0x01u8; 32].into()).unwrap();
        let verifying_key = signing_key.verifying_key();
        let msg_bytes = [0x42u8; 32];
        let aux_rand = [0x01u8; 32];
        let signature = signing_key.sign_raw(&msg_bytes, &aux_rand).unwrap();

        let payload = crate::verification::FrostVerificationPayload {
            protocol_id: crate::verification::FROST_VERIFIER_ID.to_string(),
            message_hash: hex::encode(msg_bytes),
            group_public_key: hex::encode(verifying_key.to_bytes()),
            signature: hex::encode(signature.to_bytes()),
            threshold: 3,
            participant_count: 5,
            participant_ids: vec![1, 2, 3, 4, 5],
        };

        let req = Request::builder()
            .method("POST")
            .uri("/v1/verify/frost")
            .header("content-type", "application/json")
            .body(axum::body::Body::from(
                serde_json::to_vec(&payload).unwrap(),
            ))
            .unwrap();

        let response = app.oneshot(req).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn test_verify_sui_endpoint_fails_closed_without_quorum() {
        let app = test_router_with_state(true, RGBRolloutMode::Disabled, HashSet::new()).await;
        let payload = crate::executor::sui::SuiVerificationPayload {
            transaction_digest: "G3qZp...".to_string(),
            checkpoint_sequence_number: 45001920,
            checkpoint_digest: Some(
                "0xabcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789".to_string(),
            ),
            sender: "0x0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
                .to_string(),
            mutated_object_ids: vec!["0xabc123...".to_string()],
            validator_signatures: vec!["sig_val_1...".to_string()],
            gas_budget: 10000000,
        };

        let req = Request::builder()
            .method("POST")
            .uri("/v1/verify/sui")
            .header("content-type", "application/json")
            .body(axum::body::Body::from(
                serde_json::to_vec(&payload).unwrap(),
            ))
            .unwrap();

        let response = app.oneshot(req).await.unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn test_verify_aptos_endpoint_fails_closed_without_jmt() {
        let app = test_router_with_state(true, RGBRolloutMode::Disabled, HashSet::new()).await;
        let payload = crate::executor::aptos::AptosVerificationPayload {
            ledger_version: 120491000,
            transaction_hash: "0x1234567890abcdef1234567890abcdef1234567890abcdef1234567890abcdef"
                .to_string(),
            state_root_hash: "0xfedcba0987654321fedcba0987654321fedcba0987654321fedcba0987654321"
                .to_string(),
            sender: "0x0000000000000000000000000000000000000000000000000000000000000001"
                .to_string(),
            sequence_number: 42,
            proof_nodes: vec!["0xnode1...".to_string()],
            signature_hex: "0xsig...".to_string(),
        };

        let req = Request::builder()
            .method("POST")
            .uri("/v1/verify/aptos")
            .header("content-type", "application/json")
            .body(axum::body::Body::from(
                serde_json::to_vec(&payload).unwrap(),
            ))
            .unwrap();

        let response = app.oneshot(req).await.unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn test_verify_bitvm3_endpoint_success() {
        use tower::ServiceExt;

        let gate_id: u32 = 1;
        let nonce = hex::encode([1u8; 32]);
        let l0 = hex::encode([2u8; 32]);
        let l1 = hex::encode([3u8; 32]);
        let claimed_out = hex::encode([4u8; 32]);

        let mut hasher = sha2::Sha256::new();
        hasher.update(gate_id.to_be_bytes());
        hasher.update(hex::decode(&nonce).unwrap());
        hasher.update(hex::decode(&l0).unwrap());
        hasher.update(hex::decode(&l1).unwrap());
        hasher.update(hex::decode(&claimed_out).unwrap());
        let entry_hash = hex::encode(hasher.finalize());

        let payload = crate::executor::bitvm3::Bitvm3VerificationPayload {
            circuit_id: "test-bitvm3-circuit".to_string(),
            challenge_nonce: nonce,
            gate_commitments: vec![crate::executor::bitvm3::GateCommitment {
                gate_id,
                gate_type: crate::executor::bitvm3::Bitvm3GateType::And,
                garbled_table_hashes: vec![entry_hash],
            }],
            dispute: crate::executor::bitvm3::DisputeAssertion {
                disputed_gate_id: gate_id,
                input_labels: vec![
                    crate::executor::bitvm3::WireLabel {
                        wire_id: 1,
                        label: l0,
                        value: true,
                    },
                    crate::executor::bitvm3::WireLabel {
                        wire_id: 2,
                        label: l1,
                        value: true,
                    },
                ],
                claimed_output_label: crate::executor::bitvm3::WireLabel {
                    wire_id: 3,
                    label: claimed_out,
                    value: false, // AND(true, true) is true => false is Fraud!
                },
                expected_output_digest: hex::encode([9u8; 32]),
            },
        };

        let commitment = crate::executor::bitvm3::circuit_commitment(
            &payload.circuit_id,
            &payload.gate_commitments,
        )
        .unwrap();
        let anchors = TrustAnchorRegistry::new()
            .with_anchor(TrustAnchor::new(
                AnchorChain::BitVm3,
                1,
                &payload.circuit_id,
                &commitment,
            ))
            .unwrap();
        let app =
            test_router_with_anchors(anchors, true, RGBRolloutMode::Disabled, HashSet::new()).await;

        let req = Request::builder()
            .method("POST")
            .uri("/v1/verify/bitvm3")
            .header("content-type", "application/json")
            .body(axum::body::Body::from(
                serde_json::to_vec(&payload).unwrap(),
            ))
            .unwrap();

        let response = app.oneshot(req).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn test_verify_bitvm3_disprove_endpoint_success() {
        use tower::ServiceExt;

        let assert_anchor_id =
            "assert-txid-0000000000000000000000000000000000000000000000000000000001";
        let label = [7u8; 32];
        let hashlock = hex::encode(sha2::Sha256::digest(label));

        let anchors = TrustAnchorRegistry::new()
            .with_anchor(TrustAnchor::new(
                AnchorChain::BitVm3,
                1,
                assert_anchor_id,
                &hashlock,
            ))
            .unwrap();
        let app =
            test_router_with_anchors(anchors, true, RGBRolloutMode::Disabled, HashSet::new()).await;

        let payload = crate::executor::bitvm3::Bitvm3CoreDisputeRequest {
            assert_anchor_id: assert_anchor_id.to_string(),
            revealed_false_output_label: hex::encode(label),
        };
        let req = Request::builder()
            .method("POST")
            .uri("/v1/verify/bitvm3/disprove")
            .header("content-type", "application/json")
            .body(axum::body::Body::from(
                serde_json::to_vec(&payload).unwrap(),
            ))
            .unwrap();

        let response = app.oneshot(req).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn test_verify_bitvm3_disprove_endpoint_rejects_a_wrong_label() {
        use tower::ServiceExt;

        let assert_anchor_id =
            "assert-txid-0000000000000000000000000000000000000000000000000000000002";
        let hashlock = hex::encode(sha2::Sha256::digest([7u8; 32]));

        let anchors = TrustAnchorRegistry::new()
            .with_anchor(TrustAnchor::new(
                AnchorChain::BitVm3,
                1,
                assert_anchor_id,
                &hashlock,
            ))
            .unwrap();
        let app =
            test_router_with_anchors(anchors, true, RGBRolloutMode::Disabled, HashSet::new()).await;

        let payload = crate::executor::bitvm3::Bitvm3CoreDisputeRequest {
            assert_anchor_id: assert_anchor_id.to_string(),
            revealed_false_output_label: hex::encode([8u8; 32]),
        };
        let req = Request::builder()
            .method("POST")
            .uri("/v1/verify/bitvm3/disprove")
            .header("content-type", "application/json")
            .body(axum::body::Body::from(
                serde_json::to_vec(&payload).unwrap(),
            ))
            .unwrap();

        let response = app.oneshot(req).await.unwrap();
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[tokio::test]
    async fn test_verify_proof_envelope_endpoint_success() {
        let vk_bytes = b"sample_verifying_key_bytes";
        let vk_b64 = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, vk_bytes);
        let expected_vk_hash = hex::encode(sha2::Sha256::digest(vk_bytes));

        let proof_bytes = b"sample_groth16_proof_bytes";
        let proof_b64 =
            base64::Engine::encode(&base64::engine::general_purpose::STANDARD, proof_bytes);

        let public_inputs = vec!["0x1234".to_string(), "0x5678".to_string()];
        let mut hasher = sha2::Sha256::new();
        for input in &public_inputs {
            hasher.update(input.as_bytes());
            hasher.update(b":");
        }
        let expected_inputs_hash = hex::encode(hasher.finalize());

        let payload = crate::verification::ProofEnvelopePayload {
            envelope_id: "env-001".into(),
            proof_system: crate::verification::ProofSystem::Groth16Bn254,
            curve: "bn254".into(),
            verifying_key_b64: vk_b64,
            expected_vk_hash,
            proof_bytes_b64: proof_b64,
            public_inputs,
            expected_public_inputs_hash: expected_inputs_hash,
            state_root_hex: Some(
                "0x11223344556677889900aabbccddeeff11223344556677889900aabbccddeeff".into(),
            ),
            verifier_owner: "conxian:nexus:gateway_bridge".into(),
        };

        let anchors = TrustAnchorRegistry::new()
            .with_anchor(TrustAnchor::new(
                AnchorChain::Groth16,
                1,
                &payload.verifier_owner,
                &payload.expected_vk_hash,
            ))
            .unwrap();
        let app =
            test_router_with_anchors(anchors, true, RGBRolloutMode::Disabled, HashSet::new()).await;

        let req = Request::builder()
            .method("POST")
            .uri("/v1/verify/proof-envelope")
            .header("content-type", "application/json")
            .body(axum::body::Body::from(
                serde_json::to_vec(&payload).unwrap(),
            ))
            .unwrap();

        let response = app.oneshot(req).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }
}
