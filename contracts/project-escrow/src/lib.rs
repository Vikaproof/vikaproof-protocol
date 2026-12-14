//! Project Escrow: holds a project's funded milestones and sends each one to exactly two
//! places, its payee or the owner. Deployed per project by the Factory. Immutable in v0.
//! See spec "Project Escrow".
#![no_std]

pub mod errors;
pub mod events;
pub mod storage;
pub mod types;

#[cfg(test)]
mod invariants;
#[cfg(test)]
mod mocks;
#[cfg(test)]
mod test;

use soroban_sdk::{contract, contractimpl, token::TokenClient, Address, BytesN, Env, Vec};
use vikaproof_shared::interfaces::ProjectIndexClient;
use vikaproof_shared::limits::{
    MAX_CHALLENGE_WINDOW, MAX_DELAY, MAX_MILESTONES, MAX_REQUIRED_PASSES,
};
use vikaproof_shared::ttl::bump_instance;

use events::{
    Approved, AttestationCounted, Challenged, Funded, MilestoneCancelled, MilestonesAdded,
    PayeeCancelled, PayeeChanged, PayeeProposed, Ready, Refunded, Released, ReviewReset,
    ReviewStarted,
};

pub use errors::Error;
pub use types::{
    Config, Kind, Milestone, MilestoneInput, PayeeChange, PendingPayee, State, Verdict,
};

#[contract]
pub struct ProjectEscrow;

#[contractimpl]
impl ProjectEscrow {
    /// Stores config and the schedule; every milestone starts in Draft. Requires
    /// `config.factory.require_auth()`, once. `payee_delay` and `ready_timeout` must be in
    /// `1..=MAX_DELAY`, and the schedule must have 1 to `MAX_MILESTONES` valid inputs.
    /// Implements `EscrowInit`.
    /// See spec "Project Escrow > Functions".
    pub fn init(env: Env, config: Config, milestones: Vec<MilestoneInput>) -> Result<(), Error> {
        bump_instance(&env);
        if storage::is_initialized(&env) {
            return Err(Error::AlreadyInitialized);
        }
        config.factory.require_auth();
        let delays = 1..=MAX_DELAY;
        if !delays.contains(&config.payee_delay) || !delays.contains(&config.ready_timeout) {
            return Err(Error::InvalidConfig);
        }
        storage::set_config(&env, &config);
        append_milestones(&env, &milestones)
    }

    /// Appends milestones in Draft (BOQ revisions), with ids continuing from the current
    /// count. Owner auth. Same input checks as `init`, with `MAX_MILESTONES` counted across
    /// the whole project. See spec "Project Escrow > Functions".
    pub fn add_milestones(env: Env, inputs: Vec<MilestoneInput>) -> Result<(), Error> {
        bump_instance(&env);
        storage::config(&env)?.owner.require_auth();
        append_milestones(&env, &inputs)
    }

    /// Draft -> Cancelled. Owner auth. See spec "Project Escrow > Functions".
    pub fn cancel_milestone(env: Env, id: u32) -> Result<(), Error> {
        bump_instance(&env);
        storage::config(&env)?.owner.require_auth();
        let mut milestone = storage::milestone(&env, id)?;
        if milestone.state != State::Draft {
            return Err(Error::WrongState);
        }
        milestone.state = State::Cancelled;
        storage::set_milestone(&env, id, &milestone);

        MilestoneCancelled { id }.publish(&env);
        Ok(())
    }

    /// Replaces payee and payout reference at once while in Draft. Owner auth. The payee
    /// can't be the escrow itself. See spec "Project Escrow > Functions".
    pub fn set_payee(
        env: Env,
        id: u32,
        payee: Address,
        payout_ref: BytesN<32>,
    ) -> Result<(), Error> {
        bump_instance(&env);
        storage::config(&env)?.owner.require_auth();
        let mut milestone = storage::milestone(&env, id)?;
        if milestone.state != State::Draft {
            return Err(Error::WrongState);
        }
        validate_payee(&env, &payee)?;
        milestone.input.payee = payee.clone();
        milestone.input.payout_ref = payout_ref;
        storage::set_milestone(&env, id, &milestone);

        PayeeChanged { id, payee }.publish(&env);
        Ok(())
    }

