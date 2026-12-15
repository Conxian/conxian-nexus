#![allow(clippy::result_large_err)]

use crate::storage::admin_workflows::{
    Command, Decision, Operation, Receipt, WorkflowError, WorkflowStore,
};
use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use k256::ecdsa::{signature::Verifier, Signature, VerifyingKey};
use lib_conxian_core::deployment::{VerificationOutcome, VerificationResult};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use uuid::Uuid;

lazy_static::lazy_static! {
    static ref CREDENTIALS: Mutex<HashMap<String, CredentialRecord>> = Mutex::new(HashMap::new());
    static ref CHALLENGES: Mutex<HashMap<String, std::time::Instant>> =
        Mutex::new(HashMap::new());
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct CredentialRecord {
    registration_id: String,
    scopes: Vec<String>,
    revoked: bool,
}

#[derive(Serialize)]
pub struct ProtectedStatusResponse {
    pub status: &'static str,
    pub scopes: Vec<String>,
}

#[derive(Deserialize, Debug, Serialize)]
pub struct ReleaseApprovalRequest {
    #[serde(rename = "artifactId")]
    pub artifact_id: String,
    #[serde(rename = "requestedBy")]
    pub requested_by: String,
    #[serde(rename = "secondApprover")]
    pub second_approver: Option<String>,
    #[serde(rename = "signatures")]
    pub signatures: Option<Vec<String>>,
    pub notes: Option<String>,
}

#[derive(Serialize)]
pub struct ReleaseApprovalResponse {
    pub accepted: bool,
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "auditEventId")]
    pub audit_event_id: String,
    pub message: String,
}

#[derive(Deserialize, Debug, Serialize)]
pub struct ReleaseDecisionRequest {
    #[serde(rename = "secondApprover")]
    pub second_approver: Option<String>,
    #[serde(rename = "signatures")]
    pub signatures: Option<Vec<String>>,
    #[serde(rename = "artifactId")]
    pub artifact_id: String,
    pub decision: String,
    #[serde(rename = "actorId")]
    pub actor_id: String,
    pub notes: Option<String>,
}

#[derive(Deserialize, Debug, Serialize)]
pub struct GovernanceDecisionRequest {
    #[serde(rename = "secondApprover")]
    pub second_approver: Option<String>,
    #[serde(rename = "signatures")]
    pub signatures: Option<Vec<String>>,
    #[serde(rename = "actionId")]
    pub action_id: String,
    pub decision: String,
    #[serde(rename = "actorId", alias = "actor_id")]
    pub actor_id: String,
    pub notes: Option<String>,
}

#[derive(Deserialize, Debug, Serialize)]
pub struct AdminLoginRequest {
    pub session_name: String,
    /// Server-issued, single-use challenge from `GET /v1/admin/challenge`.
    #[serde(default)]
    pub challenge: Option<String>,
    pub signatures: Option<Vec<String>>,
    pub second_approver: Option<String>,
}

const CHALLENGE_TTL: std::time::Duration = std::time::Duration::from_secs(120);

fn issue_challenge() -> String {
    let challenge = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let mut challenges = CHALLENGES.lock().unwrap();
    challenges.retain(|_, issued| issued.elapsed() < CHALLENGE_TTL);
    challenges.insert(challenge.clone(), std::time::Instant::now());
    challenge
}

/// A challenge is valid exactly once: a replayed login signature pair can
/// never mint a second credential.
fn consume_challenge(challenge: &str) -> bool {
    let mut challenges = CHALLENGES.lock().unwrap();
    match challenges.remove(challenge) {
        Some(issued) => issued.elapsed() < CHALLENGE_TTL,
        None => false,
    }
}

async fn challenge_handler() -> Json<Value> {
    Json(json!({
        "challenge": issue_challenge(),
        "expires_in_seconds": CHALLENGE_TTL.as_secs(),
    }))
}

pub fn admin_routes(state: crate::api::rest::AppState) -> Router<crate::api::rest::AppState> {
    Router::new()
        .route("/challenge", get(challenge_handler))
        .route("/login", post(login_handler))
        .route("/status", get(get_protected_status))
        .route("/releases", get(list_releases))
        .route("/governance-actions", get(list_governance_actions))
        .route("/releases/request-approval", post(request_release_approval))
        .route("/releases/decision", post(submit_release_decision))
        .route("/governance/decision", post(submit_governance_decision))
        .route("/runtime/health", get(get_runtime_health))
        .route("/runtime/readiness", get(get_runtime_readiness))
        .route("/audit-events", get(list_audit_events))
        .route("/environments/{env}", get(get_environment))
        .route("/chains", get(list_chains))
        .route("/chains/{chain}/status", get(get_chain_status))
        .route("/attestations", get(list_attestations))
        .route("/attestations/{id}", get(get_attestation))
        .route("/drift", get(get_drift))
        .route("/safety-mode", get(get_safety_mode))
        .route("/safety-mode/ack", post(ack_safety_mode))
        .route("/promotion-evidence/{release}", get(get_promotion_evidence))
        .route("/environments", get(list_environments))
        .with_state(state)
}

