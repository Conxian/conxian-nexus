# Stale-claim audit — conxian-nexus (session 3 of 16)

> **Date:** 2026-12-20 | **Commit:** `18bacbc` | **Method:** current-facing docs vs code
> **Scope:** README, SECURITY, SUPPORT, ARCHITECTURE, `docs/RELEASE.md`,
> `docs/GAP_ANALYSIS.md`, `docs/PRD.md`, AGENTS
> **Excluded by design:** `CHANGELOG.md` history, `docs/v0.4.18_PREP.md`, dated
> version-history sections in AGENTS.

## Verdicts

| # | Claim | Source | Evidence | Verdict | Action |
|:--|:---|:---|:---|:---|:---|
| 1 | "Active development (v0.4.23)" | README | `Cargo.toml` 0.5.0; `CHANGELOG.md` 0.5.0 (2026-12-17) | **Stale** | Fixed to v0.5.0 |
| 2 | "v0.4.x supported; < v0.4 EOL" | SECURITY | 0.5.0 | **Stale** | Fixed to v0.5.x / < v0.5 |
| 3 | Release examples `0.4.23` / `v0.4.23` | `docs/RELEASE.md` | 0.5.0 | Stale example | Fixed to 0.5.0 |
| 4 | Gap analysis "(v0.4.23)" | `docs/GAP_ANALYSIS.md` | 0.5.0 | Snapshot | Annotated as historical |
| 5 | Endpoints `/v1/verify/zkcp`, `/frost`, `/bitvm3`, `/v1/settlement/x402/verify` | README | `src/api/rest.rs:1150-1156`; `src/api/settlement.rs:484` | Accurate | — |
| 6 | "zkVM fail-closed; no SP1/RISC Zero backend or REST route" | README | `src/verification/zkvm.rs` `BackendUnavailable` | Accurate | — |
| 7 | MSRV 1.100.0 | README | `rust-toolchain.toml:2` | Accurate | — |
| 8 | `.env.example`, `docs/openapi.yaml`, observability runbook, production research | README links | All exist | Accurate | — |
| 9 | AGPL-3.0-or-later | README | `LICENSE` AGPL v3 | Accurate | — |
| 10 | "lib-conxian-core ≥ v0.3.3" | AGENTS | Not verified this session | Unverified | Check in core session |
| 11 | Platform AGENTS pins nexus at v0.4.23 | `conxius-platform` AGENTS | Nexus is 0.5.0 | **Stale (cross-repo)** | Fixed in platform PR #1918 |

## Fixed in this PR

- README: status version → v0.5.0.
- SECURITY: supported versions → v0.5.x, `< v0.5` EOL.
- `docs/RELEASE.md`: examples → 0.5.0.
- `docs/GAP_ANALYSIS.md`: marked as a v0.4.23 historical snapshot.

## Unverifiable without runtime

- Live chain connections and production-qualified verification — need providers and
  deployment-bound evidence.
- Managed-node availability/SLA — commercial.

## Tag verification (2026-12-20)

- Source `Cargo.toml` is `0.5.0`; the latest existing tag is **v0.4.23**. SECURITY now lists
  `main` (0.5.0, tag pending) and `v0.4.23` as supported instead of claiming a `v0.5.x` release.

## Next session

`conxius-enclave-sdk` (L3 enclave). Then `conxius-wallet`, `conxian_market`,
`lib-conxian-core`, `conxian-business`, the three sites, `.github`, `.github-private`,
`conxian-tenant0-access`, `dual-spiral-research-extension`, `governance-provider`.
