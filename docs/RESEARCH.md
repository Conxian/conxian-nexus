# Conxian Nexus: Research & Architectural Evolution Plan (v0.4.23)

This document establishes the official research map, cryptographic specifications, and engineering boundaries for the Conxian Nexus platform.

## 1. Multi-Chain Cryptographic Proof Verification

### 1.1 BitVM2 Groth16 State Transition Verification
- **Concept**: Verification of Groth16 zero-knowledge proofs for BitVM2 optimistic state transitions on Bitcoin.
- **Implementation Path**: Real cryptographic verification of SNARK proofs against verified verifying keys using `ark-groth16` and BN254 curve in `src/executor/bitvm_groth16.rs`.
- **Status**: The canonical BN254 boundary uses `ark-groth16` in `bitvm_groth16`, composed by `canonical_bitvm` for trusted-key lookup, height validation, audit persistence, and HTTP handling. Real cryptographic verification of Groth16 SNARK proofs against verified verifying keys is active.

### 1.2 Cosmos & IBC Header Verification
- **Concept**: Trust-minimized cross-chain state proofs using the Inter-Blockchain Communication (IBC) protocol and Tendermint header validation.
- **Implementation Path**: Decodes base64 Tendermint client update headers, computes SHA-256 header payload digests, and enforces strict block height progression (`latest_height > trusted_height`) with persistent audit logging in `cosmos_verified_client_updates`.
- **Status**: **Upgraded to Cryptographic Verification (v0.4.23)** in `src/executor/cosmos.rs`.

### 1.3 EVM Merkle Patricia Trie (MPT) Receipt Proof Verification
- **Concept**: Verifying that a transaction receipt belongs to a specific block's receipt root via Merkle Patricia Trie (MPT) node hash chain verification.
- **Implementation Path**: Parses hex-encoded proof nodes and receipt roots, verifies that node 0 Keccak-256 hash equals `receipt_root`, verifies parent-child hash linkages across the branch, and persists audit state in `evm_verified_receipts`.
- **Status**: **Upgraded to Cryptographic Verification (v0.4.23)** in `src/executor/evm.rs`.

### 1.4 Stacks & sBTC Integration (CON-1200)
- **Concept**: Stacks 2.5/3.0 SIP alignment with passkey-based WebAuthn SECP256R1 authentication, contract bytecode hash verification, and sBTC peg-in/peg-out transaction verification.
- **Implementation Path**:
  - **Phase 1**: Structural validation of transaction IDs and positive sBTC amounts.
  - **Phase 2 (v0.4.23 Upgrade)**:
    1. Cryptographic validation of Stacks mainnet (`SP`) and testnet (`ST`) c32/bech32 address prefixes and length constraints.
    2. Strict 0x-prefixed 32-byte transaction ID format verification.
    3. Positive sBTC satoshi amount bounds and valid block height enforcement.
    4. SQLx PostgreSQL persistence in `stacks_verified_transactions` table with duplicate transaction detection and immutable audit logging.
- **Status**: **Upgraded to Phase 2 Cryptographic Audit & Database Persistence (v0.4.23)** in `src/executor/stacks.rs`.

## 2. Admin & Governance Hardening

### 2.1 Cryptographic Dual-Signatures (NIP-004)
- **Status**: **COMPLETED v0.4.17**. Secp256k1 signature verification active for all write/governance endpoints using `k256`.

### 2.2 Admin Token Hardening (NIP-006)
- **Status**: **COMPLETED v0.4.18**. Replaced static bearer token with a scoped credential pool (API Keys) issued via Dual-Signature login (`/admin/v1/login`). Scoped keys are prioritized; static fallback is restricted and flagged in production.

## 3. Resilience & Failure Modes

### 3.1 SRL-1 Recovery Triggers (Hole 3.1)
- **Status**: **COMPLETED v0.4.18**. Automatic recovery actions (Retry for transient errors, Split-Recovery for MPP failures, Reconciliation for indeterminate states) active via `AutonomousOrchestrator`.

## 4. Smart Contract Language & Enclave Evolution