fn configured_admin_token(state: &crate::api::rest::AppState) -> Option<String> {
    state.config.admin_api_token.clone()
}

fn issue_api_key() -> String {
    format!("nx_key_{}", Uuid::new_v4().simple())
}

fn service_base(headers: &HeaderMap) -> String {
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("localhost:3000");

    let proto = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("http");

    format!("{}://{}", proto, host)
}

fn unauthorized_response(headers: &HeaderMap) -> Response {
    bearer_unauthorized_response(headers, "Agent or admin credential required")
}

fn bearer_unauthorized_response(headers: &HeaderMap, error_description: &str) -> Response {
    let resource_metadata = format!(
        "{}/.well-known/oauth-protected-resource",
        service_base(headers)
    );

    let mut response = (
        StatusCode::UNAUTHORIZED,
        Json(json!({
            "error": "invalid_token",
            "error_description": error_description
        })),
    )
        .into_response();

    response.headers_mut().insert(
        header::WWW_AUTHENTICATE,
        header::HeaderValue::from_str(&format!(
            "Bearer realm=\"Conxian Nexus Admin\", scope=\"api.read api.write admin.write\", error=\"invalid_token\", error_description=\"{}\", resource_metadata=\"{}\"",
            error_description, resource_metadata
        ))
        .unwrap(),
    );

    response
}

fn admin_token_not_configured_response() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({
            "error": "admin_api_token_not_configured",
            "error_description": "NEXUS_ADMIN_API_TOKEN environment variable must be set to access admin routes."
        })),
    )
        .into_response()
}

fn bearer_token(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(|v| v.to_string())
}

fn authorize_admin_write(
    state: &crate::api::rest::AppState,
    headers: &HeaderMap,
) -> Result<(), Response> {
    let Some(token) = bearer_token(headers) else {
        return Err(bearer_unauthorized_response(
            headers,
            "Admin API token required",
        ));
    };

    // Check credentials pool first
    {
        let credentials = CREDENTIALS.lock().unwrap();
        if let Some(record) = credentials.get(&token) {
            if !record.revoked && record.scopes.contains(&"admin.write".to_string()) {
                return Ok(());
            }
        }
    }

    // Static fallback
    let Some(expected_token) = configured_admin_token(state) else {
        return Err(admin_token_not_configured_response());
    };

    if crate::api::constant_time_eq(&token, &expected_token) {
        if !cfg!(debug_assertions) {
            tracing::warn!(
                "REMEDIATION NEEDED: Static admin token used in production-like build (Hole 1.2)."
            );
        }
        return Ok(());
    }

    Err(bearer_unauthorized_response(
        headers,
        "Invalid admin API token",
    ))
}

/// Whether `token` grants `scope` via the login credential pool or the static
/// admin token. Used by non-admin routes that still need a credential.
pub(crate) fn credential_allows(
    state: &crate::api::rest::AppState,
    token: &str,
    scope: &str,
) -> bool {
    {
        let credentials = CREDENTIALS.lock().unwrap();
        if let Some(record) = credentials.get(token) {
            if !record.revoked && record.scopes.iter().any(|granted| granted == scope) {
                return true;
            }
        }
    }

    configured_admin_token(state)
        .map(|expected| crate::api::constant_time_eq(token, &expected))
        .unwrap_or(false)
}

fn authorize_for_scope(
    state: &crate::api::rest::AppState,
    headers: &HeaderMap,
    required_scope: &str,
) -> Result<Vec<String>, Response> {
    let Some(token) = bearer_token(headers) else {
        return Err(unauthorized_response(headers));
    };

    // Check credentials pool first
    {
        let credentials = CREDENTIALS.lock().unwrap();
        if let Some(record) = credentials.get(&token) {
            if !record.revoked && record.scopes.contains(&required_scope.to_string()) {
                return Ok(record.scopes.clone());
            }
        }
    }

    // Static fallback
    if let Some(expected_token) = configured_admin_token(state) {
        if crate::api::constant_time_eq(&token, &expected_token) {
            return Ok(vec![
                "admin.write".to_string(),
                "api.read".to_string(),
                "api.write".to_string(),
            ]);
        }
    }

    Err(unauthorized_response(headers))
}

async fn get_protected_status(
    State(state): State<crate::api::rest::AppState>,
    headers: HeaderMap,
) -> Result<Json<ProtectedStatusResponse>, Response> {
    let scopes = authorize_for_scope(&state, &headers, "api.read")?;
    Ok(Json(ProtectedStatusResponse {
        status: "ok",
        scopes,
    }))
}

pub trait DualSignatureRequest {
    fn second_approver(&self) -> &Option<String>;
    fn signatures(&self) -> &Option<Vec<String>>;

    fn approval_message(&self) -> String;

