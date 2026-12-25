# BitVM Groth16 State-Transition Profile v1

Status: implemented verifier boundary for `CON-1533`. **Profile identifiers are
consensus-critical; the values below are the ones the code defines.** A real
MMR state-transition relation now exists
(`src/verification/state_transition_circuit.rs`), but it is not yet the circuit
behind this profile's published vector; read "Explicit limitations" before
treating any proof as a transition proof.

## Ownership

- **Gateway owns envelope and policy contract evolution**, including the
  canonical domains, framing, statement layout, key identity rules, and future
  schema versions.
- **Nexus owns canonical pre/post state materialization plus local pairing
  execution and required audit persistence** for
  `conxian-nexus-state-transition-bn254-v1`.
- **Core is fully decoupled from Nexus in this change.** Nexus owns the verifier
  and does not import Core's historical Groth16 verifier or modulo-reducing
  helper.
- Circuit and verification-key approval/governance is separate from this byte
  contract. A key being syntactically registrable does not approve its circuit.

## Fixed profile

- `schema_version = 1`
- `curve = "bn254"`
- `circuit_id = "conxian-nexus-state-transition-bn254-v1"`
  (`NEXUS_STATE_TRANSITION_CIRCUIT_ID` in `src/executor/bitvm_groth16.rs`)
- `public_inputs = 12` (`NEXUS_STATE_TRANSITION_PUBLIC_INPUTS`)
- registry layout tag `nexus-state-transition-v1` (`NEXUS_PUBLIC_INPUT_LAYOUT_V1`
  in `src/config.rs`)
- Proof and verification-key bytes use Arkworks 0.6 canonical compressed
  encoding. A proof is exactly 128 bytes (`A || B || C`) with no trailing bytes.
- Requests contain a verification-key ID, never verification-key bytes.
- Registry records are deployment-controlled, startup-validated, disabled by
  default, and associated with the exact schema, curve, circuit, and derived key
  ID. No usable key causes a typed `503`; there is no fallback key.

### Public inputs, in order

Each of the twelve slots is a 32-byte big-endian BN254 scalar, strictly below the
modulus, never reduced.

| Slot | Meaning | Source |
| ---: | --- | --- |
| 0 | previous state root, high 128-bit limb | derived from `prev_state_root` |
| 1 | previous state root, low 128-bit limb | derived from `prev_state_root` |
| 2 | next state root, high 128-bit limb | derived from `next_state_root` |
| 3 | next state root, low 128-bit limb | derived from `next_state_root` |
| 4 | network tag (mainnet 1, testnet 2, signet 3, regtest 4) | block context |
| 5 | anchor height as `u64` | block context |
| 6 | anchor block hash, high 128-bit limb | block context |
| 7 | anchor block hash, low 128-bit limb | block context |
| 8 | expiry-present flag (`0` or `1`) | block context |
| 9 | maximum valid height, or zero | block context |
| 10 | witness commitment, high 128-bit limb | envelope |
| 11 | witness commitment, low 128-bit limb | envelope |

Splitting is fixed: bytes `0..16` big-endian become the high limb, bytes
`16..32` become the low limb, each left-zero-extended to 32 bytes.

The adapter derives all twelve slots and byte-compares them with the supplied
vector before hashing the statement or invoking Arkworks.

Roots are exactly `0x` plus 64 lowercase hexadecimal characters. The witness
commitment is exactly 64 lowercase hexadecimal characters without `0x`.

## Canonical statement and hashes

Nexus reuses Gateway v1 byte framing exactly:

```text
SHA256(domain || u32_be(payload_length) || payload)
```

Domains:

- `CONXIAN-GROTH16-STATEMENT-ENCODING-V1`
- `CONXIAN-GROTH16-STATEMENT-HASH-V1`
- `CONXIAN-GROTH16-VERIFICATION-KEY-ID-V1`
- `CONXIAN-GROTH16-PROOF-DIGEST-V1`

The statement contains the schema, curve/field tags, circuit ID, verification
key ID, the twelve ordered public inputs, witness commitment, and Bitcoin
network, anchor height, anchor hash, and optional expiry height.

## Audit and response

`statement_hash` is the immutable/idempotent audit identity. Exact replays are
accepted idempotently; a replay whose proof digest or other immutable field
differs fails closed. `trace_id` is optional correlation metadata only and is
not part of replay identity. A successful response is emitted only after
`canonical_bitvm_receipts` persistence succeeds. The legacy confidence table
remains untouched and receives no new success writes from this profile.

## Explicit limitations

This profile does **not** claim or establish:

- complete BitVM execution or protocol correctness;
- Bitcoin transaction inclusion, SPV proof, confirmations, or finality;
- challenge/dispute execution or economic security;
- circuit or verification-key governance approval;
- production or mainnet readiness.

Two circuits exist, and they are not interchangeable:

- `PublicInputEqualityCircuit` (`tests/bitvm_groth16_contract_test.rs`,
  `examples/generate_bitvm_groth16_fixture.rs`) is the circuit behind
  `vectors/groth16-state-transition-v1.json`. It constrains each public input
  equal to a private witness copy, so it authenticates the twelve numbers and
  nothing about the transition between roots.
- `MmrStateTransitionCircuit`
  (`src/verification/state_transition_circuit.rs`) enforces slots 0..=3 and
  10..=11 as a real relation: `next_root` is the MMR root obtained by appending
  the witnessed 32-byte leaves to the witnessed previous peaks, using the tagged
  SHA-256 rules of `src/state/mod.rs`, and the witness commitment is
  `SHA256(0x03 || leaf_0 || ... || leaf_{n-1})`. Slots 4..=9 are declared but not
  constrained by it. Its shape (`prev_size`, batch length) is a compile-time
  parameter, so each shape needs its own verification key.

The circuit behind a published vector is named in that vector's
`profile.circuit` field. Do not claim the MMR relation from a fixture proof.

Remaining work, with reasons, is listed in
`docs/research/BITVM_ORG_RESEARCH_AND_ROADMAP_2026_12_25.md` §11.

The Bitcoin block context is structurally validated and authenticated by the
statement. Finality depends on the injected trusted tip
(`BitcoinRpcTipProvider` or `StacksBitcoinHeightProvider`); with the default
`UnavailableBitcoinHeightProvider` the route fails closed with `503`.
