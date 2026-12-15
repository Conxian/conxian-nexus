use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use conxian_nexus::api::rest::app_router;
use conxian_nexus::config::Config;
use conxian_nexus::executor::rgb::RGBRolloutMode;
use conxian_nexus::executor::NexusExecutor;
use conxian_nexus::state::NexusState;
use conxian_nexus::storage::tableland::TablelandAdapter;
use conxian_nexus::storage::Storage;
use conxian_nexus::verification::trust::{AnchorChain, TrustAnchor, TrustAnchorRegistry};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sha3::{Digest, Keccak256};
use std::collections::HashSet;
use std::sync::Arc;
use tower::ServiceExt;

async fn setup_test_app(anchors: TrustAnchorRegistry) -> (axum::Router, Arc<Storage>) {
    let config = Config::default_test();
    let storage = Arc::new(Storage::from_config_lazy(&config).unwrap());
    let nexus_state = Arc::new(NexusState::new());
    let executor = Arc::new(
        NexusExecutor::new(storage.clone(), RGBRolloutMode::Disabled, HashSet::new())
            .with_trust_anchors(Arc::new(anchors)),
    );
    let tableland = Arc::new(TablelandAdapter::new(
        storage.clone(),
        config.tableland_base_url.clone(),
    ));

    (
        app_router(
            storage.clone(),
            nexus_state,
            executor,
            None,
            tableland,
            None,
            None,
            Arc::new(config),
        ),
        storage,
    )
}

#[tokio::test]
async fn test_evm_receipt_verification_success() {
    // Construct cryptographically valid MPT node 0
    let node0_raw = b"mpt_leaf_receipt_node_payload_data_bytes_123456";
    let node0_hash = Keccak256::digest(node0_raw);
    let node0_hex = hex::encode(node0_raw);
    let receipt_root = format!("0x{}", hex::encode(node0_hash));
    let block_hash = "0x0000000000000000000000000000000000000000000000000000000000000001";

    let anchor = TrustAnchor::new(AnchorChain::Evm, 1, block_hash, &receipt_root);
    let anchors = TrustAnchorRegistry::new().with_anchor(anchor).unwrap();
    let (app, _) = setup_test_app(anchors).await;

    let payload = json!({
        "block_hash": block_hash,
        "transaction_index": 0,
        "proof_nodes": [node0_hex],
        "receipt_root": receipt_root
    });

    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/evm/verify-receipt")
                .header("Content-Type", "application/json")
                .body(Body::from(payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let res: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(res["valid"], true);
    assert!(res["status"].as_str().unwrap().contains("anchored"));
}

#[tokio::test]
async fn test_evm_receipt_verification_root_mismatch() {
    let block_hash = "0x0000000000000000000000000000000000000000000000000000000000000001";
    let receipt_root = "0x0000000000000000000000000000000000000000000000000000000000000002";
    let anchor = TrustAnchor::new(AnchorChain::Evm, 1, block_hash, receipt_root);
    let anchors = TrustAnchorRegistry::new().with_anchor(anchor).unwrap();
    let (app, _) = setup_test_app(anchors).await;

    let payload = json!({
        "block_hash": block_hash,
        "transaction_index": 0,
        "proof_nodes": ["6e6f646531"],
        "receipt_root": receipt_root
    });

    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/evm/verify-receipt")
                .header("Content-Type", "application/json")
                .body(Body::from(payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let res: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(res["valid"], false);
    assert!(res["status"].as_str().unwrap().contains("mismatch"));
}

#[tokio::test]
async fn test_evm_receipt_verification_invalid_format() {
    let (app, _) = setup_test_app(TrustAnchorRegistry::new()).await;

    let payload = json!({
        "block_hash": "short",
        "transaction_index": 0,
        "proof_nodes": [],
        "receipt_root": "0x0000000000000000000000000000000000000000000000000000000000000002"
    });

    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/evm/verify-receipt")
                .header("Content-Type", "application/json")
                .body(Body::from(payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let res: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(res["valid"], false);
    assert!(res["status"]
        .as_str()
        .unwrap()
        .contains("Invalid block hash"));
}