    fn validate_dual_signature(
        &self,
        config: &crate::config::Config,
    ) -> Result<(), (StatusCode, Json<Value>)> {
        // [NIP-004] Cryptographic Dual-Signature Verification
        // In test environments, if admin_public_keys is empty, we allow structural signatures.

        let signatures = self.signatures().as_ref();
        let sig_strings = signatures
            .map(|s| s.iter().collect::<HashSet<_>>())
            .unwrap_or_default();
        let unique_sigs_count = sig_strings.len();

        if unique_sigs_count < 2 {
            return Err((
                StatusCode::FORBIDDEN,
                Json(json!({
                    "error": "insufficient_approvals",
                    "message": format!("At least two unique cryptographic signatures are required for this action. Found: {}", unique_sigs_count)
                })),
            ));
        }

        // No key material means no approver can be verified. A debug build is
        // not evidence, so there is no environment in which this is allowed.
        if config.admin_public_keys.is_empty() {
            return Err((
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({
                    "error": "admin_public_keys_not_configured",
                    "error_description": "ADMIN_PUBLIC_KEYS must be set before dual approvals can be verified."
                })),
            ));
        }

        // Count distinct trusted keys, not distinct signatures: one admin key
        // can produce many valid signatures for the same message.
        let mut verified_signers: HashSet<usize> = HashSet::new();
        let msg = self.approval_message();

        for sig_hex in sig_strings {
            let sig_bytes = match hex::decode(sig_hex) {
                Ok(b) => b,
                Err(_) => continue,
            };

            let signature = match Signature::from_der(&sig_bytes) {
                Ok(s) => s,
                Err(_) => continue,
            };

            for (key_index, pk_hex) in config.admin_public_keys.iter().enumerate() {
                let pk_bytes = match hex::decode(pk_hex) {
                    Ok(b) => b,
                    Err(_) => continue,
                };

                let vk = match VerifyingKey::from_sec1_bytes(&pk_bytes) {
                    Ok(k) => k,
                    Err(_) => continue,
                };

                if vk.verify(msg.as_bytes(), &signature).is_ok() {
                    verified_signers.insert(key_index);
                    break;
                }
            }
        }

        if verified_signers.len() < 2 {
            return Err((
                StatusCode::UNAUTHORIZED,
                Json(json!({
                    "error": "cryptographic_verification_failed",
                    "message": format!("Only {} distinct admin key(s) verified; two independent approvers are required (NIP-004).", verified_signers.len())
                })),
            ));
        }

        Ok(())
    }
}

/// Length-prefixed canonical encoding for signed administrative commands.
///
/// Joining fields with a separator is ambiguous: `("a:b", "c")` and
/// `("a", "b:c")` produce identical bytes, so a signature over one command
/// would authorize the other. Each field is prefixed with its byte length.
pub fn canonical_message(purpose: &str, fields: &[&str]) -> String {
    let mut message = format!("{purpose}|v2");
    for field in fields {
        message.push('|');
        message.push_str(&field.len().to_string());
        message.push(':');
        message.push_str(field);
    }
    message
}

impl DualSignatureRequest for ReleaseApprovalRequest {
    fn approval_message(&self) -> String {
        canonical_message("approve_release", &[&self.artifact_id, &self.requested_by])
    }
    fn second_approver(&self) -> &Option<String> {
        &self.second_approver
    }
    fn signatures(&self) -> &Option<Vec<String>> {
        &self.signatures
    }
}

impl DualSignatureRequest for ReleaseDecisionRequest {
    fn approval_message(&self) -> String {
        canonical_message(
            "release_decision",
            &[&self.artifact_id, &self.decision, &self.actor_id],
        )
    }
    fn second_approver(&self) -> &Option<String> {
        &self.second_approver
    }
    fn signatures(&self) -> &Option<Vec<String>> {
        &self.signatures
    }
}

impl DualSignatureRequest for GovernanceDecisionRequest {
    fn approval_message(&self) -> String {
        canonical_message(
            "governance_decision",
            &[&self.action_id, &self.decision, &self.actor_id],
        )
    }
    fn second_approver(&self) -> &Option<String> {
        &self.second_approver
    }
    fn signatures(&self) -> &Option<Vec<String>> {
        &self.signatures
    }
}

impl DualSignatureRequest for AdminLoginRequest {
    fn approval_message(&self) -> String {
        canonical_message(
            "admin_login",
            &[&self.session_name, self.challenge.as_deref().unwrap_or("")],
        )
    }
    fn second_approver(&self) -> &Option<String> {
        &self.second_approver
    }
    fn signatures(&self) -> &Option<Vec<String>> {
        &self.signatures
    }
}

