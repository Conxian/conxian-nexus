# ITIL5 working framework — conxian-nexus

**Adopted:** 2026-12-13 · **Owner:** `conxian-labs-operations` ·
**Canonical model:** `conxian-business/docs/ITIL_OPERATING_MODEL.md` (access-gated) ·
**Local issue procedure:** [`../NEXUS_ISSUE_PROJECT_MANAGEMENT.md`](../NEXUS_ISSUE_PROJECT_MANAGEMENT.md) ·
**Scope:** the Nexus observation, proof and state-commitment surface owned by this repository.

This file records how the organization's ITIL (Version 5) aligned operating model applies in
`conxian-nexus`. It is a local implementation note, not a second canonical policy and not a claim
of ITIL certification or conformity. The full model, incident policy, SOP register and service
registry live in the access-gated business repository. Public artifacts here are sanitized: no
customer data, secrets, contracts, payment records or exploit detail.

Nexus observes and proves. It does not execute. An issue that asks Nexus to sign, settle, custody
or take an execution decision is out of scope by boundary rule, not by backlog order.

---

## 1. Service scope

The canonical service record is `ops/service-registry.json` in the business repository. The
public-safe view is [`SERVICE_CATALOGUE.md`](SERVICE_CATALOGUE.md).

| Service | Role | Criticality | Public health | SLO target | Runbook |
|---|---|---|---|---|---|
| `nexus-api` | REST + gRPC proof, event-feed, identity, settlement, ZKML and DLC surfaces | critical | `/health`, gRPC health | 99.5% availability | [`NEXUS_DEPLOY_ROLLBACK_RUNBOOK.md`](NEXUS_DEPLOY_ROLLBACK_RUNBOOK.md) |
| `nexus-sync` | Multi-chain ingestion and reorg handling (BTC/EVM/Cosmos) | critical | dependency of `nexus-api` health | see registry | [`NEXUS_DEPLOY_ROLLBACK_RUNBOOK.md`](NEXUS_DEPLOY_ROLLBACK_RUNBOOK.md) |
| `nexus-state` | MMR state-root commitments and persistence (Redis + PostgreSQL) | critical | dependency of `nexus-api` health | see registry | [`NEXUS_DEPLOY_ROLLBACK_RUNBOOK.md`](NEXUS_DEPLOY_ROLLBACK_RUNBOOK.md) |
| `nexus-executor` | Protocol adapters (BitVM2/3, RGB, Stacks, Lightning, Fedimint, EVM, Cosmos) | high | adapter health through `nexus-api` | see registry | [`NEXUS_DEPLOY_ROLLBACK_RUNBOOK.md`](NEXUS_DEPLOY_ROLLBACK_RUNBOOK.md) |
| `nexus-safety` | Drift monitoring and the SRL-1 Lightning resilience layer | high | safety mode in `/health` | see registry | [`NEXUS_DEPLOY_ROLLBACK_RUNBOOK.md`](NEXUS_DEPLOY_ROLLBACK_RUNBOOK.md) |

The SLO is a declared target until an independent measurement window exists. A healthy endpoint is
not a measured SLO, and a merged fix is not a deployed fix.

---

## 2. Phased adoption

| Phase | Outcome | Artifact in this repo | State |
|---|---|---|---|
| 0. Baseline | Service record, owner, SLO, dependencies | `SERVICE_CATALOGUE.md` + private registry | done |
| 1. Intake | Every work item has an outcome, owner, priority and evidence | `.github/ISSUE_TEMPLATE/*` | this change |
| 2. Change | Every material change has type, risk, rollback and verification | `PULL_REQUEST_TEMPLATE.md`, `change.yml` | this change |
| 3. Operate | Incident, problem and service-request routes plus a runbook | `incident.yml`, `problem.yml`, `service_request.yml`, runbook | this change |
| 4. Improve | Improvement and risk records; measurement definitions | `improvement.yml`, `risk.yml`, §6 | this change |
| 5. Assure | Guards that fail if the working layer drifts | `scripts/verify_itil5_framework.py` | this change |
| 6. Org rollout | Reuse the same templates and guards in the other repositories | sibling repositories | planned |

"Implemented" means the artifact exists and its guard passes. It does not mean the practice has
been exercised in production; record that separately as evidence.

---

## 3. Work intake

Use the issue forms:

| Template | Prefix | Labels |
|---|---|---|
| Incident | `[incident] ...` | `type:incident`, `state:intake`, `evidence:required` |
| Problem | `[problem] ...` | `type:problem`, `state:intake`, `evidence:required` |
| Change | `[change] ...` | `type:change`, `state:intake`, `evidence:required` |
| Service request | `[request] ...` | `type:service-request`, `state:intake` |
| Improvement | `[improvement] ...` | `type:improvement`, `state:intake` |
| Risk | `[risk] ...` | `type:risk`, `state:intake` |

Every issue states: outcome and measurable acceptance; priority `P0`–`P3`; accountable owner (role
or handle); current verified state; dependencies; bounded next action; privacy class; evidence link
or opaque restricted reference.

