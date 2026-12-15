use crate::executor::bitvm_groth16::{
    BitcoinNetwork, Groth16Curve, PublicInputLayout, TrustedVerificationKeyConfig,
    TrustedVerificationKeyRegistry, VerificationKeyId, GROTH16_SCHEMA_VERSION,
    NEXUS_STATE_TRANSITION_CIRCUIT_ID, NEXUS_STATE_TRANSITION_PUBLIC_INPUTS,
};
use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine as _};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::{env, fmt};

pub const DEFAULT_DATABASE_URL: &str = "postgres://postgres:password@localhost:5432/nexus";
pub const DEFAULT_REDIS_URL: &str = "redis://127.0.0.1:6379";
pub const DEFAULT_STACKS_NODE_RPC_URL: &str = "https://api.mainnet.hiro.so/";

pub const ENV_ALLOW_DEFAULT_DB: &str = "ALLOW_DEFAULT_DB";
pub const ENV_ALLOW_DEFAULT_REDIS: &str = "ALLOW_DEFAULT_REDIS";
pub const ENV_EXPERIMENTAL_APIS: &str = "NEXUS_EXPERIMENTAL_APIS";
pub const ENV_ORACLE_ENABLED: &str = "ORACLE_ENABLED";
pub const ENV_ORACLE_STUB_OK: &str = "ORACLE_STUB_OK";
pub const ENV_ORACLE_ENDPOINT_URL: &str = "ORACLE_ENDPOINT_URL";
pub const ENV_ORACLE_CONTRACT_PRINCIPAL: &str = "ORACLE_CONTRACT_PRINCIPAL";
pub const ENV_ORACLE_ALLOW_MOCK_KEY: &str = "ORACLE_ALLOW_MOCK_KEY";
pub const ENV_ORACLE_GENERATE_MOCK_KEY: &str = "ORACLE_GENERATE_MOCK_KEY";
pub const ENV_ORACLE_MOCK_KEY: &str = "ORACLE_MOCK_KEY";
pub const ENV_ERP_ATTESTATION_TRUSTED_KEYS: &str = "ERP_ATTESTATION_TRUSTED_KEYS_JSON";
pub const ENV_ADMIN_API_TOKEN: &str = "NEXUS_ADMIN_API_TOKEN";
pub const ENV_BITVM_GROTH16_TRUSTED_REGISTRY: &str = "NEXUS_BITVM_GROTH16_TRUSTED_REGISTRY_JSON";
/// Comma-separated browser origins allowed to call the REST API. Empty means
/// no cross-origin access (same-origin only); non-browser clients are unaffected.
pub const ENV_CORS_ALLOWED_ORIGINS: &str = "NEXUS_CORS_ALLOWED_ORIGINS";
/// Whether submissions must present a valid enclave attestation certificate.
/// Unset defaults to hard enforcement outside debug builds.
pub const ENV_REQUIRE_ATTESTATION: &str = "NEXUS_REQUIRE_ATTESTATION";