#[tracing::instrument(skip(state))]
async fn login_handler(
    State(state): State<crate::api::rest::AppState>,
    Json(payload): Json<AdminLoginRequest>,
) -> Result<Json<Value>, Response> {
    let challenge = payload
        .challenge
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            (
                StatusCode::UNAUTHORIZED,
                Json(json!({
                    "error": "missing_challenge",
                    "message": "request a single-use challenge from GET /v1/admin/challenge and sign it"
                })),
            )
                .into_response()
        })?;
    if !consume_challenge(challenge) {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(json!({
                "error": "invalid_challenge",
                "message": "challenge is unknown, expired, or already used"
            })),
        )
            .into_response());
    }

    payload
        .validate_dual_signature(&state.config)
        .map_err(|(code, json)| (code, json).into_response())?;

    let credential = issue_api_key();
    let scopes = vec![
        "admin.write".to_string(),
        "api.read".to_string(),
        "api.write".to_string(),
    ];

    CREDENTIALS.lock().unwrap().insert(
        credential.clone(),
        CredentialRecord {
            registration_id: format!("login_{}", payload.session_name),
            scopes: scopes.clone(),
            revoked: false,
        },
    );

    tracing::info!(
        "Admin login successful for session: {}",
        payload.session_name
    );

    Ok(Json(json!({
        "status": "success",
        "credential": credential,
        "scopes": scopes
    })))
}

fn workflow_error(error: WorkflowError) -> Response {
    let (status, code) = match error {
        WorkflowError::InvalidInput => (StatusCode::BAD_REQUEST, "invalid_workflow_input"),
        WorkflowError::NotFound => (StatusCode::NOT_FOUND, "workflow_entity_not_found"),
        WorkflowError::CommandConflict => (StatusCode::CONFLICT, "workflow_command_conflict"),
        WorkflowError::InvalidTransition => (StatusCode::CONFLICT, "invalid_workflow_transition"),
        WorkflowError::Backend(_) | WorkflowError::Receipt(_) => (
            StatusCode::SERVICE_UNAVAILABLE,
            "workflow_storage_unavailable",
        ),
    };
    (status, Json(json!({"error": code}))).into_response()
}

async fn commit_workflow(
    state: &crate::api::rest::AppState,
    headers: &HeaderMap,
    command: Command,
) -> Result<Json<Receipt>, Response> {
    let fingerprint = command.fingerprint().map_err(workflow_error)?;
    // An optional caller key binds retries to one semantic command. Older
    // clients retain deterministic content-key retries without a wire change.
    // This key is not a signing nonce or proof of independent approval.
    let command_id = match headers.get("idempotency-key") {
        Some(value) => {
            let key = value
                .to_str()
                .map_err(|_| workflow_error(WorkflowError::InvalidInput))?;
            if key.trim().is_empty() {
                return Err(workflow_error(WorkflowError::InvalidInput));
            }
            format!("http:{}", key)
        }
        None => format!("content:{}", fingerprint),
    };
    let store = WorkflowStore::new(state.storage.pg_pool.clone());
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        store.apply(&command_id, &command),
    )
    .await
    .map_err(|_| workflow_error(WorkflowError::Backend(sqlx::Error::PoolTimedOut)))?;
    result.map(Json).map_err(workflow_error)
}

async fn request_release_approval(
    State(state): State<crate::api::rest::AppState>,
    headers: HeaderMap,
    Json(payload): Json<ReleaseApprovalRequest>,
) -> Result<Json<Receipt>, Response> {
    authorize_admin_write(&state, &headers)?;
    payload
        .validate_dual_signature(&state.config)
        .map_err(|(code, json)| (code, json).into_response())?;
    commit_workflow(
        &state,
        &headers,
        Command {
            operation: Operation::RequestRelease,
            entity_id: payload.artifact_id,
            actor: payload.requested_by,
            decision: None,
            notes: payload.notes,
        },
    )
    .await
}

fn workflow_decision(value: &str) -> Result<Decision, Response> {
    match value {
        "approve" => Ok(Decision::Approve),
        "reject" => Ok(Decision::Reject),
        "request_changes" => Ok(Decision::RequestChanges),
        _ => Err(workflow_error(WorkflowError::InvalidInput)),
    }
}

async fn submit_release_decision(
    State(state): State<crate::api::rest::AppState>,
    headers: HeaderMap,
    Json(payload): Json<ReleaseDecisionRequest>,
) -> Result<Json<Receipt>, Response> {
    authorize_admin_write(&state, &headers)?;
    payload
        .validate_dual_signature(&state.config)
        .map_err(|(code, json)| (code, json).into_response())?;
    let decision = workflow_decision(&payload.decision)?;
    commit_workflow(
        &state,
        &headers,
        Command {
            operation: Operation::DecideRelease,
            entity_id: payload.artifact_id,
            actor: payload.actor_id,
            decision: Some(decision),
            notes: payload.notes,
        },
    )
    .await
}

