# Conxian Nexus

Conxian Nexus is a universal chain node and proof layer, serving as the primary observation, synchronization, and verification point for Tier 1 Chain Families in the Conxian ecosystem.

Read [architecture](ARCHITECTURE.md) and [capability discovery](docs/CAPABILITY_DISCOVERY.md) for current evidence semantics. Registered observation components and legacy family lists do not establish live chain connections or production-qualified verification.

## Public protocol and managed service boundary

Nexus owns observation, state commitments, and proof verification. Its public-protocol role is the deterministic, Bitcoin-anchored verification interface. Conxian-Labs may operate managed Nexus nodes with availability and support commitments, but those commercial operations do not change proof validity or introduce a native token, staking asset, or protocol tokenomics.

This repository is licensed under AGPL-3.0-or-later, an OSI-approved open-source license. The Nexus core is free and open source; Conxian-Labs managed-node operations and enterprise modules are separately licensed commercial offerings and do not change proof validity or introduce a native token.

ISO 20022 parsing, API-key tenancy, commercial rate limits, and banking compliance orchestration belong to `conxian-gateway`. Multi-tenant deployment and SLA dashboards belong to `conxius-platform`. Hardware-backed signing belongs to `conxius-enclave-sdk`; Nexus consumes attested evidence and must not hold signing keys.

The ecosystem is Bitcoin L1 anchored and has no Conxian native token. References to assets on observed third-party networks describe external state and must not be interpreted as Conxian token issuance or staking.

## Purpose

Provide a verifiable synchronization, ordering, and proof layer for Conxian services. Nexus ensures authoritative off-chain state remains aligned with multi-chain activity across Tier 1 chain families (Bitcoin, EVM, Cosmos, Solana, Sui, Aptos) via cryptographic state root commitments (MMR) and multi-chain verification adapters.

## Status

**Active development (v0.4.23).** Capabilities have different evidence levels.
Treat a verifier as production-ready only when its implementation, conformance
fixtures, deployment configuration, and external review satisfy its documented
gate. The zkVM surface currently provides a fail-closed provider interface; it
does not yet ship an SP1 or RISC Zero verifier backend or public REST route.

## Audience

- **Infrastructure Operators:** Deploying high-availability synchronization and verification nodes.
- **Protocol Developers:** Building applications that require deterministic, cross-chain event feeds and state proofs.
- **Security Auditors:** Verifying the integrity of off-chain state commitments against L1 finality.

## Scope

This repository owns the universal chain verification implementation, multi-chain state normalization, and verifiable service interfaces. It is a core protocol component.

## Governance relation

Maintained by Conxian-Labs as public infrastructure. It provides the proof baseline for the Conxian Gateway and public application clients, maintaining strict boundary rules between observation and execution.

## Relationship to the Conxian stack

- **Public protocol:** Bitcoin-anchored verification contracts and evidence schemas
- **Middleware:** `conxian-gateway` (routing, ISO 20022, tenancy and compliance)
- **Libraries:** Nexus-owned protocol and compatibility primitives
- **Operations:** `conxius-platform` (managed deployment and SLA evidence)
- **Clients:** `conxius-wallet`

## Architecture

Nexus is designed as a modular "Glass Node" that provides a verifiable synchronization layer between Layer 1 blockchains and the Conxian ecosystem.

- **Verifiable Proofs**: Generates MMR state root commitments for off-chain state and executes cryptographic verifiers for zero-knowledge circuits (ZKCP), FROST threshold signatures, OP_CAT covenants, DLC oracle attestations, and x402 V2 settlement rails.
- **Multi-Chain Adapters**: Standardized normalization and cryptographic state verification for Bitcoin (UTXO, BitVM2, BitVM3 garbled circuits, Stacks/sBTC, Fedimint), EVM (Merkle Patricia Trie Keccak-256 root matching), Cosmos (Tendermint IBC SHA-256 header digests), Solana (Ed25519/slot verification), Sui (BCS transaction effects & Move objects), and Aptos (Jellyfish Merkle Tree sparse state proofs) (see [ADR-006](./docs/ADR-006_Tier1_Chain_Families.md) and [NIP-005](./docs/NIP-005_Real_MultiChain_Verification.md)).
- **Resilience & Storage**: Integrated SRL-1 recovery layer for Lightning Network reliability and Neon PostgreSQL IdempotencyStore transactional locks.