    /// Pulls the exact total from the owner; each milestone Draft -> Funded. Owner auth.
    /// Fails with `Paused` if this escrow or the Factory is paused. A repeated id fails with
    /// `WrongState`, and any error reverts the whole call.
    /// See spec "Project Escrow > Functions".
    pub fn fund(env: Env, ids: Vec<u32>) -> Result<(), Error> {
        bump_instance(&env);
        let config = storage::config(&env)?;
        config.owner.require_auth();
        // A read-only precondition on the trusted Factory, not an interaction.
        if config.paused || ProjectIndexClient::new(&env, &config.factory).is_paused() {
            return Err(Error::Paused);
        }
        if ids.is_empty() {
            return Err(Error::EmptyInput);
        }

        // Each milestone is written before the next id is read, so a repeated id sees
        // Funded and fails instead of being charged twice.
        let mut total: i128 = 0;
        for id in ids.iter() {
            let mut milestone = storage::milestone(&env, id)?;
            if milestone.state != State::Draft {
                return Err(Error::WrongState);
            }
            total = total
                .checked_add(milestone.input.amount)
                .ok_or(Error::Overflow)?;
            milestone.state = State::Funded;
            storage::set_milestone(&env, id, &milestone);
        }

        Funded { ids, total }.publish(&env);
        transfer(
            &env,
            &config.token,
            &config.owner,
            &env.current_contract_address(),
            total,
        )
    }

    /// Funded -> Ready, recording `ready_at`. Milestone's ready signer auth.
    /// See spec "Project Escrow > Functions".
    pub fn mark_ready(env: Env, id: u32) -> Result<(), Error> {
        bump_instance(&env);
        storage::config(&env)?;
        let mut milestone = storage::milestone(&env, id)?;
        let ready_signer = milestone.input.ready_signer.clone();
        ready_signer.require_auth();
        if milestone.state != State::Funded {
            return Err(Error::WrongState);
        }
        milestone.state = State::Ready;
        milestone.ready_at = env.ledger().timestamp();
        storage::set_milestone(&env, id, &milestone);

        Ready { id, ready_signer }.publish(&env);
        Ok(())
    }

    /// Counts a verdict in Ready, InReview or Challenged. Attestation Registry only.
    /// Implements `AttestationTarget`.
    /// See spec "Project Escrow > Attestation rules in on_attestation".
    pub fn on_attestation(
        env: Env,
        milestone_id: u32,
        attestation_id: u64,
        inspector: Address,
        verdict: Verdict,
        is_recheck: bool,
    ) -> Result<(), Error> {
        bump_instance(&env);
        storage::config(&env)?.registry.require_auth();
        let id = milestone_id;
        let mut milestone = storage::milestone(&env, id)?;
        let now = env.ledger().timestamp();

        let mut outcome = Outcome::Recorded;
        match (milestone.state, verdict, is_recheck) {
            (State::Ready, Verdict::Pass, _) => {
                add_pass(&mut milestone, &inspector)?;
                if milestone.passed_by.len() >= milestone.input.required_passes {
                    milestone.state = State::InReview;
                    milestone.review_started_at = now;
                    outcome = Outcome::ReviewStarted;
                }
            }
            (State::Ready, Verdict::Fail, _) => milestone.passed_by = Vec::new(&env),
            (State::Ready, Verdict::Partial, _) => {}
            (State::Challenged, Verdict::Pass, true) => {
                add_pass(&mut milestone, &inspector)?;
                milestone.state = State::Approved;
                outcome = Outcome::Approved;
            }
            (State::InReview | State::Challenged, Verdict::Partial | Verdict::Fail, true) => {
                milestone.state = State::Ready;
                milestone.passed_by = Vec::new(&env);
                milestone.review_started_at = 0;
                milestone.ready_at = now;
                outcome = Outcome::ReviewReset;
            }
            // A re-check Pass in InReview, or a late first inspection in InReview or
            // Challenged: recorded by the registry and the event, nothing else.
            (State::InReview | State::Challenged, _, _) => {}
            _ => return Err(Error::WrongState),
        }
        storage::set_milestone(&env, id, &milestone);

        AttestationCounted {
            id,
            attestation_id,
            verdict,
            passes: milestone.passed_by.len(),
        }
        .publish(&env);
        match outcome {
            Outcome::Recorded => {}
            Outcome::ReviewStarted => ReviewStarted {
                id,
                window_ends_at: window_ends_at(&milestone),
            }
            .publish(&env),
            Outcome::Approved => Approved { id, early: false }.publish(&env),
            Outcome::ReviewReset => ReviewReset { id, attestation_id }.publish(&env),
        }
        Ok(())
    }

