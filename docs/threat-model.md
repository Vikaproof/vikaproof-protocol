# Threat model

- **Status:** Draft, started from spec v0.2 "Security and audit readiness"
- **Resolved:** the earlier "token trust" gap is closed by the Factory token allowlist (T-14), which blocks malicious tokens such as re-entrancy or fee-on-transfer tokens.
- **Scope:** v0 contracts (Attestation Registry, Project Escrow, Project Factory, Site Registry)

This document will grow into the threat model handed to auditors, extended with off-chain threats (backend, relayer, keeper, payout partner, inspector app). Each on-chain defence should map to at least one test.

## Assets

| Asset | Where it lives |
| --- | --- |
| Escrowed tokens (USDC) | Each Project Escrow's token balance |
| Payee and payout reference per milestone | Escrow persistent storage |
| Attestation records and assignments | Attestation Registry persistent storage |
| Site grades | Site Registry persistent storage |
| Owner, operator and governance keys | Passkey smart accounts; operator and governance multisigs |

## Trust boundaries

| Actor | Trusted for | Not trusted for |
| --- | --- | --- |
| Owner | Funding, early approval, challenges, refunds, payee changes on their own project | Releasing without the required passes |
| Payee / ready signer | Marking a milestone ready | Changing amounts or destinations |
| Inspector | Attesting on milestones assigned to them | Attesting without an assignment, on their own project, or twice |
| Operator | Inspector registry, assignments, site grades | Moving tokens, changing payees, amounts or states |
| Governance | Pause/unpause, operator rotation, timelocked upgrades | Moving tokens, bypassing the timelock |
| Anyone | Calling `release` once rules are met; extending TTLs | Anything else |

## Threats the contracts must resist

| ID | Threat | Defence in the contracts | Invariants | Tests |
| --- | --- | --- | --- | --- |
| T-1 | Fake escrow receives attestations or impersonates a project | Registry accepts a target only if `factory.is_project(target)` or it is the stored Site Registry; escrow and Site Registry check the caller is the stored registry (`require_auth`) | I-9 | TODO |
| T-2 | Replayed or double-counted attestation | Assignment marked used; `passed_by` holds distinct inspectors only | I-4 | TODO |
| T-3 | Inspector attests on their own project or site | Conflict check against `get_parties(milestone_id)` at assignment and again at submission (parties can change after assignment) | I-8 | `inspector_who_became_a_party_cannot_submit`, `assign_party_fails_with_conflict_of_interest` |
| T-4 | Release before the window closes | Timestamp check in `release`; tested at the exact boundary | I-5 | TODO |
| T-5 | Payee swapped at release time | Payee read from storage only; changes after funding go through the owner-signed delay | I-1, I-7 | TODO |
| T-6 | Re-entrancy through the token | State updated before `token.transfer`; only allowlisted tokens accepted (T-14); Soroban forbids contract re-entry. The ordering can't be observed by a test (moving the write after the transfer passes every test), so it is enforced by review | I-2, I-3 | Ordering: review only. Repeated ids: `fund_with_repeated_id_fails_and_charges_nothing`, `refund_with_repeated_id_fails_and_pays_nothing` |
| T-7 | Funds stuck forever | Refund path for every funded state before review; refunds work while paused | I-10 | `refund_works_while_escrow_and_factory_are_paused`, `refund_from_ready_succeeds` |
| T-8 | State archived mid-project | Bump-on-access plus a keeper; archived entries are restorable | — | TODO |
| T-9 | Front-run initialisation | Governance signature required inside `init` (Factory signature for escrows) | — | Escrow: `init_fails_when_wrong_address_signs`, `init_is_authorised_by_factory_only`. Registry: `init_fails_when_wrong_address_signs` |
| T-10 | Malicious upgrade | Escrow immutable; other contracts behind a 7-day timelock (timelock planned, see spec) | I-6 | TODO |
| T-11 | Attestation credited to the wrong site | Site checks use the site's unique `index` as `milestone_id`, not a constant | — | TODO |
| T-12 | Project created on rejected or unknown land | Factory calls `SiteReader::get_grade`; missing → `SiteNotFound`, Rejected → `SiteRejected` | — | TODO |
| T-13 | Funding or release during an incident | Escrow checks its own `paused` flag and `factory.is_paused()` in `fund` and `release` | I-10 | `escrow_pause_blocks_fund`, `factory_pause_blocks_fund` (release: PR 2) |
| T-14 | Malicious or non-standard token: re-entrancy through transfer hooks, fee-on-transfer (escrow receives less than the milestone amount), or arbitrary code | Factory token allowlist managed by governance; `create_project` fails with `TokenNotAllowed` for anything else. v0 allows only the USDC Stellar Asset Contract | I-2, I-3 | TODO |

## Known gaps and open items

- **Operator assignment power.** The operator chooses which inspector is assigned; collusion between operator and inspector is mitigated only by owner re-checks and public events until v1 adds verifiable randomness.
- **Timelock not yet specified in detail.** `set_escrow_wasm` and contract upgrades are governance-only stubs until the timelock PR lands.

## Off-chain threats (to be written)

- Relayer XLM drain; rate limits per user and per contract
- Keeper failure (missed releases, TTL expiry)
- Operator / governance key compromise and rotation procedure
- Inspector evidence forgery (GPS spoofing, replayed media); challenge-code handling
- Payout partner failure or mismatched payout references
- Smart account signer addition (48-hour delay) and recovery