async fn submit_governance_decision(
    State(state): State<crate::api::rest::AppState>,
    headers: HeaderMap,
    Json(payload): Json<GovernanceDecisionRequest>,
) -> Result<Json<Receipt>, Response> {
    authorize_admin_write(&state, &headers)?;
    payload
        .validate_dual_signature(&state.config)
        .map_err(|(code, json)| (code, json).into_response())?;
    let decision = workflow_decision(&payload.decision)?;
    commit_workflow(
        &state,
        &headers,
        Command {
            operation: Operation::DecideGovernance,
            entity_id: payload.action_id,
            actor: payload.actor_id,
            decision: Some(decision),
            notes: payload.notes,
        },
    )
    .await
}

#[derive(Deserialize)]
struct WorkflowPage {
    #[serde(default = "default_workflow_limit")]
    limit: u32,
    #[serde(default)]
    offset: u32,
}
fn default_workflow_limit() -> u32 {
    100
}
impl WorkflowPage {
    fn validate(&self) -> Result<(), Response> {
        if !(1..=1000).contains(&self.limit) || self.offset > 1_000_000 {
            return Err(workflow_error(WorkflowError::InvalidInput));
        }
        Ok(())
    }
}

async fn workflow_entities(
    state: &crate::api::rest::AppState,
    page: WorkflowPage,
    kind: &str,
) -> Result<Json<Value>, Response> {
    page.validate()?;
    let store = WorkflowStore::new(state.storage.pg_pool.clone());
    let rows = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        store.entities(kind, page.limit, page.offset),
    )
    .await
    .map_err(|_| workflow_error(WorkflowError::Backend(sqlx::Error::PoolTimedOut)))?
    .map_err(workflow_error)?;
    let rows: Vec<Value> = rows
        .into_iter()
        .map(|entity| {
            let mut value = serde_json::to_value(&entity).expect("typed entity is serializable");
            if kind == "release" {
                value["name"] = json!(entity.title);
            }
            value
        })
        .collect();
    let key = if kind == "release" {
        "releases"
    } else {
        "governanceActions"
    };
    // A full page might have a successor; pagination is explicit, not an
    // assertion that an unbounded collection has been returned.
    let next = if rows.len() == page.limit as usize {
        Some(page.offset + page.limit)
    } else {
        None
    };
    let mut result = json!({"limit": page.limit, "offset": page.offset, "nextOffset": next});
    result[key] = json!(rows);
    Ok(Json(result))
}

async fn list_releases(
    State(state): State<crate::api::rest::AppState>,
    headers: HeaderMap,
    Query(page): Query<WorkflowPage>,
) -> Result<Json<Value>, Response> {
    authorize_for_scope(&state, &headers, "api.read")?;
    workflow_entities(&state, page, "release").await
}

async fn list_governance_actions(
    State(state): State<crate::api::rest::AppState>,
    headers: HeaderMap,
    Query(page): Query<WorkflowPage>,
) -> Result<Json<Value>, Response> {
    authorize_for_scope(&state, &headers, "api.read")?;
    workflow_entities(&state, page, "governance").await
}

fn current_timestamp() -> String {
    format!("{}Z", chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S"))
}

async fn get_runtime_health(
    State(state): State<crate::api::rest::AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, Response> {
    authorize_for_scope(&state, &headers, "api.read")?;
    let safety_mode = crate::safety::is_safety_mode_active(&state.storage)
        .await
        .map_err(|_| safety_state_unavailable())?;
    if safety_mode {
        return Err((
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "status": "safety-mode", "safety_mode": true,
                "version": env!("CARGO_PKG_VERSION"), "timestamp": current_timestamp()
            })),
        )
            .into_response());
    }
    Ok(Json(json!({
        "status": "healthy",
        "timestamp": current_timestamp(),
        "version": env!("CARGO_PKG_VERSION"),
        "safety_mode": safety_mode
    })))
}

async fn get_runtime_readiness(
    State(state): State<crate::api::rest::AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, Response> {
    authorize_for_scope(&state, &headers, "api.read")?;
    Ok(Json(json!({
        "status": "ready",
        "timestamp": current_timestamp()
    })))
}

async fn list_audit_events(
    State(state): State<crate::api::rest::AppState>,
    headers: HeaderMap,
    Query(page): Query<WorkflowPage>,
) -> Result<Json<Value>, Response> {
    authorize_for_scope(&state, &headers, "api.read")?;
    page.validate()?;
    let store = WorkflowStore::new(state.storage.pg_pool.clone());
    let events = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        store.audit(page.limit, page.offset),
    )
    .await
    .map_err(|_| workflow_error(WorkflowError::Backend(sqlx::Error::PoolTimedOut)))?
    .map_err(workflow_error)?;
    let next = if events.len() == page.limit as usize {
        Some(page.offset + page.limit)
    } else {
        None
    };
    Ok(Json(
        json!({"events": events, "limit": page.limit, "offset": page.offset, "nextOffset": next}),
    ))
}

async fn get_environment(
    State(state): State<crate::api::rest::AppState>,
    headers: HeaderMap,
    Path(env): Path<String>,
) -> Result<Json<Value>, Response> {
    authorize_for_scope(&state, &headers, "api.read")?;
    Ok(Json(json!({
        "environment": env,
        "status": "active"
    })))
}

