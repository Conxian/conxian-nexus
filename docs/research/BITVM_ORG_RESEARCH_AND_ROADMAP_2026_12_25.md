# BitVM across Conxian: connected evidence, real gaps, and the path to a verified state

**Date:** 2026-12-25
**Scope:** every Conxian repository, every BitVM knowledge-base document, every
tracking issue, plus live upstream sources and on-chain artefacts.
**Status of this document:** research and implementation plan. It does not
claim any new production capability, and it does not move any existing
capability to "production".

Supersedes the BitVM sections of `.github/docs/research/bitvm3-and-groth16-readiness.md`
(2026-07-22) and `conxian-gateway/docs/research/BITVM3_GAP_ANALYSIS_2026-08-06.md`
where they are contradicted below. Those documents' *evidence-gate framework* is
kept; their *upstream facts* and *cross-repo status table* are stale.

---

## 1. Why this document exists

BitVM work exists in seven repositories and is described in at least nine
documents that disagree with each other and, in several places, with the code.
The practical consequences are:

1. Two repositories implement BitVM proof verification on **different elliptic
   curves**, so their verdicts can never be composed.
2. The only circuit Nexus verifies is a **test fixture** whose constraint system
   is "public input equals a private copy". It does not encode a state
   transition, so a successful verification says nothing about the MMR root.
3. Two surfaces report **"fraud proven" / "verified" from values the caller
   supplied**, including one that returns `true` for essentially any 32-byte
   blob (Core `verify_subsegment_proof_checked`).
4. The upstream landscape moved: a **released, Apache-2.0, node-level BitVM3
   implementation** now exists (`GOATNetwork/bitvm2-node` v0.4.0, 2026-11-20),
   the reference garbled verifier now ships **three cut-and-choose protocols
   including the VSSS+adaptor-signature variant the BitVM3 paper uses**, and a
   mainnet bridge built on this family (**Citrea Clementine**) is live. The
   org's documents still say "no stable SDK exists; monitor only".
5. No artefact exists that can be checked **across** Gateway and Nexus, so
   "it verifies" is untestable end to end.

This document fixes the map, defines what "fully verified BitVM state" means as
a ladder of testable levels, and sequences the work.

---

## 2. Method and evidence classes

Everything below was verified on 2026-12-25 by reading source at a pinned
revision, querying the GitHub API, fetching the primary paper, or querying a
public block explorer. Each claim carries one of these classes, matching the
org's existing taxonomy:

| Class | Meaning |
| --- | --- |
| **Source-verified** | I read the file, commit, release, or paper at the stated ref. |
| **On-chain** | A public transaction is addressable on a named network. |
| **Local-code** | Behaviour established by reading Conxian source at `dev` HEAD. |
| **Upstream-reported** | The upstream project states it; I did not reproduce it. |
| **Unverified** | Could not confirm; not to be relied on. |

Repositories read at `dev`/`main` HEAD on 2026-12-25: `conxian-nexus`,
`conxian-gateway`, `lib-conxian-core`, `conxius-enclave-sdk`, `conxius-platform`,
`conxius-wallet`, `conxian-business`, `conxian_market`, `.github`,
`.github-private`.

---

## 3. Upstream ground truth

### 3.1 The four protocols are not interchangeable

| Name | What it actually is | On-chain cost evidence | Conxian boundary |
| --- | --- | --- | --- |
| **BitVM1** | Interactive bisection; deprecated in the official repo. | Historic. | Out of scope. |
| **BitVM2** | Chunked one-shot dispute; a Groth16 verifier is re-executed on-chain in script chunks. | Worst-case disputes "on the order of $16,000" and up to a full block (**source-verified**, BitVM3 paper §1–2.4). | This is what Clementine and the official `BitVM/BitVM` repo implement. |
| **BitVM3-core** | Garbled-circuit verification: the verifier is garbled off-chain; the chain only holds a hashlock that a challenger opens with the false-output label `L*`. | `Assert` ≈ 2.4 kvB (~$4), `Disprove` ≈ 93 vB (<$0.20), ≈1000× cheaper (**source-verified**, §8.1). | Not implemented anywhere in the org. |
| **BitVM3-bridge** | BitVM3-core + a variable-difficulty Bitcoin light client, for Ethereum-finality and rollup variants. | Total ≈ $9 (**source-verified**, abstract). | Not implemented anywhere in the org. |
| **BitVMX-CPU** | RISC-V execution trace + n-ary challenge-response. | Historical prototype. | Gateway has an isolated evaluator only. |

The single most important structural fact: **BitVM3 moved the cryptography
off-chain and left an on-chain hashlock**. The verifier that must run on Bitcoin
is no longer "a Groth16 verifier in script"; it is `OP_SHA256 <H(L*)> OP_EQUAL`
inside a Taproot leaf, with a relative timelock on the sibling path. Any Conxian
design that says "BitVM3 verification" but describes a pairing check on-chain is
describing BitVM2.

### 3.2 BitVM3-core mechanics that a verifier must reproduce

From the paper (§4.1, Tables 3–4; source-verified at `bitvm.org/bitvm3.pdf`):

