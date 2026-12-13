# Changelog

## [Unreleased]

### Added
- **Core capability contract binding (#440/#418).** Nexus now publishes `tests/fixtures/capability/consumer_declaration.json`, generated from Core's `consumer_declaration_template` and validated by `ConsumerCapabilityDeclaration::validate_complete()`. Every chain is declared `known` with no evidence, so the file asserts no adapter, observation or production support; CI fails if the pinned Core taxonomy moves without the declaration being regenerated, and Core's validator rejects overstated, stale or lossy rows. Core pin advanced to `f1b6519` (the merged dev commit carrying the additive capability API).
- **R3a — real Ziren (ZKM) v2.0.0 ZKML verification.** `src/verification/zkm` implements the BN254 Groth16 pairing check against the pinned upstream verifying key (`crates/verifier/bn254-vk/groth16_vk.bin`, 428 B, sha256 `b3e14fe9…`) and recursion vk root (32 B, sha256 `b4bbafa8…`). Wire formats follow gnark, not arkworks: points are little-endian with the compression flag in the top two bits, and a proof carries a 4-byte selector equal to `sha256(verifying_key)[0..4]`. Public inputs are `[vkey_hash, hash_public_values(pv), vk_root]`, with the public-values digest masked to `0x1F` in its first byte. Exposed as `POST /v1/verify/zkm`. Verified against the upstream `fibonacci_groth16_proof.json` fixture, with tampered proofs, mutated public values, a mutated vkey hash, selector mismatches and trailing bytes all rejected.
- Canonical Stacks chain ingestion (`src/sync/chain_ingest.rs`): the sync service now derives committed Bitcoin burn blocks from the canonical block indexer and persists them into `stacks_blocks`, so the safety monitor has a real processed burn height to compare against `/v2/info` `burn_block_height` instead of staying permanently fail-closed (#516). Includes reorg handling (a replaced burn block at the same height is marked `orphaned` in the replacement transaction) and disposable-database conformance tests.
- Portable PostgreSQL administrative workflow projections and atomic audit receipts, idempotent retries, explicit lifecycle transitions, authenticated release/governance collections and canonical decision IDs. Includes real disposable-database concurrency, rollback and reconnect conformance; production and signing qualification remain separate.

### Fixed
- **R3a — ZKML rejections no longer answer `200 OK`.** `POST /v1/zkml/verify` returned `200` with `{"valid": false}` for a rejected proof, so a caller that inspected only the status code treated a forgery as attested. Rejections now return `422 Unprocessable Entity` with the same body shape. The same defect is fixed on `POST /v1/verify/zkcp`, where a well-formed but unverifiable Groth16 proof also returned `200`.
- Correct the BIP-110 proposal status in `docs/BIP110_ALIGNMENT.md`: the canonical `bitcoin/bips` source marks BIP-110 `Closed` (Version 1.0.1, 2026-08-09) "following a chain split with stalled mining", not `Complete`. The observed-size policy module is unchanged and remains a metadata-only assessment (#516).
- Require an explicit disposable PostgreSQL fixture for replay conformance; isolate every case in a private schema, reject unsafe configuration before connection and run mandatory fixture-backed CI tests (#439).

- Document the actual zkVM library envelope and unqualified backend boundary without advertising an unregistered REST route; retain trusted promotion-policy behavior.

### Changed
- Pin Core's shared billing configuration and SDK hardening source; retain the public Nexus tier type/wire behavior while sharing quota/upgrade definitions. Dependency policy and conformance checks bind the same revision. Configuration is not paid entitlement (Business #1343/#1390).

### Security
- Require a credential on `POST /v1/submit` (`api.write`) and `POST /v1/billing/generate-key` (`admin.write`); accept a login-pool credential, the static admin token (constant-time), or a Redis `apikey:` machine credential, and fail closed with 503 when the credential backend is unreachable (#588).
- Replace permissive `Any` CORS with same-origin-by-default and an explicit `NEXUS_CORS_ALLOWED_ORIGINS` allow-list (#588, alert #56).
- Default enclave attestation to required outside debug builds; `NEXUS_REQUIRE_ATTESTATION` overrides explicitly (#588, alert #39).
- Run the runtime container as a non-root user and stop publishing the Redis port on the host (#588, alerts #46/#61).
- Use wide arithmetic for DLC CET payouts and a CSPRNG for ROAST session ids (#588, alerts #60/#70).
- Fix release changelog extraction (the version heading was treated as a regex character class, producing empty notes), attach binary/SBOM/checksums, and gate crates.io publication behind `PUBLISH_TO_CRATES_IO` (#683).
- Document `GET /v1/capabilities` and the authenticated `POST /v1/submit` in `docs/openapi.yaml`, and add fail-closed adapter-manifest drift tests (#418).

## [0.4.23] - 2026-08-18

- Implemented Cross-Repo Proof Surface & Verifier Ownership Contract Alignment (`Candidate C`) in `src/verification/proof_envelope.rs`, establishing standardized proof envelope validation, curve alignment, SHA-256 verifying key and public input hash commitments, state root binding, verifier ownership assertions, and `/v1/verify/proof-envelope` REST API endpoint.


### Added
- **Hole 2.1 TEE Remote Attestation Depth & Measurement Verification**: Enhanced `NexusExecutor` in `src/executor/mod.rs` with X.509 DER certificate validity window checks (`not_before` / `not_after`), trusted enclave measurement set validation (`trusted_enclave_measurements`), and remote attestation verification.
- Added BitVM3 Garbled-Circuit Fraud Proof Verifier (`src/executor/bitvm3.rs`) and `/v1/verify/bitvm3` REST API endpoint for ~200B fast-dispute assertions.
- **CON-804 x402 V2 Settlement Rail Payment Verifier**: Implemented `X402PaymentVerifier` in `src/verification/x402.rs` and exposed `/v1/settlement/x402/verify` REST endpoint for HTTP 402 payment authorization proofs, Schnorr payment signatures, satoshi amounts, expiration bounds, and replay protection nonces.
- **CON-803 DLC Oracle Attestation Verification & CET Outcome Endpoint**: Upgraded `src/api/dlc.rs` to include cryptographic BIP-340 Schnorr signature verification for DLC Oracles and added `/v1/dlc/cet/verify` REST endpoint for CET outcome verification and payout calculation.
- **CON-44 & NEXUS-ANALYTICS Unit Test Coverage Expansion**: Added unit test suites to `src/api/identity.rs` and `src/api/analytics.rs` testing BNS/ENS name lookup handlers, WorldID missing configuration fallbacks, unsupported protocol parameter validation, non-STX asset parameter rejection, and invalid analytics metric filtering.
- **CON-70 ZKML Circuit-Key Verifier Execution**: Enabled Groth16 ZKCP verifier execution for ZKML compliance proofs (`src/api/zkml.rs`) with base64 key loading and hex commitment verification.
- **Verification REST API Expansion**: Added `/v1/verify/zkcp` and `/v1/verify/op-cat` REST endpoints in `src/api/rest.rs` and documented schemas in `docs/openapi.yaml`.
- **CON-1303 OP_CAT Recursive Covenants & Taproot Introspection Verifier**: Implemented `OpCatCovenantVerifier` in `src/verification/op_cat.rs` supporting script element concatenation simulation, max element bounds checking (≤ 520 bytes), recursion depth limits (≤ 16), and vault script state hash verification for Bitcoin.
- **CON-1313 Zero-Knowledge Contingent Payments (ZKCP) SHA-256 Pre-Image Verifier**: Implemented `ZkcpVerifier` in `src/verification/zkcp.rs` supporting Groth16 SNARK SHA-256 pre-image proof verification on BN254 curve (`ark-groth16` and `ark-bn254`).
- **CON-1302 FROST Threshold Signatures & ROAST Orchestrator Integration**: Integrated `FrostSigningContext` into `src/orchestrator/roast.rs` supporting 2-round Schnorr threshold signing, participant timeout and fault isolation, cooperative subset selection, and BIP-340 Schnorr signature aggregation.
- **Hole 2.1 Hardware Enclave X.509 DER Certificate Verification**: Upgraded `src/executor/mod.rs` to parse X.509 DER attestation certificates using `x509-cert`, enforce validity window bounds (`not_before` / `not_after`), and reject invalid or expired attestation envelopes.
- **CON-1304 Fedimint Phase 2 Cryptographic Audit**: Implemented Fedimint e-cash blinded mint proof verification in `src/executor/fedimint.rs`, including prefix checks (`fed:`, `fed1:`), payload length validation, SHA-256 nonce hash derivation, double-spend detection against PostgreSQL, and audit persistence (`migrations/20260818000000_fedimint_mint_audit.sql`).
- **NIP-005 Phase 2 Cryptographic Verification**: Upgraded EVM (MPT receipt proof Keccak-256 root matching) and Cosmos (IBC Tendermint base64 header SHA-256 digest computation) adapters to full cryptographic verification.
- **CON-24 B2B Paid Subscription Tiers**: Implemented `Free`, `Pro`, and `Enterprise` subscription tiers with feature-gating for DLC, ZKML, Tableland, and canonical BitVM (`src/api/billing/mod.rs`).
- **Lightning Network Tier Upgrades**: Added `/billing/upgrade` and `/billing/verify-payment` REST endpoints to facilitate automated tier upgrades settled via Lightning Network invoices.
- **CON-1533 BitVM Groth16 Research Salvage**: Salvaged BitVM Groth16 research artifacts into unit test coverage and verifier integration.

### Changed
- Synchronized repository documentation (`docs/GAP_ANALYSIS.md`, `docs/RESEARCH.md`, and `CHANGELOG.md`) with v0.4.23 implementation state.

## [0.4.22] - 2026-07-15

### Changed
- Updated release workflow: stages now run independently for better reliability

## [0.4.21] - 2026-07-15

### Changed
- Enhanced AGENTS.md with comprehensive release documentation
- Added crates.io setup requirements to documentation
- Updated pre-publish checklist

### Fixed
- Release workflow: publish and attest now independent of create-github-release stage

## [0.4.20] - 2026-07-15

### Changed
- Enhanced AGENTS.md with version alignment matrix and release process documentation
- Updated AGENTS.md with multi-dimensional knowledge base structure

## [0.4.19] - 2026-07-07

### Added
- **NIP-005 Hardening**: Enhanced structural validation for EVM, Cosmos, Fedimint, and Stacks adapters.
- **API Refactoring**: Implemented `AppConfig` for REST server initialization to improve state isolation and testability.
- **Route Synchronization**: Integrated missing DLC, Identity, and Services routes into the primary router.

### Changed
- Refactored `src/api/rest.rs` and `src/main.rs` to use centralized `AppConfig`.
- Updated test suites for all protocol adapters to verify hardened structural checks.

### Fixed
- Removed unused code and dead variants in `admin.rs` and `erp.rs` to resolve compiler warnings.
- Corrected type inference issues in `sqlx` and `reqwest` call sites across the API layer.

## [0.4.18] - 2026-07-06

### Added
- **NIP-006**: Scoped Admin API Keys and Dual-Signature Login (`/admin/v1/login`).
- **Hole 1.2**: Hardened Redis connection enforcement (authentication required in release builds).
- **Hole 3.1**: SRL-1 Resilience recovery triggers (Retry, Split-Recovery, Reconciliation).

### Changed
- Refactored `src/api/admin.rs` to prioritize scoped credentials over static fallback token.
- Updated `Storage::new` to bail on unauthenticated Redis in release builds unless overridden.
- Synchronized `docs/GAP_ANALYSIS.md` and `docs/RESEARCH.md` with v0.4.18 implementations.

## [0.4.17] - 2026-06-27

### Added
- **NIP-005**: Real Groth16 cryptographic verification for BitVM2 transitions using `ark-groth16`.
- **Hole 4.1**: Expanded MEV audit logging with full transaction payloads and sequencer priority metadata.
- **NIP-004**: Cryptographic dual-signature verification for release approvals and governance.
- **NIP-007**: Safety Mode enforcement in the submission path.
