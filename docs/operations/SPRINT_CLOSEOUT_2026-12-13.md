# Sprint close — 2026-12-13

Sprint record for the ITIL5 adoption sprint, written at close. It covers every open
issue in the fourteen active repositories: 224 issues read, each with its ITIL state,
type, priority and the merged pull requests that reference it.

Method: for every open issue the timeline was read for cross-referenced pull requests,
and each pull request was checked for a merge date inside the sprint window. A merged
reference proves movement, never acceptance. Nothing was closed on the strength of a
merged pull request alone.

## What closed the sprint

- The ITIL5 working layer was written for `conxian-nexus` and replicated to twelve more
  repositories, with a guard (`scripts/verify_itil5_framework.py`) that fails when the
  layer drifts. Thirteen pull requests were opened, one per repository. Eleven merged
  before the close: `conxian-nexus` #813, `conxian-gateway` #1482, `lib-conxian-core`
  #742, `conxius-enclave-sdk` #977, `conxius-wallet` #1317, `conxian_market` #490,
  `conxian-org-site` #69, `.github` #124, `conxian-tenant0-access` #79,
  `conxian.github.io` #25 and `.github-private` #215. Two remain: `conxius-platform`
  #1869 (blocked) and `conxian-business` #2697 (open).
- 62 open issues carry a pull request merged inside the sprint window. Each one received
  a sprint-close comment naming those pull requests and the next action.
- Every repository anchor issue received a closeout comment with its open-issue tally,
  its moved issues, its verification queue and its blocked set.

## Open issues at close

| Repository | Open | intake | qualified | planned | in-progress | verification | blocked | accepted |
|---|---|---|---|---|---|---|---|---|
| `conxian-business` | 98 | 1 | 46 | 25 | 20 | 1 | 5 | 0 |
| `conxian-gateway` | 33 | 0 | 15 | 1 | 3 | 6 | 8 | 0 |
| `conxius-platform` | 21 | 0 | 10 | 11 | 0 | 0 | 0 | 0 |
| `conxius-enclave-sdk` | 15 | 5 | 10 | 0 | 0 | 0 | 0 | 0 |
| `conxian_market` | 10 | 0 | 3 | 2 | 1 | 0 | 4 | 0 |
| `.github` | 10 | 0 | 7 | 0 | 0 | 0 | 3 | 0 |
| `conxius-wallet` | 9 | 0 | 5 | 1 | 1 | 1 | 1 | 0 |
| `.github-private` | 8 | 6 | 0 | 1 | 1 | 0 | 0 | 0 |
| `conxian-nexus` | 6 | 0 | 3 | 0 | 0 | 2 | 1 | 0 |
| `lib-conxian-core` | 5 | 0 | 2 | 0 | 1 | 0 | 1 | 1 |
| `conxian-labs-site` | 5 | 1 | 1 | 2 | 0 | 0 | 1 | 0 |
| `conxian-org-site` | 2 | 0 | 0 | 1 | 1 | 0 | 0 | 0 |
| `conxian-tenant0-access` | 1 | 0 | 0 | 0 | 0 | 0 | 1 | 0 |
| `conxian.github.io` | 1 | 1 | 0 | 0 | 0 | 0 | 0 | 0 |
| **Total** | **224** | **14** | **102** | **44** | **28** | **10** | **25** | **1** |

By type: change 95, governance 37, research 22, strategy 18, finance 17, ops 13,
risk 12, problem 6, incident 2, sales 2.
By priority: P0 41, P1 77, P2 68, P3 38.

## Verification queue

Ten issues wait on acceptance evidence, not on code: `conxian-nexus` #439 and #520;
`conxian-gateway` #729, #961, #963, #964, #1196 and #1396; `conxius-wallet` #1120;
`conxian-business` #2557. `lib-conxian-core` #440 is the accepted baseline. Each closes
when the evidence named in its own acceptance criteria is attached. A merged pull
request is not that evidence.

## Blocked, with the cause

