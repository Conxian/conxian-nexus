//! Machine credential checks for mutating REST routes (Nexus #588).
//!
//! Verification endpoints stay public, but anything that mints credentials or
//! forwards to the executor requires an authenticated caller.

use crate::api::billing::SubscriptionTier;
use crate::api::rest::AppState;
use axum::extract::{FromRequestParts, Request, State};
use axum::http::request::Parts;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde_json::json;

fn presented_token(headers: &HeaderMap) -> Option<String> {
    if let Some(value) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    {
        if let Some(token) = value.strip_prefix("Bearer ") {
            let token = token.trim();
            if !token.is_empty() {
                return Some(token.to_string());
            }
        }
    }
    headers
        .get("x-api-key")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn unauthorized() -> Response {
    let mut response = (
        StatusCode::UNAUTHORIZED,
        axum::Json(json!({
            "error": "invalid_token",
            "error_description": "A valid API credential is required"
        })),
    )
        .into_response();
    response.headers_mut().insert(
        header::WWW_AUTHENTICATE,
        HeaderValue::from_static("Bearer realm=\"Conxian Nexus\""),
    );
    response
}

fn forbidden_tier(required: SubscriptionTier) -> Response {
    (
        StatusCode::FORBIDDEN,
        axum::Json(json!({
            "error": "insufficient_tier",
            "error_description": "The caller's subscription does not include this feature",
            "required_tier": tier_name(required)
        })),
    )
        .into_response()
}

fn tier_name(tier: SubscriptionTier) -> &'static str {
    match tier {
        SubscriptionTier::Free => "free",
        SubscriptionTier::Pro => "pro",
        SubscriptionTier::Enterprise => "enterprise",
    }
}

fn parse_tier(raw: &str) -> SubscriptionTier {
    match raw.trim().to_ascii_lowercase().as_str() {
        "pro" => SubscriptionTier::Pro,
        "enterprise" => SubscriptionTier::Enterprise,
        _ => SubscriptionTier::Free,
    }
}

fn tier_rank(tier: SubscriptionTier) -> u8 {
    match tier {
        SubscriptionTier::Free => 0,
        SubscriptionTier::Pro => 1,
        SubscriptionTier::Enterprise => 2,
    }
}

/// Whether `actual` grants every feature of `required`.
pub(crate) fn tier_allows(actual: SubscriptionTier, required: SubscriptionTier) -> bool {
    tier_rank(actual) >= tier_rank(required)
}

enum MachineIdentity {
    /// Login-pool or static admin token: operator access, not tier-limited.
    Operator,
    Tenant {
        tier: SubscriptionTier,
    },
}

#[allow(clippy::result_large_err)] // the rejection is an axum Response by design
async fn authenticate_machine(
    state: &AppState,
    headers: &HeaderMap,
    scope: &str,
) -> Result<MachineIdentity, Response> {
    let Some(token) = presented_token(headers) else {
        return Err(unauthorized());
    };

    if crate::api::admin::credential_allows(state, &token, scope) {
        return Ok(MachineIdentity::Operator);
    }

    let mut conn = match state
        .storage
        .redis_client
        .get_multiplexed_async_connection()
        .await
    {
        Ok(conn) => conn,
        Err(error) => {
            tracing::error!(error = %error, "credential backend unavailable during authorization");
            return Err((
                StatusCode::SERVICE_UNAVAILABLE,
                axum::Json(json!({ "error": "auth_backend_unavailable" })),
            )
                .into_response());
        }
    };

    let raw_tier: Option<String> = redis::cmd("HGET")
        .arg(format!("apikey:{token}"))
        .arg("tier")
        .query_async(&mut conn)
        .await
        .unwrap_or(None);

    if let Some(raw_tier) = raw_tier {
        return Ok(MachineIdentity::Tenant {
            tier: parse_tier(&raw_tier),
        });
    }

    let exists: bool = redis::cmd("EXISTS")
        .arg(format!("apikey:{token}"))
        .query_async(&mut conn)
        .await
        .unwrap_or(false);

    if exists {
        // Key predates the tier field: treat it as the lowest paid entitlement.
        Ok(MachineIdentity::Tenant {
            tier: SubscriptionTier::Free,
        })
    } else {
        Err(unauthorized())
    }
}