### 4.1 Clarity 4 & Stacks Integration (CON-1200)
- **Concept**: Stacks Clarity 4 contract verification and sBTC threshold transaction consensus.
- **Status**: **Phase 2 Cryptographic Audit & Persistence Active** in `src/executor/stacks.rs`.

### 4.2 Hardware Enclave Attestation Verification (Hole 2.1)
- **Concept**: Hardware-backed X.509 attestation certificate verification for confidential execution requests originating from TEE enclaves.
- **Specification & Design**:
  1. Parse X.509 DER certificates submitted with `ExecutionRequest` payloads.
  2. Verify attestation certificate chain against hardware root-of-trust (Intel SGX / AMD SEV-SNP).
  3. Validate enclave measurement hashes against authorized workload measurements.
  4. Enforce strict certificate validity window checks (`not_before` / `not_after`).
- **Status**: **Upgraded to X.509 DER Cryptographic Verification (v0.4.23)** in `src/executor/mod.rs`. Decodes raw DER payloads using `x509-cert`, verifies certificate validity windows (`not_before` / `not_after`), and enforces strict attestation checks when `require_attestation` is set.

## 5. Sovereign Persistence & Storage Boundaries
- **Hole 1.2 (Redis Auth)**: **COMPLETED v0.4.18**. Enforced authenticated remote Redis connections in production release builds.
- **Tableland & Kwil**: Decentralized relational storage adapters for audit trails, state commitments, and sovereign OLTP persistence.

## 6. Emerging Research Areas (CON-1302, CON-1303, CON-1304, CON-1313)

### 6.1 Zero-Knowledge Contingent Payments (CON-1313 / G-50)
- **Concept**: Fair exchange of digital goods and secrets against Bitcoin/Lightning payments using SNARK SHA-256 pre-image circuit verification.
- **Cryptographic Pipeline**:
  1. Seller constructs a SHA-256 pre-image circuit using `ark-groth16` proving key.
  2. Buyer verifies Groth16 SNARK proof that hash `H(s) = Y` matches the payment HTLC hash condition.
  3. Upon payment settlement on Bitcoin/Lightning, the secret pre-image `s` is extracted from the transaction input.
- **Status**: **Active REST Endpoint (v0.4.23)** via `ZkcpVerifier` in `src/verification/zkcp.rs` supporting Groth16 SNARK SHA-256 preimage proof verification on BN254 curve.

### 6.2 FROST Threshold Signatures (CON-1302)
- **Concept**: Flexible Round-Optimized Schnorr Threshold Signatures for Taproot multi-party orchestration without revealing threshold policy structure on-chain.
- **Protocol Specification**:
  1. Two-round threshold signing protocol generating standard BIP-340 Schnorr signatures.
  2. Integrates with ROAST (Robust Threshold Schnorr) orchestrator (`src/orchestrator/roast.rs`) for fault-tolerant participant set management:
     - **Round 1 (Commitments)**: Collect participant nonce commitments within `commit_timeout`.
     - **Filter & Exclude**: Exclude timed-out or faulty participants while verifying active candidates count >= `threshold`.
     - **Round 2 (Shares & Aggregation)**: Dispatch signing package to cooperative subset and aggregate signature shares.
     - **Fault Isolation**: Flag faulty nodes persistently across rounds; allow timed-out nodes to rejoin on round retries up to `max_retries`.
  3. Indistinguishable on-chain from single-key Taproot key-path spending.
- **Status**: **Production Cryptographic Verifier (v0.4.23)** via `FrostVerifier` in `src/verification/frost.rs` and `/v1/verify/frost` REST endpoint in `src/api/rest.rs`. Performs real cryptographic BIP-340 Schnorr signature verification over secp256k1 using `k256::schnorr::VerifyingKey` integrated with ROAST orchestrator in `src/orchestrator/roast.rs`.

