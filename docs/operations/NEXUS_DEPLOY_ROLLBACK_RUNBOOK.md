# Nexus deploy and rollback runbook

**Service:** `nexus-api` and its dependencies · **Owner:** `conxian-labs-operations` ·
**Workflows:** [`.github/workflows/deploy.yml`](../../.github/workflows/deploy.yml),
[`.github/workflows/rollback.yml`](../../.github/workflows/rollback.yml) ·
**Related:** [`ITIL5_WORKING_FRAMEWORK.md`](ITIL5_WORKING_FRAMEWORK.md),
[`SERVICE_CATALOGUE.md`](SERVICE_CATALOGUE.md), [`../../docs/RELEASE.md`](../RELEASE.md).

This runbook covers the production surface `nexus.conxian.org` on DigitalOcean App Platform.
Deployment is dispatch-only until `DIGITAL_OCEAN_API_KEY` exists in the repository and one manual
run has been confirmed.

## 1. Preconditions

- The change is promoted through `feature -> dev -> staged -> main` and the promotion gate passed.
- `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo build --workspace --locked` and `cargo test --workspace --locked` are green on the exact
  head being deployed.
- The repository holds `DIGITAL_OCEAN_API_KEY` with App Platform deploy rights.
- The operator knows the current deployment id (App Platform -> app `conxian-nexus-v2` -> Activity).

## 2. Deploy

1. Run `Deploy to DigitalOcean App Platform` (`deploy.yml`) from `main` via **Run workflow**.
2. The workflow triggers a forced build, waits for the deployment to reach `ACTIVE`, then asserts
   the platform built `GITHUB_SHA` rather than merely accepting a 200.
3. It then checks:
   - `https://nexus.conxian.org/health` returns `status: ok` and `service: conxian-nexus`;
   - `/v1/proof/manifest` reports healthy with `proof_routes`;
   - `/v1/capabilities` identifies `Conxian/conxian-nexus`;
   - the documented not-implemented routes still fail closed with HTTP `501` and
     `error: not_implemented`.
4. The run publishes a deployment manifest to the `deployment-manifests` branch. That manifest is
   the deployment evidence; a green workflow without it is incomplete.

Record on the change issue: workflow run URL, deployment id, built commit, `/health` body and the
manifest path.

## 3. Verify after deploy

| Check | Command / URL | Pass condition |
|---|---|---|
| Process health | `curl -sS https://nexus.conxian.org/health` | `status: ok`, `service: conxian-nexus` |
| gRPC health | gRPC health service on the deployed endpoint | `SERVING` |
| Proof surface | `curl -sS https://nexus.conxian.org/v1/proof/manifest` | `health.status: ok`, `proof_routes` present |
| Capability identity | `curl -sS https://nexus.conxian.org/v1/capabilities` | repository identity matches |
| Deployment evidence | `deployment-manifests` branch | manifest for this run and commit |

A 200 proves a process answered. It does not prove observation freshness, a committed state root,
or a verified proof. Those claims need their own evidence.

## 4. Rollback

1. Open **Actions -> Rollback -> Run workflow**.
2. Leave `deployment-id` empty to target the deployment the active one replaced, or pass a specific
   deployment id.
3. Leave `pin` false unless the rollback must block later deploys. A pinned app stays on the rollback
   until the pin is committed or reverted.
4. The workflow rolls the `nexus` component back, checks out the rolled-back commit, verifies the
   live identity at `https://nexus.conxian.org/health`, and publishes a rollback manifest to
   `deployment-manifests`.

Record on the incident or change issue: rollback run URL, target and resulting deployment ids,
`/health` body and the rollback manifest.

## 5. Failure and escalation

- **Deployment ends `ERROR`, `CANCELED` or `SUPERSEDED`:** stop, roll back, and open an incident
  issue (`incident.yml`) with severity against the table in the framework doc.
- **Platform built the wrong commit:** treat as SEV2 until corrected; the deployment evidence is
  invalid even if `/health` is green.
- **Health or proof-surface journey fails after an `ACTIVE` deploy:** roll back first, diagnose
  second. Restore-over-root-cause is the default.
- **Missing `DIGITAL_OCEAN_API_KEY`:** the workflow fails closed by design. Do not fake a deployment
  record; record the blocked state on the issue.
- **Database or MMR persistence fault:** no state-root claim is made while persistence is unverified.
  Record the degraded capability explicitly.