pub const NEXUS_PUBLIC_INPUT_LAYOUT_V1: &str = "nexus-state-transition-v1";

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BitvmGroth16TrustedRegistryConfig {
    pub expected_bitcoin_network: String,
    pub records: Vec<BitvmGroth16TrustedRecordConfig>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BitvmGroth16TrustedRecordConfig {
    pub schema_version: u16,
    pub curve: String,
    pub circuit_id: String,
    pub verification_key_id: String,
    pub public_input_count: usize,
    pub public_input_layout: String,
    pub enabled: bool,
    pub verification_key_base64: String,
}

impl BitvmGroth16TrustedRegistryConfig {
    pub fn build_registry(
        &self,
    ) -> anyhow::Result<(BitcoinNetwork, TrustedVerificationKeyRegistry)> {
        use anyhow::{bail, Context};

        if self.records.is_empty() {
            bail!("trusted BitVM Groth16 registry must contain at least one record");
        }
        let network = BitcoinNetwork::parse(&self.expected_bitcoin_network)
            .context("invalid expected Bitcoin network in trusted BitVM Groth16 registry")?;
        let mut registry = TrustedVerificationKeyRegistry::default();
        for (index, record) in self.records.iter().enumerate() {
            if record.schema_version != GROTH16_SCHEMA_VERSION
                || record.curve != "bn254"
                || record.circuit_id != NEXUS_STATE_TRANSITION_CIRCUIT_ID
                || record.public_input_count != NEXUS_STATE_TRANSITION_PUBLIC_INPUTS
                || record.public_input_layout != NEXUS_PUBLIC_INPUT_LAYOUT_V1
            {
                bail!("unsupported trusted BitVM Groth16 metadata at record {index}");
            }
            if record.verification_key_id.len() != 64
                || !record
                    .verification_key_id
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            {
                bail!(
                    "trusted BitVM Groth16 verification_key_id at record {index} must be 64 lowercase hexadecimal characters"
                );
            }
            let verification_key_id: [u8; 32] = hex::decode(&record.verification_key_id)
                .context("invalid trusted BitVM Groth16 verification_key_id")?
                .try_into()
                .map_err(|_| {
                    anyhow::anyhow!("invalid trusted BitVM Groth16 verification_key_id width")
                })?;
            let verification_key_bytes = BASE64_STANDARD
                .decode(&record.verification_key_base64)
                .with_context(|| format!("invalid base64 verification key at record {index}"))?;
            registry
                .register(TrustedVerificationKeyConfig {
                    schema_version: record.schema_version,
                    curve: Groth16Curve::Bn254,
                    circuit_id: record.circuit_id.clone(),
                    verification_key_id: VerificationKeyId(verification_key_id),
                    public_input_count: record.public_input_count,
                    public_input_layout: PublicInputLayout::NexusStateTransitionV1,
                    enabled: record.enabled,
                    verification_key_bytes,
                })
                .with_context(|| format!("invalid trusted BitVM Groth16 record {index}"))?;
        }
        Ok((network, registry))
    }
}

/// Whether the OracleService is currently a stub or real.
pub const ORACLE_SERVICE_IS_STUBBED: bool = false;

#[derive(Clone, Serialize, Deserialize)]
pub struct Config {
    pub database_url: String,
    pub redis_url: String,
    pub rest_port: u16,
    pub grpc_port: u16,
    /// Host interface the REST/gRPC listeners bind to. Defaults to loopback so
    /// a plaintext listener is not reachable from other hosts.
    pub bind_addr: String,
    /// Explicit opt-in to bind a cleartext listener to a non-loopback address.
    /// Only set this when a TLS-terminating proxy is in front of the service.
    pub allow_cleartext_bind: bool,
    pub stacks_node_rpc_url: String,
    pub stacks_node_ws_url: String,
    /// Bitcoin Core JSON-RPC endpoint; without it canonical BitVM verification
    /// has no trusted block hash and stays disabled.
    /// BIP-340 oracle keys (hex) whose DLC attestations this node accepts.
    /// Empty means no CET outcome can be verified.
    pub dlc_oracle_pubkeys: Vec<String>,
    pub bitcoin_rpc_url: Option<String>,
    pub bitcoin_rpc_user: Option<String>,
    pub bitcoin_rpc_password: Option<String>,
    pub gateway_url: Option<String>,
    pub experimental_apis_enabled: bool,
    pub nostr_secret_key: Option<String>,
    pub nostr_relays: Vec<String>,
    pub tableland_base_url: String,
    pub kwil_provider_url: Option<String>,
    pub kwil_db_id: Option<String>,
    pub kwil_private_key_hex: Option<String>,
    pub oracle_enabled: bool,
    pub oracle_stub_ok: bool,
    pub oracle_allow_mock_key: bool,
    pub oracle_endpoint_url: Option<String>,
    pub oracle_contract_principal: Option<String>,
    pub erp_attestation_trusted_keys: HashMap<String, String>,
    pub rust_log: String,
    pub worldid_app_id: String,
    pub worldid_api_url: String,
    pub zkml_vks: HashMap<String, String>,
    pub zkcp_verifying_key: Option<String>,
    pub x402_token_key: Option<String>,
    pub bitvm_groth16_trusted_registry: Option<BitvmGroth16TrustedRegistryConfig>,
    pub admin_api_token: Option<String>,
    pub admin_public_keys: Vec<String>,
    pub cors_allowed_origins: Vec<String>,
    pub require_attestation: bool,
    pub lightning_invoice_check_url: Option<String>,
    pub otel_exporter_otlp_endpoint: Option<String>,
    pub otel_service_name: String,
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("database_url", &"<redacted>")
            .field("redis_url", &"<redacted>")
            .field("rest_port", &self.rest_port)
            .field("grpc_port", &self.grpc_port)
            .field("bind_addr", &self.bind_addr)
            .field("allow_cleartext_bind", &self.allow_cleartext_bind)
            .field("stacks_node_rpc_url", &self.stacks_node_rpc_url)
            .field("stacks_node_ws_url", &self.stacks_node_ws_url)
            .field("dlc_oracle_pubkeys", &self.dlc_oracle_pubkeys)
            .field("bitcoin_rpc_url", &self.bitcoin_rpc_url)
            .field("bitcoin_rpc_user", &self.bitcoin_rpc_user)
            .field(
                "bitcoin_rpc_password",
                &self.bitcoin_rpc_password.as_ref().map(|_| "<redacted>"),
            )
            .field("gateway_url", &self.gateway_url)
            .field("experimental_apis_enabled", &self.experimental_apis_enabled)
            .field("oracle_enabled", &self.oracle_enabled)
            .field("oracle_stub_ok", &self.oracle_stub_ok)
            .field("oracle_allow_mock_key", &self.oracle_allow_mock_key)
            .field("oracle_endpoint_url", &self.oracle_endpoint_url)
            .field("oracle_contract_principal", &self.oracle_contract_principal)
            .field("erp_attestation_trusted_keys", &"<redacted>")
            .field("rust_log", &self.rust_log)
            .field("worldid_app_id", &self.worldid_app_id)
            .field("worldid_api_url", &self.worldid_api_url)
            .field("zkml_vks", &"<redacted>")
            .field(
                "zkcp_verifying_key",
                &self.zkcp_verifying_key.as_ref().map(|_| "<redacted>"),
            )
            .field(
                "x402_token_key",
                &self.x402_token_key.as_ref().map(|_| "<redacted>"),
            )
            .field(
                "bitvm_groth16_trusted_registry",
                &self
                    .bitvm_groth16_trusted_registry
                    .as_ref()
                    .map(|_| "<redacted>"),
            )
            .field(
                "admin_api_token",
                &self.admin_api_token.as_ref().map(|_| "<redacted>"),
            )
            .field("admin_public_keys", &self.admin_public_keys)
            .field("cors_allowed_origins", &self.cors_allowed_origins)
            .field("require_attestation", &self.require_attestation)
            .field(
                "lightning_invoice_check_url",
                &self
                    .lightning_invoice_check_url
                    .as_ref()
                    .map(|_| "<redacted>"),
            )
            .field(
                "otel_exporter_otlp_endpoint",
                &self.otel_exporter_otlp_endpoint,
            )
            .field("otel_service_name", &self.otel_service_name)
            .finish()
    }
}