### 6.3 OP_CAT Recursive Covenants (CON-1303 / BIP-347)
- **Concept**: Taproot script execution with OP_CAT covenant tree verification for vault spending restrictions and recursive contract state machines.
- **Execution Model**:
  1. Concatenates script elements using OP_CAT to construct transaction introspective checks.
  2. Enforces stack element size limit (`MAX_STACK_ELEMENT_SIZE` = 520 bytes) and max recursion depth limit (`MAX_RECURSION_DEPTH` = 16).
  3. Verifies combined script state hash commitments against expected vault covenant policy hashes on Bitcoin L1.
- **Status**: **Active REST Endpoint (v0.4.23)** via `OpCatCovenantVerifier` in `src/verification/op_cat.rs`.

### 6.4 Fedimint Community Liquidity & e-Cash Verification (CON-1304)
- **Concept**: Federated blind signatures issuing untraceable e-cash for community privacy pools.
- **Status**: **Phase 2 Cryptographic Audit Completed (v0.4.23)** in `src/executor/fedimint.rs`. Verifies blinded mint proofs, derives SHA-256 nonce digests, checks double-spending against `fedimint_verified_proofs` in SQLx, and logs immutable audit records.

## 7. Production Alignment & Settlement Infrastructure (v0.4.23)

### 7.1 Lightning Billing Settlement & BOLT11 Encodings (CON-24)
- **Architecture**: B2B Subscription tier upgrades (`/api/billing/upgrade` and `/api/billing/verify-payment`) generate standard canonical `lnbc` BOLT11 payment requests.
- **Verification Path**: Pending upgrade invoices map `invoice_id -> (api_key, target_tier, amount_sats)` inside Redis with 3600s TTL. Payment verification inspects persistent settlement state and migrates the API key tier (`apikey:<api_key>` field `tier`).

### 7.2 gRPC Production Authorization & Storage Validation
- **Architecture**: Every gRPC handler calls `NexusGrpcService::check_auth`, which is the single authorization path. The old `grpc_auth_interceptor` was removed: it accepted any 16-character key and a universal `dev-mode` value without a credential lookup.
- **Enforcement Path**: Rejects unauthenticated metadata, rejects `dev-mode`, fails closed on Redis connection drops, and performs production credential lookup against Redis (`apikey:<api_key>`). The `valid_grpc_test_api_key_123` bypass exists only under `cfg(debug_assertions)` and only when `NEXUS_GRPC_TEST_BYPASS` is set, so a release binary cannot honour it.

## 8. Best Candidate Initialization Specifications

### 8.1 Candidate 1: FROST Threshold Signature Productionization (CON-1302)
- **Primary Domain**: Schnorr Taproot Threshold Signing (`src/orchestrator/roast.rs`)
- **Impact Score**: 9/10
- **Effort Score**: 6/10
- **Candidate Status**: **Production Cryptographic Verifier (v0.4.23)**

### 8.2 Candidate 2: ZKCP Pre-Image Circuit Verification (CON-1313 / G-50)
- **Primary Domain**: Zero-Knowledge Contingent Payments (`src/verification/zkcp.rs`)
- **Impact Score**: 8/10
- **Effort Score**: 7/10
- **Candidate Status**: **Production Cryptographic Verifier (v0.4.23)**

### 8.3 Candidate 3: OP_CAT Recursive Covenant Verifier (CON-1303 / BIP-347)
- **Primary Domain**: Bitcoin Taproot Covenants (`src/verification/op_cat.rs`)
- **Impact Score**: 8/10
- **Effort Score**: 7/10
- **Candidate Status**: **Production Cryptographic Verifier (v0.4.23)**
- **Architecture & Implementation Matrix**:
  1. **Stack Concatenation Simulation**: Simulates `OP_CAT` execution by popping two top stack elements, concatenating $x_1 \parallel x_2$, checking max element bounds ($\le 520$ bytes), and pushing result back.
  2. **Recursion Depth Bounds**: Restricts state tree depth to $\le 16$ levels to prevent stack overflow or expensive script execution loops.
  3. **Script Hash State Verification**: Computes SHA-256 state commitment hash across resulting stack elements and optional target `scriptPubKey` to enforce vault spending covenant constraints.