- Setup: garble the circuit of the SNARK verifier; derive `(pk_GS, sk_GS)` from
  the garbling's encoding information; publish `GC`, decoding info `d`, `pk_GS`.
- `Assert` output is a Taproot output with two leaves:
  1. **Disprove leaf:** `Hashlock(H(L*))`, `L*` = output label decoding to `false`;
  2. **Timeout leaf:** relative timelock `t`, after which the prover claims.
- `Assert` witness carries `σ_GS`, an adaptor signature over the proof; the
  extractability property lets any challenger recover the garbled encoding of
  `π` and evaluate off-chain.
- `Disprove` spends the leaf with `L*` as its witness. That is the *entire*
  on-chain fraud proof. Nothing else about the circuit is on chain.
- Setup honesty is enforced out-of-band by **cut-and-choose** or by a
  **SNARK/STARK attesting correct garbling**. This is the part most likely to be
  skipped by an integration, and skipping it breaks soundness.

### 3.3 The garbled-circuit implementations that exist today

| Implementation | Verified state | Licence | Missing for our use |
| --- | --- | --- | --- |
| `BitVM/garbled-snark-verifier` | **Source-verified**: three runnable protocols — vanilla cut-and-choose, **soldering** (SP1 zkVM deltas), **VSSS + adaptor signatures** ("wide-label commitments for Bitcoin bridging"). Badges: 10.4B total / 2.7B non-free / 7.7B free gates. Last push 2026-03-12. No GitHub Release. | GPL-3.0-only | Open issues #80 (G1/G2 subgroup checks), #82 (gate hash may be unsuitable), #87 (garbling-table hash may be unsuitable), #76 (validate on-chain committed data), #48 (randomness in garbling mode). **These are soundness-relevant.** |
| `GOATNetwork/bitvm2-gc` | **Source-verified**: Groth16 and DV-SNARK verifiers; benchmarks 10,398,026,901 gates for the Groth16 circuit, 374 GB peak for the DV-SNARK variant, 136 s garbling on 32c/480 G. Last push 2026-11-24. | **No `LICENSE` file at root** (API reports `null`) | Licence artefact, release tag, independent reproduction. |
| `GOATNetwork/bitvm2-node` | **Source-verified**: `v0.4.0` released 2026-11-20, `LICENSE` = Apache-2.0, roles for Committee/Operator/Challenger/Watchtower/Verifier/Relayer, `transaction-graph.svg`, `circuits/`, TLA+ specs under `audit/tla`. **No third-party audit report in the repo.** | Apache-2.0 | Audit report; independent review of the presign graph. |
| `FairgateLabs/BitVMX-CPU` | **Source-verified**: latest release `v0.5.11` (2026-02-02), pushed 2026-12-17, Apache-2.0 metadata/README MIT conflict still present. | Unresolved | Vendor-blocking licence contradiction. |

**Decision-relevant:** `GOATNetwork/bitvm2-node` is the first upstream artefact
that clears the org's licence and release gates at once. It is still not
qualified — an audit report and an independent reproduction are missing — but
the old blanket "no stable SDK, monitor only" disposition is no longer accurate.

### 3.4 What is live on Bitcoin mainnet

| Artefact | What it is | Verified facts |
| --- | --- | --- |
| `75eb2ad4f22263440fc4ceb61c51b0bb77721661dbfbec961358520b04107ec3` | BitVMX interactive SNARK-verifier execution step. | **On-chain verified via mempool.space:** confirmed in block **853871**, block time **2024-07-25T06:51:10Z**, weight **11,832 WU**, 1 input, 1 output, **199 witness elements**, input spends a **P2TR** output (script-path). Upstream states the program **input was hardcoded** and the **memory-read challenge was still unimplemented** at publication. So: real mainnet execution of a verifier *step*, not a complete dispute protocol. |
| Citrea **Clementine** | Production BitVM2-family two-way peg BTC↔cBTC. | **Source-verified** in Citrea docs: 1-of-N honesty; operator bond ≈ **2 BTC**; `KickOff` → **1.5 day** challenge window → `NoChallenge`; payouts use `SIGHASH_SINGLE|ANYONECANPAY`; optimistic payout needs signers online within **12 hours**; a single proven fraudulent claim slashes the operator's whole round bond; **challenge-cost reimbursement is explicitly not deployed**. Deposits capped at **10 BTC** per transaction. "Mainnet is Live." |
| GOAT **BitVM3 testnet** | `bitvm3-testnet4.goat.network`, `bitvm2-node` v0.4.0. | **Source-verified** in GOAT docs: operator needs ~10,000 sats prepaid per graph, ≥50,000 sats at startup, ≥0.06 WGBTC staked on L2; watchtower needs ~4,000 sats per challenge; verifier is permissioned via allowlisted libp2p `PEER_ID`; graph states `Take-1` / `Disprove` / `Take-2`; node sizing 8 vCPU / 16 GiB / 500 GB, peak RAM ~15.26 GiB at `batch_size=100`; verifier storage drops to ~26 KB after peg-in while the operator retains ~6.4 GiB. Testnet only. |
| `bitvm.ai` | Not a bridge. | **Source-verified:** parked GoDaddy "Launching Soon" page. Any Conxian doc citing it as a bridge is wrong. |