## Modules

- `nexus-sync`: Multi-chain ingestion and reorg handling (Bitcoin, EVM, Cosmos, Solana, Sui, Aptos).
- `nexus-state`: MMR state root commitments, IdempotencyStore Neon PostgreSQL transactional locking, and persistence.
- `nexus-executor`: Multi-chain protocol adapters (BitVM2, BitVM3, EVM MPT, Cosmos IBC, Solana, Sui, Aptos, Fedimint, Stacks/sBTC) and sequencing logic.
- `nexus-verification`: Cryptographic verifiers for FROST Threshold Signatures (CON-1302), OP_CAT Covenants (CON-1303), ZKCP Pre-Image Circuits (CON-1313), DLC Oracle Attestations (CON-803), and x402 V2 Settlement Rails (CON-804).
- `nexus-safety`: Drift monitoring, Hardware Enclave Attestation verification (Hole 2.1), and SRL-1 resilience layer.
- `api`: REST and gRPC surfaces for multi-chain proofs, settlement verification, identity resolution, and event feeds.

## Documentation

Comprehensive documentation is available at [docs.conxian-labs.com/nexus](https://docs.conxian-labs.com/nexus) (GitHub Pages route).

- [Operator Guide](./docs/PRD.md)
- [Architecture and ownership boundary](./docs/ARCHITECTURE.md)
- [API Reference](./docs/openapi.yaml)
- [Security Model](./SECURITY.md)
- [Observability & Runbooks](./docs/remediation/OBSERVABILITY_RUNBOOK.md)
- [Issue & Project Management Framework](./docs/NEXUS_ISSUE_PROJECT_MANAGEMENT.md)
- [Production Enablement Research](./docs/PRODUCTION_ENABLEMENT_RESEARCH_2026-09-11.md)

## Getting started

### Prerequisites

- Docker and Docker Compose
- Rust 1.100.0 (MSRV), PostgreSQL 15, and Redis 7

### Setup & Local Development

1.  **Environment Configuration**:
    Copy the example environment file and configure your secrets:
    ```bash
    cp .env.example .env
    ```
    *Note: Ensure `DATABASE_URL` and `REDIS_URL` are correctly set for your local or docker environment.*

    The Oracle worker is disabled by default. Enabling it with `ORACLE_ENABLED=1`
    also requires `ORACLE_ENDPOINT_URL`, `ORACLE_CONTRACT_PRINCIPAL`, and a signer
    in `CONXIAN_PRIVATE_KEY_HEX` (or the legacy `NEXUS_PRIVATE_KEY` alias). Nexus
    refuses to start the Oracle worker without that signer; it never generates an
    ephemeral production key. Other signing APIs likewise require an explicitly
    configured signer when invoked.

2.  **Database Migrations**:
    Nexus requires a PostgreSQL database. Apply migrations using `sqlx`:
    ```bash
    cargo install sqlx-cli --no-default-features --features postgres
    sqlx migrate run
    ```

3.  **Local Build & Test**:
    Build the workspace binaries and execute the unit and integration test suite:
    ```bash
    cargo build --workspace
    cargo test --workspace
    ```
    The replay conformance suites fail closed without an explicitly disposable
    PostgreSQL fixture, so a bare `cargo test` exits non-zero by design. That is
    the guard working, not a broken build. See
    [`docs/REPLAY_CONFORMANCE.md`](docs/REPLAY_CONFORMANCE.md) for the one-container
    fixture, the required role and the exact environment variables.

4.  **Running the Node**:
    Start the Nexus node directly using Cargo:
    ```bash
    cargo run
    ```

5.  **Verifying Service Health & Proof APIs**:
    Probe the local REST API server to verify node status and multi-chain verification endpoints:
    ```bash
    # Node health check
    curl -f http://localhost:8080/health

    # ZKCP Pre-Image Circuit Verification
    curl -X POST http://localhost:8080/v1/verify/zkcp \
      -H "Content-Type: application/json" \
      -d '{"proof": "...", "public_inputs": "..."}'

    # FROST Threshold Signature Verification
    curl -X POST http://localhost:8080/v1/verify/frost \
      -H "Content-Type: application/json" \
      -d '{"group_public_key": "...", "signature": "...", "message": "..."}'

    # BitVM3 Garbled Circuit Fraud Proof Verification
    curl -X POST http://localhost:8080/v1/verify/bitvm3 \
      -H "Content-Type: application/json" \
      -d '{"garbled_table_hash": "...", "wire_labels": [], "equivocation_proof": null}'

    # x402 V2 Settlement Payment Verification
    curl -X POST http://localhost:8080/v1/settlement/x402/verify \
      -H "Content-Type: application/json" \
      -d '{"payment_proof": "...", "amount_sats": 1000, "nonce": "..."}'
    ```

### Quick Start (Docker)

If you prefer using Docker, you can start the entire stack (including Postgres and Redis) with:

```bash
docker-compose up --build
```

For more detailed setup instructions, including production hardening, see the [Operator Guide](./docs/PRD.md).

## Policies & Release Guidance

- [Administrative workflow persistence and portable recovery boundary](./docs/ADMIN_WORKFLOW_PERSISTENCE.md)

- [CONTRIBUTING.md](./CONTRIBUTING.md)
- [SECURITY.md](./SECURITY.md)
- [SUPPORT.md](./SUPPORT.md)
- [RELEASE.md](./docs/RELEASE.md)
- [CHANGELOG.md](./CHANGELOG.md)
- [CODEOWNERS](./.github/CODEOWNERS)
- [REPO_OWNERSHIP.md](./docs/REPO_OWNERSHIP.md)
- [LICENSE](./LICENSE)

## Support Expectations & Escalation Matrix

As a sovereign, non-custodial infrastructure component, Conxian Nexus operates on a fail-closed model. Public support is community best-effort with **no guaranteed response or resolution SLA**. The targets below are non-binding maintainer guidelines; commercial commitments exist only under a signed B2B agreement.

| Severity Level | Definition | Target Acknowledgment | Target Resolution | Escalation Path |
|---|---|---|---|---|
| **L3 - Critical** | Network downtime, TEE/Enclave attestation failures, or potential security vulnerabilities. | 3 business days | Best effort; target advisory within 10 business days. | Email to `security@conxian-labs.com` / PGP-encrypted dispatch to lead maintainers. |
| **L2 - Major** | Multi-chain adapter synchronization drift (> 2 blocks) triggering Safety Mode, or SRL-1 payment recovery blocks. | 5 business days | Best effort; target within 20 business days. | Technical Issue template on GitHub / routing via `@Conxian/security-team`. |
| **L1 - Minor** | Local configuration, documentation ambiguity, non-breaking CLI issues, or API telemetry updates. | 10 business days | Roadmap dependent; no fixed date. | General Support template on GitHub / routing to community maintainers. |

All issues are routed and prioritized according to the administrative registry in [CODEOWNERS](./.github/CODEOWNERS). Technical compliance is managed under the policies described in [CONTRIBUTING.md](./CONTRIBUTING.md) and [SECURITY.md](./SECURITY.md).

## Contact

- Support: [support@conxian-labs.com](mailto:support@conxian-labs.com) (See [SUPPORT.md](./SUPPORT.md) for details)
- Security: [security@conxian-labs.com](mailto:security@conxian-labs.com) (See [SECURITY.md](./SECURITY.md) for details)

## License

AGPL-3.0-or-later (GNU Affero General Public License v3.0 or later). See `LICENSE` for the full text. Nexus core is open source under AGPL-3.0-or-later; Conxian-Labs managed-node deployments and enterprise modules remain separately licensed commercial offerings.