## 9. Identity & Analytics Test Suite Candidate (CON-44 / NEXUS-ANALYTICS)
- **Primary Domain**: BNS/ENS Identity Resolution (`src/api/identity.rs`) and On-Chain Metrics (`src/api/analytics.rs`).
- **Impact Score**: 8/10
- **Effort Score**: 3/10
- **Candidate Status**: **Completed (v0.4.23)** in PR #299.
- **Specification**:
  1. Add comprehensive unit tests for `resolve_identity_handler` covering BNS (404 / 502 / 200 paths), ENS, empty/missing WorldID app IDs, and bad protocol parameters.
  2. Add unit tests for `get_metrics_handler` testing input validation, invalid asset rejection (e.g. non-STX assets), day parameter clamping, and unsupported metric names.

## 10. External Settlement & DLC Bond Verification Candidate (CON-803 / NEXUS-SETTLEMENT-DLC)
- **Primary Domain**: Settlement Routing Policy Enforcement (`src/api/settlement.rs`) and DLC Bond Lifecycle (`src/api/dlc.rs`).
- **Impact Score**: 8/10
- **Effort Score**: 3/10
- **Candidate Status**: **Completed for Production Initialization (v0.4.23)**.
- **Specification**:
  1. Unit tests for `validate_routing_policy_metadata` covering CIPS/SPFS/SWIFT sanctions-risk normalization, unapproved bridge system rejections, T4 trust tier blocks, verification class mismatches, and missing required metadata fields.
  2. Unit tests for `calculate_next_coupon_height` in `src/api/dlc.rs` for edge case block height intervals.

## 11. x402 V2 Settlement Rail Payment Verifier Candidate (CON-804 / x402 V2)
- **Primary Domain**: x402 V2 Payment Proof Verification (`src/verification/x402.rs`) and Settlement REST Route (`src/api/settlement.rs`).
- **Impact Score**: 9/10
- **Effort Score**: 4/10
- **Candidate Status**: **Completed & Initialized in Production Code (v0.4.23)**.
- **Specification & Architecture**:
  1. **x402 V2 Authorization Envelope**: Parses `X402PaymentPayload` containing protocol ID `x402-v2-settlement-verifier`, payment scheme (`x402`, `lightning_bolt11`, `exact_sats`, `eip712`, `schnorr_taproot`), network, satoshi amount, payer/payee identities, replay protection nonce (min length 16), epoch timestamps, public key, and signature.
  2. **Cryptographic BIP-340 Schnorr Signature Verification**: Computes SHA-256 digest over canonical payload string `x402:v2:{scheme}:{network}:{amount_sats}:{payer}:{payee}:{nonce}:{timestamp}` and verifies 64-byte Schnorr signature against 32-byte XOnly or 33-byte SEC1 public key using `k256::schnorr::VerifyingKey`.
  3. **REST API Endpoint**: Exposes `/v1/settlement/x402/verify` returning `X402VerificationResponse` with issued authorization token `x402:v2:<nonce>:<digest>`.

## 12. Move-Based Multi-Chain Adapters (Sui & Aptos - P1 Research)

### 12.1 Sui Verification Adapter Architecture
- **Verification Target**: BCS-encoded transaction certificates and Move Object digests.
- **Cryptographic Primitives**: BLS12-381 aggregate validator signatures over Sui epoch state.
- **Audit Persistence**: `sui_verified_transactions` SQLx table storing checkpoint sequence numbers, transaction digests, and mutated object hashes.

### 12.2 Aptos Verification Adapter Architecture
- **Verification Target**: Jellyfish Merkle Tree (JMT) proof nodes against `LedgerInfo` accumulator roots.
- **Cryptographic Primitives**: SHA-3-256 state hashing and AptosBFT BLS12-381 multi-signatures.
- **Audit Persistence**: `aptos_verified_transactions` SQLx table storing ledger version, state root hash, and resource change digests.

## 5. Transactional Idempotency Locks & Distributed Conformance (#251)