### 3.5 The cost and resource envelope (do not plan without it)

- BitVM3 on-chain: `Assert` 2.4 kvB, `Disprove` 93 vB, ~$4 + <$0.20 at 2 sat/vB.
- Garbling one Groth16-verifier circuit: 2.7B non-free gates, **41.2 GB** of
  garbled tables, **353.7 s** to garble and **352.1 s** to evaluate on a
  16-thread Ryzen 7 7840U.
- Cut-and-choose (181, 7): **288.4 GB** storage and **3 h 24 min** setup, before
  VSSS label compression.
- The streaming implementations claim bounded RSS (<200 MB per garbling task)
  and much lower node RAM in practice (~15 GiB at batch 100 on GOAT), which is
  the difference between "runs in CI" and "runs on a node". Neither figure is a
  CI figure.

Any Conxian plan that puts garbling in a request path is wrong. Garbling belongs
to operators; Conxian observes and verifies verdicts.

---

## 4. What Conxian actually has today

### 4.1 Nexus (this repository)

| Surface | File | What it really does | Class |
| --- | --- | --- | --- |
| Canonical Groth16 envelope + pairing | `src/executor/bitvm_groth16.rs` | **Real** `Groth16::<Bn254>::verify_proof` over a 128-byte compressed proof, with strict decoders that consume every byte, canonical scalar check against the BN254 modulus, 12 ordered public inputs derived from named fields, domain-separated statement hash, and a startup-validated trusted VK registry keyed by `(schema, curve, circuit, vk_id)`. | Local-code (strong) |
| Runtime service | `src/executor/canonical_bitvm.rs` | Network check → trusted tip (Stacks `burn_block_height` or Bitcoin Core `getblockchaininfo`, both returning a *hash* as well as a height) → verification → immutable receipt → success. Audit failure prevents success. Idempotent receipt id = `H(statement_hash ‖ proof_digest)`. | Local-code (strong) |
| Persistence | `migrations/20260726000000_canonical_bitvm_receipts.sql` | `canonical_bitvm_receipts` with hex-length `CHECK`s, `UNIQUE(statement_hash, proof_digest)`, and no synthetic confidence columns. | Local-code |
| HTTP | `src/api/canonical_bitvm.rs` | `POST /v1/bitvm2/verify-state-transition` — 16 KiB body cap, unknown fields rejected, typed 400/409/413/422/501/503/500 policy. Legacy `/v1/bitvm2/verify-state-root` returns typed `501` and never deserialises. | Local-code |
| BitVM3 dispute | `src/executor/bitvm3.rs` | Two surfaces: (a) **new** `verify_core_dispute` — preimage check of the revealed false-output label against a **hashlock anchored from the operator's `Assert`**, authoritative; (b) legacy `verify_fraud_proof` — gate/wire-label inspection over caller-supplied values, now explicitly `authoritative: false`. | Local-code (this change) |

**What that means:** Nexus is the strongest BitVM surface in the org, and it is
stronger than its own documentation says. It verifies proofs; it does not
verify *a state transition*, and it does not verify *a bridge*.

### 4.2 Gateway

- `internal/engine/src/bitcoin/groth16_verifier.rs` defines the **canonical
  BN254 schema-v1 contract** — this is the reference Nexus implements
  (source-verified: matching domains `CONXIAN-GROTH16-*`, 32-byte big-endian
  scalars, `circuit_inputs ‖ commitment_high_128 ‖ commitment_low_128`).
- `bitvm_adapter.rs`: backend-neutral envelope parsing + injected verifier;
  **no pairing backend is wired**; `verify_state_proof` remains metadata-only.
- `bitvm3_adapter.rs`: registered `bitvm3` lane; `verify_state_proof` fails
  closed (typed unavailable), `get_latest_height` returns 0.
- `tools/bitvmx-eval/`: isolated BitVMX-CPU harness, outside the production
  dependency graph.

Gateway is therefore the **schema owner with no verifier**, which is exactly the
inverse of Nexus (**verifier, needs schema conformance proof**).

### 4.3 lib-conxian-core

`src/protocol/bitvmx.rs` implements a challenge state machine
(`Initialized → Challenged → Responded → TimedOut`) plus
`verify_subsegment_proof_checked`. That function is:

```rust
let expected_hash = SHA256("BITVMX-STEP-COMMITMENT" ‖ trace_commitment ‖ step_index ‖ proof[..32]);
Ok(expected_hash[0] != 0xFF)
```

This returns `true` for ~255 of 256 arbitrary 32-byte blobs. `respond()` gates
its state transition on this result, so Core's BitVMX "proof verification"
accepts almost anything. This is the caller-supplied-evidence anti-pattern the
org's own `AGENTS.md` forbids, and it is the single highest-severity code defect
found in this sweep.

Core also carries `BridgeSystem::Bitvm2` in `verifier.rs`, and the `BITVM`
capability is correctly `🔒 gated` in `.github-private/docs/CAPABILITY_GATES.md`
("Reviewed BitVM2 verifier + dispute backend").