async fn list_chains(
    State(state): State<crate::api::rest::AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, Response> {
    authorize_for_scope(&state, &headers, "api.read")?;
    // The canonical chain list is derived from the Core taxonomy, not a local
    // hard-coded list (Nexus #418). It is a known-identifier set, not a live
    // support claim; adapter_discovery carries the runtime registration.
    let known: Vec<String> = lib_conxian_core::capability::known_chains()
        .into_iter()
        .filter_map(|entry| serde_json::to_value(entry.chain).ok())
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect();
    Ok(Json(json!({
        "chains": known,
        "semantics": "known-taxonomy-identifiers-not-live-support",
        "taxonomy_version": lib_conxian_core::capability::CHAIN_TAXONOMY_VERSION,
        "adapter_discovery": crate::api::capabilities::registered_observation_adapters(&state)
    })))
}

async fn get_chain_status(
    State(state): State<crate::api::rest::AppState>,
    headers: HeaderMap,
    Path(chain): Path<String>,
) -> Result<Json<Value>, Response> {
    authorize_for_scope(&state, &headers, "api.read")?;
    Err((
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({
            "chain": chain,
            "error": "chain_observation_unavailable",
            "height": null,
            "synchronized": null
        })),
    )
        .into_response())
}

async fn list_attestations(
    State(state): State<crate::api::rest::AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, Response> {
    authorize_for_scope(&state, &headers, "api.read")?;
    Ok(Json(json!({
        "attestations": []
    })))
}

async fn get_attestation(
    State(state): State<crate::api::rest::AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, Response> {
    authorize_for_scope(&state, &headers, "api.read")?;
    Err((
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({
            "id": id,
            "error": "attestation_evidence_unavailable",
            "verified": null
        })),
    )
        .into_response())
}

async fn get_drift(
    State(state): State<crate::api::rest::AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, Response> {
    authorize_for_scope(&state, &headers, "api.read")?;
    Err((
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({
            "error": "drift_observation_unavailable",
            "drift_ms": null,
            "status": "unavailable"
        })),
    )
        .into_response())
}

async fn get_safety_mode(
    State(state): State<crate::api::rest::AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, Response> {
    authorize_for_scope(&state, &headers, "api.read")?;
    let active = crate::safety::is_safety_mode_active(&state.storage)
        .await
        .map_err(|_| safety_state_unavailable())?;
    Ok(Json(json!({
        "active": active,
        "triggered_at": Value::Null
    })))
}

fn safety_state_unavailable() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({
            "status": "unavailable", "error": "safety_state_unavailable",
            "active": Value::Null, "safety_mode": Value::Null,
            "triggered_at": Value::Null
        })),
    )
        .into_response()
}