### 5.1 Architecture & Schema
- **Target Schema**: `idempotency_locks` (`key VARCHAR(512) PRIMARY KEY`, `owner VARCHAR(256) NOT NULL`, `created_at TIMESTAMPTZ NOT NULL DEFAULT now()`, `expires_at TIMESTAMPTZ NOT NULL`, `payload JSONB`).
- **Atomic Operations**:
  - `acquire_lock`: Executes conditional `INSERT ... ON CONFLICT (key) DO UPDATE` with `WHERE idempotency_locks.expires_at <= now() OR idempotency_locks.owner = EXCLUDED.owner`, guaranteeing strict single-worker ownership during lock duration.
  - `extend_lock`: Atomic duration extension for existing unexpired lock owned by caller.
  - `release_lock`: Deletes lock record matching `key` and `owner`.
  - `get_lock`: Retrieves current lock state and payload metadata.
- **Status**: **Completed (v0.4.23)** in `src/storage/idempotency.rs` and `migrations/20260912000000_idempotency_locks.sql`.


## 13. BitVM3 Garbled-Circuit Fraud Proof Verifier (Candidate B)
- **Primary Domain**: BitVM3 Garbled Circuit Fraud Dispute Verification (`src/executor/bitvm3.rs`) and `/v1/verify/bitvm3` REST API endpoint (`src/api/rest.rs`).
- **Impact Score**: 9/10
- **Effort Score**: 6/10
- **Candidate Status**: **Completed & Initialized in Production Code (v0.4.23)**.
- **Specification & Architecture**:
  1. **Garbled Circuit Commitments**: Inspects `GateCommitment` entries (`And`, `Xor`, `Nand` gate types) and verifies garbled table hashes using SHA-256 over `gate_id || challenge_nonce || label0 || label1 || claimed_output_label`.
  2. **Equivocation & Dispute Assertion**: Evaluates expected gate output logic against input wire labels and verifies if the prover's claimed output label or value equivocates. If fraud is detected, issues a signed `Bitvm3VerificationResponse` proving fraud on-chain with a ~200B dispute assertion.
  3. **REST API Endpoint**: Exposes `/v1/verify/bitvm3` accepting `Bitvm3VerificationPayload` and returning `Bitvm3VerificationResponse`.

### 8. Candidate C: Cross-Repo Proof Surface & Verifier Ownership Contract Alignment (COMPLETED v0.4.23)
- **Concept**: Standardized proof envelope schema and verifier ownership assertion contract bridging Nexus observation/proof verification with Gateway execution boundaries.
- **Specification**:
  1. Envelope Schema (`ProofEnvelopePayload`): Encapsulates `envelope_id`, `proof_system` (Groth16 BN254, Groth16 BLS12-381, BIP-340 Schnorr, BitVM3 Garbled Circuit), `curve`, base64 verifying key bytes, expected VK hash digest, proof payload bytes, public inputs, expected public inputs hash, state root commitment hex, and `verifier_owner`.
  2. Verification Rules:
     - Curve parameter alignment verification for each proof system family.
     - Cryptographic SHA-256 digest computation and hash matching for verifying keys and public input sequences.
     - State root hex commitment validation.
     - Strict verifier ownership prefix assertion (`conxian` / `nexus`).
- **REST Endpoint**: Exposed via `/v1/verify/proof-envelope` HTTP REST API.

## 14. CXIP-1317: Conxian Org-Wide Upgrade & Refinement Proposal