### 4.4 conxius-enclave-sdk

- `src/protocol/bitvm2.rs`: typed, fail-closed boundary; observation ledger;
  challenge-window and forfeit types; **Groth16 verification is BLS12-381**
  behind a `groth16` feature, otherwise `VerificationUnavailable`.
- `src/protocol/bitvm.rs`: `BitVmSnarkValidator` → `BitVm2Groth16Verifier`.
- Consequence: **Enclave and Nexus cannot agree on a verdict for the same
  proof**, because BitVM2/BitVM3 upstream (and Gateway, and Nexus) are BN254 and
  Enclave is BLS12-381.

### 4.5 conxius-platform / conxius-wallet

- Platform `admin-dashboard/src/lib/support/bitvm.ts`, `bitvm3.ts` and
  `verifier-contract.ts`: renderer-side helpers; `verifier-contract.ts` is the
  one that carries the shared envelope shape. `attestations/bitvm/2026-12-12.json`
  exists as a checked-in attestation artefact.
- Wallet `services/bitvm.ts` + Android `BitVmManager.kt`: **always** return
  `unsupported`/`simulated`; no authoritative outcome is reachable. This is
  correct and deliberate (spec status RESEARCH / QUARANTINED).

These two are honest. They must stay consumers, never verifiers.

### 4.6 conxian_market

`openspec/changes/2026-10-19-bitvm3-verification-boundary/proposal.md` already
decided that caller metadata is not verification and that the BitVM3 path must
return unavailable. Consistent with the finding in §4.3 and §4.1.

---

## 5. The six root causes (the "dots")

**R1 — Curve split.** Nexus and Gateway: BN254. Enclave: BLS12-381. Upstream
BitVM2/BitVM3: BN254. One of these must move; upstream and the canonical schema
say Enclave is the one that is wrong. Until then, no verdict composes.

