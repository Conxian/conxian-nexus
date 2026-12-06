//! [CON-44] Identity Resolution Service.
//! Resolves BNS names and WorldID proofs for Conxian Gateway.

use crate::api::rest::AppState;
use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use reqwest::StatusCode as ReqwestStatusCode;
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize)]
pub struct IdentityResolveRequest {
    pub name: String,
    pub protocol: String, // "BNS", "ENS", "WorldID"
    pub nullifier_hash: Option<String>,
    pub merkle_root: Option<String>,
    pub proof: Option<String>,
    pub verification_level: Option<String>,
    pub action: Option<String>,
    pub signal: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct IdentityResolveResponse {
    pub address: String,
    pub protocol: String,
    pub proof_of_personhood: bool,
}

#[derive(Deserialize)]
struct BnsNameResponse {
    address: String,
}

fn is_worldid_hex(value: &str) -> bool {
    let hex = value.strip_prefix("0x").unwrap_or(value);
    hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit())
}

/// A BNS or ENS label is alphanumeric plus `-`, `_` and `.`. Anything else —
/// path separators, `?`, `#`, `@`, control characters — would let a caller
/// retarget the outbound lookup, so the name is rejected before any URL is
/// built.
fn is_resolvable_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// Joins `base` with `prefix` segments and the caller-supplied `name`, encoding
/// the name as a single path segment so it cannot escape the intended path.
fn lookup_url(base: &str, prefix: &[&str], name: &str) -> Option<url::Url> {
    let mut url = url::Url::parse(base).ok()?;
    {
        let mut segments = url.path_segments_mut().ok()?;
        segments.pop_if_empty();
        for segment in prefix {
            segments.push(segment);
        }
        segments.push(name);
    }
    Some(url)
}

fn identity_error(status: StatusCode, protocol: String) -> axum::response::Response {
    (
        status,
        Json(IdentityResolveResponse {
            address: String::new(),
            protocol,
            proof_of_personhood: false,
        }),
    )
        .into_response()
}