State vocabulary: `state:intake` → `state:qualified` → `state:planned` → `state:in-progress` →
`state:verification` → `state:accepted`, with `state:blocked` for an external dependency. Evidence
vocabulary: `evidence:required`, `evidence:verified`, `evidence:restricted`.

A Nexus issue that claims cryptographic or custody evidence must name the artefact: a state root,
a signature, a conformance transcript or a provider read-back. A prefix check, a hash comparison
without a trusted root, or caller-supplied threshold metadata is not cryptographic evidence.

---

## 4. Change enablement

| Type | Examples | Route | Approval |
|---|---|---|---|
| Standard | docs, tests, dependency bumps, copy fixes | feature -> `dev` -> `staged` -> `main` | required checks + CODEOWNERS |
| Normal | adapter behaviour, API contract, schema, workflow | feature -> `dev` -> `staged` -> `main` | required checks + independent review |
| Emergency | incident mitigation, rollback, security fix | hotfix -> `main`, or fast-track through `dev` | incident commander + owner; retrospective |

Every PR records: change type, service(s) affected, risk and blast radius, rollback, verification
evidence, and the linked issue. The promotion gate (`Enforce branch promotion rules`) is the
machine control; the PR record is the human-readable change record.

State distinctions are mandatory: merged is not deployed; deployed is not healthy; healthy is not
useful; a probe response is not a capability; source presence is not a supported chain.

---

## 5. Operate

- **Incident:** declare, triage against a live probe, set severity, mitigate, communicate, resolve
  only when health, status and the originating alert clear, then review SEV1/SEV2.
- **Problem:** root cause, corrective action, regression test, known-error entry.
- **Service request:** requester, authorization, fulfilment, verification, closure.
- **Security:** do not open a public issue; use the private route in [`SECURITY.md`](../../SECURITY.md).
- **Runbook:** [`NEXUS_DEPLOY_ROLLBACK_RUNBOOK.md`](NEXUS_DEPLOY_ROLLBACK_RUNBOOK.md).

Severity summary (the full table is in the canonical incident policy):

| Severity | Impact | Acknowledgement | Review |
|---|---|---|---|
| SEV1 | critical service down or unsafe; proof or state-root integrity at risk; data loss; suspected breach | 1 business hour | required, <=10 business days |
| SEV2 | critical/high service materially degraded, no workaround | 4 business hours | required, <=10 business days |
| SEV3 | single capability or chain adapter degraded, workaround exists | 1 business day | optional |
| SEV4 | cosmetic or operational noise | next business day | no |

When in doubt, start one level higher.

---

## 6. Measure and improve

Establish a baseline per service before setting targets. Nexus-relevant measures: proof request
success rate, state-root commitment freshness, reorg detection and recovery time, drift-triggered
safety-mode transitions, change lead time, failed-deployment recovery time, change fail rate and
security remediation age.

| Rhythm | What |
|---|---|
| Per change | issue -> PR -> exact-head evidence -> review -> promotion -> deploy/read-back |
| Daily | triage open issues/PRs, security advisories and failed checks |
| Weekly per repo | dependency-ordered PR/issue review, KB and deployment follow-through |
| Monthly | service metric review, SOP drift, improvement outcomes |
| Per SEV1/SEV2 | post-incident review within 10 business days |

A green check is not acceptance. Record actual run time, coverage, skipped checks and the resulting
actions.

---

## 7. Evidence boundary

Nexus is the proof layer, so its evidence rules are stricter than a normal service repository:

1. Bitcoin is the canonical trust root for universal-chain observation. An observation claim names
   the Bitcoin anchor it is bound to.
2. A state-root claim names the MMR root, the leaf set and the persistence backend it was read from.
3. A conformance claim names the environment, the fixture and the exact revision under test. A
   skipped or absent database is recorded as skipped, never as passed.
4. Restricted evidence (provider credentials, customer identifiers, internal host detail) stays in
   the access-gated systems and is referenced by an opaque ID.
5. An agent may inspect, draft, implement, test and open PRs within standing authorization. An agent
   cannot self-approve, fabricate independent review or acceptance, or perform value-bearing signing,
   custody or production recovery.

---

## 8. Roles (RACI-lite)

| Role | Accountable for |
|---|---|
| Service Owner | service boundary, SLO, acceptance |
| Incident Commander | severity, mitigation, all-clear |
| Problem Owner | root cause, corrective action, known error |
| Change Owner | change record, risk, rollback, verification |
| Communications Lead | incident and status wording |
| Agent Operator | bounded automation within standing authorization |

One person may hold several roles.

---

## 9. Definition of done

An item is accepted only when all of the following are recorded on the issue:

1. The outcome and measurable acceptance from intake are met, or the issue is re-scoped with a
   reason.
2. The verification command or journey, its environment and its result are attached as evidence.
3. The change record (PR) links the issue, states the affected service, risk, rollback and
   verification, and was promoted through the policy route.
4. Documentation and the knowledge base are updated where behaviour changed.
5. Residual risk, follow-up work and the evidence locator are stated; restricted evidence is named
   by opaque reference only.
