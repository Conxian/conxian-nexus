# Contributing to Conxian Nexus

Thank you for your interest in contributing!

## Development Process

1. Fork the repository.
2. Create a new branch for your feature or bugfix.
3. Ensure all tests pass.
4. Submit a Pull Request with a detailed description of changes.
5. **Auto-merge**: When all CI checks pass and required reviewers approve, your PR may be auto-merged.

## Auto-Merge

This repository has auto-merge enabled. Pull requests that meet the following conditions will be automatically merged:

- All required CI checks pass
- All required reviewers have approved
- No blocking reviews or unresolved threads

For Dependabot PRs, dependencies are grouped and auto-merged weekly when checks pass.

## Local Development

To set up your local environment for development:

1. **Environment**: Copy `.env.example` to `.env` and configure your local PostgreSQL and Redis connection strings.
2. **Database**: Run migrations using `sqlx-cli` or ensure your local Postgres matches the schema in `migrations/`:
   ```bash
   cargo install sqlx-cli --no-default-features --features postgres
   sqlx migrate run
   ```
3. **Build & Test**: Provision the explicitly disposable fixture in [Replay conformance](docs/REPLAY_CONFORMANCE.md) before running the workspace suite. Generic DATABASE_URL is never used by destructive conformance setup. Then run workspace compilation and test suites:
   ```bash
   cargo build --workspace
   cargo test --workspace
   ```
4. **Hygiene & Boundary Checks**: Run contamination guard, dependency checks, and production boundary checks:
   ```bash
   python3 scripts/verify_contamination_guard.py
   ./scripts/check_production_boundary.sh
   python3 scripts/check_dependency_declarations.py
   ```

## Running the full test suite

`cargo test --locked` alone fails on a clean checkout. Ten conformance tests
require a database they are allowed to destroy, and refuse to run without one:

```
CONFORMANCE_DATABASE_URL is required
```

That guard is deliberate — the tests drop and recreate schema. The fixture is
committed so nobody has to reverse engineer it:

```bash
./scripts/conformance_fixture.sh test        # start a throwaway database, test, tear down
./scripts/conformance_fixture.sh up          # leave it running
./scripts/conformance_fixture.sh env         # print the variables it exports
```

It uses the `conformance` service in `docker-compose.yml`, which is separate from
the application `postgres` service and listens on `127.0.0.1:5433`. If you
already have a disposable server, export the two variables from `env` and run
`./scripts/conformance_fixture.sh test-existing`.

`scripts/test_conformance_fixture.py` fails if the fixture and the tests drift
apart, so renaming a variable in `tests/support/conformance_database.rs` breaks
CI rather than a developer's afternoon.

## Coding Standards

- Follow standard Rust formatting (`cargo fmt`).
- Ensure all public functions have doc comments.
- Maintain high test coverage for new logic.
- **Do not commit secrets, private SSH/TLS keys, source code dumps, audit logs, session or agent tracking files (`.session/`), web build outputs (`.next/`, `dist/`, `build/`), temporary artifacts, or Python build/cache outputs** (`__pycache__`, `.pytest_cache`, `.coverage`). Check `.gitignore` and `.dockerignore` for current ignore patterns.

## Governance Support Routing

- For support and issue-routing guidance, use [SUPPORT.md](SUPPORT.md).
- For vulnerability handling, follow [SECURITY.md](SECURITY.md) and avoid public disclosure.

## Sensitive File Changes

Changes to governance-sensitive files require CODEOWNERS review:

- `CODEOWNERS`
- `SECURITY.md`
- `SUPPORT.md`
- `docs/RELEASE.md`
- `CHANGELOG.md`
- `.github/ISSUE_TEMPLATE/**`
- `.github/PULL_REQUEST_TEMPLATE*`
- `.github/workflows/**`
- `.github/release.yml`

## Contact

For operational questions (non-security), you can reach:

- Maintainer: [@botshelomokoka](https://github.com/botshelomokoka) (botshelo [at] conxian-labs.com)
- Shared inboxes: support [at] conxian-labs.com, info [at] conxian-labs.com, admin [at] conxian-labs.com

For security reports, follow [`SECURITY.md`](./SECURITY.md).

## Core Modules Update

- **NexusState**: Now uses a native Merkle Tree for verifiable state root tracking.
- **lib-conxian-core**: Enhanced with a full Wallet implementation (k256/ECDSA).