**R2 — Fixture circuit is not a state transition.** `tests/bitvm_groth16_contract_test.rs`
builds `PublicInputEqualityCircuit`, which constrains each public input to equal
a witness copy. A valid proof therefore authenticates *the 12 numbers*, not the
claim "next root = MMR append(prev root, these leaves)". Nexus's own
`docs/BITVM_GROTH16_CONTRACT.md` says so ("deterministic boundary fixture, **not**
a production transition circuit"). This is the single largest gap between
"verifies proofs" and "verified BitVM state".

**R3 — Self-referential anchors.** Where a verifier accepts the value it is
supposed to check from the same request, the verdict is a tautology:
Core `verify_subsegment_proof_checked`; Nexus legacy `verify_fraud_proof`
(gate table anchored by a commitment computed *from that table*); and per
Nexus #858, the EVM/Stacks/Sui/Aptos/Solana/Cosmos adapters. Fixed for the
Nexus BitVM3 *core* path in this change; the rest is #858 work.

**R4 — Stale upstream facts in the knowledge base.** `.github` and Gateway
research still assert "no stable BitVM3/BitVMX-GC SDK or release", "BitVMX-GC
closed source", "garbled-snark-verifier has no cut-and-choose protocols for
Bitcoin". All three are now false (§3.3). Also: Nexus #169 is closed but still
listed as an open gate; `docs/BITVM_GROTH16_STATE_TRANSITION_V1.md` documents a
**7-input** profile and circuit id `conxian-nexus-bitvm-state-transition-v1`
while the code implements **12 inputs** and
`conxian-nexus-state-transition-bn254-v1`; and
`docs/BITVM_GROTH16_CONTRACT.md` cites `examples/generate_bitvm_groth16_fixture.rs`,
a file that does not exist.

**R5 — No cross-repository conformance artefact.** Gateway owns the schema,
Nexus owns the verifier, and nothing proves they agree on one byte string. Both
documents list this as follow-up. Without it, "verified" is unfalsifiable.

**R6 — No protocol layer, anywhere.** No repository constructs `Assert` or
`Disprove` transactions, no repository tracks a challenge window on Bitcoin, no
repository does SPV inclusion, and no repository can answer "is this peg-out
reimbursement still challengeable?". Nexus observes; Gateway must prove and
coordinate. That layer does not exist. This is what "BitVM is not finished"
means operationally.

---

## 6. What "fully verified and working BitVM state" means

A ladder, each level with an acceptance test that can fail. Do not skip levels.

| Level | Claim | Acceptance test (must exist and pass in CI) |
| --- | --- | --- |
| **L0** | No false positives | Every verification surface returns a typed non-authoritative error for: missing anchor, caller-supplied anchor, mutated proof, wrong VK, wrong circuit, wrong network, expired statement, replayed divergent proof. |
| **L1** | A proof verifies against a *real* circuit | A circuit that actually constrains `next_root = f(prev_root, leaves)` under the witness commitment, with a reproducible setup and a published VK digest; positive vector + at least 6 negative mutations. |
| **L2** | Two implementations agree byte-for-byte | One JSON vector set (envelope, VK, proof, expected statement hash, expected receipt id) consumed by Gateway **and** Nexus **and** Enclave; any disagreement fails CI in all three repos. |
| **L3** | The anchored context is real | Proof anchored to a Bitcoin block hash the node obtained from its own tip or an anchored checkpoint; finality rule stated (N confirmations; competition window). Tested against a recorded mainnet fixture and against a reorg fixture. |
| **L4** | A dispute can be executed | A `Disprove` witness (false-output label) is produced from an operator `Assert` and validated against the anchored hashlock; the negative case (wrong label) is rejected; the timeout case (no dispute) is modelled. |
| **L5** | A bridge state is observable end to end | Given a live/recorded peg-in or peg-out graph, Nexus reports: graph state, challenge window remaining, bond at risk, and the evidence class for each; a proof that the operator's claim is unreimbursable is produced and independently re-checked. |

Nexus is now at **L0**, **L1 (relation)**, **L2 (Nexus side)** and **L3
(recorded anchor)**, with **L4 partial** (hashlock leaf exposed, execution not).
The qualifiers matter and are listed in section 11. L4/L5 cannot be reached from
this repository alone: they need Gateway.

**L2 update (2026-12-25):** Gateway now consumes the shared vector and reproduces
the published statement hash byte-for-byte, so L2 holds for two of the three named
implementations. Enclave remains. See section 11, "Step 5, half done".

---

## 7. Implementation plan

Ordered so that each phase produces a test that keeps the previous phase honest.
Effort is engineering days for one experienced Rust engineer with review.

### Phase 0 — Truth in surfaces (0.5 day, Nexus)

- [x] Separate BitVM3 observation from BitVM3-core dispute; add
      `verify_core_dispute` bound to an anchored `Assert` hashlock;
      `authoritative`/`evidence_class` on both verdicts. *(this change)*
- [x] Correct `docs/openapi.yaml` for `/v1/verify/bitvm3`.
- [ ] Reconcile `docs/BITVM_GROTH16_STATE_TRANSITION_V1.md` with the implemented
      12-input profile; delete the reference to the non-existent example.
- [ ] Add a `site-facts`-style guard so a document cannot describe a circuit id or
      public-input count that the code does not define.

### Phase 1 — L1: a real state-transition circuit (10–15 days, Nexus)

Build the circuit the docs already promise:

```text
public: prev_root[2], next_root[2], network, height, block_hash[2],
        expiry_flag, max_height, witness_commit[2]
private: leaves[n], leaf_count, mmr peaks/path material
constraints:
  (a) commit = H(leaves) matches witness_commit limbs;
  (b) MMR append(prev_root, leaves) == next_root (peaks rule from src/state/mod.rs:
      LEAF_TAG 0x00 / NODE_TAG 0x01 / ODD_TAG 0x02, no duplication of odd nodes);
  (c) block_hash is the hash at `height` on `network` (via the light-client relation
      or, initially, an authenticated commitment to it).
```

- [x] Relation implemented in `src/verification/state_transition_circuit.rs`
      (SHA-256 gadget, tagged MMR rules, commitment limb). *(this change)*
- [x] Positive equivalence test against `MMRFoundation` + four witness mutations.
- [x] Gated end-to-end Groth16 setup/prove/verify through the production verifier.
- [ ] VK/router parameterisation: the circuit's `prev_size` and batch shape are
      currently baked into one verification key; the registry must key VKs by
      `(prev_size, batch)` before this is production-usable.
- [ ] Reproducible setup script + published VK digest for the production shape.

Acceptance: reproducible setup script, VK digest published in-repo, ≥1 positive
and ≥8 negative vectors (mutated root, mutated commitment, inserted leaf,
reordered leaves, duplicated odd node, wrong network tag, height above tip,
expired). **Note the honest dependency:** `src/state/mod.rs` hashes are SHA-256
over tagged concatenations; a circuit reproducing them needs a SHA-256 gadget in
BN254, which is expensive but standard. If that proves too costly, the honest
alternative is to publish the digest of a canonicalised leaf list and prove
`next_root = H(commitment)` — weaker, and must be labelled as such.

### Phase 2 — L2: the conformance artefact (3–5 days, Gateway + Nexus)

- `vectors/groth16-state-transition-v1.json`: `schema_version`, `curve`,
  `circuit_id`, `vk_id`, `vk_b64`, `statement` (all named fields),
  `public_inputs`, `proof_b64`, `statement_hash`, `expected_receipt_id`,
  plus the matching negative vectors.
- Gateway test: parse + validate the envelope, assert statement hash and VK id.
- Nexus test: full `verify_and_persist` against a fake height provider, assert
  receipt id.
- Enclave test: same vector once the curve is reconciled (Phase 4).
- Generated by `examples/generate_bitvm_groth16_fixture.rs` (the file the
  contract doc already references) so the vector is reproducible, not hand-made.

Status: the vector and the Nexus consumer test exist (`vectors/groth16-state-transition-v1.json`,
`tests/groth16_conformance_vector_test.rs`, 8 negative mutations). The vector uses
hex, not base64, and the VK is published as hex too. Gateway and Enclave
consumption is still open, so L2 is satisfied in one repository out of three.

### Phase 3 — L3: anchor and finality (5 days, Nexus)

- Wire `BitcoinRpcTipProvider` / `StacksBitcoinHeightProvider` per network with
  an explicit confirmation policy; reject anchors newer than `tip - N`.
- [x] Record a mainnet fixture: block 853871 (hash, height, expiry) and a
      reorg fixture (same height, different hash).
      *(this change: `tests/bitcoin_anchor_binding_test.rs`, 5 tests)*
- [ ] Anchor the header inside the proof (public inputs 4..=9 are declared but
      not constrained by the transition circuit).
- Expose a `/health`-adjacent readiness probe: registry loaded?, height source
  reachable?, last verification age.

### Phase 4 — R1: reconcile the curve (2 days Enclave, 1 day Nexus)

- Enclave's earlier BLS12-381 boundary stays available for its own use, but any
  BitVM2/BitVM3 interop path must be BN254 and must consume the Phase 2 vectors.
- Do not delete BLS12-381 code; add BN254 and make the choice explicit in the
  envelope (`curve` is already a field).

### Phase 5 — R6/L4–L5: the dispute and bridge layer (20+ days, Gateway)

This is new construction, not repair. Minimum viable slice:

1. **Assert/Disprove builder** for BitVM3-core: Taproot output with
   `Hashlock(H(L*))` + relative timelock; `Disprove` spend with the label. Test
   on `bitcoin` regtest, with a script-level test asserting the hashlock matches
   Nexus's `verify_core_dispute` digest convention. Nexus now exposes the
   verifier side as `POST /v1/verify/bitvm3/disprove`; the builder is Gateway's.
2. **Assert anchoring**: on seeing an `Assert`, publish `(assert_txid, hashlock)`
   into Nexus's trust-anchor registry so `verify_core_dispute` becomes usable on
   real data. This is the join between Gateway and Nexus and is currently absent.
3. **Graph state machine** mirroring the operator/watchtower/verifier roles
   (GOAT's `Take-1`/`Disprove`/`Take-2`, or Clementine's
   `KickOff`/`Challenge`/`NoChallenge`), with the challenge window as a
   first-class, observable field.
4. **Operator bond accounting**: bond at risk, slashing condition, and the
   "one proven fraud slashes the round" rule.

Do not build a prover. Operators garble; Conxian verifies verdicts.

### Phase 6 — Optional: vendor a reference implementation behind a gate (10 days)

If Phase 5 needs a node to test against, pin `GOATNetwork/bitvm2-node@v0.4.0`
(Apache-2.0) **as a test harness only**, never as a production dependency, and
record: licence file, release digest, node sizing, and the absence of a
third-party audit. This keeps the org's evidence discipline while giving Phase 5
something real to talk to.

---

## 8. Corrections to apply outside this repository

| Location | Correction |
| --- | --- |
| `.github/docs/research/bitvm3-and-groth16-readiness.md` | "No stable SDK/release" is no longer accurate for the node layer (`bitvm2-node` v0.4.0). Add the three garbling protocols to the evidence table. |
| `conxian-gateway/docs/research/BITVM3_BITVMX_EVIDENCE_AND_TRIAGE_2026-07-22.md` | Same; add the mainnet transaction's verified facts (block 853871, 199 witness elements, hardcoded input caveat) and Clementine/GOAT as production/testnet datapoints. |
| `conxian-gateway/docs/research/BITVM3_GAP_ANALYSIS_2026-08-06.md` | The cross-repo gate table lists Nexus #169 as open; it is closed. Replace with the L0–L5 ladder. |
| `lib-conxian-core/src/protocol/bitvmx.rs` | Replace `expected_hash[0] != 0xFF` with a real check or return `Unsupported`. Not a documentation issue. |
| `conxius-enclave-sdk` | Record the BN254/BLS12-381 split as an explicit interop limitation until Phase 4. |
| `.github/docs/research/source-and-gap-map.md` | "BitVM3/Groth16 mock verifiers" as the Lane 3 blocker should name the fixture circuit, which is the actual blocker. |

---

## 9. Risks and non-claims

- **Cut-and-choose is the weak link.** A BitVM3 integration that accepts an
  operator's garbling without cut-and-choose or an attested garbling is unsound
  regardless of how clean the hashlock check is. Nexus's `verify_core_dispute`
  checks the *leaf*, not the *setup*. Settlement must not proceed on the leaf
  alone.
- **Open soundness issues upstream.** `garbled-snark-verifier` issues #80/#82/#87
  are about subgroup checks and gate/table hashes — i.e. exactly what makes a
  garbled verdict binding. Any adoption needs those resolved or independently
  compensated.
- **No audit anywhere in this chain.** None of `bitvm2-node`, `bitvm2-gc`, or
  `garbled-snark-verifier` publishes a third-party audit. "Released" is not
  "reviewed".
- **Committee liveness.** Per the paper, safety rests on one honest signer
  deleting their key, but liveness needs the committee for every new operator or
  deposit. A Conxian offering must state the liveness dependency.
- **This document claims no new capability.** Nexus still verifies a fixture
  circuit. The BitVM3 core dispute path is now honest about its evidence class;
  it is not a bridge.

---

## 10. Appendix — evidence log

Primary sources read or queried on 2026-12-25:

- `https://bitvm.org/bitvm3.pdf` — BitVM3: Efficient Bitcoin Bridges via Garbled
  Circuits (Woll, Alexopoulos, Aumayr, Avarikioti, Maffei, Tse). §2.4, §4.1–4.2,
  §5, §8, §10.
- `https://eprint.iacr.org/2026/933` — paper record (per org KB; not fetched here).
- `https://github.com/BitVM/BitVM` — README title "BitVM Bridge"; `DO NOT USE IN
  PRODUCTION`; Groth16 script "currently around 1 GB"; releases
  `v0.1.2-dev` (2025-12-16), `v0.1.1-dev`, `v0.1.0-alpha`; last push 2026-10-22.
- `https://github.com/BitVM/garbled-snark-verifier` — README (three protocols,
  half-gates, Free-XOR, streaming, Rust 1.90); badges 10.4B / 2.7B / 7.7B gates;
  open issues #80, #82, #87, #76, #48; GPL-3.0; no release; last push 2026-03-12.
- `https://github.com/GOATNetwork/bitvm2-gc` — Groth16 + DV-SNARK verifiers;
  10,398,026,901 gates; 374 GB peak; 136 s garbling; last push 2026-11-24;
  no root `LICENSE`.
- `https://github.com/GOATNetwork/bitvm2-node` — `v0.4.0` (2026-11-20),
  Apache-2.0, roles table, `audit/tla`, last push 2026-12-14.
- `https://docs.goat.network/docs/users/goat-bitvm3-user-guide` — testnet4,
  graph states, operator/verifier/watchtower requirements, node sizing.
- `https://docs.citrea.xyz/essentials/clementine-trust-minimized-bitcoin-bridge.md`,
  `https://docs.citrea.xyz/essentials/security-properties.md`,
  `https://docs.citrea.xyz/welcome/bridge-to-citrea.md` — Clementine parameters,
  10 BTC cap, "Mainnet is Live".
- `https://bitvmx.org/knowledge/a-new-era-for-bitcoin-successful-snark-proof-verification-with-bitvmx`
  — SNARK-verifier execution on mainnet, hardcoded input caveat, remaining
  challenges.
- `https://mempool.space/api/tx/75eb2ad4f22263440fc4ceb61c51b0bb77721661dbfbec961358520b04107ec3`
  — confirmation facts cited in §3.4.
- Conxian source at `dev`/`main` HEAD, files cited inline in §4.

---

## 11. What landed on 2026-12-25, and what did not

Every claim below is backed by a test in this repository that fails if the claim
stops being true. Nothing here is production-qualified.

### Landed

| Artefact | Evidence | Level |
| --- | --- | --- |
| `src/executor/bitvm3.rs`: `verify_core_dispute`, `authoritative`, `evidence_class`, `DisputeAssertion`, typed errors | 6 unit tests in the module | L0 / L4 (leaf) |
| `POST /v1/verify/bitvm3/disprove` + OpenAPI path and schemas | 2 REST tests | L4 (leaf) |
| `src/verification/state_transition_circuit.rs`: tagged SHA-256 MMR append relation, commitment limbs, genesis zero root | `tests/state_transition_circuit_test.rs` (10 tests) | L1 |
| Real Groth16 setup → prove → verify through `CanonicalStateTransitionVerifier` | `tests/state_transition_groth16_e2e.rs` (gated: `NEXUS_BITVM_E2E=1`) | L1 |
| `vectors/groth16-state-transition-v1.json` + generator + consumer | `tests/groth16_conformance_vector_test.rs` (1 positive, 8 negative) | L2 (Nexus) |
| Recorded mainnet anchor: block 853871, reorg, expiry, network tag | `tests/bitcoin_anchor_binding_test.rs` (5 tests) | L3 (fixture) |
| `docs/BITVM_GROTH16_STATE_TRANSITION_V1.md` reconciled with the 12-input code | document | — |

### Deliberately not claimed

1. **The circuit is one shape per verification key.** `prev_size` and the batch
   length are compile-time parameters, so a VK is only valid for that shape. The
   registry keys by `circuit_id` alone, and `NEXUS_STATE_TRANSITION_CIRCUIT_ID`
   does not name a shape. `circuit_id_for_shape(prev_size, batch)` now produces a
   shape-qualified identifier and is covered by a test, but adopting it changes
   the profile and is Gateway's call. Until it is adopted, only one MMR shape can
   be registered at a time and the identifier does not say which.
2. **Leaves are 32-byte digests, not transaction ids.** `MMRFoundation::add_leaf`
   hashes variable-length bytes; the circuit hashes exactly 32. Callers must
   digest payloads before they enter the batch, and that rule has to be published
   next to the vector.
3. **Public inputs 4..=9 are declared, not constrained.** Network, anchor height,
   anchor hash, expiry and maximum height are bound into the statement hash but no
   circuit relation ties them to a header chain. Stated plainly: a proof over the transition
   says nothing about *which* block it is anchored to beyond the signed statement.
4. **The relation proves existence, not canonicity.** It proves `next_root` is
   reachable from the witnessed peaks by appending the witnessed leaves. It does
   not prove those peaks are the ones the network agreed on; that is the Gateway's
   anchored-state agreement.
5. **The fixture circuit still ships in the vector.** `vectors/groth16-state-transition-v1.json`
   is generated from `PublicInputEqualityCircuit`, because changing the vector to
   the MMR circuit changes its profile (shape-parameterised VK). The vector's
   `profile.circuit` field says so.
6. **No execution.** Nothing in this change builds an `Assert`/`Disprove`
   transaction, moves a bond, or talks to Bitcoin. Nexus observes and proves.

### Next five steps, in order

1. Encode `(prev_size, batch)` in the circuit id and make the registry enforce it.
2. Generate the MMR vector (shape `prev_size=3, batch=1`) and retire the fixture
   circuit from the published profile.
3. Publish the leaf-digest rule and the setup script; pin the VK digest in-repo.
4. Add the header-chain relation for public inputs 4..=9 (Phase 3), or state
   loudly in every surface that the anchor is a statement, not a proof.
5. Hand the vector to Gateway and Enclave and make their CI consume it.

### Step 5, half done: Gateway consumes the vector — 2026-12-25

`Conxian/conxian-gateway#1632` vendors `vectors/groth16-state-transition-v1.json`
byte-for-byte, pins its SHA-256 (`272b2710…`) and this commit (`a1e2217`), and
consumes it in `internal/engine/tests/nexus_state_transition_vector.rs` (9 tests).
That closes **L2 for two of the three named implementations**. Enclave is the
remaining one ([Conxian/conxius-enclave-sdk#1083](https://github.com/Conxian/conxius-enclave-sdk/issues/1083)),
blocked on the BLS12-381 → BN254 move.

What Gateway reproduced on the first run, and what it did not:

| Value | Result |
| --- | --- |
| statement hash (`CONXIAN-GROTH16-STATEMENT-HASH-V1`) | reproduced exactly |
| verification-key id (`CONXIAN-GROTH16-VERIFICATION-KEY-ID-V1`) | reproduced exactly |
| commitment limbs at slots 10..=12 | same layout |
| all 8 published mutations | rejected |
| proof digest (`CONXIAN-GROTH16-PROOF-DIGEST-V1`) | reproduced after the 2026-12-25 alignment |

The proof digest did not reproduce while this repository scoped it to
`CONXIAN-NEXUS-CANONICAL-BITVM-PROOF-DIGEST-V1` and Gateway used the schema
owner's `CONXIAN-GROTH16-PROOF-DIGEST-V1`. The framing was identical; only the
domain string differed. Since `receipt_id = H(statement_hash ‖ proof_digest)`, a
Gateway digest could never produce a Nexus receipt id.

**Resolved 2026-12-25, option A** ([Conxian/conxian-nexus#972](https://github.com/Conxian/conxian-nexus/issues/972)):
Nexus now uses the shared contract domain, and the vector's `expected.proof_digest`
was regenerated (`f2cd3e98…`). The proof digest therefore composes across
repositories. `expected.receipt_id` remains a Nexus-scoped receipt value, because
the receipt id domain is still `CONXIAN-NEXUS-CANONICAL-BITVM-RECEIPT-ID-V1` and
Gateway computes no receipt ids; it changed only as a consequence of the proof
digest. Gateway's consumer test now asserts agreement on the proof digest and
keeps the receipt id explicitly Nexus-internal, so neither side can claim a
shared receipt id it does not have.

Two further points, so L2 is not read as more than it is:

- **The vector is an encoding contract, not soundness evidence.** Its proof still
  comes from `PublicInputEqualityCircuit` (`profile.circuit` says so), so L1 rests
  on `tests/state_transition_groth16_e2e.rs`, not on the vector. Step 2 above
  still stands.
- **Gateway cannot check two of the eight mutations semantically.**
  `reordered_public_inputs` and `wrong_network` need a verifier that derives the
  expected public inputs from the MMR relation. Gateway has no MMR and catches
  them through the proof binding instead, which is what a pairing backend does.

Issues opened from this work, so nothing is carried in prose only:

| Issue | What it tracks |
| --- | --- |
| [#971](https://github.com/Conxian/conxian-nexus/issues/971) | constrain public inputs 4..=9 to a real Bitcoin header chain (L3) |
| [#972](https://github.com/Conxian/conxian-nexus/issues/972) | align the proof-digest domain so receipts compose |
| [Gateway #1630](https://github.com/Conxian/conxian-gateway/issues/1630) | shape-qualified circuit id in the envelope (step 1) |
| [Gateway #1631](https://github.com/Conxian/conxian-gateway/issues/1631) | `Assert`/`Disprove` builder + anchor publishing (L4) |
| [Enclave #1083](https://github.com/Conxian/conxius-enclave-sdk/issues/1083) | BN254 move + consume the vector (L2, third consumer) |
| [`.github` #151](https://github.com/Conxian/.github/issues/151) | stale BitVM3/BitVMX-GC readiness claims |

