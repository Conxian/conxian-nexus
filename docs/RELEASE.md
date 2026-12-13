# Conxian Nexus Release Governance Runbook

This document details the release process, versioning rules, governance sign-offs, and automated CI pipeline controls for releasing `conxian-nexus`.

## Versioning & Tagging Policy

- **Semantic Versioning**: Follow `MAJOR.MINOR.PATCH` (e.g., `0.4.23`).
- **Tag Format**: Release tags must follow `vMAJOR.MINOR.PATCH` (e.g., `v0.4.23`).
- **MSRV Alignment**: Releases require Rust 1.100.0 (MSRV) as specified in `Cargo.toml` and `.github/workflows/release.yml`.
- **Version Synchronization**: The version in `Cargo.toml`, `Cargo.lock`, and `CHANGELOG.md` must be identical prior to creating a release tag.

## Changelog Requirements

- Update `CHANGELOG.md` before creating a release tag.
- Add an explicit `## [X.Y.Z] - YYYY-MM-DD` section detailing:
  - `Added`: New endpoints, verifiers, or capabilities.
  - `Changed`: Upgraded dependencies, refactored interfaces, or documentation updates.
  - `Fixed`: Bug fixes or security hardings.

## Automated CI Release Pipeline

Releases are processed through the automated workflow in `.github/workflows/release.yml`:

| Stage | Name | Key Controls & Checks |
|-------|------|----------------------|
| **1** | **Hygiene & Contamination Guard** | Gitleaks secret scanning (v8.18.2 with SHA-256 validation), `verify_contamination_guard.py`, `check_production_boundary.sh`, and workflow YAML verification. |
| **2** | **Build, Test & Scoped Coverage** | Cargo workspace build/test execution under Rust 1.100.0; enforcing Lightning coverage (≥90%) and Bitcoin coverage (≥92%). |
| **3** | **Version Validation & Notes Extraction** | Ensures tag version matches `Cargo.toml` `version` field; parses release notes directly from `CHANGELOG.md`. |
| **4** | **Release License Compliance Gate** | Executes `scripts/run_license_compliance.sh` using pinned tools (`cargo-deny` 0.18.6, `cargo-about` 0.8.2, `cargo-cyclonedx` 0.5.7) to verify software licenses and generate SBOM/attestation artifacts in `target/compliance/`. |
| **5** | **Create GitHub Release (draft)** | Creates the release as a **draft** with extracted changelog notes and prerelease flags. Notes extraction fails the job when no matching `## [X.Y.Z]` section is found, so an empty release cannot be published silently. The draft stays mutable so assets can be attached. |
| **5b** | **Attach release assets and publish** | Builds the release binary, collects the SBOM/license artifacts, writes `SHA256SUMS`, uploads them to the draft, then publishes it. Publishing last is required when the repository enables immutable releases: assets cannot be added after publication. |
| **5c** | **Backfill existing release** | `workflow_dispatch` only: when the release already exists, refreshes its notes from `CHANGELOG.md`. If the release is mutable it also uploads binary, SBOM and checksums with `--clobber`; if it is immutable it updates the notes, emits a warning, and exits successfully. Immutable releases cannot accept assets after publication, so ship assets in a new version. |
| **6** | **crates.io publication (disabled by default)** | Nexus is not published to crates.io. The job only runs when the `PUBLISH_TO_CRATES_IO` repository variable is `true`; otherwise it is skipped entirely. The GitHub tag and release assets are the release identity. |
| **7** | **Generate SLSA Attestation** | Generates SLSA build provenance attestations for the compiled release binary (`./target/release/conxian-nexus`). Provenance lives in the GitHub attestation API; verify with `gh attestation verify`. |

## Release Step-by-Step Procedure

1. **Prepare Release Branch / PR**:
   - Verify all feature PRs are merged into `main`.
   - Update `Cargo.toml` and `Cargo.lock` version.
   - Update `CHANGELOG.md` with release version, date, and categorised notes.
   - Obtain required CODEOWNERS sign-off on release PR.

2. **Local Pre-Release Verification**:
   ```bash
   # 1. Clean build & test suite
   cargo build --workspace --locked
   cargo test --workspace --locked

   # 2. Production boundary & contamination checks
   python3 scripts/verify_contamination_guard.py
   ./scripts/check_production_boundary.sh
   python3 scripts/check_dependency_declarations.py
   ```

3. **Tag & Push Release**:
   ```bash
   git checkout main
   git pull origin main
   git tag -a vX.Y.Z -m "Release vX.Y.Z"
   git push origin vX.Y.Z
   ```

4. **Monitor Release Pipeline**:
   - Track workflow execution under GitHub Actions (`.github/workflows/release.yml`).
   - Confirm all 7 release stages pass successfully.

## Pre-Release Control Checklist

- [ ] Version in `Cargo.toml` matches tag `vX.Y.Z`.
- [ ] `CHANGELOG.md` contains an entry for `[X.Y.Z]` with matching date and notes.
- [ ] State-proof and synchronization adapters reviewed for multi-chain safety.
- [ ] Production storage boundary (remote authenticated Postgres/Redis) verified.
- [ ] No secrets, private operational data, or forbidden testnet keys introduced.
- [ ] CODEOWNERS review obtained for governance and release changes.
- [ ] GitHub Release, release assets/checksums, and SLSA attestation generated upon pipeline completion; crates.io publication is recorded as published or explicitly skipped.

## Rollback and recovery

Release tags are protected and must not be moved or deleted. If a published release is defective:

1. Stop promotion and mark the affected GitHub Release as a pre-release so it is not presented as current.
2. Cut a corrective patch `vX.Y.(Z+1)` from reviewed `main`; do not reuse the bad version.
3. Attach the binary, SBOM, checksums, and provenance to the corrective release.
4. For a running deployment, redeploy the last known-good image digest and verify `/health` and the affected endpoint before reopening traffic.
5. If a migration is implicated, follow the forward-fix or restore procedure in the relevant operations runbook; do not roll back the database schema blindly.
6. Record the incident, the last-known-good digest, the corrective tag, and the verification evidence in the release issue.

Owner: repository release owner. Verification: checksum and `gh attestation verify` on the corrective assets, plus the runtime health check for the deployed service.
