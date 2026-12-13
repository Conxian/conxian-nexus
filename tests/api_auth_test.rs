//! Mutating REST routes must reject unauthenticated callers (Nexus #588).

use axum::{
    body::Body,
    http::{header, Request, StatusCode},
};
use conxian_nexus::api::rest::app_router;
use conxian_nexus::config::Config;
use conxian_nexus::executor::rgb::RGBRolloutMode;
use conxian_nexus::executor::NexusExecutor;
use conxian_nexus::state::NexusState;
use conxian_nexus::storage::tableland::TablelandAdapter;
use conxian_nexus::storage::Storage;
use serde_json::json;
use std::collections::HashSet;
use std::sync::Arc;
use tower::ServiceExt;

fn build_app(config: Config) -> axum::Router {
    let storage = Arc::new(Storage::from_config_lazy(&config).expect("lazy storage"));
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
    app_router(
        storage,
        nexus_state,
        executor,
        None,
        tableland,
        None,
        None,
        Arc::new(config),
    )
}

fn submit_request() -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri("/v1/submit")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{}"))
        .unwrap()
}

fn generate_key_request() -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri("/v1/billing/generate-key")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({
                "organization_id": "org1",
                "developer_email": "dev@example.com",
                "project_name": "project1"
            })
            .to_string(),
        ))
        .unwrap()
}

#[tokio::test]
async fn submit_requires_a_credential() {
    let app = build_app(Config::default_test());
    let response = app.oneshot(submit_request()).await.unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn submit_rejects_a_wrong_credential() {
    let app = build_app(Config::default_test());
    let request = Request::builder()
        .method("POST")
        .uri("/v1/submit")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, "Bearer not-the-token")
        .body(Body::from("{}"))
        .unwrap();
    let response = app.oneshot(request).await.unwrap();
    // A wrong token is 401 when the credential store is reachable. With no
    // Redis in the test environment the store is unreachable, and the request
    // must fail closed with 503 rather than being accepted.
    assert!(
        matches!(
            response.status(),
            StatusCode::UNAUTHORIZED | StatusCode::SERVICE_UNAVAILABLE
        ),
        "unexpected status: {}",
        response.status()
    );
}

#[tokio::test]
async fn generate_key_requires_admin_credential() {
    let app = build_app(Config::default_test());
    let response = app.oneshot(generate_key_request()).await.unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn cross_origin_is_rejected_without_configured_origins() {
    let app = build_app(Config::default_test());
    let request = Request::builder()
        .method("OPTIONS")
        .uri("/health")
        .header(header::ORIGIN, "https://evil.example")
        .header(header::ACCESS_CONTROL_REQUEST_METHOD, "GET")
        .body(Body::empty())
        .unwrap();
    let response = app.oneshot(request).await.unwrap();
    assert!(
        response
            .headers()
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .is_none(),
        "unconfigured cross-origin must not be allowed"
    );
}

#[tokio::test]
async fn configured_origin_is_allowed() {
    let mut config = Config::default_test();
    config.cors_allowed_origins = vec!["https://app.conxian.org".to_string()];
    let app = build_app(config);
    let request = Request::builder()
        .method("OPTIONS")
        .uri("/health")
        .header(header::ORIGIN, "https://app.conxian.org")
        .header(header::ACCESS_CONTROL_REQUEST_METHOD, "GET")
        .body(Body::empty())
        .unwrap();
    let response = app.oneshot(request).await.unwrap();
    assert_eq!(
        response
            .headers()
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .and_then(|value| value.to_str().ok()),
        Some("https://app.conxian.org")
    );
}