async fn ack_safety_mode(
    State(state): State<crate::api::rest::AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, Response> {
    authorize_admin_write(&state, &headers)?;
    Ok(Json(json!({
        "status": "acknowledged",
        "timestamp": current_timestamp()
    })))
}

async fn get_promotion_evidence(
    State(state): State<crate::api::rest::AppState>,
    headers: HeaderMap,
    Path(release): Path<String>,
) -> Result<Json<Value>, Response> {
    authorize_for_scope(&state, &headers, "api.read")?;

    // Promotion evidence is the recorded workflow outcome, not a constant.
    // Returning `Pass` for any identifier let a read credential mint proof of
    // a promotion that never happened.
    let store = WorkflowStore::new(state.storage.pg_pool.clone());
    let entity = match store.entity("release", &release).await {
        Ok(Some(entity)) => entity,
        Ok(None) => {
            return Err((
                StatusCode::NOT_FOUND,
                Json(json!({
                    "error": "no_promotion_evidence",
                    "message": format!("No recorded release workflow exists for {release}."),
                })),
            )
                .into_response())
        }
        Err(error) => return Err(workflow_error(error)),
    };

    let outcome = match entity.status.as_str() {
        "approved" => VerificationOutcome::Pass,
        "rejected" => VerificationOutcome::Fail,
        _ => VerificationOutcome::Pending,
    };

    let mut verification = VerificationResult::new(&format!("promotion_{release}"), &release);
    verification.outcome = outcome.clone();
    verification.add_evidence(
        "nexus-workflow",
        &format!("admin_workflow_entities:{}", entity.status),
        Some(entity.updated_at.to_rfc3339()),
    );

    Ok(Json(json!({
        "release": release,
        "evidence_type": "release_workflow_record",
        "status": entity.status,
        "recorded_at": entity.updated_at,
        "verified": matches!(outcome, VerificationOutcome::Pass),
        "deployment_verification": verification,
    })))
}

async fn list_environments(
    State(state): State<crate::api::rest::AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, Response> {
    authorize_for_scope(&state, &headers, "api.read")?;
    let environments: Vec<Value> = KNOWN_ENVIRONMENTS
        .iter()
        .map(|name| environment_record(name))
        .collect();
    Ok(Json(json!({ "environments": environments })))
}

/// The runtime environments this control plane reports.
///
/// Kept in lock-step with the previous bare-string list so no consumer loses an
/// environment; only the shape changes to satisfy the canonical contract.
const KNOWN_ENVIRONMENTS: [&str; 3] = ["dev", "staging", "prod"];

/// Build a `RuntimeEnvironmentRecord` for `name`.
///
/// Nexus does not observe the deployment's live posture from inside this
/// process, so the evidence fields are reported honestly as `unknown` and the
/// verification status as `pending` — never a fabricated `verified`. The record
/// exists to satisfy the control-plane contract, not to assert qualification.
fn environment_record(name: &str) -> Value {
    let classification = match name {
        "dev" => "local",
        "staging" => "staging",
        "prod" | "production" => "production",
        _ => "restricted",
    };
    json!({
        "id": name,
        "name": name,
        "owner": "conxian-labs",
        "classification": classification,
        "verificationStatus": "pending",
        "status": "unknown",
        "trustTier": "unknown",
        "evidenceLevel": "unknown",
        "lastUpdated": current_timestamp(),
    })
}

#[cfg(test)]
mod cryptographic_hardening_tests {
    use super::*;
    use hex;
    use k256::ecdsa::{signature::Signer, Signature, SigningKey};

    #[test]
    fn canonical_message_is_unambiguous_across_field_boundaries() {
        // "a:b" + "c" and "a" + "b:c" must not sign the same bytes.
        assert_ne!(
            canonical_message("approve_release", &["a:b", "c"]),
            canonical_message("approve_release", &["a", "b:c"])
        );
        assert_ne!(
            canonical_message("approve_release", &["ab", "c"]),
            canonical_message("approve_release", &["a", "bc"])
        );
        assert_ne!(
            canonical_message("approve_release", &["a"]),
            canonical_message("release_decision", &["a"])
        );
    }

    #[test]
    fn missing_admin_keys_never_authorize_dual_signature_operations() {
        // A debug build is not evidence: without configured keys nothing can be
        // verified, so the request must fail even in test builds.
        let mut config = crate::config::Config::default_test();
        config.admin_public_keys = vec![];
        let req = ReleaseApprovalRequest {
            artifact_id: "art_123".to_string(),
            requested_by: "alice".to_string(),
            second_approver: Some("bob".to_string()),
            signatures: Some(vec!["aa".to_string(), "bb".to_string()]),
            notes: None,
        };
        let (status, body) = req.validate_dual_signature(&config).unwrap_err();
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(body["error"], "admin_public_keys_not_configured");
    }

    #[tokio::test]
    async fn test_dual_signature_rejection_of_identical_signatures() {
        let sk1 = SigningKey::from_slice(&[1u8; 32]).unwrap();
        let pk1_hex = hex::encode(sk1.verifying_key().to_sec1_bytes());

        let mut config = crate::config::Config::default_test();
        config.admin_public_keys = vec![pk1_hex];

        let req = ReleaseApprovalRequest {
            artifact_id: "art_123".to_string(),
            requested_by: "alice".to_string(),
            second_approver: Some("bob".to_string()),
            signatures: None,
            notes: None,
        };
        let msg = req.approval_message();
        let sig1 = hex::encode(Signer::<Signature>::sign(&sk1, msg.as_bytes()).to_der());

        let req_with_sigs = ReleaseApprovalRequest {
            signatures: Some(vec![sig1.clone(), sig1.clone()]),
            ..req
        };

        assert!(req_with_sigs.validate_dual_signature(&config).is_err());
    }

    #[tokio::test]
    async fn test_dual_signature_cryptographic_verification_success() {
        let sk1 = SigningKey::from_slice(&[1u8; 32]).unwrap();
        let sk2 = SigningKey::from_slice(&[2u8; 32]).unwrap();
        let pk1_hex = hex::encode(sk1.verifying_key().to_sec1_bytes());
        let pk2_hex = hex::encode(sk2.verifying_key().to_sec1_bytes());

        let mut config = crate::config::Config::default_test();
        config.admin_public_keys = vec![pk1_hex, pk2_hex];

        let req = ReleaseApprovalRequest {
            artifact_id: "art_123".to_string(),
            requested_by: "alice".to_string(),
            second_approver: Some("bob".to_string()),
            signatures: None,
            notes: None,
        };
        let msg = req.approval_message();

        let sig1 = hex::encode(Signer::<Signature>::sign(&sk1, msg.as_bytes()).to_der());
        let sig2 = hex::encode(Signer::<Signature>::sign(&sk2, msg.as_bytes()).to_der());

        let req_with_sigs = ReleaseApprovalRequest {
            signatures: Some(vec![sig1, sig2]),
            ..req
        };

        assert!(req_with_sigs.validate_dual_signature(&config).is_ok());
    }

    #[tokio::test]
    async fn test_dual_signature_cryptographic_verification_failure_wrong_key() {
        let sk1 = SigningKey::from_slice(&[1u8; 32]).unwrap();
        let sk_untrusted = SigningKey::from_slice(&[3u8; 32]).unwrap();
        let pk1_hex = hex::encode(sk1.verifying_key().to_sec1_bytes());

        let mut config = crate::config::Config::default_test();
        config.admin_public_keys = vec![pk1_hex];

        let req = ReleaseApprovalRequest {
            artifact_id: "art_123".to_string(),
            requested_by: "alice".to_string(),
            second_approver: Some("bob".to_string()),
            signatures: None,
            notes: None,
        };
        let msg = req.approval_message();

        let sig1 = hex::encode(Signer::<Signature>::sign(&sk1, msg.as_bytes()).to_der());
        let sig_untrusted =
            hex::encode(Signer::<Signature>::sign(&sk_untrusted, msg.as_bytes()).to_der());

        let req_with_sigs = ReleaseApprovalRequest {
            signatures: Some(vec![sig1, sig_untrusted]),
            ..req
        };

        let result = req_with_sigs.validate_dual_signature(&config);
        assert!(result.is_err());
    }

    fn admin_state(config: crate::config::Config) -> crate::api::rest::AppState {
        crate::api::rest::AppState {
            storage: crate::storage::Storage::for_tests(),
            nexus_state: std::sync::Arc::new(crate::state::NexusState::new()),
            executor: std::sync::Arc::new(crate::executor::NexusExecutor::new(
                crate::storage::Storage::for_tests(),
                crate::executor::rgb::RGBRolloutMode::Disabled,
                std::collections::HashSet::new(),
            )),
            oracle: None,
            tableland: std::sync::Arc::new(crate::storage::tableland::TablelandAdapter::new(
                crate::storage::Storage::for_tests(),
                "test".to_string(),
            )),
            kwil: None,
            nostr: None,
            gateway_url: None,
            http_client: reqwest::Client::new(),
            config: std::sync::Arc::new(config),
        }
    }

    fn login_config() -> crate::config::Config {
        let sk1 = SigningKey::from_slice(&[1u8; 32]).unwrap();
        let sk2 = SigningKey::from_slice(&[2u8; 32]).unwrap();
        let mut config = crate::config::Config::default_test();
        config.admin_public_keys = vec![
            hex::encode(sk1.verifying_key().to_sec1_bytes()),
            hex::encode(sk2.verifying_key().to_sec1_bytes()),
        ];
        config
    }

    fn signed_login(challenge: Option<String>, keys: &[SigningKey]) -> AdminLoginRequest {
        let request = AdminLoginRequest {
            session_name: "test_session".to_string(),
            challenge,
            signatures: None,
            second_approver: None,
        };
        let msg = request.approval_message();
        let signatures = keys
            .iter()
            .map(|key| hex::encode(Signer::<Signature>::sign(key, msg.as_bytes()).to_der()))
            .collect();
        AdminLoginRequest {
            signatures: Some(signatures),
            ..request
        }
    }

    #[tokio::test]
    async fn test_admin_login_requires_challenge_and_two_distinct_keys() {
        let sk1 = SigningKey::from_slice(&[1u8; 32]).unwrap();
        let sk2 = SigningKey::from_slice(&[2u8; 32]).unwrap();

        // No challenge: rejected before any signature is considered.
        let response = login_handler(
            State(admin_state(login_config())),
            Json(signed_login(None, &[sk1.clone(), sk2.clone()])),
        )
        .await
        .unwrap_err();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

        // One admin key cannot satisfy the two-approver rule.
        let challenge = issue_challenge();
        let response = login_handler(
            State(admin_state(login_config())),
            Json(signed_login(Some(challenge), &[sk1.clone(), sk1.clone()])),
        )
        .await
        .unwrap_err();
        assert!(matches!(
            response.status(),
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
        ));

        // A challenge is single use: replaying the signed pair fails.
        let challenge = issue_challenge();
        let request = signed_login(Some(challenge.clone()), &[sk1.clone(), sk2.clone()]);
        let response = login_handler(State(admin_state(login_config())), Json(request)).await;
        assert!(response.is_ok());
        let response = login_handler(
            State(admin_state(login_config())),
            Json(signed_login(Some(challenge), &[sk1.clone(), sk2.clone()])),
        )
        .await
        .unwrap_err();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

        // Fresh challenge with two distinct keys succeeds.
        let response = login_handler(
            State(admin_state(login_config())),
            Json(signed_login(
                Some(issue_challenge()),
                &[sk1.clone(), sk2.clone()],
            )),
        )
        .await
        .unwrap();
        assert_eq!(response["status"], "success");
        assert!(response["credential"]
            .as_str()
            .unwrap()
            .starts_with("nx_key_"));
    }
}
