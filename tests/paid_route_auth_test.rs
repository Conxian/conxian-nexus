//! Code-scanning alert #66: paid route groups must authenticate and enforce tier.

use std::collections::HashSet;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use conxian_nexus::api::rest::app_router;
use conxian_nexus::config::Config;
use conxian_nexus::executor::rgb::RGBRolloutMode;
use conxian_nexus::executor::NexusExecutor;
use conxian_nexus::state::NexusState;
use conxian_nexus::storage::tableland::TablelandAdapter;
use conxian_nexus::storage::Storage;
use tower::ServiceExt;

const OPERATOR_TOKEN: &str = "paid-route-test-token";

fn router(admin_token: Option<&str>) -> Router {
    let mut config = Config::default_test();
    config.admin_api_token = admin_token.map(str::to_string);
    let config = Arc::new(config);
    let storage = Arc::new(Storage::from_config_lazy(&config).unwrap());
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
        Arc::new(NexusState::new()),
        executor,
        None,
        tableland,
        None,
        None,
        config,
    )
}

const CASES: [(&str, &str); 3] = [
    (
        "/v1/zkml/verify",
        r#"{"model_id":"m","input_commitment":"c","proof":"p"}"#,
    ),
    (
        "/v1/dlc/bond",
        r#"{"bond_id":"b","principal_sbtc":1,"expiry_height":1,"coupon_rate":0.1}"#,
    ),
    (
        "/v1/bitvm2/verify-state-transition",
        r#"{"previous_state_root":"00","next_state_root":"00","envelope":{}}"#,
    ),
];

async fn post(app: Router, uri: &str, body: &str, token: Option<&str>) -> StatusCode {
    let mut request = Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", "application/json");
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    app.oneshot(request.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap()
        .status()
}

#[tokio::test]
async fn paid_routes_reject_unauthenticated_callers_before_body_parsing() {
    for (uri, body) in CASES {
        let status = post(router(None), uri, body, None).await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "{uri} must require a credential"
        );
    }
}

#[tokio::test]
async fn paid_routes_accept_operator_credentials() {
    for (uri, body) in CASES {
        let status = post(
            router(Some(OPERATOR_TOKEN)),
            uri,
            body,
            Some(OPERATOR_TOKEN),
        )
        .await;
        assert_ne!(
            status,
            StatusCode::UNAUTHORIZED,
            "{uri} must accept the configured operator credential"
        );
        assert_ne!(
            status,
            StatusCode::FORBIDDEN,
            "{uri} must not tier-limit operator credentials"
        );
    }
}

#[tokio::test]
async fn deprecated_bitvm_stub_stays_unauthenticated() {
    let status = post(
        router(None),
        "/v1/bitvm2/verify-state-root",
        r#"{"prev_state_root":"00"}"#,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
}
