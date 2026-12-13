//! Machine credential checks for mutating REST routes (Nexus #588).
//!
//! Verification endpoints stay public, but anything that mints credentials or
//! forwards to the executor requires an authenticated caller.

use crate::api::rest::AppState;
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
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

/// Authorizes a mutating request against the in-memory admin credential pool,
/// the configured static admin token, or a Redis-backed `apikey:` machine
/// credential. An unreachable credential backend is a 503, never an allow.
#[allow(clippy::result_large_err)] // the rejection is an axum Response by design
pub async fn authorize_machine(
    state: &AppState,
    headers: &HeaderMap,
    scope: &str,
) -> Result<(), Response> {
    let Some(token) = presented_token(headers) else {
        return Err(unauthorized());
    };

    if crate::api::admin::credential_allows(state, &token, scope) {
        return Ok(());
    }

    match state
        .storage
        .redis_client
        .get_multiplexed_async_connection()
        .await
    {
        Ok(mut conn) => {
            let exists: bool = redis::cmd("EXISTS")
                .arg(format!("apikey:{token}"))
                .query_async(&mut conn)
                .await
                .unwrap_or(false);
            if exists {
                Ok(())
            } else {
                Err(unauthorized())
            }
        }
        Err(error) => {
            tracing::error!(error = %error, "credential backend unavailable during authorization");
            Err((
                StatusCode::SERVICE_UNAVAILABLE,
                axum::Json(json!({ "error": "auth_backend_unavailable" })),
            )
                .into_response())
        }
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