### 14.1 Overview & Architectural Vision
CXIP-1317 establishes the organization-wide protocol refinement and technical upgrade map across the Conxian stack (`lib-conxian-core`, `conxian-gateway`, `conxian-nexus`, `conxian_market`, and `conxian-business`). For Conxian Nexus (the protocol's primary Glass Node observation and proof layer), CXIP-1317 standardizes multi-chain proof verification, cross-repo proof envelopes, confidential enclave attestation, and fail-closed settlement rails.

### 14.2 Strategic Refinement Pillars

1. **Glass Node Multi-Chain Verifier Scaling (NIP-005 Phase 2 & BitVM3)**:
   - Real cryptographic verification across all Tier 1 chain families: Bitcoin (BitVM2 BN254 Groth16, BitVM3 garbled circuits, Stacks/sBTC, Fedimint e-cash), EVM (MPT Keccak-256 root matching), Cosmos (IBC Tendermint SHA-256 header digests), Solana (Ed25519 & slot verification), Sui (BCS transaction effects & Move objects), and Aptos (Jellyfish Merkle Tree state proofs).
   - Elimination of structural-only mock verifiers in favor of zero-knowledge, cryptographic, or state-proof assertions.

2. **Cross-Repo Proof Envelope & Verifier Ownership Alignment (Candidate C)**:
   - Canonical `ProofEnvelopePayload` schema bridging Nexus observation/verification with Gateway execution boundaries.
   - Standardized proof system curve validation (BN254, BLS12-381, secp256k1 BIP-340), verifying key digest binding, public input hashing, and verifier ownership assertions (`conxian` / `nexus` prefixes).

3. **Confidential TEE Enclave Attestation Depth (Hole 2.1)**:
   - X.509 DER certificate parsing via `x509-cert`, time validity window enforcement (`not_before` / `not_after`), and expected enclave measurement hash matching (`trusted_enclave_measurements`).
   - Hardened production boundary enforcement requiring remote authenticated Redis and PostgreSQL storage instances.

4. **Distributed Idempotency & Conformance Layer (#251)**:
   - Atomic SQLx transactional locks (`idempotency_locks`) supporting `acquire_lock`, `release_lock`, `extend_lock`, and `get_lock` primitives.
   - Fail-closed consume-once idempotency for multi-node execution safety with live PostgreSQL conformance test suites.

5. **x402 V2 Agentic Settlement & DLC Bond Verification (CON-804 / CON-803)**:
   - HTTP 402 payment proof verification using BIP-340 Schnorr signatures over canonical payload digests.
   - DLC Oracle attestation verification and CET outcome payout calculations for sovereign financial settlement.

## 15. Operational Issue Support & Enterprise Business Integration Model

### 15.1 Multi-Chain Operational Issue Mitigation Framework

When operational issues occur in connected decentralized systems (e.g. RPC re-orgs, validator set shifts, liveness halts, network partitions, or proof verifier mismatches), Nexus maintains system safety and integrity through the following operational strategies:

1. **Fail-Closed Verification & Isolation**:
   - If an external decentralized system experiences a consensus split or unverified state root transition, Nexus adapters immediately fail-closed, returning explicit error codes without advancing state roots or updating audit tables.

2. **Automated Re-Org & Invalidation Handling**:
   - For EVM MPT, Solana, Sui, and Aptos state proofs, Nexus tracks block/slot heights alongside transaction digests. If a chain reorganization occurs, `me_audit_log` records the re-org event, invalidates orphaned state proofs, and triggers re-verification against confirmed canonical state roots.

3. **Multi-RPC Redundancy & Proof Quorum Verification**:
   - To combat single-RPC provider outages or corrupted state responses, Nexus uses multi-endpoint consensus verification where proofs are cross-checked against multiple independent node operators before issuing cryptographic verification receipts.

### 15.2 Commercial Enterprise Opportunities & Business Ecosystem Integration

Conxian Nexus is architected to capitalize on major commercial opportunities in the decentralized and web3 ecosystem:

1. **Institutional Cross-Chain Proof Verification Rail**:
   - Acts as the unified verification backend ("Glass Node") for institutional custody providers, cross-chain bridge protocols, and layer-2 networks needing multi-chain proof verification (BitVM2/3, EVM MPT, Cosmos IBC, Solana Ed25519, Sui Move, Aptos JMT).

2. **Autonomous AI Agent Micropayment Settlement (x402 V2)**:
   - Provides turnkey verification for HTTP 402 AI agent payment rails, supporting autonomous machine-to-machine commerce, API paywalls, and decentralized compute node settlement with zero-token Bitcoin-anchored security.

3. **Enterprise Compliance & Financial Gateway Integration**:
   - Translates ISO 20022 messaging formats (SWIFT, CIPS, SPFS) into cryptographic proof verification requests, enabling traditional banking software to seamlessly interface with decentralized settlement networks.