/// Authorizes a mutating request against the in-memory admin credential pool,
/// the configured static admin token, or a Redis-backed `apikey:` machine
/// credential. An unreachable credential backend is a 503, never an allow.
#[allow(clippy::result_large_err)] // the rejection is an axum Response by design
pub async fn authorize_machine(
    state: &AppState,
    headers: &HeaderMap,
    scope: &str,
) -> Result<(), Response> {
    authenticate_machine(state, headers, scope)
        .await
        .map(|_| ())
}

/// Like [`authorize_machine`], but a tenant credential must also hold `required`.
/// Operator credentials (login pool / static admin token) are not tier-limited.
#[allow(clippy::result_large_err)]
pub async fn authorize_machine_tier(
    state: &AppState,
    headers: &HeaderMap,
    scope: &str,
    required: SubscriptionTier,
) -> Result<(), Response> {
    match authenticate_machine(state, headers, scope).await? {
        MachineIdentity::Operator => Ok(()),
        MachineIdentity::Tenant { tier } if tier_allows(tier, required) => Ok(()),
        MachineIdentity::Tenant { .. } => Err(forbidden_tier(required)),
    }
}

/// Feature tier enforced by a protected route group.
#[derive(Clone, Copy, Debug)]
pub struct TierGuard {
    pub required: SubscriptionTier,
}

/// Route middleware: reject unauthenticated or under-entitled callers before
/// the handler parses the body.
pub async fn require_tier(
    State((state, guard)): State<(AppState, TierGuard)>,
    request: Request,
    next: Next,
) -> Response {
    match authorize_machine_tier(&state, request.headers(), "api.write", guard.required).await {
        Ok(()) => next.run(request).await,
        Err(response) => response,
    }
}

/// Extractor that enforces `api.write` before the request body is parsed, so
/// an unauthenticated caller is rejected with 401 regardless of body validity.
#[derive(Debug)]
pub struct ApiWriteCredential;

impl FromRequestParts<AppState> for ApiWriteCredential {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        authorize_machine(state, &parts.headers, "api.write").await?;
        Ok(ApiWriteCredential)
    }
}

/// Extractor that enforces `admin.write` before the request body is parsed.
#[derive(Debug)]
pub struct AdminWriteCredential;

impl FromRequestParts<AppState> for AdminWriteCredential {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        authorize_machine(state, &parts.headers, "admin.write").await?;
        Ok(AdminWriteCredential)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_tier_accepts_known_values_and_defaults_to_free() {
        assert_eq!(parse_tier("free"), SubscriptionTier::Free);
        assert_eq!(parse_tier("Pro"), SubscriptionTier::Pro);
        assert_eq!(parse_tier(" ENTERPRISE "), SubscriptionTier::Enterprise);
        assert_eq!(parse_tier("unknown"), SubscriptionTier::Free);
    }

    #[test]
    fn tier_allows_is_ordinal() {
        assert!(tier_allows(SubscriptionTier::Free, SubscriptionTier::Free));
        assert!(!tier_allows(SubscriptionTier::Free, SubscriptionTier::Pro));
        assert!(tier_allows(SubscriptionTier::Pro, SubscriptionTier::Free));
        assert!(tier_allows(SubscriptionTier::Pro, SubscriptionTier::Pro));
        assert!(!tier_allows(
            SubscriptionTier::Pro,
            SubscriptionTier::Enterprise
        ));
        assert!(tier_allows(
            SubscriptionTier::Enterprise,
            SubscriptionTier::Enterprise
        ));
    }

    #[test]
    fn forbidden_tier_reports_the_requirement() {
        let response = forbidden_tier(SubscriptionTier::Enterprise);
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }
}