    /// InReview -> Approved, before or after the window closes. Owner auth.
    /// See spec "Project Escrow > Functions".
    pub fn approve_early(env: Env, id: u32) -> Result<(), Error> {
        bump_instance(&env);
        storage::config(&env)?.owner.require_auth();
        let mut milestone = storage::milestone(&env, id)?;
        if milestone.state != State::InReview {
            return Err(Error::WrongState);
        }
        milestone.state = State::Approved;
        storage::set_milestone(&env, id, &milestone);

        Approved { id, early: true }.publish(&env);
        Ok(())
    }

    /// InReview -> Challenged while `now < window_ends_at`. Owner auth.
    /// See spec "Project Escrow > Functions".
    pub fn challenge(env: Env, id: u32, reason_hash: BytesN<32>) -> Result<(), Error> {
        bump_instance(&env);
        storage::config(&env)?.owner.require_auth();
        let mut milestone = storage::milestone(&env, id)?;
        if milestone.state != State::InReview {
            return Err(Error::WrongState);
        }
        if env.ledger().timestamp() >= window_ends_at(&milestone) {
            return Err(Error::WindowClosed);
        }
        milestone.state = State::Challenged;
        storage::set_milestone(&env, id, &milestone);

        Challenged { id, reason_hash }.publish(&env);
        Ok(())
    }

    /// Transfers the recorded amount to the current payee, from Approved, or from InReview
    /// once `now >= window_ends_at`. Anyone. Fails with `Paused` if this escrow or the
    /// Factory is paused, and with `TransferFailed` (changing nothing) if the payee can't
    /// receive the token. Clears any pending payee change.
    /// See spec "Project Escrow > Functions".
    pub fn release(env: Env, id: u32) -> Result<(), Error> {
        bump_instance(&env);
        let config = storage::config(&env)?;
        // A read-only precondition on the trusted Factory, not an interaction.
        if config.paused || ProjectIndexClient::new(&env, &config.factory).is_paused() {
            return Err(Error::Paused);
        }
        let mut milestone = storage::milestone(&env, id)?;
        match milestone.state {
            State::Approved => {}
            State::InReview => {
                if env.ledger().timestamp() < window_ends_at(&milestone) {
                    return Err(Error::WindowOpen);
                }
            }
            _ => return Err(Error::WrongState),
        }
        milestone.state = State::Released;
        // A pending payee change ends with the milestone; no separate event.
        milestone.pending_payee = PayeeChange::None;
        storage::set_milestone(&env, id, &milestone);

        let input = milestone.input;
        Released {
            id,
            payee: input.payee.clone(),
            amount: input.amount,
            payout_ref: input.payout_ref,
        }
        .publish(&env);
        transfer(
            &env,
            &config.token,
            &env.current_contract_address(),
            &input.payee,
            input.amount,
        )
    }

