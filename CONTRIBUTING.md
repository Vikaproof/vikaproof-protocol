# Contributing

Thanks for helping build the Vikaproof Protocol. These contracts will hold real money, so the bar is high and the process is deliberate.

Everyone taking part is expected to follow our [Code of Conduct](CODE_OF_CONDUCT.md).

## Setup

1. Install Rust via [rustup](https://rustup.rs). The repo's `rust-toolchain.toml` selects stable and installs `rustfmt`, `clippy` and the `wasm32v1-none` target.
2. Install the [Stellar CLI](https://developers.stellar.org/docs/tools/cli) v30 or later: `brew install stellar-cli` or `cargo install --locked stellar-cli`.
3. Install [`just`](https://github.com/casey/just): `brew install just`.
4. Check everything works:

   ```bash
   just lint && just test && just build
   ```

## The spec comes first

[`docs/spec.md`](docs/spec.md) is the source of truth. Contracts implement it exactly: names of contracts, types, functions, errors and events match it.

**If your change alters behaviour, update the spec in the same PR** and add an entry under its "Changes since …" section. If the spec is unclear or wrong, open a *Spec change* issue before writing code.

## Branches

| Branch | Purpose |
| --- | --- |
| `main` | Production. Changes only through release PRs from `develop` |
| `develop` | Integration. The default branch; every feature, fix and chore lands here first |

**Never commit directly to `main` or `develop`.** Branch from `develop` and name the branch by type:

- `feat/<short-topic>` — new functionality, e.g. `feat/escrow-fund`
- `fix/<short-topic>` — bug fixes
- `chore/<short-topic>` — tooling, CI, docs, refactors with no behaviour change

## Commits

Use [Conventional Commits](https://www.conventionalcommits.org/):

```
feat(project-escrow): implement fund and refund
fix(attestation-registry): reject expired assignments at the boundary
test(integration-tests): cover challenge and re-check flow
docs(spec): clarify payee delay
ci: cache stellar-cli
chore: bump soroban-sdk
```

Scopes are crate names (`shared`, `attestation-registry`, `project-escrow`, `project-factory`, `site-registry`, `integration-tests`) or `spec`.

## Pull requests

- **One topic per PR.** One feature, one fix, or one chore. Small PRs get reviewed faster and more carefully.
- **Every PR needs tests.** Cover the happy path, every error code, every wrong-state call and every unauthorized caller (see spec "Invariants and test plan"). Use `mock_all_auths` only where auth is not the subject of the test.
- **No `unwrap()` or `expect()` on anything a caller controls.** Return a named error.
- `just lint`, `just test` and `just build` must pass. CI runs the same checks.
- Update `CHANGELOG.md` under *Unreleased*.
- Fill in the PR template, including the spec section you implemented.

### Merging and releases

1. **Feature, fix and chore PRs** target `develop` and are merged with **squash or rebase**, keeping `develop`'s history linear.
2. **Releases** are PRs from `develop` into `main`, merged with a **merge commit**.
3. After a release is merged, tag the merge commit on `main` as `vX.Y.Z` ([Semantic Versioning](https://semver.org/)) and move the *Unreleased* entries in `CHANGELOG.md` under that version.

## Security

Never open a public issue or PR for a vulnerability. See [SECURITY.md](SECURITY.md).