impl Config {
    pub fn default_test() -> Self {
        Self {
            database_url: "postgres://localhost/nexus_test".to_string(),
            redis_url: DEFAULT_REDIS_URL.to_string(),
            rest_port: 3000,
            grpc_port: 50051,
            bind_addr: "127.0.0.1".to_string(),
            allow_cleartext_bind: false,
            stacks_node_rpc_url: DEFAULT_STACKS_NODE_RPC_URL.to_string(),
            stacks_node_ws_url: "wss://api.mainnet.hiro.so/extended/v1/ws".to_string(),
            dlc_oracle_pubkeys: vec![],
            bitcoin_rpc_url: None,
            bitcoin_rpc_user: None,
            bitcoin_rpc_password: None,
            gateway_url: None,
            experimental_apis_enabled: true,
            nostr_secret_key: None,
            nostr_relays: vec![],
            tableland_base_url: "https://validator.tableland.xyz".to_string(),
            kwil_provider_url: None,
            kwil_db_id: Option::None,
            kwil_private_key_hex: None,
            oracle_enabled: false,
            oracle_stub_ok: true,
            oracle_allow_mock_key: false,
            oracle_endpoint_url: None,
            oracle_contract_principal: None,
            erp_attestation_trusted_keys: HashMap::new(),
            rust_log: "info".to_string(),
            worldid_app_id: "".to_string(),
            worldid_api_url: "https://developer.worldcoin.org".to_string(),
            zkml_vks: HashMap::new(),
            zkcp_verifying_key: None,
            x402_token_key: None,
            bitvm_groth16_trusted_registry: None,
            admin_api_token: None,
            admin_public_keys: vec![],
            cors_allowed_origins: vec![],
            require_attestation: false,
            lightning_invoice_check_url: None,
            otel_exporter_otlp_endpoint: None,
            otel_service_name: "conxian-nexus".to_string(),
        }
    }