    /// Transfers amounts back to the owner from Funded, or from Ready once `ready_timeout`
    /// has passed since `ready_at`, clearing any pending payee change. Owner auth. Works
    /// while paused. A repeated id fails with `WrongState`, and any error reverts the
    /// whole call.
    /// See spec "Project Escrow > Functions".
    pub fn refund(env: Env, ids: Vec<u32>) -> Result<(), Error> {
        bump_instance(&env);
        let config = storage::config(&env)?;
        config.owner.require_auth();
        if ids.is_empty() {
            return Err(Error::EmptyInput);
        }

        // Pays the recorded milestone amounts, never the token balance.
        let mut total: i128 = 0;
        for id in ids.iter() {
            let mut milestone = storage::milestone(&env, id)?;
            check_refundable(&env, &config, &milestone)?;
            total = total
                .checked_add(milestone.input.amount)
                .ok_or(Error::Overflow)?;
            milestone.state = State::Refunded;
            // A pending payee change ends with the milestone; no separate event.
            milestone.pending_payee = PayeeChange::None;
            storage::set_milestone(&env, id, &milestone);
        }

        Refunded { ids, total }.publish(&env);
        transfer(
            &env,
            &config.token,
            &env.current_contract_address(),
            &config.owner,
            total,
        )
    }

    /// Stores a pending payee change with `effective_at = now + payee_delay`, replacing any
    /// existing one and restarting the delay. Owner auth in Funded; owner and current
    /// payee auth in Ready, InReview, Challenged or Approved, because the work has been
    /// claimed done. See spec "Project Escrow > Payee change rules".
    pub fn propose_payee(
        env: Env,
        id: u32,
        payee: Address,
        payout_ref: BytesN<32>,
    ) -> Result<(), Error> {
        bump_instance(&env);
        let config = storage::config(&env)?;
        config.owner.require_auth();
        let mut milestone = storage::milestone(&env, id)?;
        let payee_consented = if milestone.state == State::Funded {
            false
        } else if needs_payee_consent(milestone.state) {
            // A second `require_auth` for the same address would need a second
            // signature, so an owner who is also the payee signs once.
            if milestone.input.payee != config.owner {
                milestone.input.payee.require_auth();
            }
            true
        } else {
            return Err(Error::WrongState);
        };
        validate_payee(&env, &payee)?;

        let effective_at = env.ledger().timestamp().saturating_add(config.payee_delay);
        milestone.pending_payee = PayeeChange::Pending(PendingPayee {
            payee: payee.clone(),
            payout_ref,
            effective_at,
            payee_consented,
        });
        storage::set_milestone(&env, id, &milestone);

        PayeeProposed {
            id,
            payee,
            effective_at,
        }
        .publish(&env);
        Ok(())
    }

    /// Applies the pending payee change once `now >= effective_at`, while the milestone
    /// holds money. Anyone. A change proposed in Funded without the payee's signature
    /// can't be applied once the milestone is Ready or later (`PayeeConsentRequired`).
    /// See spec "Project Escrow > Payee change rules".
    pub fn execute_payee(env: Env, id: u32) -> Result<(), Error> {
        bump_instance(&env);
        storage::config(&env)?;
        let mut milestone = storage::milestone(&env, id)?;
        if !holds_money(milestone.state) {
            return Err(Error::WrongState);
        }
        let pending = milestone
            .pending_payee
            .take()
            .ok_or(Error::NoPendingPayee)?;
        if env.ledger().timestamp() < pending.effective_at {
            return Err(Error::DelayNotElapsed);
        }
        if needs_payee_consent(milestone.state) && !pending.payee_consented {
            return Err(Error::PayeeConsentRequired);
        }
        milestone.input.payee = pending.payee.clone();
        milestone.input.payout_ref = pending.payout_ref;
        storage::set_milestone(&env, id, &milestone);

        PayeeChanged {
            id,
            payee: pending.payee,
        }
        .publish(&env);
        Ok(())
    }

    /// Deletes the pending payee change. `by` must sign and be the owner, or the current
    /// payee while the milestone is Ready, InReview, Challenged or Approved (withdrawing
    /// consent); anyone else gets `Unauthorized`.
    /// See spec "Project Escrow > Payee change rules".
    pub fn cancel_payee(env: Env, id: u32, by: Address) -> Result<(), Error> {
        bump_instance(&env);
        let config = storage::config(&env)?;
        by.require_auth();
        let mut milestone = storage::milestone(&env, id)?;
        let pending = milestone
            .pending_payee
            .take()
            .ok_or(Error::NoPendingPayee)?;
        let is_consenting_payee =
            by == milestone.input.payee && needs_payee_consent(milestone.state);
        if by != config.owner && !is_consenting_payee {
            return Err(Error::Unauthorized);
        }
        storage::set_milestone(&env, id, &milestone);

        PayeeCancelled {
            id,
            payee: pending.payee,
            by,
        }
        .publish(&env);
        Ok(())
    }

