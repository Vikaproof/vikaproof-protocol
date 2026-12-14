pl# Threat model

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
| Site grades, recorded site checks and each site's builders | Site Registry persistent storage |
| Owner, operator and governance keys | Passkey smart accounts; operator and governance multisigs |

## Trust boundaries

| Actor | Trusted for | Not trusted for |
| --- | --- | --- |
| Owner | Funding, early approval, challenges, refunds, payee changes on their own project; registering a site, updating its documents and naming its builders | Releasing without the required passes; grading their own site |
| Builder | Creating projects on a site whose owner named them | Changing the site, its documents or its builders |
| Payee / ready signer | Marking a milestone ready | Changing amounts or destinations |
| Inspector | Attesting on milestones and sites assigned to them | Attesting without an assignment, on their own project or site (as owner or builder), or twice |
| Operator | Inspector registry, assignments, site grades | Moving tokens, changing payees, amounts or states |
| Governance | Pause/unpause, operator rotation, timelocked upgrades | Moving tokens, bypassing the timelock |
| Anyone | Calling `release` once rules are met; extending TTLs | Anything else |

## Threats the contracts must resist

| ID | Threat | Defence in the contracts | Invariants | Tests |
| --- | --- | --- | --- | --- |
| T-1 | Fake escrow receives attestations or impersonates a project | Registry accepts a target only if `factory.is_project(target)` or it is the stored Site Registry; escrow and Site Registry check the caller is the stored registry (`require_auth`) | I-9 | Escrow and Site Registry: `on_attestation_from_another_contract_fails`, `on_attestation_fails_when_anyone_but_the_registry_signs`, `on_attestation_from_the_registry_contract_succeeds_without_mocked_auths` |
| T-2 | Replayed or double-counted attestation | Assignment marked used; `passed_by` holds distinct inspectors only, and the escrow rejects a repeat Pass with `DuplicateInspector` even though the registry already prevents it | I-4 | `passes_are_counted_by_distinct_inspectors`, `recheck_pass_in_challenged_from_an_earlier_passer_fails_with_duplicate_inspector`, `random_sequences_match_the_model_and_every_milestone_can_settle` (randomised, against a reference model) |
| T-3 | Inspector attests on their own project or site | Conflict check against `get_parties(milestone_id)` at assignment and again at submission (parties can change after assignment). A site's parties are its owner and builders | I-8 | `inspector_who_became_a_party_cannot_submit`, `assign_party_fails_with_conflict_of_interest`. Sites: `the_owner_or_a_builder_cannot_be_assigned_to_inspect_their_site`, `an_inspector_made_a_builder_after_assignment_cannot_submit`, `get_parties_is_the_owner_then_the_builders_and_drops_removed_builders` |
| T-4 | Release before the window closes | Timestamp check in `release` (`now >= window_ends_at`) and `challenge` (`now < window_ends_at`); tested at the exact boundary; a Challenged milestone can't be released until a re-check passes | I-5 | `release_one_second_before_the_window_ends_fails_and_exactly_at_it_succeeds`, `challenge_exactly_when_the_window_ends_fails_with_window_closed`, `release_of_a_challenged_milestone_fails_until_a_recheck_passes`, `random_sequences_match_the_model_and_every_milestone_can_settle` (randomised, against a reference model) |
| T-5 | Payee swapped at release time | Payee read from storage only; changes after funding go through an owner-signed proposal and `payee_delay` (and the payee's co-signature from Ready onwards); `refund` and `release` clear a pending change | I-1, I-7 | `release_pays_exactly_the_amount_to_the_stored_payee`, `release_pays_the_milestone_amount_not_the_token_balance`, `execute_one_second_before_the_delay_fails_and_exactly_at_it_succeeds`, `release_clears_a_pending_change_and_pays_the_current_payee`, `refund_clears_a_pending_change_and_stays_conserved`, `random_sequences_match_the_model_and_every_milestone_can_settle` (randomised, against a reference model) |
| T-6 | Re-entrancy through the token | State updated before the token transfer (`fund`, `refund`, `release`); only allowlisted tokens accepted (T-14); Soroban forbids contract re-entry. The ordering can't be observed by a test (moving the write after the transfer passes every test), so it is enforced by review | I-2, I-3 | Ordering: review only. Repeated ids: `fund_with_repeated_id_fails_and_charges_nothing`, `refund_with_repeated_id_fails_and_pays_nothing` |
| T-7 | Funds stuck forever | Refund path for every funded state before review (Ready after the Ready timeout); refunds work while paused. A release the payee can't receive fails with `TransferFailed` and leaves the money in escrow; a payee change (PR 3) is the recovery path | I-10, I-11 | `refund_works_while_escrow_and_factory_are_paused`, `refund_from_ready_after_the_timeout_works_while_paused`, `release_to_a_payee_who_cannot_receive_fails_with_transfer_failed_and_changes_nothing`, `random_sequences_match_the_model_and_every_milestone_can_settle` (randomised, against a reference model) |
| T-8 | State archived mid-project | Bump-on-access plus a keeper; archived entries are restorable | — | TODO |
| T-9 | Front-run initialisation | Governance signature required inside `init` (Factory signature for escrows) | — | Escrow: `init_fails_when_wrong_address_signs`, `init_is_authorised_by_factory_only`. Registry and Site Registry: `init_fails_when_wrong_address_signs` |
| T-10 | Malicious upgrade | Escrow immutable; other contracts behind a 7-day timelock (timelock planned, see spec) | I-6 | TODO |
| T-11 | Attestation credited to the wrong site | Site checks use the site's unique `index` as `milestone_id`, not a constant; an unknown index fails with `SiteNotFound`, so `assign` aborts | — | `attestations_are_credited_to_the_site_at_their_index`, `each_site_receives_only_the_attestations_sent_to_its_index`, `on_attestation_for_an_unknown_index_fails_with_site_not_found`, `assigning_to_an_unknown_site_index_aborts` |
| T-12 | Project created on rejected, unchecked or unknown land | Factory calls `SiteReader::get_grade` and accepts only Approved or ApprovedWithRisk: missing → `SiteNotFound`, Rejected → `SiteRejected`, Pending → `SiteNotApproved`. Grading Approved or ApprovedWithRisk needs a recorded Pass (`NoPassingAttestation`) | — | Site Registry: `get_grade_follows_the_site_and_is_none_for_an_unknown_site`, `record_grade_approved_without_a_pass_fails_with_no_passing_attestation`, `record_grade_with_an_id_not_recorded_on_the_site_fails_with_unknown_attestation`. Factory: TODO (Factory PR) |
| T-13 | Funding or release during an incident | Escrow checks its own `paused` flag and `factory.is_paused()` in `fund` and `release` | I-10 | `escrow_pause_blocks_fund`, `factory_pause_blocks_fund`, `escrow_pause_blocks_release`, `factory_pause_blocks_release`, `random_sequences_match_the_model_and_every_milestone_can_settle` (randomised, against a reference model) |
| T-14 | Malicious or non-standard token: re-entrancy through transfer hooks, fee-on-transfer (escrow receives less than the milestone amount), or arbitrary code | Factory token allowlist managed by governance; `create_project` fails with `TokenNotAllowed` for anything else. v0 allows only the USDC Stellar Asset Contract | I-2, I-3 | TODO |
| T-15 | Owner pulls the money back after the contractor has finished the work (marked Ready), before an inspection can happen | `refund` from Ready only once `ready_at + ready_timeout` has passed (`DelayNotElapsed` before); a failed re-check restarts the timeout; a Fail in Ready doesn't | I-11 | `refund_from_ready_fails_one_second_before_the_timeout_and_succeeds_exactly_at_it`, `failed_recheck_restarts_the_timeout`, `fail_in_ready_does_not_restart_the_timeout`, `random_sequences_match_the_model_and_every_milestone_can_settle` (randomised, against a reference model) |
| T-16 | Owner redirects the payment for finished work to another address (for example proposing in Funded, waiting for the contractor to mark Ready, then executing) | From Ready onwards `propose_payee` needs the current payee's signature too; an owner-only change from Funded can't be executed once the milestone is Ready (`PayeeConsentRequired`); the payee can cancel from Ready onwards | I-7 | `propose_from_ready_onwards_fails_with_the_owner_alone_or_the_payee_alone`, `an_owner_only_proposal_from_funded_cannot_be_executed_once_the_work_is_ready`, `current_payee_can_cancel_from_ready_onwards`, `random_sequences_match_the_model_and_every_milestone_can_settle` (randomised, against a reference model) |
| T-17 | Owner of a Rejected site reopens it for building by uploading any new document hash | `update_documents` resets the grade to Pending, which the Factory doesn't accept (`SiteNotApproved`), and clears the recorded attestations, so checks on the old documents can't justify a new grade; only the operator grades, and never to Pending (`InvalidGrade`) | — | `update_documents_resets_to_pending_clears_attestations_keeps_builders_and_emits`, `a_rejected_site_can_apply_again_with_new_documents`, `record_grade_pending_fails_with_invalid_grade_before_the_site_lookup`. Factory: TODO (Factory PR) |
| T-18 | Project created on someone else's approved site, so it looks as if the creator's land was checked | Factory requires `SiteReader::can_build(site_id, owner)`: the site's owner or a builder the owner named (`NotAuthorisedForSite`). Only the site owner can add or remove builders; the owner and the Site Registry can't be builders | — | `can_build_is_true_only_for_the_owner_and_current_builders`, `add_builder_fails_when_wrong_address_signs`, `remove_builder_fails_when_wrong_address_signs`, `the_owner_or_the_site_registry_as_a_builder_fails_with_invalid_builder`, `reads_work_through_the_site_reader_interface`. Factory: TODO (Factory PR) |
| T-19 | A site's lists grow until site checks become too expensive or fail | At most `MAX_SITE_ATTESTATIONS` (32) recorded attestations and `MAX_BUILDERS` (5) builders; `just cost` measures a site check on the largest possible site | — | `on_attestation_records_up_to_the_limit_then_fails_with_too_many_attestations`, `a_submission_to_a_full_site_reverts_in_the_registry`, `add_builder_up_to_the_limit_then_fails_with_too_many_builders`, `site_check_on_the_largest_site_stays_under_half_of_mainnet_limits` |

## Known gaps and open items

- **Payee disappears on an Approved milestone (v0 limitation).** If the payee loses their keys or stops responding after the milestone is Ready or later, the money can stay in escrow for good: `release` pays an address nobody controls (or fails with `TransferFailed` if the account can't receive), the owner can't refund past Ready (after Ready only once the Ready timeout passes, and never from InReview, Challenged or Approved), and a payee change needs the payee's signature. Governance can't move escrowed funds, by design. A v1 dispute module could add a recovery path. The randomised test's liveness check allows exactly this case and names it when it occurs.
- **Who owns the land is decided off-chain.** `Site.owner` is the applicant whose right to build was verified by the land check (own title, inheritance papers such as letters of administration, or the title holder's signed consent), not necessarily the title holder. Family land disputes are resolved off-chain; the land check reduces the risk (for example by requiring consent from the family head), but the contract doesn't decide ownership.
- **Two buyers, one plot.** `site_id` includes the owner, so the same boundary registered by two owners gives two sites, each checked and graded on its own documents. The registry doesn't decide between them; the land check is where a competing claim should surface.
- **Grades and builders are checked only at project creation.** A downgrade (for example to Rejected after a later problem) or a removed builder blocks new projects but doesn't affect existing escrows, which never read the site, by design: governance and the operator can't freeze escrowed funds. The owner can still refund anything that hasn't been reviewed. Attestations made after grading aren't recorded on the site but stay public in the Attestation Registry under the site's index.
- **Operator assignment power.** The operator chooses which inspector is assigned; collusion between operator and inspector is mitigated only by owner re-checks and public events until v1 adds verifiable randomness.
- **Timelock not yet specified in detail.** `set_escrow_wasm` and contract upgrades are governance-only stubs until the timelock PR lands.

## Off-chain threats (to be written)

- Relayer XLM drain; rate limits per user and per contract
- Keeper failure (missed releases, TTL expiry)
- Operator / governance key compromise and rotation procedure
- Inspector evidence forgery (GPS spoofing, replayed media); challenge-code handling
- Payout partner failure or mismatched payout references
- Smart account signer addition (48-hour delay) and recovery