    pub fn from_env() -> anyhow::Result<Self> {
        use anyhow::{bail, Context};

        let rust_log = env::var("RUST_LOG").unwrap_or_else(|_| "info".to_string());

        let allow_default_db = cfg!(debug_assertions) || env_flag(ENV_ALLOW_DEFAULT_DB);
        let database_url = match env::var("DATABASE_URL") {
            Ok(raw) => {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    if allow_default_db {
                        DEFAULT_DATABASE_URL.to_string()
                    } else {
                        bail!("Missing env var: DATABASE_URL");
                    }
                } else {
                    trimmed.to_string()
                }
            }
            Err(env::VarError::NotPresent) => {
                if allow_default_db {
                    DEFAULT_DATABASE_URL.to_string()
                } else {
                    bail!("Missing env var: DATABASE_URL");
                }
            }
            Err(env::VarError::NotUnicode(_)) => bail!("DATABASE_URL must be valid unicode"),
        };

        let allow_default_redis = cfg!(debug_assertions) || env_flag(ENV_ALLOW_DEFAULT_REDIS);
        let redis_url = match env::var("REDIS_URL") {
            Ok(raw) => {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    if allow_default_redis {
                        DEFAULT_REDIS_URL.to_string()
                    } else {
                        bail!("Missing env var: REDIS_URL");
                    }
                } else {
                    trimmed.to_string()
                }
            }
            Err(env::VarError::NotPresent) => {
                if allow_default_redis {
                    DEFAULT_REDIS_URL.to_string()
                } else {
                    bail!("Missing env var: REDIS_URL");
                }
            }
            Err(env::VarError::NotUnicode(_)) => bail!("REDIS_URL must be valid unicode"),
        };

        let stacks_node_rpc_url = match env::var("STACKS_NODE_RPC_URL") {
            Ok(raw) => {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    DEFAULT_STACKS_NODE_RPC_URL.to_string()
                } else {
                    trimmed.to_string()
                }
            }
            Err(env::VarError::NotPresent) => DEFAULT_STACKS_NODE_RPC_URL.to_string(),
            Err(env::VarError::NotUnicode(_)) => DEFAULT_STACKS_NODE_RPC_URL.to_string(),
        };

        let optional_env = |key: &str| {
            env::var(key)
                .ok()
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        };
        let dlc_oracle_pubkeys = env::var("DLC_ORACLE_PUBKEYS")
            .ok()
            .map(|value| {
                value
                    .split(',')
                    .map(|key| key.trim().to_string())
                    .filter(|key| !key.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let bitcoin_rpc_url = optional_env("BITCOIN_RPC_URL");
        let bitcoin_rpc_user = optional_env("BITCOIN_RPC_USER");
        let bitcoin_rpc_password = optional_env("BITCOIN_RPC_PASSWORD");

        let experimental_apis_enabled = env_flag(ENV_EXPERIMENTAL_APIS);
        let stacks_node_ws_url = env::var("STACKS_NODE_WS_URL")
            .unwrap_or_else(|_| "wss://api.mainnet.hiro.so/extended/v1/ws".to_string());
        let oracle_enabled = env_flag(ENV_ORACLE_ENABLED);
        let oracle_stub_ok = env_flag(ENV_ORACLE_STUB_OK);
        let oracle_endpoint_url = env::var(ENV_ORACLE_ENDPOINT_URL)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let oracle_contract_principal = env::var(ENV_ORACLE_CONTRACT_PRINCIPAL)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let oracle_allow_mock_key = env_flag(ENV_ORACLE_ALLOW_MOCK_KEY)
            || env_flag(ENV_ORACLE_GENERATE_MOCK_KEY)
            || env_flag(ENV_ORACLE_MOCK_KEY);

        if oracle_enabled && ORACLE_SERVICE_IS_STUBBED && !oracle_stub_ok {
            anyhow::bail!(
                "{} is blocked because OracleService is still stubbed. For dev/test only, also set {}=1 (or true/yes/on).",
                ENV_ORACLE_ENABLED,
                ENV_ORACLE_STUB_OK
            );
        }

        let nostr_secret_key = env::var("NOSTR_SECRET_KEY").ok().filter(|s| !s.is_empty());
        let nostr_relays = env::var("NOSTR_RELAYS")
            .unwrap_or_else(|_| "ws://127.0.0.1:8080".to_string())
            .split(",")
            .map(|s| s.trim().to_string())
            .collect();

        let tableland_base_url = env::var("TABLELAND_BASE_URL")
            .unwrap_or_else(|_| "https://validator.tableland.xyz".to_string());
        let kwil_provider_url = env::var("KWIL_PROVIDER_URL")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let kwil_db_id = env::var("KWIL_DB_ID")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let kwil_private_key_hex = env::var("KWIL_PRIVATE_KEY_HEX")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let erp_attestation_trusted_keys = match env::var(ENV_ERP_ATTESTATION_TRUSTED_KEYS) {
            Ok(raw) => serde_json::from_str(&raw)
                .context("Failed to parse ERP_ATTESTATION_TRUSTED_KEYS_JSON")?,
            Err(_) => HashMap::new(),
        };

        let worldid_app_id = env::var("WORLDID_APP_ID").unwrap_or_default();
        let worldid_api_url = env::var("WORLDID_API_URL")
            .unwrap_or_else(|_| "https://developer.worldcoin.org".to_string());

        let otel_exporter_otlp_endpoint = env::var("OTEL_EXPORTER_OTLP_ENDPOINT")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let otel_service_name =
            env::var("OTEL_SERVICE_NAME").unwrap_or_else(|_| "conxian-nexus".to_string());
        let admin_api_token = env::var(ENV_ADMIN_API_TOKEN)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let admin_public_keys = env::var("ADMIN_PUBLIC_KEYS")
            .unwrap_or_default()
            .split(",")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let cors_allowed_origins = env::var(ENV_CORS_ALLOWED_ORIGINS)
            .unwrap_or_default()
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let require_attestation = match env::var(ENV_REQUIRE_ATTESTATION) {
            Ok(value) => parse_flag(&value),
            Err(_) => !cfg!(debug_assertions),
        };

        let zkcp_verifying_key = env::var("ZKCP_VERIFYING_KEY").ok();
        let x402_token_key = env::var("X402_TOKEN_KEY").ok();

        let mut zkml_vks = HashMap::new();
        for (key, value) in env::vars() {
            if key.starts_with("ZKML_VK_B64_") {
                zkml_vks.insert(key, value);
            }
        }

        let bitvm_groth16_trusted_registry = match env::var(ENV_BITVM_GROTH16_TRUSTED_REGISTRY) {
            Ok(raw) => {
                let parsed: BitvmGroth16TrustedRegistryConfig = serde_json::from_str(&raw)
                    .context("Failed to parse NEXUS_BITVM_GROTH16_TRUSTED_REGISTRY_JSON")?;
                parsed
                    .build_registry()
                    .context("Invalid NEXUS_BITVM_GROTH16_TRUSTED_REGISTRY_JSON")?;
                Some(parsed)
            }
            Err(env::VarError::NotPresent) => None,
            Err(env::VarError::NotUnicode(_)) => {
                bail!("NEXUS_BITVM_GROTH16_TRUSTED_REGISTRY_JSON must be valid unicode")
            }
        };

        Ok(Self {
            nostr_secret_key,
            nostr_relays,
            tableland_base_url,
            kwil_provider_url,
            kwil_db_id,
            kwil_private_key_hex,
            database_url,
            redis_url,
            rest_port: resolve_rest_port_with(|key| env::var(key))?,
            bind_addr: env::var("NEXUS_BIND_ADDR")
                .ok()
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| "127.0.0.1".to_string()),
            allow_cleartext_bind: env_flag("NEXUS_ALLOW_CLEARTEXT_BIND"),
            grpc_port: env::var("GRPC_PORT")
                .unwrap_or_else(|_| "50051".to_string())
                .parse()
                .context("Invalid GRPC_PORT")?,
            stacks_node_rpc_url,
            stacks_node_ws_url,
            dlc_oracle_pubkeys,
            bitcoin_rpc_url,
            bitcoin_rpc_user,
            bitcoin_rpc_password,
            gateway_url: env::var("GATEWAY_URL")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            experimental_apis_enabled,
            oracle_enabled,
            oracle_stub_ok,
            oracle_allow_mock_key,
            oracle_endpoint_url,
            oracle_contract_principal,
            erp_attestation_trusted_keys,
            rust_log,
            worldid_app_id,
            worldid_api_url,
            zkml_vks,
            zkcp_verifying_key,
            x402_token_key,
            bitvm_groth16_trusted_registry,
            admin_api_token,
            admin_public_keys,
            cors_allowed_origins,
            require_attestation,
            lightning_invoice_check_url: env::var("LIGHTNING_INVOICE_CHECK_URL")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            otel_exporter_otlp_endpoint,
            otel_service_name,
        })
    }
}