    /// Blocks `fund` and `release`. Governance auth.
    /// See spec "Project Escrow > Functions" and "Governance > Pause".
    pub fn pause(env: Env) -> Result<(), Error> {
        set_paused(&env, true)
    }

    /// Allows `fund` and `release`. Governance auth.
    /// See spec "Project Escrow > Functions" and "Governance > Pause".
    pub fn unpause(env: Env) -> Result<(), Error> {
        set_paused(&env, false)
    }

    /// Fails with `NotInitialized` if config is missing. See spec "Project Escrow > Functions".
    pub fn get_config(env: Env) -> Result<Config, Error> {
        bump_instance(&env);
        storage::config(&env)
    }

    /// Fails with `NotInitialized` if config is missing.
    /// See spec "Project Escrow > Functions".
    pub fn get_milestone(env: Env, id: u32) -> Result<Milestone, Error> {
        bump_instance(&env);
        storage::config(&env)?;
        storage::milestone(&env, id)
    }

    /// Fails with `NotInitialized` if config is missing.
    /// See spec "Project Escrow > Functions".
    pub fn get_pending_payee(env: Env, id: u32) -> Result<Option<PendingPayee>, Error> {
        bump_instance(&env);
        storage::config(&env)?;
        Ok(storage::milestone(&env, id)?.pending_payee.get())
    }

    /// Owner, all payees, all ready signers and all pending payees, each once;
    /// `milestone_id` is ignored (project-wide conflict check). Fails with `NotInitialized` if config is missing. Implements
    /// `AttestationTarget`. See spec "Project Escrow > Functions".
    pub fn get_parties(env: Env, milestone_id: u32) -> Result<Vec<Address>, Error> {
        // Project-wide check; the name stays in the interface for `AttestationTarget`.
        let _ = milestone_id;
        bump_instance(&env);
        let config = storage::config(&env)?;
        let mut parties = Vec::new(&env);
        push_unique(&mut parties, config.owner);
        for id in 0..storage::milestone_count(&env) {
            let milestone = storage::milestone(&env, id)?;
            push_unique(&mut parties, milestone.input.payee);
            push_unique(&mut parties, milestone.input.ready_signer);
            if let PayeeChange::Pending(pending) = milestone.pending_payee {
                push_unique(&mut parties, pending.payee);
            }
        }
        Ok(parties)
    }

    /// See spec "Shared conventions".
    pub fn version(_env: Env) -> u32 {
        1
    }
}

/// What a counted attestation did to the milestone, for the follow-up event.
enum Outcome {
    Recorded,
    ReviewStarted,
    Approved,
    ReviewReset,
}

/// The only place that decides whether a milestone can be refunded: Funded always, Ready
/// only once `ready_timeout` has passed since `ready_at` (else `DelayNotElapsed`), so a
/// contractor who has finished the work gets time for the inspection.
/// See spec "Project Escrow > Ready timeout".
fn check_refundable(env: &Env, config: &Config, milestone: &Milestone) -> Result<(), Error> {
    match milestone.state {
        State::Funded => Ok(()),
        State::Ready => {
            let refundable_at = milestone.ready_at.saturating_add(config.ready_timeout);
            if env.ledger().timestamp() < refundable_at {
                return Err(Error::DelayNotElapsed);
            }
            Ok(())
        }
        _ => Err(Error::WrongState),
    }
}

/// States that hold money (spec I-3).
fn holds_money(state: State) -> bool {
    matches!(
        state,
        State::Funded | State::Ready | State::InReview | State::Challenged | State::Approved
    )
}

/// States where the work has been claimed done, so a payee change needs the current
/// payee's signature too. See spec "Project Escrow > Payee change rules".
fn needs_payee_consent(state: State) -> bool {
    matches!(
        state,
        State::Ready | State::InReview | State::Challenged | State::Approved
    )
}