pub async fn resolve_identity_handler(
    State(state): State<AppState>,
    Query(payload): Query<IdentityResolveRequest>,
) -> impl IntoResponse {
    tracing::info!(
        "Resolving identity for {} via {}",
        payload.name,
        payload.protocol
    );

    match payload.protocol.as_str() {
        "BNS" => {
            if !is_resolvable_name(&payload.name) {
                return identity_error(StatusCode::BAD_REQUEST, payload.protocol);
            }
            let Some(url) = lookup_url(
                &state.config.stacks_node_rpc_url,
                &["v1", "names"],
                &payload.name,
            ) else {
                tracing::warn!("BNS lookup base URL is not a valid absolute URL");
                return identity_error(StatusCode::BAD_GATEWAY, payload.protocol);
            };

            let resp = match state.http_client.get(url).send().await {
                Ok(resp) => resp,
                Err(err) => {
                    tracing::warn!(error = %err, "BNS name lookup failed");
                    return (
                        StatusCode::BAD_GATEWAY,
                        Json(IdentityResolveResponse {
                            address: "".to_string(),
                            protocol: payload.protocol,
                            proof_of_personhood: false,
                        }),
                    )
                        .into_response();
                }
            };

            if resp.status() == ReqwestStatusCode::NOT_FOUND {
                return (
                    StatusCode::NOT_FOUND,
                    Json(IdentityResolveResponse {
                        address: "".to_string(),
                        protocol: payload.protocol,
                        proof_of_personhood: false,
                    }),
                )
                    .into_response();
            }

            if !resp.status().is_success() {
                return (
                    StatusCode::BAD_GATEWAY,
                    Json(IdentityResolveResponse {
                        address: "".to_string(),
                        protocol: payload.protocol,
                        proof_of_personhood: false,
                    }),
                )
                    .into_response();
            }

            let parsed: BnsNameResponse = match resp.json().await {
                Ok(parsed) => parsed,
                Err(err) => {
                    tracing::warn!(error = %err, "BNS response JSON parse failed");
                    return (
                        StatusCode::BAD_GATEWAY,
                        Json(IdentityResolveResponse {
                            address: "".to_string(),
                            protocol: payload.protocol,
                            proof_of_personhood: false,
                        }),
                    )
                        .into_response();
                }
            };

            (
                StatusCode::OK,
                Json(IdentityResolveResponse {
                    address: parsed.address,
                    protocol: payload.protocol,
                    proof_of_personhood: false,
                }),
            )
                .into_response()
        }
        "ENS" => {
            if !is_resolvable_name(&payload.name) {
                return identity_error(StatusCode::BAD_REQUEST, payload.protocol);
            }
            let Some(url) = lookup_url(
                "https://api.ensideas.com",
                &["v1", "resolve"],
                &payload.name,
            ) else {
                return identity_error(StatusCode::BAD_GATEWAY, payload.protocol);
            };
            let resp = match state.http_client.get(url).send().await {
                Ok(r) => r,
                Err(err) => {
                    tracing::warn!(error = %err, "ENS resolution failed");
                    return (
                        StatusCode::BAD_GATEWAY,
                        Json(IdentityResolveResponse {
                            address: "".to_string(),
                            protocol: payload.protocol,
                            proof_of_personhood: false,
                        }),
                    )
                        .into_response();
                }
            };

            if !resp.status().is_success() {
                return (
                    StatusCode::NOT_FOUND,
                    Json(IdentityResolveResponse {
                        address: "".to_string(),
                        protocol: payload.protocol,
                        proof_of_personhood: false,
                    }),
                )
                    .into_response();
            }

            #[derive(Deserialize)]
            struct EnsResponse {
                address: Option<String>,
            }

            let parsed: EnsResponse = match resp.json().await {
                Ok(p) => p,
                Err(_) => {
                    return (
                        StatusCode::BAD_GATEWAY,
                        Json(IdentityResolveResponse {
                            address: "".to_string(),
                            protocol: payload.protocol,
                            proof_of_personhood: false,
                        }),
                    )
                        .into_response();
                }
            };

            if let Some(addr) = parsed.address {
                (
                    StatusCode::OK,
                    Json(IdentityResolveResponse {
                        address: addr,
                        protocol: payload.protocol,
                        proof_of_personhood: false,
                    }),
                )
                    .into_response()
            } else {
                (
                    StatusCode::NOT_FOUND,
                    Json(IdentityResolveResponse {
                        address: "".to_string(),
                        protocol: payload.protocol,
                        proof_of_personhood: false,
                    }),
                )
                    .into_response()
            }
        }
        "WorldID" => {
            let app_id = &state.config.worldid_app_id;
            if app_id.is_empty() {
                tracing::warn!("WORLDID_APP_ID missing. Dropping WorldID request for security.");
                return (
                    StatusCode::BAD_GATEWAY,
                    Json(IdentityResolveResponse {
                        address: "".to_string(),
                        protocol: payload.protocol,
                        proof_of_personhood: false,
                    }),
                )
                    .into_response();
            }

            let (Some(nullifier_hash), Some(merkle_root), Some(proof)) = (
                payload.nullifier_hash.as_deref(),
                payload.merkle_root.as_deref(),
                payload.proof.as_deref(),
            ) else {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(IdentityResolveResponse {
                        address: "".to_string(),
                        protocol: payload.protocol,
                        proof_of_personhood: false,
                    }),
                )
                    .into_response();
            };

            if !is_worldid_hex(nullifier_hash) || !is_worldid_hex(merkle_root) || proof.is_empty() {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(IdentityResolveResponse {
                        address: "".to_string(),
                        protocol: payload.protocol,
                        proof_of_personhood: false,
                    }),
                )
                    .into_response();
            }

            let action = payload.action.as_deref().unwrap_or(payload.name.as_str());
            if action.is_empty() {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(IdentityResolveResponse {
                        address: "".to_string(),
                        protocol: payload.protocol,
                        proof_of_personhood: false,
                    }),
                )
                    .into_response();
            }

            let verification_level = payload.verification_level.as_deref().unwrap_or("orb");
            if verification_level != "orb" && verification_level != "device" {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(IdentityResolveResponse {
                        address: "".to_string(),
                        protocol: payload.protocol,
                        proof_of_personhood: false,
                    }),
                )
                    .into_response();
            }

            let mut body = serde_json::json!({
                "nullifier_hash": nullifier_hash,
                "merkle_root": merkle_root,
                "proof": proof,
                "verification_level": verification_level,
                "action": action,
            });
            if let Some(signal) = payload.signal.as_deref().filter(|s| !s.is_empty()) {
                body["signal"] = serde_json::Value::String(signal.to_string());
            }

            let url = format!(
                "{}/api/v2/verify/{}",
                state.config.worldid_api_url.trim_end_matches('/'),
                app_id
            );
            let resp = match state.http_client.post(&url).json(&body).send().await {
                Ok(resp) => resp,
                Err(err) => {
                    tracing::warn!(error = %err, "WorldID verification request failed");
                    return (
                        StatusCode::BAD_GATEWAY,
                        Json(IdentityResolveResponse {
                            address: "".to_string(),
                            protocol: payload.protocol,
                            proof_of_personhood: false,
                        }),
                    )
                        .into_response();
                }
            };

            if !resp.status().is_success() {
                tracing::warn!(status = %resp.status(), "WorldID proof rejected");
                return (
                    StatusCode::UNAUTHORIZED,
                    Json(IdentityResolveResponse {
                        address: "".to_string(),
                        protocol: payload.protocol,
                        proof_of_personhood: false,
                    }),
                )
                    .into_response();
            }

            #[derive(Deserialize)]
            struct WorldIdVerifyResponse {
                success: bool,
            }

            let parsed: WorldIdVerifyResponse = match resp.json().await {
                Ok(parsed) => parsed,
                Err(err) => {
                    tracing::warn!(error = %err, "WorldID response JSON parse failed");
                    return (
                        StatusCode::BAD_GATEWAY,
                        Json(IdentityResolveResponse {
                            address: "".to_string(),
                            protocol: payload.protocol,
                            proof_of_personhood: false,
                        }),
                    )
                        .into_response();
                }
            };

            if !parsed.success {
                return (
                    StatusCode::UNAUTHORIZED,
                    Json(IdentityResolveResponse {
                        address: "".to_string(),
                        protocol: payload.protocol,
                        proof_of_personhood: false,
                    }),
                )
                    .into_response();
            }

            (
                StatusCode::OK,
                Json(IdentityResolveResponse {
                    address: nullifier_hash.to_string(),
                    protocol: payload.protocol,
                    proof_of_personhood: true,
                }),
            )
                .into_response()
        }
        _ => (
            StatusCode::BAD_REQUEST,
            Json(IdentityResolveResponse {
                address: "".to_string(),
                protocol: payload.protocol,
                proof_of_personhood: false,
            }),
        )
            .into_response(),
    }
}
use axum::routing::get;
use axum::Router;
pub fn identity_routes() -> Router<AppState> {
    Router::new().route("/resolve", get(resolve_identity_handler))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::rest::AppState;
    use crate::config::Config;
    use crate::executor::NexusExecutor;
    use crate::state::NexusState;
    use crate::storage::tableland::TablelandAdapter;
    use crate::storage::Storage;
    use axum::extract::{Query, State};
    use std::collections::HashSet;
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn mock_app_state(worldid_app_id: &str, worldid_api_url: &str) -> AppState {
        let mut config = Config::default_test();
        config.worldid_app_id = worldid_app_id.to_string();
        config.worldid_api_url = worldid_api_url.to_string();
        let config = Arc::new(config);
        let storage = Arc::new(Storage::from_config_lazy(&config).unwrap());
        let nexus_state = Arc::new(NexusState::new());
        let executor = Arc::new(NexusExecutor::new(
            storage.clone(),
            crate::executor::rgb::RGBRolloutMode::Disabled,
            HashSet::new(),
        ));
        let tableland = Arc::new(TablelandAdapter::new(storage.clone(), "test".to_string()));

        AppState {
            config,
            storage,
            nexus_state,
            executor,
            oracle: None,
            tableland,
            kwil: None,
            nostr: None,
            gateway_url: None,
            http_client: reqwest::Client::new(),
        }
    }

    fn worldid_request(
        name: &str,
        nullifier_hash: &str,
        merkle_root: &str,
        proof: &str,
    ) -> IdentityResolveRequest {
        IdentityResolveRequest {
            name: name.to_string(),
            protocol: "WorldID".to_string(),
            nullifier_hash: Some(nullifier_hash.to_string()),
            merkle_root: Some(merkle_root.to_string()),
            proof: Some(proof.to_string()),
            verification_level: Some("orb".to_string()),
            action: Some("conxian-identity".to_string()),
            signal: Some("tenant0".to_string()),
        }
    }

    #[tokio::test]
    async fn test_resolve_identity_unsupported_protocol() {
        let state = mock_app_state("", "https://developer.worldcoin.org");
        let req = IdentityResolveRequest {
            name: "alice.btc".to_string(),
            protocol: "UNKNOWN".to_string(),
            nullifier_hash: None,
            merkle_root: None,
            proof: None,
            verification_level: None,
            action: None,
            signal: None,
        };

        let res = resolve_identity_handler(State(state), Query(req))
            .await
            .into_response();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn test_resolve_identity_worldid_missing_app_id() {
        let state = mock_app_state("", "https://developer.worldcoin.org");
        let req = worldid_request("alice", &"0".repeat(64), &"1".repeat(64), "0xproof");

        let res = resolve_identity_handler(State(state), Query(req))
            .await
            .into_response();
        assert_eq!(res.status(), StatusCode::BAD_GATEWAY);
    }

    #[tokio::test]
    async fn test_resolve_identity_worldid_requires_proof_material() {
        let state = mock_app_state("app_12345", "https://developer.worldcoin.org");
        let req = IdentityResolveRequest {
            name: "alice".to_string(),
            protocol: "WorldID".to_string(),
            nullifier_hash: None,
            merkle_root: None,
            proof: None,
            verification_level: None,
            action: None,
            signal: None,
        };

        let res = resolve_identity_handler(State(state), Query(req))
            .await
            .into_response();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn test_resolve_identity_rejects_unresolvable_names() {
        for name in [
            "../admin",
            "a/b",
            "a?x=1",
            "a#frag",
            "a@evil.test",
            "a\nb",
            "",
        ] {
            for protocol in ["BNS", "ENS"] {
                let state = mock_app_state("", "https://developer.worldcoin.org");
                let req = IdentityResolveRequest {
                    name: name.to_string(),
                    protocol: protocol.to_string(),
                    nullifier_hash: None,
                    merkle_root: None,
                    proof: None,
                    verification_level: None,
                    action: None,
                    signal: None,
                };

                let res = resolve_identity_handler(State(state), Query(req))
                    .await
                    .into_response();
                assert_eq!(
                    res.status(),
                    StatusCode::BAD_REQUEST,
                    "{protocol} accepted {name:?}"
                );
            }
        }
    }

    #[test]
    fn lookup_url_keeps_the_name_in_one_segment() {
        let url = lookup_url("https://stacks.example/api/", &["v1", "names"], "alice.btc")
            .expect("valid base");
        assert_eq!(
            url.as_str(),
            "https://stacks.example/api/v1/names/alice.btc"
        );
    }

    async fn worldid_server(status: &str, body: &str) -> (String, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0; 8192];
            let size = stream.read(&mut request).await.unwrap();
            let text = std::str::from_utf8(&request[..size]).unwrap();
            assert!(text.starts_with("POST /api/v2/verify/app_12345 "));
            assert!(text.contains("\"action\":\"conxian-identity\""));
            assert!(text.contains("\"verification_level\":\"orb\""));
            stream.write_all(response.as_bytes()).await.unwrap();
        });
        (format!("http://{address}"), server)
    }

    #[tokio::test]
    async fn test_resolve_identity_worldid_accepts_verified_proof() {
        let (url, server) = worldid_server("200 OK", r#"{"success":true}"#).await;
        let state = mock_app_state("app_12345", &url);
        let nullifier = format!("0x{}", "a".repeat(64));
        let req = worldid_request(
            "alice",
            &nullifier,
            &format!("0x{}", "b".repeat(64)),
            "0xproof",
        );

        let res = resolve_identity_handler(State(state), Query(req))
            .await
            .into_response();
        server.await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .unwrap();
        let parsed: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(parsed["proof_of_personhood"], true);
        assert_eq!(parsed["address"], nullifier);
    }

    #[tokio::test]
    async fn test_resolve_identity_worldid_rejects_invalid_proof() {
        let (url, server) = worldid_server("400 Bad Request", r#"{"success":false}"#).await;
        let state = mock_app_state("app_12345", &url);
        let req = worldid_request(
            "alice",
            &format!("0x{}", "a".repeat(64)),
            &format!("0x{}", "b".repeat(64)),
            "0xproof",
        );

        let res = resolve_identity_handler(State(state), Query(req))
            .await
            .into_response();
        server.await.unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }
}