fn resolve_rest_port_with(
    get: impl Fn(&str) -> Result<String, env::VarError>,
) -> anyhow::Result<u16> {
    use anyhow::{bail, Context};

    for key in ["REST_PORT", "PORT"] {
        match get(key) {
            Ok(raw) => {
                let port: u16 = raw.parse().with_context(|| format!("Invalid {key}"))?;
                if port == 0 {
                    bail!("{key} must be a non-zero TCP port");
                }
                return Ok(port);
            }
            Err(env::VarError::NotPresent) => continue,
            Err(env::VarError::NotUnicode(_)) => bail!("{key} must be valid unicode"),
        }
    }
    Ok(3000)
}

/// Whether a bind host is a loopback interface. Hostnames other than
/// `localhost` are never treated as loopback: `127.example.com` may resolve
/// anywhere, so only literal IPs are accepted.
pub fn is_loopback_host(host: &str) -> bool {
    let host = host.trim();
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    let literal = host.trim_start_matches('[').trim_end_matches(']');
    literal
        .parse::<std::net::IpAddr>()
        .map(|ip| ip.is_loopback())
        .unwrap_or(false)
}

/// Format a host and port as a socket address, bracketing IPv6 literals.
pub fn socket_addr(host: &str, port: u16) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

pub fn env_flag(key: &str) -> bool {
    env::var(key).map(|v| parse_flag(&v)).unwrap_or(false)
}

