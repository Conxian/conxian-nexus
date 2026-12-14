# ADR-007: Rustls Crypto Provider for the Nexus TLS Surface

## Status
Accepted (2026-12-14)

## Context
`src/main.rs` installs the process-wide `rustls` default `CryptoProvider` at startup:

```rust
rustls::crypto::ring::default_provider()
    .install_default()
    .ok();
```

Two upstream changes force a decision:

1. `rustls 0.23.48` deprecates the `ring` provider constructor:

   ```
   #[deprecated(since = "0.23.48", note = "no support for post-quantum algorithms")]
   pub fn default_provider() -> CryptoProvider
   ```

   The `rust-dependencies` bump (#799) raised `rustls` to that line, and CI compiles
   with `-D warnings`, so the build failed:

   ```
   error: use of deprecated function `rustls::crypto::ring::default_provider`: no support for post-quantum algorithms
     --> src/main.rs:77:27
      = note: `-D deprecated` implied by `-D warnings`
   ```

   Measured on #799, run `49162432037`, job `151234271097` (2026-12-13T20:55:57Z).

2. `rustls 0.23.49` additionally deprecates the implicit-provider constructors
   `ClientConfig::builder()`, `ServerConfig::builder()`,
   `ClientConfig::builder_with_protocol_versions()`,
   `ServerConfig::builder_with_protocol_versions()`,
   `WebPkiServerVerifier::builder()` and `WebPkiClientVerifier::builder()` in favour of the
   `builder_with_provider()` equivalents.

This is a provider/cipher-suite decision, not a rename. The two built-in providers ship
different default key-exchange groups:

| Provider | `DEFAULT_KX_GROUPS` | Post-quantum |
|----------|---------------------|--------------|
| `rustls::crypto::ring` | `SECP384R1, X25519, SECP256R1` | none |
| `rustls::crypto::aws_lc_rs` | `X25519MLKEM768, SECP384R1, X25519, SECP256R1` | hybrid X25519 + ML-KEM-768 by default |

## Decision
Nexus adopts the **aws-lc-rs** provider (`rustls::crypto::aws_lc_rs::default_provider()`)
and upgrades `rustls` to **0.23.49**. aws-lc-rs is rustls's own default feature
(`default = ["aws_lc_rs", "logging", "std", "tls12"]`).

Rationale:
- It is the only built-in provider that offers post-quantum hybrid key exchange by default
  (`X25519MLKEM768` is first in the default group order), matching rustls's
  "always prefer post-quantum key exchange" direction. `0.23.49` further strengthens this:
  a TLS 1.3 client now sends key shares for its preferred post-quantum group *and* its
  preferred classical group, and a server picks the most secure mutually supported group.
- It is the rustls default, so staying in step with upstream requires no bespoke feature
  selection.
- A FIPS-140-3 build remains available through the `fips` feature if a qualified deployment
  requires it.

The `0.23.49` builder deprecations do not affect nexus: the crate touches `rustls` only to
install the process default provider in `src/main.rs`. TLS clients in the dependency tree
(`reqwest`, `tokio-tungstenite`, `sqlx`) are third-party crates and are unaffected by this
crate's `-D warnings` gate.

Trade-offs accepted:
- aws-lc-rs compiles `aws-lc-sys` (C, built via `cmake`), which is heavier than `ring`. The
  dependency was already in the resolved graph because `aws_lc_rs` is a rustls default
  feature, so the CI image already builds it.
- The explicit `install_default()` call is retained: the process compiles more than one
  provider feature across the dependency graph, and rustls panics in
  `ClientConfig::builder()` when a default is ambiguous unless one is installed.

The `-D warnings` gate is kept. Suppressing the lint with `#[allow(deprecated)]` would hide
exactly the signal the bump exists to surface.

## Implementation
- `Cargo.toml`: `rustls = { version = "0.23", features = ["aws_lc_rs"] }` (was `["ring"]`).
- `Cargo.lock`: `rustls 0.23.47` -> `0.23.49`.
- `src/main.rs`: install `rustls::crypto::aws_lc_rs::default_provider()`.

## Conformance
Verified at `rustls 0.23.49`:

- `cargo build --workspace --locked` — pass
- `cargo clippy --workspace --all-targets --locked -- -D warnings` — pass
- `cargo test --workspace --locked` — all non-database tests pass; the three
  `*_conformance` suites require the disposable PostgreSQL fixture (`CONFORMANCE_DATABASE_URL`)
  that the CI service provides.

## References
*   #818 — migrate the rustls crypto provider install
*   #799 — the dependency bump this unblocks
*   [rustls 0.23.49 release notes](https://github.com/rustls/rustls/releases/tag/v%2F0.23.49)
*   [rustls `crypto` module documentation](https://docs.rs/rustls/0.23.49/rustls/crypto/index.html)
