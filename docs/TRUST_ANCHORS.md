# Trust Anchors

Nexus observes other chains; it does not execute on them. Every claim it
accepts about another chain must be checked against a value this node already
trusts. A root, height, or block hash inside a request is data to be proven,
never the proof itself.

## Model

```text
TrustAnchor { chain, height, block_id, state_root, source }
```

- `state_root` is the anchored value: an EVM receipts root, a Stacks
  transaction-merkle root, an Aptos state root, a Solana block hash, a Sui
  checkpoint digest, or a Cosmos header hash.
- `block_id` binds the anchor to the block, checkpoint, or client it belongs to.
- `source` records where the anchor came from: `operator_config` or
  `local_chain_state`.

Identifiers are normalised for comparison: a `0x` prefix is stripped and
hexadecimal values are lowercased. Base58 values (Solana) are compared
verbatim.

## Configuration

Anchors are read once at startup from `NEXUS_TRUST_ANCHORS`:

```json
[
  {
    "chain": "evm",
    "height": 19000000,
    "block_id": "0xabc…",
    "state_root": "0xdef…"
  }
]
```

Rules:

- Unknown chain names, duplicate `(chain, block_id)` pairs, and empty state
  roots are configuration errors.
- An invalid configuration is logged and leaves the registry empty. Every
  adapter then reports `unanchored` instead of verified — the service fails
  closed, it does not fall back to request data.
- Anchors are immutable for the process lifetime. Rotate them by restarting
  with a new value.

## Per-chain semantics

| Chain | Height | Block id | State root |
|---|---|---|---|
| EVM | anchor height (reported, not proven) | `block_hash` | `receipt_root` |
| Stacks | `block_height` | `block_id` | tx-merkle root over txids (NEXUS-MERKLE-V1) |
| Cosmos | `latest_height` | client id | `sha256(decoded header)` |
| Sui | `checkpoint_sequence_number` | checkpoint digest | `checkpoint_digest` |
| Aptos | `ledger_version` | state root | `state_root_hash` |
| Solana | `slot` | `block_hash` | `block_hash` |
| Bitcoin | block height | empty | `block_hash` (display order) |
| BitVM3 | gate-table version (informational) | `circuit_id` | NEXUS-BITVM3-CIRCUIT-V1 gate-table commitment |
| Groth16 | key version (informational) | `verifier_owner` | `sha256(verifying_key bytes)` |
| Covenant | covenant version (informational) | `target_script_pubkey` (hex) | `sha256(concatenated stack ‖ target script)` |

NEXUS-MERKLE-V1 is SHA-256 over 32-byte leaves with index-directed pairing:
for leaf position `i`, each level hashes `left || right` where `left` is the
sibling when the current index is odd. The anchor's `state_root` is the root
the operator computed from the canonical block's ordered txids.

The three proof-surface anchors are commitments, not chain checkpoints:

- **NEXUS-BITVM3-CIRCUIT-V1** orders gates by `gate_id` and hashes
  `domain ‖ circuit_id ‖ (gate_id, gate_type, len, hash)…` with every hash
  length-prefixed. Duplicate gate ids are rejected before evaluation.
- **Proof envelopes** anchor the verifying key per `verifier_owner`.
  `expected_vk_hash` and `expected_public_inputs_hash` are consistency checks
  against what the caller supplied; they are not the source of trust. A missing
  `expected_public_inputs_hash` is rejected outright.
- **OP_CAT covenants** require `target_script_pubkey`; the computed state hash
  must equal the anchor for that script. A covenant without a target script is
  unanchored.
- **Canonical BitVM envelopes** bind `block_context.block_hash` to the trusted
  Bitcoin tip. At the tip height the hash must equal `bestblockhash`; at any
  other height it must match a `bitcoin` anchor. There is no unanchored path:
  a node without a Bitcoin RPC tip (`BITCOIN_RPC_URL`) does not enable
  canonical verification at all.

## Enclave attestation

Attestation is fail-closed. `NexusExecutor` rejects every presented
certificate until an `AttestationBackend` is configured that validates the
certificate chain against its root, extracts the measurement from the
certificate, and binds it to `ExecutionRequest::payload_hash()`. The request
fields `expected_enclave_measurement` and `trusted_enclave_measurements` are
never used as evidence: the allowlist is only applied to the measurement the
backend returns.

## Approver and oracle identity

- **Admin login** requires a server-issued, single-use challenge from
  `GET /v1/admin/challenge` (120 s TTL). The signed message covers the
  challenge, so a captured login cannot be replayed.
- **Dual approval** counts distinct trusted admin keys, not distinct
  signatures: one key can produce many valid signatures for the same message.
- **DLC CET attestations** are verified only against `DLC_ORACLE_PUBKEYS`. The
  key presented in the request must be one of the configured keys; with no keys
  configured every outcome is rejected.

## Node state commitment

The Nexus state root commits to the burn blocks this node has actually
ingested, in ascending height order. Ingestion refreshes it after every
successful write and `load_initial_state` restores it from PostgreSQL on
startup, so a restart never serves the genesis root alongside a processed
height. The safety heartbeat refuses to clear safety mode while the tree is
empty, so an advertised healthy state always has a state commitment behind it.

## Failure behaviour

Adapters never return an error for a missing or mismatched anchor. They return
`valid: false` / `verified: false` with a message beginning `unanchored:` so a
caller can distinguish "the chain disagrees" from "this node cannot prove it".
The HTTP routes map that to a 400 response.

## Operational guidance

- Refresh anchors from your own validated chain ingestion, not from a request
  or an unauthenticated RPC. The registry accepts `source: local_chain_state`
  for anchors derived that way.
- A stale anchor is safe but restrictive: proofs for newer blocks are reported
  unanchored until the anchor is updated.
- Do not treat a successful anchor match as a light-client proof. It proves the
  claim matches the checkpoint this node trusts; trust in the checkpoint itself
  comes from the operator's chain ingestion.

## Roadmap

- Phase 2 (done): BitVM3 circuit commitments, proof-envelope verifying keys,
  OP_CAT covenant commitments.
- Phase 3: canonical BitVM block-hash binding and enclave attestation chains.
- Phase 4: admin/DLC replay and authentication, workflow permissions.