pub fn parse_flag(v: &str) -> bool {
    let low = v.to_lowercase();
    low == "1" || low == "true" || low == "yes" || low == "on"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bind_host_helpers_cover_ipv4_ipv6_and_hostnames() {
        assert!(is_loopback_host("127.0.0.1"));
        assert!(is_loopback_host("127.1.2.3"));
        assert!(is_loopback_host("localhost"));
        assert!(is_loopback_host("::1"));
        assert!(is_loopback_host("[::1]"));
        assert!(!is_loopback_host("0.0.0.0"));
        assert!(!is_loopback_host("::"));
        assert!(!is_loopback_host("nexus.internal"));
        assert!(!is_loopback_host("127.example.com"));
        assert_eq!(socket_addr("127.0.0.1", 3000), "127.0.0.1:3000");
        assert_eq!(socket_addr("::1", 50051), "[::1]:50051");
        assert_eq!(socket_addr("[::1]", 50051), "[::1]:50051");
    }

    #[test]
    fn hosting_port_respects_explicit_override_and_rejects_invalid_values() {
        let resolve = |rest: Option<&str>, hosting: Option<&str>| {
            resolve_rest_port_with(|key| {
                match key {
                    "REST_PORT" => rest,
                    "PORT" => hosting,
                    _ => None,
                }
                .map(str::to_owned)
                .ok_or(env::VarError::NotPresent)
            })
        };
        assert_eq!(resolve(None, None).unwrap(), 3000);
        assert_eq!(resolve(None, Some("10000")).unwrap(), 10000);
        assert_eq!(resolve(Some("3001"), Some("10000")).unwrap(), 3001);
        assert_eq!(resolve(Some("3001"), Some("invalid")).unwrap(), 3001);
        for invalid in ["", "invalid", "0", "65536", "-1", " 10000 "] {
            assert!(resolve(None, Some(invalid)).is_err());
            assert!(resolve(Some(invalid), Some("10000")).is_err());
        }
        let error =
            resolve_rest_port_with(|_| Err(env::VarError::NotUnicode(std::ffi::OsString::new())));
        assert!(error.is_err());
    }

    #[test]
    fn test_config_from_env_consolidation() {
        env::set_var("DATABASE_URL", "postgres://localhost/test_consolidation");
        env::set_var("REDIS_URL", "redis://localhost/test_consolidation");
        env::set_var("RUST_LOG", "debug");
        env::set_var(ENV_ERP_ATTESTATION_TRUSTED_KEYS, r#"{"key1": "secret1"}"#);
        env::set_var("WORLDID_APP_ID", "app123");
        env::set_var("ZKML_VK_B64_MODEL1", "vk123");

        let config = Config::from_env().unwrap();
        assert_eq!(
            config.database_url,
            "postgres://localhost/test_consolidation"
        );
        assert_eq!(config.redis_url, "redis://localhost/test_consolidation");
        assert_eq!(config.rust_log, "debug");
        assert_eq!(
            config.erp_attestation_trusted_keys.get("key1").unwrap(),
            "secret1"
        );
        assert_eq!(config.worldid_app_id, "app123");
        assert_eq!(config.worldid_api_url, "https://developer.worldcoin.org");
        assert_eq!(config.zkml_vks.get("ZKML_VK_B64_MODEL1").unwrap(), "vk123");
    }
}
