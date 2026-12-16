# vikaproof-protocol

Soroban (Stellar) smart contracts that release money for a physical project only after independent inspectors attest that each stage is done.

Vikaproof is the product; the Vikaproof Protocol is its open-source on-chain layer. An owner funds a project milestone by milestone into a per-project escrow. Each milestone can pay out to exactly two places: its fixed payee or back to the owner. A release needs a set number of passing attestations from assigned, distinct inspectors, then a closed challenge window. Nobody — including the platform and governance — can withdraw or redirect escrowed funds. The protocol speaks of generic deliverables and payees, so any app that pays for physical work after verification (construction, farms, school buildings, NGO projects) can use it.

## Status

**v0 contracts implemented and tested. Not deployed to mainnet. Not audited.** The Attestation Registry, Project Escrow, Project Factory and Site Registry are implemented against specification v0.3, with unit, randomised, integration and end-to-end tests. Do not use this code with real funds.

The specification (v0.3) is the source of truth: [`docs/spec.md`](docs/spec.md).

Branches: `main` is production (released code only); `develop` is where development happens, and PRs target it.

## Repository layout

```
contracts/
  shared/                 vikaproof-shared: types, cross-contract interfaces, TTL and event helpers
  attestation-registry/   inspectors, assignments, attestations
  project-escrow/         per-project milestone escrow (the only contract that holds tokens)
  project-factory/        deploys escrows, indexes genuine projects, global pause
  site-registry/          verified plots and their grades
  integration-tests/      all four contracts in one Env
docs/
  spec.md                 protocol specification
  threat-model.md         threats and defences
  adr/                    architecture decision records
sdk/                      TypeScript SDK (planned)
scripts/                  deploy and end-to-end scripts (planned)
deployments/              contract addresses per network (planned)
```

## Quickstart

Requirements:

- Rust stable with the `wasm32v1-none` target (pinned by `rust-toolchain.toml`; `rustup` installs it automatically)
- [Stellar CLI](https://developers.stellar.org/docs/tools/cli) **v30 or later** (`brew install stellar-cli`). soroban-sdk 30 refuses to build with older versions.
- [`just`](https://github.com/casey/just) (`brew install just`)

```bash
just build   # stellar contract build -> target/wasm32v1-none/release/*.wasm
just test    # cargo test --workspace
just lint    # cargo fmt --check + clippy -D warnings
just fmt     # cargo fmt --all
```

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Report security issues privately as described in [SECURITY.md](SECURITY.md).

## Licence

[Apache-2.0](LICENSE).
