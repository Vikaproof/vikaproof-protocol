# Changelog

All notable changes to this project are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses [Semantic Versioning](https://semver.org/). Releases will list Wasm hashes and deployed addresses per network.

## [Unreleased]

## [0.1.0] - 2026-12-16 (testnet)

First release: the four v0 contracts are complete and deployed to Stellar testnet. **Not audited and not on mainnet; don't use with real funds.**

- **Contracts:** the Attestation Registry, Project Escrow, Project Factory and Site Registry are complete against specification v0.3 (`docs/spec.md`), with unit, auth, randomised (escrow invariants and liveness), integration and end-to-end tests, deliberate-break checks, and resource checks at the limits (`just cost`).
- **Testnet deployment** (commit `79f24c1`, tag `testnet-2026-12-15`, details in `deployments/testnet.json`):

  | Contract | Address | Wasm hash |
  | --- | --- | --- |
  | Attestation Registry | `CBEGGNVKKPXA7KJVZBHDKJCJCTPVGTAVNEJ5ULPFZTUXCKRYAY4VWYKL` | `c0925492c106ba82e3945f9c1c9db2d9b3c4bacd784fdced725a88c988bae755` |
  | Site Registry | `CBTOKRVYCUQE6YWAZX5LYHLZJEKVK3FYFL72TBVAFW735FP4YIFUI2A5` | `9856da91a3e0459742462551cbae92f30b70f132b99b9701b28dd1fa43f970f9` |
  | Project Factory | `CCFEYGUCGV2UCFFEJ3VBTNDCIFQNQPRTCT2LPNQLNUYLOMHGKVH6CBYH` | `b2c48b00cbabeb398f949cde05638b4fdbbd24efd60915294898a41f8f7c783a` |
  | Project Escrow (deployed per project by the Factory) | — | `59863a42aa7c2ac0d25284346d74031a11ed20f0de5fa191c5509162e6e96d92` |

  Allowed tokens: VUSD, our revocable test asset (`CBIRL5M56XNNJC5735LGE7PFRF7A4XSOO4AR3HURARYAY3AEHSLT3CC2`), and Circle's testnet USDC (`CBIELTK6YBZJU5UP2WWQEUCYKLPU6AUNZ2BQ4WWFEIE3USCIHMXQDAMA`). The smoke test (scenario 1 with real accounts) passed on testnet.
- **Fees** (`docs/fees.md`): ordinary calls cost from under 0.001 to about 0.5 XLM on testnet. The large charges are rent on contract code entries: the first call that extends a contract's code to 120 days pays tens of XLM, so a weekly keeper extends code and instance entries ahead of time (about 67 XLM a month for the shared contracts). The SDK's local fee estimate is about 9 times the testnet figure because it uses the test environment's fee settings.
- **Before mainnet:** the timelock for upgrades (with the registry's `add_factory`), constructors instead of `init` for the shared contracts, a governance multisig, a relayer fee cap with keeper-first retries, a re-estimate of fees and the keeper budget against mainnet's network settings, and an external audit.

### Added

- Cargo workspace pinned to `soroban-sdk = "=30.0.0"` with the standard Soroban release profile.
- `vikaproof-shared` crate: shared types, cross-contract client interfaces, TTL helpers and event conventions.
- Scaffolds for the Attestation Registry, Project Escrow, Project Factory and Site Registry: interfaces, storage keys, types, errors and event names. Function bodies are `todo!()` except `version()`.
- `integration-tests` crate with a `Setup` helper.
- CI (lint, test, Wasm build), `justfile`, repo docs, ADR template, threat model.
- Code of Conduct (Contributor Covenant 2.1).
- ADR 0001 accepted: build our own Project Escrow.
- Attestation Registry: `init`, `set_operator` and `get_config` (with `RegistryConfig`), and the inspector registry (`register_inspector`, `set_inspector_active`, `get_inspector`). Typed `initialized`, `operator_set`, `inspector_registered` and `inspector_status` events, TTL extension on every access, and tests for auth, every error, events and TTL.
- Attestation Registry: `assign` with target, inspector, conflict-of-interest, re-check and expiry checks, the typed `assigned` event, and `get_assignment`. Test-only mock Factory and target contracts.
- Attestation Registry: `submit_attestation` (ordered checks including a submit-time conflict-of-interest check, effects before the target callback, atomic revert if the callback fails, `jobs_done` for any verdict), the typed `attested` event, `get_attestation`, `get_milestone_attestations` and error 15 `Overflow`. The registry is complete for v0.
- Project Escrow: `init` (Factory auth, milestone input validation), `get_config`, `get_milestone`, Draft editing (`set_payee`, `cancel_milestone`), `pause`/`unpause`, `fund` and `refund`, with typed events, errors 14 `Overflow` and 15 `InvalidMilestone`, and tests against a real Stellar Asset Contract that check balance conservation after every money-moving call.
- Project Escrow: `mark_ready`, `on_attestation` (registry auth, distinct-inspector pass counting, re-checks in InReview and Challenged), `approve_early`, `challenge`, `release` and `get_parties`, the Ready refund timeout (`ready_timeout` in `Config`, `ready_at` on `Milestone`), schedule limits (`MAX_CHALLENGE_WINDOW`, `MAX_REQUIRED_PASSES`, `MAX_MILESTONES`), the `review_reset` event and errors 16 `TransferFailed`, 17 `InvalidConfig` and 18 `TooManyMilestones`. Project Factory stub: `ready_timeout` in `init` and `set_ready_timeout`.
- Project Escrow: `add_milestones` (limits across the whole project), payee changes after funding (`propose_payee` with the payee's co-signature from Ready onwards, `execute_payee` open to anyone after the delay, `cancel_payee(id, by)` for the owner or the consenting payee, `get_pending_payee`), pending changes cleared by `refund` and `release` and included in `get_parties`, `init` delays capped at 30 days, and error 19 `PayeeConsentRequired`. `just cost`, also run in CI, checks the conflict-of-interest check at `MAX_MILESTONES` against half the mainnet per-transaction limits.
- Project Escrow: randomised invariant and liveness tests (`proptest`, dev-only). Random sequences across every escrow function are compared with a reference model after every step, with conservation, I-1 to I-11 and a final settle-everything liveness check. 256 cases in `just test` and CI, `just fuzz` for long runs, failures saved in `proptest-regressions/`.
- Site Registry: `init`, `register_site`, `update_documents`, `on_attestation` (registry auth, recorded only while Pending, at most `MAX_SITE_ATTESTATIONS`), `record_grade`, `set_operator`, builders (`add_builder`, `remove_builder`, at most `MAX_BUILDERS`), `get_parties` (owner and builders), `get_site`, `get_grade` and `can_build`, with typed events, errors 9 to 15 and tests against the real Attestation Registry. `just cost` also measures a site check on the largest possible site.
- Project Factory: `init` (escrow Wasm hash fixed, delays checked), `create_project` (pause, token allowlist, schedule size, site grade and `can_build` checks, deterministic owner-salted address, escrow deployed and initialised in one call, `InvalidMilestones` on any escrow `init` error), `project_address`, `is_project`, `is_paused`, `set_token_allowed`, `set_payee_delay`, `set_ready_timeout`, `pause`/`unpause`, `get_config` and `is_token_allowed`, with typed events and errors 12 `ProjectExists`, 13 `TooManyMilestones` and 14 `InvalidMilestones`, tested against the real Site Registry, Attestation Registry and escrow Wasm. Integration tests create projects through the real Factory and include an end-to-end release; `just cost` measures `create_project` at `MAX_MILESTONES`.
- End-to-end scenarios across every real contract (eleven scenarios, checking balances, total supply and I-3 after every money-moving step) and event fixtures for the SDK in `sdk/fixtures/`, checked by tests and regenerated with `just fixtures`.
- Testnet deployment (`just deploy-testnet`, addresses in `deployments/testnet.json`), a smoke test of scenario 1 with real accounts (`just smoke-testnet`), worst-case fee measurement (`just fees-testnet`) and a minimal TTL keeper (`just keeper-testnet`), with measured fees in `docs/fees.md`. A secret scan runs as a pre-commit hook and in CI.
- A weekly GitHub Action runs the testnet keeper with a dedicated key and fails when its balance is under 200 XLM.

### Changed

- Attestation Registry: `escrow` renamed `target` in `assign`, `submit_attestation`, `get_milestone_attestations`, `Attestation` and the `assigned`/`attested` events (interface change).
- Project Escrow: a failed token transfer in `fund` or `refund` now returns `TransferFailed` instead of the token's own error code.
- Project Escrow: the pending payee change moves into `Milestone`, replacing `DataKey::PendingPayee`; `cancel_payee` gains a `by` argument and `payee_cancelled` gains `by` (interface change).
- `SiteReader` gains `can_build(site_id, who)` (interface change). The Site Registry's `site_graded` event gains `attestation_ids`, and `update_documents` now clears recorded attestations.
- Specification: the Factory will accept only Approved or ApprovedWithRisk sites (new errors `SiteNotApproved` and `NotAuthorisedForSite`, to be built in the Factory PR).
- Project Factory: `set_escrow_wasm`, `list_projects`, `EscrowVersion`, `OwnerProjects` and the `escrow_wasm_set` event are removed; `project_created` gains `token` (interface change).
- CI: the test and build jobs are merged, so the Wasm is built before tests and `just test` runs `just build` first; the cost step is renamed "Cost checks".
- Specification bumped to v0.2. See "Changes since v0.1" in `docs/spec.md`.
- Specification bumped to v0.3. See "Changes since v0.2" in `docs/spec.md` (items 50 onward).

[Unreleased]: https://github.com/Vikaproof/vikaproof-protocol/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/Vikaproof/vikaproof-protocol/releases/tag/v0.1.0
