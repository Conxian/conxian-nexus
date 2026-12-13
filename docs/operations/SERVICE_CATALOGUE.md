# Service catalogue — conxian-nexus (public-safe view)

**Owner:** `conxian-labs-operations` · **Last verified:** 2026-12-13 ·
**Canonical record:** `ops/service-registry.json` in the access-gated business repository.

This is the public-safe view of the services this repository operates. It names boundaries and
declared targets only. It does not publish credentials, host detail, customer data or internal
topology.

| Service | Role | Criticality | Health signal | Declared SLO | Runbook |
|---|---|---|---|---|---|
| `nexus-api` | REST + gRPC surfaces for proofs, event feeds, identity, settlement, ZKML and DLC | critical | `GET /health`, gRPC health service | 99.5% availability | [`NEXUS_DEPLOY_ROLLBACK_RUNBOOK.md`](NEXUS_DEPLOY_ROLLBACK_RUNBOOK.md) |
| `nexus-sync` | Multi-chain ingestion and reorg handling for BTC, EVM and Cosmos families | critical | reflected in `nexus-api` health and sync metrics | see registry | [`NEXUS_DEPLOY_ROLLBACK_RUNBOOK.md`](NEXUS_DEPLOY_ROLLBACK_RUNBOOK.md) |
| `nexus-state` | MMR state-root commitments and persistence over Redis and PostgreSQL | critical | reflected in `nexus-api` health and state-root reads | see registry | [`NEXUS_DEPLOY_ROLLBACK_RUNBOOK.md`](NEXUS_DEPLOY_ROLLBACK_RUNBOOK.md) |
| `nexus-executor` | Observation and proof adapters: BitVM2/3, RGB, Stacks, Lightning, Fedimint, EVM, Cosmos | high | adapter status through `nexus-api` | see registry | [`NEXUS_DEPLOY_ROLLBACK_RUNBOOK.md`](NEXUS_DEPLOY_ROLLBACK_RUNBOOK.md) |
| `nexus-safety` | Drift monitoring and the SRL-1 Lightning resilience layer | high | safety mode in `/health` | see registry | [`NEXUS_DEPLOY_ROLLBACK_RUNBOOK.md`](NEXUS_DEPLOY_ROLLBACK_RUNBOOK.md) |

## Boundary

Nexus observes and proves; it does not execute. Execution, settlement and custody are the Gateway's
domain. A supported chain identifier is not a configured adapter, and a configured adapter is not a
production connection.

## SLO caveats

- The 99.5% target for `nexus-api` is a declared target. It is **not yet independently measured**
  over a complete window; uptime figures from the provider are inputs, not acceptance evidence.
- Dependency services inherit the `nexus-api` target until the registry records their own.
- A healthy endpoint proves the process answered. It does not prove the observation data is current,
  the state root is committed, or a proof verified against the canonical trust root.

## Dependencies

| Dependency | Role | Failure posture |
|---|---|---|
| PostgreSQL | MMR node persistence, replay conformance | fail closed; no state-root claim without a durable read |
| Redis | cache and coordination | degraded mode only where the code path documents it |
| Bitcoin RPC | canonical trust root for observation | observation claims are unavailable, not inferred |
| Upstream chain RPCs | EVM and Cosmos observation | adapter reports unverified, never guessed |
| Lightning node | SRL-1 resilience inputs | safety mode reports the degradation |