| Issue | Cause |
|---|---|
| `conxian-gateway` #466, #768 | ZSE provisioning and the LNbits invoice backend are not deployed |
| `conxian-gateway` #1232 | Lightning invoice backend returns HTTP 520 |
| `conxian-gateway` #500 | Institutional custody account not available |
| `conxian-gateway` #962, #975, #1299 | sBTC peg execution, protocol-fee settlement and the DLC bond need funded mainnet rails |
| `conxian-gateway` #1072 | Bitflow venue admission record outstanding |
| `lib-conxian-core` #716 | Taproot MAST work needs a signing surface that does not exist yet |
| `conxius-wallet` #1121 | Five hardware-surface providers return synthetic data; no device farm |
| `conxian_market` #159, #360, #363, #364 | Testnet deployer identity and a funded treasury multisig |
| `.github` #43, #47, #53 | Organisation settings need an owner with admin rights |
| `conxian-business` #2423, #1592 | Credential rotation and org 2FA need the account owner |
| `conxian-business` #2556 | OCI A1.Flex capacity unavailable in `af-johannesburg-1` |
| `conxian-business` #2304, #2411 | Fleet dependency consolidation and code-scanning dismissals need repository admin |
| `conxian-tenant0-access` #37 | Vault machine identity and auto-promotion credential |
| `conxian-labs-site` #407 | Zero inbound Lightning liquidity |

## Pre-existing CI failures found at close

These were failing before the ITIL5 work and are not regressions from it.

| Workflow | Cause | Fixable in code |
|---|---|---|
| `conxius-wallet` / `android-release.yml` | Release audit gate blocks on `GHSA-848j-6mx2-7j84`, whose exception is `pending`. The upgrade path is exhausted: npm's newest `elliptic` is 6.6.1, the version the advisory marks vulnerable, and the `>=6.6.2` range it lists has never been published. Wallet PR #1320 takes every other dependency to latest and still leaves this gate red | Needs a security decision |
| `lib-conxian-core` / `release-standard.yml` | "Create or update GitHub Release" exits 1 for `v0.3.3` | To investigate |
| `conxius-enclave-sdk` / `WASM Runtime Evidence` | Runner disk corruption (`dpkg ... Input/output error`) while installing Chromium | Runner repair |
| `conxius-platform` / `ci.yml` | Startup failure with zero jobs on push; the same shape as the billing gate recorded in `conxian-business` | Billing or runner |
| `conxian-org-site` / `deploy.yml` | DigitalOcean returns 403; the account is locked | Account unlock |
| `conxian-tenant0-access` / `tenant0 scorecard`, `vault health` | `cloudflared` install and vault reachability on the self-hosted runner | Infrastructure |
| `.github-private` / `Code Quality`, `Governance & Alignment` | `Analyze (python)`, `pages-build-check`, `verify-sync` and `json-lint` fail without a usable log | To investigate |
| `conxian-business` / `project-status-drift.yml` | Fails on `dev` as well as on the ITIL5 branch | To investigate |

## Carryover into the next sprint

1. Merge or reject the two remaining ITIL5 pull requests (`conxius-platform` #1869,
   `conxian-business` #2697).
2. Clear the verification queue with real evidence, starting with the gateway adapters.
3. Decide the `GHSA-848j-6mx2-7j84` exception so `conxius-wallet` releases again.
4. Repair or retire the workflows in the pre-existing failure table; each is either a
   runner fault, an account lock or an owner decision, and none should stay red.
5. Give every blocked issue a named owner and a retry date.

## State refresh — 2026-12-13T22:15Z

Read after the sprint close, against the live API.

- Eleven of the thirteen ITIL5 pull requests merged between 21:34Z and 21:46Z. Two are
  still open: `conxius-platform` #1869 (blocked) and `conxian-business` #2697.
- The only failing check on the merged pull requests is `Enforce branch promotion rules`,
  which reports that a feature branch has not been promoted; it is the policy job doing
  its job, not a regression.
- The wallet was upgraded end to end (`conxius-wallet` #1320): thirteen in-range updates
  plus `rollup` 4.71.0, `pnpm outdated` empty, 667 tests green, lint clean, typecheck on
  TypeScript 6 and 7, production build in 28.6s. The `pnpm` toolchain pin stays at
  12.21.0 because it is owner-approved and asserted by
  `tests/ci/toolchain-version.test.mjs`.
- The wallet release gate still fails, and no upgrade can change that:
  `Release approval missing for GHSA-848j-6mx2-7j84: exception status is pending.` The
  advisory has no patched release to adopt. Clearing it is an approval decision on the
  existing exception record, not an engineering task.