/// Adds a passing inspector, rejecting one who has already passed this milestone.
fn add_pass(milestone: &mut Milestone, inspector: &Address) -> Result<(), Error> {
    if milestone.passed_by.contains(inspector) {
        return Err(Error::DuplicateInspector);
    }
    milestone.passed_by.push_back(inspector.clone());
    Ok(())
}

/// End of the challenge window. Can't saturate while `challenge_window` is capped at
/// `MAX_CHALLENGE_WINDOW`.
fn window_ends_at(milestone: &Milestone) -> u64 {
    milestone
        .review_started_at
        .saturating_add(milestone.input.challenge_window)
}

fn push_unique(list: &mut Vec<Address>, addr: Address) {
    if !list.contains(&addr) {
        list.push_back(addr);
    }
}

/// Moves `amount` of `token` and maps any failure to `TransferFailed`, so a token's own
/// error code is never mistaken for one of the escrow's. The caller returns the error,
/// which reverts every write and event made earlier in the call.
fn transfer(
    env: &Env,
    token: &Address,
    from: &Address,
    to: &Address,
    amount: i128,
) -> Result<(), Error> {
    match TokenClient::new(env, token).try_transfer(from, to, &amount) {
        Ok(Ok(())) => Ok(()),
        _ => Err(Error::TransferFailed),
    }
}

/// Sets this escrow's own pause flag. Governance auth. Setting the current value again is
/// allowed and still emits the event. Moves no tokens (I-6).
fn set_paused(env: &Env, paused: bool) -> Result<(), Error> {
    bump_instance(env);
    let mut config = storage::config(env)?;
    config.governance.require_auth();
    config.paused = paused;
    storage::set_config(env, &config);

    let by = config.governance;
    if paused {
        events::Paused { by }.publish(env);
    } else {
        events::Unpaused { by }.publish(env);
    }
    Ok(())
}

/// Validates and stores `inputs` as Draft milestones after the existing ones, then emits
/// `milestones_added`. Fails with `EmptyInput` for an empty list and `TooManyMilestones` if
/// the project would exceed `MAX_MILESTONES`; nothing is written if any input is invalid.
fn append_milestones(env: &Env, inputs: &Vec<MilestoneInput>) -> Result<(), Error> {
    if inputs.is_empty() {
        return Err(Error::EmptyInput);
    }
    let first_id = storage::milestone_count(env);
    let total = first_id
        .checked_add(inputs.len())
        .ok_or(Error::TooManyMilestones)?;
    if total > MAX_MILESTONES {
        return Err(Error::TooManyMilestones);
    }
    for input in inputs.iter() {
        validate_input(env, &input)?;
    }

    for (id, input) in (first_id..total).zip(inputs.iter()) {
        let milestone = Milestone {
            input,
            state: State::Draft,
            passed_by: Vec::new(env),
            review_started_at: 0,
            ready_at: 0,
            pending_payee: PayeeChange::None,
        };
        storage::set_milestone(env, id, &milestone);
    }
    storage::set_milestone_count(env, total);

    MilestonesAdded {
        first_id,
        count: inputs.len(),
    }
    .publish(env);
    Ok(())
}

/// Rejects a non-positive amount (`InvalidAmount`), a `required_passes` outside
/// `1..=MAX_REQUIRED_PASSES`, a `challenge_window` outside `1..=MAX_CHALLENGE_WINDOW`, or
/// a payee that is the escrow itself (`InvalidMilestone`).
fn validate_input(env: &Env, input: &MilestoneInput) -> Result<(), Error> {
    if input.amount <= 0 {
        return Err(Error::InvalidAmount);
    }
    if !(1..=MAX_REQUIRED_PASSES).contains(&input.required_passes)
        || !(1..=MAX_CHALLENGE_WINDOW).contains(&input.challenge_window)
    {
        return Err(Error::InvalidMilestone);
    }
    validate_payee(env, &input.payee)
}

/// The escrow can never be a milestone's payee.
fn validate_payee(env: &Env, payee: &Address) -> Result<(), Error> {
    if *payee == env.current_contract_address() {
        return Err(Error::InvalidMilestone);
    }
    Ok(())
}
