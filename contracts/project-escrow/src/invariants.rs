//! Randomised invariant and liveness tests (spec "Invariants and test plan").
//!
//! Each case builds a project, runs a random sequence of up to `MAX_STEPS` actions across
//! every escrow function, and compares the contract with a small reference model after
//! every step: the exact result of each call (success, contract error or aborted auth),
//! every milestone, the balances of every address that can hold tokens, `get_parties`,
//! and the pause flag. A failed call must change nothing and emit nothing. At the end of
//! each case every milestone that still holds money is driven to a final state, and the
//! escrow must be left holding only tokens sent to it directly, except for the documented
//! gap: a milestone past Ready whose payee has disappeared.
//!
//! `just test` runs `DEFAULT_CASES` cases; `just fuzz` runs more (`PROPTEST_CASES`).
//! Failures are saved under `proptest-regressions/` and re-run first on every run.
//!
//! Regression seeds: a seed replays a sequence only for the generator that produced it.
//! Whenever the generator changes (the `Action` enum, its strategies or weights, `Case`,
//! or how actions are mapped to calls), first turn every seed in
//! `proptest-regressions/invariants.txt` into a deterministic hand-written test in
//! `test.rs` that runs the same minimal sequence, so the bug it found stays covered, and
//! only then clear the file.
extern crate std;

use core::sync::atomic::{AtomicUsize, Ordering};
use std::{boxed::Box, format, string::String, vec, vec::Vec};

use proptest::prelude::*;
use proptest::test_runner::{Config as RunnerConfig, FileFailurePersistence, TestRunner};
use soroban_sdk::{
    testutils::{
        Address as _, EnvTestConfig, Events as _, IssuerFlags, Ledger as _, MockAuth,
        MockAuthInvoke,
    },
    token::{StellarAssetClient, TokenClient},
    Address, BytesN, Env, IntoVal, Val,
};
use vikaproof_shared::limits::{MAX_CHALLENGE_WINDOW, MAX_MILESTONES, MAX_REQUIRED_PASSES};

use crate::mocks::{MockFactory, MockFactoryClient, MockRegistry, MockRegistryClient};
use crate::storage::DataKey;
use crate::{
    Config, Error, Kind, Milestone, MilestoneInput, PayeeChange, PendingPayee, ProjectEscrow,
    ProjectEscrowClient, State, Verdict,
};

const DEFAULT_CASES: u32 = 256;
const MAX_STEPS: usize = 40;

const UNIT: i128 = 10_000_000;
const START: u64 = 1_750_000_000;
const WINDOW: u64 = 259_200;
const SHORT_WINDOW: u64 = 600;
const PAYEE_DELAY: u64 = 172_800;
const READY_TIMEOUT: u64 = 1_209_600;
const ADVANCES: [u64; 7] = [1, 60, 3_600, 86_400, WINDOW, PAYEE_DELAY, READY_TIMEOUT];

/// Generated cases so far in this process, and the count when the first failure was
/// seen. Used to report how quickly a deliberate break is caught.
static CASES_RUN: AtomicUsize = AtomicUsize::new(0);
static FIRST_FAILURE_AT: AtomicUsize = AtomicUsize::new(0);
/// Milestones left in escrow at the end of a case because their payee disappeared.
static GAP_HITS: AtomicUsize = AtomicUsize::new(0);
/// Outcome counts per function, printed with `VIKAPROOF_STATS=1` to show what the
/// generator reaches.
static STATS: std::sync::Mutex<std::collections::BTreeMap<String, usize>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

// ------------------------------------------------------------------ generated input

#[derive(Clone, Debug)]
enum Signer {
    Right,
    /// Index into the wrong-signer pool; may land on the right signer.
    Wrong(u8),
}

#[derive(Clone, Debug)]
enum ProposeSigners {
    Owner,
    Payee,
    Both,
    Wrong(u8),
}

#[derive(Clone, Copy, Debug)]
enum Boundary {
    WindowEnd,
    ReadyTimeout,
    PayeeDelay,
}

#[derive(Clone, Debug)]
struct InputSpec {
    /// Whole tokens; 0 is invalid.
    amount: u8,
    /// Index into the payee pool; may be the owner or the escrow.
    payee: u8,
    ready_signer: u8,
    /// 0 and above `MAX_REQUIRED_PASSES` are invalid.
    passes: u32,
    short_window: bool,
    /// Above `MAX_CHALLENGE_WINDOW`; invalid.
    long_window: bool,
}

#[derive(Clone, Debug)]
enum Action {
    Fund(Vec<u8>, Signer),
    Refund(Vec<u8>, Signer),
    SetPayee(u8, u8, Signer),
    CancelMilestone(u8, Signer),
    MarkReady(u8, Signer),
    Attest {
        m: u8,
        inspector: u8,
        verdict: u8,
        recheck: bool,
    },
    AttestFromImpostor(u8),
    ApproveEarly(u8, Signer),
    Challenge(u8, Signer),
    Release(u8),
    Propose(u8, u8, ProposeSigners),
    Execute(u8),
    CancelPayee {
        m: u8,
        by: u8,
        by_signs: bool,
    },
    AddMilestones(Vec<InputSpec>, Signer),
    Pause {
        on: bool,
        right: bool,
    },
    FactoryPause(bool),
    Advance(u8),
    ToBoundary(u8, Boundary, i8),
    Block(u8, bool),
    Direct(u8),
    /// Moves a milestone one natural step on with the right signer (fund, mark ready,
    /// a pass, approve or challenge or wait out the window, a re-check, release), so
    /// sequences reach the later states often. `choice` picks among the options.
    Drive(u8, u8),
}

#[derive(Clone, Debug)]
struct Case {
    owner_balance_units: u8,
    first_payee_is_owner: bool,
    /// The third payee disappears: blocked on the token from the start and never able
    /// to sign or receive.
    lost_payee: bool,
    schedule: Vec<InputSpec>,
    actions: Vec<Action>,
}

fn signer() -> impl Strategy<Value = Signer> {
    prop_oneof![4 => Just(Signer::Right), 1 => any::<u8>().prop_map(Signer::Wrong)]
}

fn valid_input() -> impl Strategy<Value = InputSpec> {
    (1u8..=5, 0u8..4, 0u8..2, 1u32..=2, any::<bool>()).prop_map(
        |(amount, payee, ready_signer, passes, short_window)| InputSpec {
            amount,
            payee,
            ready_signer,
            passes,
            short_window,
            long_window: false,
        },
    )
}

fn any_input() -> impl Strategy<Value = InputSpec> {
    prop_oneof![
        8 => valid_input(),
        1 => (valid_input(), 0u8..5).prop_map(|(mut i, kind)| {
            match kind {
                0 => i.amount = 0,
                1 => i.passes = 0,
                2 => i.passes = MAX_REQUIRED_PASSES + 1,
                3 => i.long_window = true,
                _ => i.payee = PAYEE_IS_ESCROW,
            }
            i
        }),
    ]
}

fn action() -> impl Strategy<Value = Action> {
    let m = any::<u8>();
    prop_oneof![
        6 => (prop::collection::vec(any::<u8>(), 0..3), signer()).prop_map(|(v, s)| Action::Fund(v, s)),
        3 => (prop::collection::vec(any::<u8>(), 0..3), signer()).prop_map(|(v, s)| Action::Refund(v, s)),
        2 => (m, any::<u8>(), signer()).prop_map(|(m, p, s)| Action::SetPayee(m, p, s)),
        1 => (m, signer()).prop_map(|(m, s)| Action::CancelMilestone(m, s)),
        6 => (m, signer()).prop_map(|(m, s)| Action::MarkReady(m, s)),
        10 => (m, 0u8..5, 0u8..3, any::<bool>()).prop_map(|(m, inspector, verdict, recheck)| {
            Action::Attest { m, inspector, verdict, recheck }
        }),
        1 => m.prop_map(Action::AttestFromImpostor),
        3 => (m, signer()).prop_map(|(m, s)| Action::ApproveEarly(m, s)),
        3 => (m, signer()).prop_map(|(m, s)| Action::Challenge(m, s)),
        6 => m.prop_map(Action::Release),
        8 => (m, any::<u8>(), prop_oneof![
            1 => Just(ProposeSigners::Owner),
            1 => Just(ProposeSigners::Payee),
            2 => Just(ProposeSigners::Both),
            1 => any::<u8>().prop_map(ProposeSigners::Wrong),
        ]).prop_map(|(m, p, s)| Action::Propose(m, p, s)),
        3 => m.prop_map(Action::Execute),
        3 => (m, 0u8..4, prop::bool::weighted(0.8)).prop_map(|(m, by, by_signs)| Action::CancelPayee { m, by, by_signs }),
        2 => (prop::collection::vec(any_input(), 0..3), signer()).prop_map(|(v, s)| Action::AddMilestones(v, s)),
        1 => (prop::bool::weighted(0.4), any::<bool>()).prop_map(|(on, right)| Action::Pause { on, right }),
        1 => prop::bool::weighted(0.3).prop_map(Action::FactoryPause),
        5 => (0u8..ADVANCES.len() as u8).prop_map(Action::Advance),
        5 => (m, prop_oneof![
            Just(Boundary::WindowEnd),
            Just(Boundary::ReadyTimeout),
            Just(Boundary::PayeeDelay),
        ], -1i8..=1).prop_map(|(m, b, off)| Action::ToBoundary(m, b, off)),
        1 => (0u8..5, any::<bool>()).prop_map(|(who, blocked)| Action::Block(who, blocked)),
        1 => (1u8..=9).prop_map(Action::Direct),
        24 => (m, any::<u8>()).prop_map(|(m, c)| Action::Drive(m, c)),
    ]
}

fn case() -> impl Strategy<Value = Case> {
    (
        5u8..=40,
        prop::bool::weighted(0.2),
        prop::bool::weighted(0.15),
        prop::collection::vec(valid_input(), 1..=3),
        prop::collection::vec(action(), 0..=MAX_STEPS),
    )
        .prop_map(
            |(owner_balance_units, first_payee_is_owner, lost_payee, schedule, actions)| Case {
                owner_balance_units,
                first_payee_is_owner,
                lost_payee,
                schedule,
                actions,
            },
        )
}

// ------------------------------------------------------------------ the contract side

/// Payee pool index that resolves to the escrow itself (always invalid).
const PAYEE_IS_ESCROW: u8 = 8;

struct World<'a> {
    env: Env,
    id: Address,
    client: ProjectEscrowClient<'a>,
    token: TokenClient<'a>,
    sac: StellarAssetClient<'a>,
    factory: MockFactoryClient<'a>,
    registry: MockRegistryClient<'a>,
    impostor: MockRegistryClient<'a>,
    owner: Address,
    governance: Address,
    stranger: Address,
    /// Four payees; the owner is added as a fifth choice in `payee()`.
    payees: [Address; 4],
    ready_signers: [Address; 2],
    inspectors: [Address; 5],
}

impl World<'_> {
    fn new(case: &Case) -> Self {
        let env = Env::new_with_config(EnvTestConfig {
            capture_snapshot_at_drop: false,
        });
        env.ledger().set_timestamp(START);
        let id = env.register(ProjectEscrow, ());
        let factory = env.register(MockFactory, ());
        let registry = env.register(MockRegistry, ());
        let impostor = env.register(MockRegistry, ());
        let sac = env.register_stellar_asset_contract_v2(Address::generate(&env));
        sac.issuer().set_flag(IssuerFlags::RevocableFlag);
        let gen = || Address::generate(&env);
        let w = World {
            client: ProjectEscrowClient::new(&env, &id),
            token: TokenClient::new(&env, &sac.address()),
            sac: StellarAssetClient::new(&env, &sac.address()),
            factory: MockFactoryClient::new(&env, &factory),
            registry: MockRegistryClient::new(&env, &registry),
            impostor: MockRegistryClient::new(&env, &impostor),
            owner: gen(),
            governance: gen(),
            stranger: gen(),
            payees: [gen(), gen(), gen(), gen()],
            ready_signers: [gen(), gen()],
            inspectors: [gen(), gen(), gen(), gen(), gen()],
            id,
            env,
        };
        w.env.mock_all_auths();
        w.sac
            .mint(&w.owner, &(case.owner_balance_units as i128 * UNIT));
        w
    }

    fn config(&self) -> Config {
        Config {
            owner: self.owner.clone(),
            token: self.token.address.clone(),
            registry: self.registry.address.clone(),
            factory: self.factory.address.clone(),
            governance: self.governance.clone(),
            site_id: BytesN::from_array(&self.env, &[9; 32]),
            payee_delay: PAYEE_DELAY,
            ready_timeout: READY_TIMEOUT,
            paused: false,
        }
    }

    /// Payee pool: four payees and the owner; `PAYEE_IS_ESCROW` is the escrow.
    fn payee(&self, i: u8) -> Address {
        match i {
            PAYEE_IS_ESCROW => self.id.clone(),
            i if i % 5 == 4 => self.owner.clone(),
            i => self.payees[(i % 5) as usize].clone(),
        }
    }

    /// Pool for `Signer::Wrong`; it can land on the right signer, which the model
    /// handles like any other signature.
    fn wrong(&self, i: u8, owner_allowed: bool) -> Address {
        let pool = [
            &self.governance,
            &self.stranger,
            &self.payees[1],
            &self.ready_signers[0],
            &self.owner,
        ];
        let n = if owner_allowed { 5 } else { 4 };
        pool[(i % n) as usize].clone()
    }

    fn input(&self, spec: &InputSpec) -> MilestoneInput {
        MilestoneInput {
            kind: Kind::PhysicalWork,
            amount: spec.amount as i128 * UNIT,
            payee: self.payee(spec.payee),
            payout_ref: BytesN::from_array(&self.env, &[spec.amount; 32]),
            ready_signer: self.ready_signers[spec.ready_signer as usize % 2].clone(),
            required_passes: spec.passes,
            challenge_window: if spec.long_window {
                MAX_CHALLENGE_WINDOW + 1
            } else if spec.short_window {
                SHORT_WINDOW
            } else {
                WINDOW
            },
        }
    }

    fn inputs(&self, specs: &[InputSpec]) -> soroban_sdk::Vec<MilestoneInput> {
        let mut v = soroban_sdk::Vec::new(&self.env);
        for s in specs {
            v.push_back(self.input(s));
        }
        v
    }

    /// Sets the auths for the next call: everything (the right signer), or exactly the
    /// listed addresses signing `fn_name(args)` on the escrow.
    fn sign(&self, auth: &Auth, fn_name: &str, args: soroban_sdk::Vec<Val>) {
        match auth {
            Auth::All => self.env.mock_all_auths(),
            Auth::Only(list) => {
                let invoke = MockAuthInvoke {
                    contract: &self.id,
                    fn_name,
                    args,
                    sub_invokes: &[],
                };
                let auths: Vec<MockAuth> = list
                    .iter()
                    .map(|address| MockAuth {
                        address,
                        invoke: &invoke,
                    })
                    .collect();
                self.env.mock_auths(&auths);
            }
        }
    }

    fn snapshot(&self, count: u32) -> Snapshot {
        Snapshot {
            milestones: (0..count)
                .map(|id| self.client.get_milestone(&id))
                .collect(),
            count: self.env.as_contract(&self.id, || {
                self.env
                    .storage()
                    .instance()
                    .get(&DataKey::MilestoneCount)
                    .unwrap()
            }),
            paused: self.client.get_config().paused,
            parties: self.client.get_parties(&0).iter().collect(),
            balances: self
                .tracked()
                .iter()
                .map(|a| self.token.balance(a))
                .collect(),
        }
    }

    /// Every address that can hold tokens in a case.
    fn tracked(&self) -> Vec<Address> {
        let mut v = vec![
            self.id.clone(),
            self.owner.clone(),
            self.governance.clone(),
            self.stranger.clone(),
        ];
        v.extend(self.payees.iter().cloned());
        v.extend(self.ready_signers.iter().cloned());
        v.extend(self.inspectors.iter().cloned());
        v
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Snapshot {
    milestones: Vec<Milestone>,
    count: u32,
    paused: bool,
    parties: Vec<Address>,
    balances: Vec<i128>,
}

#[derive(Clone, Debug)]
enum Auth {
    All,
    Only(Vec<Address>),
}

/// What a call should do: succeed, fail with a contract error, or abort (failed auth).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Outcome {
    Ok,
    Err(Error),
    Abort,
}

fn outcome<T, C, I>(r: Result<Result<T, C>, Result<Error, I>>) -> Outcome
where
    C: core::fmt::Debug,
    I: core::fmt::Debug,
{
    match r {
        Ok(Ok(_)) => Outcome::Ok,
        Ok(Err(c)) => panic!("conversion error: {c:?}"),
        Err(Ok(e)) => Outcome::Err(e),
        Err(Err(_)) => Outcome::Abort,
    }
}

// ------------------------------------------------------------------ the reference model

#[derive(Clone, Debug)]
struct ModelMilestone {
    input: MilestoneInput,
    state: State,
    passed_by: Vec<Address>,
    review_started_at: u64,
    ready_at: u64,
    pending: Option<PendingPayee>,
    /// Times money left the escrow for this milestone (I-2: at most once).
    payouts: u32,
}

impl ModelMilestone {
    fn new(input: MilestoneInput) -> Self {
        ModelMilestone {
            input,
            state: State::Draft,
            passed_by: Vec::new(),
            review_started_at: 0,
            ready_at: 0,
            pending: None,
            payouts: 0,
        }
    }

    fn window_end(&self) -> u64 {
        self.review_started_at
            .saturating_add(self.input.challenge_window)
    }
}

fn holds_money(s: State) -> bool {
    matches!(
        s,
        State::Funded | State::Ready | State::InReview | State::Challenged | State::Approved
    )
}

fn needs_consent(s: State) -> bool {
    matches!(
        s,
        State::Ready | State::InReview | State::Challenged | State::Approved
    )
}

#[derive(Clone, Debug)]
struct Model {
    escrow: Address,
    owner: Address,
    governance: Address,
    ms: Vec<ModelMilestone>,
    paused: bool,
    factory_paused: bool,
    now: u64,
    blocked: Vec<Address>,
    lost: Option<Address>,
    /// (address, balance) for every tracked address.
    balances: Vec<(Address, i128)>,
    funded: i128,
    refunded: i128,
    released: i128,
    direct: i128,
    next_attestation: u64,
}

type Res = Result<(), Outcome>;

impl Model {
    fn balance(&self, a: &Address) -> i128 {
        self.balances
            .iter()
            .find(|(b, _)| b == a)
            .map(|(_, v)| *v)
            .unwrap_or(0)
    }

    fn add(&mut self, a: &Address, delta: i128) {
        match self.balances.iter_mut().find(|(b, _)| b == a) {
            Some((_, v)) => *v += delta,
            None => self.balances.push((a.clone(), delta)),
        }
    }

    fn transfer(&mut self, from: &Address, to: &Address, amount: i128) -> Res {
        if self.blocked.contains(from) || self.blocked.contains(to) || self.balance(from) < amount {
            return Err(Outcome::Err(Error::TransferFailed));
        }
        self.add(from, -amount);
        self.add(to, amount);
        Ok(())
    }

    fn get(&mut self, id: u32) -> Result<&mut ModelMilestone, Outcome> {
        self.ms
            .get_mut(id as usize)
            .ok_or(Outcome::Err(Error::MilestoneNotFound))
    }

    fn fund(&mut self, ids: &[u32], auth: &Auth) -> Res {
        need(auth, &self.owner.clone())?;
        if self.paused || self.factory_paused {
            return fail(Error::Paused);
        }
        if ids.is_empty() {
            return fail(Error::EmptyInput);
        }
        let mut total = 0;
        for &id in ids {
            let m = self.get(id)?;
            if m.state != State::Draft {
                return fail(Error::WrongState);
            }
            total += m.input.amount;
            m.state = State::Funded;
        }
        let (owner, escrow) = (self.owner.clone(), self.escrow.clone());
        self.transfer(&owner, &escrow, total)?;
        self.funded += total;
        Ok(())
    }

    fn refund(&mut self, ids: &[u32], auth: &Auth) -> Res {
        need(auth, &self.owner.clone())?;
        if ids.is_empty() {
            return fail(Error::EmptyInput);
        }
        let now = self.now;
        let mut total = 0;
        for &id in ids {
            let m = self.get(id)?;
            match m.state {
                State::Funded => {}
                State::Ready => {
                    if now < m.ready_at.saturating_add(READY_TIMEOUT) {
                        return fail(Error::DelayNotElapsed);
                    }
                }
                _ => return fail(Error::WrongState),
            }
            total += m.input.amount;
            m.state = State::Refunded;
            m.pending = None;
            m.payouts += 1;
        }
        let (owner, escrow) = (self.owner.clone(), self.escrow.clone());
        self.transfer(&escrow, &owner, total)?;
        self.refunded += total;
        Ok(())
    }

    fn set_payee(&mut self, id: u32, payee: &Address, payout_ref: &BytesN<32>, auth: &Auth) -> Res {
        need(auth, &self.owner.clone())?;
        let escrow = self.escrow.clone();
        let m = self.get(id)?;
        if m.state != State::Draft {
            return fail(Error::WrongState);
        }
        if *payee == escrow {
            return fail(Error::InvalidMilestone);
        }
        m.input.payee = payee.clone();
        m.input.payout_ref = payout_ref.clone();
        Ok(())
    }

    fn cancel_milestone(&mut self, id: u32, auth: &Auth) -> Res {
        need(auth, &self.owner.clone())?;
        let m = self.get(id)?;
        if m.state != State::Draft {
            return fail(Error::WrongState);
        }
        m.state = State::Cancelled;
        Ok(())
    }

    fn mark_ready(&mut self, id: u32, auth: &Auth) -> Res {
        let now = self.now;
        let m = self.get(id)?;
        need(auth, &m.input.ready_signer)?;
        if m.state != State::Funded {
            return fail(Error::WrongState);
        }
        m.state = State::Ready;
        m.ready_at = now;
        Ok(())
    }

    fn attest(&mut self, id: u32, inspector: &Address, verdict: Verdict, recheck: bool) -> Res {
        let now = self.now;
        let m = self.get(id)?;
        let add_pass = |m: &mut ModelMilestone| -> Res {
            if m.passed_by.contains(inspector) {
                return fail(Error::DuplicateInspector);
            }
            m.passed_by.push(inspector.clone());
            Ok(())
        };
        match (m.state, verdict, recheck) {
            (State::Ready, Verdict::Pass, _) => {
                add_pass(m)?;
                if m.passed_by.len() as u32 >= m.input.required_passes {
                    m.state = State::InReview;
                    m.review_started_at = now;
                }
            }
            (State::Ready, Verdict::Fail, _) => m.passed_by.clear(),
            (State::Ready, Verdict::Partial, _) => {}
            (State::Challenged, Verdict::Pass, true) => {
                add_pass(m)?;
                m.state = State::Approved;
            }
            (State::InReview | State::Challenged, Verdict::Partial | Verdict::Fail, true) => {
                m.state = State::Ready;
                m.passed_by.clear();
                m.review_started_at = 0;
                m.ready_at = now;
            }
            (State::InReview | State::Challenged, _, _) => {}
            _ => return fail(Error::WrongState),
        }
        Ok(())
    }

    fn approve_early(&mut self, id: u32, auth: &Auth) -> Res {
        need(auth, &self.owner.clone())?;
        let m = self.get(id)?;
        if m.state != State::InReview {
            return fail(Error::WrongState);
        }
        m.state = State::Approved;
        Ok(())
    }

    fn challenge(&mut self, id: u32, auth: &Auth) -> Res {
        need(auth, &self.owner.clone())?;
        let now = self.now;
        let m = self.get(id)?;
        if m.state != State::InReview {
            return fail(Error::WrongState);
        }
        if now >= m.window_end() {
            return fail(Error::WindowClosed);
        }
        m.state = State::Challenged;
        Ok(())
    }

    fn release(&mut self, id: u32) -> Res {
        if self.paused || self.factory_paused {
            return fail(Error::Paused);
        }
        let now = self.now;
        let m = self.get(id)?;
        match m.state {
            State::Approved => {}
            State::InReview if now < m.window_end() => return fail(Error::WindowOpen),
            State::InReview => {}
            _ => return fail(Error::WrongState),
        }
        // I-4: released only with enough distinct passes.
        assert!(m.passed_by.len() as u32 >= m.input.required_passes, "I-4");
        m.state = State::Released;
        m.pending = None;
        m.payouts += 1;
        let (payee, amount) = (m.input.payee.clone(), m.input.amount);
        let escrow = self.escrow.clone();
        self.transfer(&escrow, &payee, amount)?;
        self.released += amount;
        Ok(())
    }

    fn propose(&mut self, id: u32, payee: &Address, payout_ref: &BytesN<32>, auth: &Auth) -> Res {
        let (owner, escrow, now) = (self.owner.clone(), self.escrow.clone(), self.now);
        need(auth, &owner)?;
        let m = self.get(id)?;
        let payee_consented = if m.state == State::Funded {
            false
        } else if needs_consent(m.state) {
            if m.input.payee != owner {
                need(auth, &m.input.payee)?;
            }
            true
        } else {
            return fail(Error::WrongState);
        };
        if *payee == escrow {
            return fail(Error::InvalidMilestone);
        }
        m.pending = Some(PendingPayee {
            payee: payee.clone(),
            payout_ref: payout_ref.clone(),
            effective_at: now.saturating_add(PAYEE_DELAY),
            payee_consented,
        });
        Ok(())
    }

    fn execute(&mut self, id: u32) -> Res {
        let now = self.now;
        let m = self.get(id)?;
        if !holds_money(m.state) {
            return fail(Error::WrongState);
        }
        let p = m
            .pending
            .clone()
            .ok_or(Outcome::Err(Error::NoPendingPayee))?;
        if now < p.effective_at {
            return fail(Error::DelayNotElapsed);
        }
        if needs_consent(m.state) && !p.payee_consented {
            return fail(Error::PayeeConsentRequired);
        }
        // I-7: the change was proposed by the owner (and the payee, if needed), and the
        // delay has passed.
        m.input.payee = p.payee;
        m.input.payout_ref = p.payout_ref;
        m.pending = None;
        Ok(())
    }

    fn cancel_payee(&mut self, id: u32, by: &Address, auth: &Auth) -> Res {
        need(auth, by)?;
        let owner = self.owner.clone();
        let m = self.get(id)?;
        if m.pending.is_none() {
            return fail(Error::NoPendingPayee);
        }
        if *by != owner && !(*by == m.input.payee && needs_consent(m.state)) {
            return fail(Error::Unauthorized);
        }
        m.pending = None;
        Ok(())
    }

    fn add_milestones(&mut self, inputs: &[MilestoneInput], auth: &Auth) -> Res {
        need(auth, &self.owner.clone())?;
        if inputs.is_empty() {
            return fail(Error::EmptyInput);
        }
        if self.ms.len() + inputs.len() > MAX_MILESTONES as usize {
            return fail(Error::TooManyMilestones);
        }
        for i in inputs {
            if i.amount <= 0 {
                return fail(Error::InvalidAmount);
            }
            if !(1..=MAX_REQUIRED_PASSES).contains(&i.required_passes)
                || !(1..=MAX_CHALLENGE_WINDOW).contains(&i.challenge_window)
                || i.payee == self.escrow
            {
                return fail(Error::InvalidMilestone);
            }
        }
        self.ms
            .extend(inputs.iter().cloned().map(ModelMilestone::new));
        Ok(())
    }

    fn pause(&mut self, on: bool, auth: &Auth) -> Res {
        need(auth, &self.governance.clone())?;
        self.paused = on;
        Ok(())
    }

    fn expected_milestone(&self, env: &Env, m: &ModelMilestone) -> Milestone {
        let mut passed_by = soroban_sdk::Vec::new(env);
        for a in &m.passed_by {
            passed_by.push_back(a.clone());
        }
        Milestone {
            input: m.input.clone(),
            state: m.state,
            passed_by,
            review_started_at: m.review_started_at,
            ready_at: m.ready_at,
            pending_payee: match &m.pending {
                Some(p) => PayeeChange::Pending(p.clone()),
                None => PayeeChange::None,
            },
        }
    }

    fn expected_parties(&self) -> Vec<Address> {
        let mut v = vec![self.owner.clone()];
        let mut push = |a: &Address| {
            if !v.contains(a) {
                v.push(a.clone());
            }
        };
        for m in &self.ms {
            push(&m.input.payee);
            push(&m.input.ready_signer);
            if let Some(p) = &m.pending {
                push(&p.payee);
            }
        }
        v
    }
}

fn fail(e: Error) -> Res {
    Err(Outcome::Err(e))
}

/// Fails with `Abort` unless `addr` signed. A disappeared payee never signs.
fn need(auth: &Auth, addr: &Address) -> Res {
    match auth {
        Auth::All => Ok(()),
        Auth::Only(list) if list.contains(addr) => Ok(()),
        Auth::Only(_) => Err(Outcome::Abort),
    }
}

// ------------------------------------------------------------------ running a case

struct Run<'a> {
    w: World<'a>,
    model: Model,
    last: Snapshot,
    log: Vec<String>,
}

impl Run<'_> {
    fn new(case: &Case) -> Self {
        let w = World::new(case);
        let mut specs = case.schedule.clone();
        if case.first_payee_is_owner {
            specs[0].payee = 4;
        }
        let inputs = w.inputs(&specs);
        w.factory.init_escrow(&w.id, &w.config(), &inputs);

        let lost = case.lost_payee.then(|| w.payees[2].clone());
        let mut model = Model {
            escrow: w.id.clone(),
            owner: w.owner.clone(),
            governance: w.governance.clone(),
            ms: inputs.iter().map(ModelMilestone::new).collect(),
            paused: false,
            factory_paused: false,
            now: START,
            blocked: Vec::new(),
            lost: lost.clone(),
            balances: vec![(w.owner.clone(), case.owner_balance_units as i128 * UNIT)],
            funded: 0,
            refunded: 0,
            released: 0,
            direct: 0,
            next_attestation: 1,
        };
        if let Some(p) = lost {
            w.env.mock_all_auths();
            w.sac.set_authorized(&p, &false);
            model.blocked.push(p);
        }
        let last = w.snapshot(model.ms.len() as u32);
        let mut run = Run {
            w,
            model,
            last,
            log: Vec::new(),
        };
        run.check(true);
        run
    }

    fn id(&self, m: u8) -> u32 {
        // One past the end now and then, for MilestoneNotFound.
        if m >= 240 {
            self.model.ms.len() as u32
        } else {
            (m as usize % self.model.ms.len()) as u32
        }
    }

    /// Usually a milestone matching `wanted`, if there is one; otherwise as `id`.
    fn pick(&self, m: u8, wanted: impl Fn(&ModelMilestone) -> bool) -> u32 {
        let matching: Vec<u32> = (0..self.model.ms.len() as u32)
            .filter(|&i| wanted(&self.model.ms[i as usize]))
            .collect();
        if !m.is_multiple_of(4) && !matching.is_empty() {
            matching[m as usize % matching.len()]
        } else {
            self.id(m)
        }
    }

    fn ids(&self, v: &[u8]) -> Vec<u32> {
        v.iter().map(|&m| self.id(m)).collect()
    }

    fn sv(&self, ids: &[u32]) -> soroban_sdk::Vec<u32> {
        let mut v = soroban_sdk::Vec::new(&self.w.env);
        for &i in ids {
            v.push_back(i);
        }
        v
    }

    /// A signature set that leaves out the disappeared payee.
    fn only(&self, list: Vec<Address>) -> Auth {
        Auth::Only(
            list.into_iter()
                .filter(|a| Some(a) != self.model.lost.as_ref())
                .collect(),
        )
    }

    fn single(&self, s: &Signer, owner_allowed: bool) -> Auth {
        match s {
            Signer::Right => Auth::All,
            Signer::Wrong(i) => self.only(vec![self.w.wrong(*i, owner_allowed)]),
        }
    }

    fn payout_ref(&self, b: u8) -> BytesN<32> {
        BytesN::from_array(&self.w.env, &[b; 32])
    }

    /// Runs one escrow call: predicts the outcome on a copy of the model, makes the call,
    /// and requires the same outcome, the right events, and (on failure) no change at all.
    fn call(
        &mut self,
        what: String,
        predict: impl FnOnce(&mut Model) -> Res,
        call: impl FnOnce(&World) -> Outcome,
    ) {
        let mut next = self.model.clone();
        let expected = match predict(&mut next) {
            Ok(()) => Outcome::Ok,
            Err(o) => o,
        };
        let got = call(&self.w);
        self.log.push(format!("{what} -> {got:?}"));
        let name = what.split(' ').next().unwrap_or_default();
        *STATS
            .lock()
            .unwrap()
            .entry(format!("{name} -> {got:?}"))
            .or_default() += 1;
        assert_eq!(got, expected, "outcome of {what}\n{}", self.trail());

        let events = self.w.env.events().all();
        if got == Outcome::Ok {
            assert!(
                !events.filter_by_contract(&self.w.id).events().is_empty(),
                "{what} succeeded without an escrow event\n{}",
                self.trail()
            );
            self.model = next;
        } else {
            assert!(
                events.events().is_empty(),
                "failed {what} emitted events\n{}",
                self.trail()
            );
        }
        self.check(got != Outcome::Ok);
    }

    fn trail(&self) -> String {
        self.log.join("\n")
    }

    fn step(&mut self, a: &Action) {
        let env = self.w.env.clone();
        match a {
            Action::Fund(v, s) => {
                let ids = self.ids(v);
                let auth = self.single(s, false);
                let sv = self.sv(&ids);
                self.call(
                    format!("fund {ids:?} {s:?}"),
                    |m| m.fund(&ids, &auth),
                    |w| {
                        w.sign(&auth, "fund", (sv.clone(),).into_val(&w.env));
                        outcome(w.client.try_fund(&sv))
                    },
                );
            }
            Action::Refund(v, s) => {
                let ids = self.ids(v);
                let auth = self.single(s, true);
                let sv = self.sv(&ids);
                self.call(
                    format!("refund {ids:?} {s:?}"),
                    |m| m.refund(&ids, &auth),
                    |w| {
                        w.sign(&auth, "refund", (sv.clone(),).into_val(&w.env));
                        outcome(w.client.try_refund(&sv))
                    },
                );
            }
            Action::SetPayee(m, p, s) => {
                let (id, payee, auth, r) = (
                    self.id(*m),
                    self.w.payee(*p),
                    self.single(s, true),
                    self.payout_ref(*p),
                );
                self.call(
                    format!("set_payee {id} {s:?}"),
                    |md| md.set_payee(id, &payee, &r, &auth),
                    |w| {
                        w.sign(
                            &auth,
                            "set_payee",
                            (id, payee.clone(), r.clone()).into_val(&w.env),
                        );
                        outcome(w.client.try_set_payee(&id, &payee, &r))
                    },
                );
            }
            Action::CancelMilestone(m, s) => {
                let (id, auth) = (self.id(*m), self.single(s, true));
                self.call(
                    format!("cancel_milestone {id} {s:?}"),
                    |md| md.cancel_milestone(id, &auth),
                    |w| {
                        w.sign(&auth, "cancel_milestone", (id,).into_val(&w.env));
                        outcome(w.client.try_cancel_milestone(&id))
                    },
                );
            }
            Action::MarkReady(m, s) => {
                let (id, auth) = (self.id(*m), self.single(s, true));
                self.call(
                    format!("mark_ready {id} {s:?}"),
                    |md| md.mark_ready(id, &auth),
                    |w| {
                        w.sign(&auth, "mark_ready", (id,).into_val(&w.env));
                        outcome(w.client.try_mark_ready(&id))
                    },
                );
            }
            Action::Attest {
                m,
                inspector,
                verdict,
                recheck,
            } => {
                let id = self.id(*m);
                let inspector = self.w.inspectors[*inspector as usize % 5].clone();
                let verdict =
                    [Verdict::Pass, Verdict::Partial, Verdict::Fail][*verdict as usize % 3];
                self.attest(id, &inspector, verdict, *recheck);
            }
            Action::AttestFromImpostor(m) => {
                let id = self.id(*m);
                let inspector = self.w.inspectors[0].clone();
                self.call(
                    format!("on_attestation {id} from an impostor"),
                    |_| Err(Outcome::Abort),
                    |w| {
                        w.env.set_auths(&[]);
                        outcome(w.impostor.try_attest(
                            &w.id,
                            &id,
                            &999,
                            &inspector,
                            &Verdict::Pass,
                            &true,
                        ))
                    },
                );
            }
            Action::ApproveEarly(m, s) => {
                let (id, auth) = (self.id(*m), self.single(s, true));
                self.call(
                    format!("approve_early {id} {s:?}"),
                    |md| md.approve_early(id, &auth),
                    |w| {
                        w.sign(&auth, "approve_early", (id,).into_val(&w.env));
                        outcome(w.client.try_approve_early(&id))
                    },
                );
            }
            Action::Challenge(m, s) => {
                let (id, auth) = (self.id(*m), self.single(s, true));
                let reason = self.payout_ref(0xCC);
                self.call(
                    format!("challenge {id} {s:?}"),
                    |md| md.challenge(id, &auth),
                    |w| {
                        w.sign(&auth, "challenge", (id, reason.clone()).into_val(&w.env));
                        outcome(w.client.try_challenge(&id, &reason))
                    },
                );
            }
            Action::Release(m) => self.release(self.id(*m)),
            Action::Drive(m, choice) => self.drive(self.id(*m), *choice),
            Action::Propose(m, p, s) => {
                let id = self.id(*m);
                let payee = self.w.payee(*p);
                let r = self.payout_ref(0xAB);
                let current = self
                    .model
                    .ms
                    .get(id as usize)
                    .map(|m| m.input.payee.clone())
                    .unwrap_or_else(|| self.w.stranger.clone());
                let owner = self.w.owner.clone();
                let auth = match s {
                    ProposeSigners::Owner => self.only(vec![owner]),
                    ProposeSigners::Payee => self.only(vec![current]),
                    ProposeSigners::Both => self.only(vec![owner, current]),
                    ProposeSigners::Wrong(i) => self.only(vec![self.w.wrong(*i, false)]),
                };
                self.call(
                    format!("propose_payee {id} {s:?}"),
                    |md| md.propose(id, &payee, &r, &auth),
                    |w| {
                        w.sign(
                            &auth,
                            "propose_payee",
                            (id, payee.clone(), r.clone()).into_val(&w.env),
                        );
                        outcome(w.client.try_propose_payee(&id, &payee, &r))
                    },
                );
            }
            Action::Execute(m) => {
                let id = self.pick(*m, |ms| ms.pending.is_some());
                self.call(
                    format!("execute_payee {id}"),
                    |md| md.execute(id),
                    |w| {
                        w.env.set_auths(&[]);
                        outcome(w.client.try_execute_payee(&id))
                    },
                );
            }
            Action::CancelPayee { m, by, by_signs } => {
                let id = self.pick(*m, |ms| ms.pending.is_some());
                let ms = self.model.ms.get(id as usize);
                let by = match by % 4 {
                    0 => self.w.owner.clone(),
                    1 => ms
                        .map(|m| m.input.payee.clone())
                        .unwrap_or_else(|| self.w.stranger.clone()),
                    2 => ms
                        .and_then(|m| m.pending.as_ref().map(|p| p.payee.clone()))
                        .unwrap_or_else(|| self.w.stranger.clone()),
                    _ => self.w.stranger.clone(),
                };
                let signer = if *by_signs {
                    by.clone()
                } else {
                    self.w.governance.clone()
                };
                let auth = self.only(vec![signer]);
                self.call(
                    format!("cancel_payee {id} by_signs={by_signs}"),
                    |md| md.cancel_payee(id, &by, &auth),
                    |w| {
                        w.sign(&auth, "cancel_payee", (id, by.clone()).into_val(&w.env));
                        outcome(w.client.try_cancel_payee(&id, &by))
                    },
                );
            }
            Action::AddMilestones(specs, s) => {
                let inputs = self.w.inputs(specs);
                let list: Vec<MilestoneInput> = inputs.iter().collect();
                let auth = self.single(s, true);
                self.call(
                    format!("add_milestones x{} {s:?}", specs.len()),
                    |md| md.add_milestones(&list, &auth),
                    |w| {
                        w.sign(&auth, "add_milestones", (inputs.clone(),).into_val(&w.env));
                        outcome(w.client.try_add_milestones(&inputs))
                    },
                );
            }
            Action::Pause { on, right } => {
                let auth = if *right {
                    Auth::All
                } else {
                    self.only(vec![self.w.owner.clone()])
                };
                let on = *on;
                self.call(
                    format!("{} right={right}", if on { "pause" } else { "unpause" }),
                    |md| md.pause(on, &auth),
                    |w| {
                        let name = if on { "pause" } else { "unpause" };
                        w.sign(&auth, name, ().into_val(&w.env));
                        if on {
                            outcome(w.client.try_pause())
                        } else {
                            outcome(w.client.try_unpause())
                        }
                    },
                );
            }
            Action::FactoryPause(on) => {
                self.w.factory.set_paused(on);
                self.model.factory_paused = *on;
                self.log.push(format!("factory paused={on}"));
            }
            Action::Advance(i) => {
                self.set_now(self.model.now + ADVANCES[*i as usize % ADVANCES.len()])
            }
            Action::ToBoundary(m, b, off) => {
                let wanted = match b {
                    Boundary::WindowEnd => State::InReview,
                    Boundary::ReadyTimeout => State::Ready,
                    Boundary::PayeeDelay => State::Funded,
                };
                let id = match b {
                    Boundary::PayeeDelay => self.pick(*m, |ms| ms.pending.is_some()),
                    _ => self.pick(*m, |ms| ms.state == wanted),
                };
                let Some(ms) = self.model.ms.get(id as usize) else {
                    return;
                };
                let target = match b {
                    Boundary::WindowEnd if ms.state == State::InReview => ms.window_end(),
                    Boundary::ReadyTimeout if ms.state == State::Ready => {
                        ms.ready_at + READY_TIMEOUT
                    }
                    Boundary::PayeeDelay => match &ms.pending {
                        Some(p) => p.effective_at,
                        None => return,
                    },
                    _ => return,
                };
                let t = (target as i64 + *off as i64) as u64;
                if t > self.model.now {
                    self.set_now(t);
                }
            }
            Action::Block(who, blocked) => {
                let who = self.w.payee(*who % 5);
                if !*blocked && Some(&who) == self.model.lost.as_ref() {
                    return;
                }
                env.mock_all_auths();
                self.w.sac.set_authorized(&who, &!blocked);
                self.model.blocked.retain(|a| *a != who);
                if *blocked {
                    self.model.blocked.push(who);
                }
                self.log.push(format!("blocked={blocked}"));
                self.last = self.w.snapshot(self.model.ms.len() as u32);
            }
            Action::Direct(units) => {
                let amount = *units as i128 * UNIT / 10;
                env.mock_all_auths();
                self.w.sac.mint(&self.w.id, &amount);
                self.model.add(&self.w.id.clone(), amount);
                self.model.direct += amount;
                self.log.push(format!("direct {amount}"));
                self.check(false);
            }
        }
    }

    fn attest(&mut self, id: u32, inspector: &Address, verdict: Verdict, recheck: bool) {
        let aid = self.model.next_attestation;
        self.model.next_attestation += 1;
        let inspector = inspector.clone();
        self.call(
            format!("on_attestation {id} {verdict:?} recheck={recheck}"),
            |md| md.attest(id, &inspector, verdict, recheck),
            |w| {
                w.env.set_auths(&[]);
                outcome(
                    w.registry
                        .try_attest(&w.id, &id, &aid, &inspector, &verdict, &recheck),
                )
            },
        );
    }

    fn drive(&mut self, id: u32, choice: u8) {
        let Some(ms) = self.model.ms.get(id as usize).cloned() else {
            return self.release(id);
        };
        let inspector = self.w.inspectors[choice as usize % 5].clone();
        // Time jumps land one second before, exactly on, or one second after a boundary.
        let offset = (choice / 16 % 3) as i64 - 1;
        // A pending payee change: sometimes wait it out and execute it first.
        if let Some(p) = &ms.pending {
            if choice.is_multiple_of(3) {
                self.jump_to(p.effective_at, offset);
                return self.step(&Action::Execute(id as u8));
            }
        }
        match ms.state {
            State::Draft => self.step(&Action::Fund(vec![id as u8], Signer::Right)),
            State::Funded => self.step(&Action::MarkReady(id as u8, Signer::Right)),
            State::Ready if choice % 5 == 4 => {
                self.jump_to(ms.ready_at + READY_TIMEOUT, offset);
                self.refund_one(id);
            }
            State::Ready => self.attest(id, &inspector, Verdict::Pass, choice.is_multiple_of(4)),
            State::InReview => match choice % 4 {
                0 => self.step(&Action::ApproveEarly(id as u8, Signer::Right)),
                1 => self.step(&Action::Challenge(id as u8, Signer::Right)),
                2 => {
                    self.jump_to(ms.window_end(), offset);
                    self.step(&Action::Challenge(id as u8, Signer::Right));
                }
                _ => {
                    self.jump_to(ms.window_end(), offset);
                    self.release(id);
                }
            },
            State::Challenged => {
                let verdict = [
                    Verdict::Pass,
                    Verdict::Pass,
                    Verdict::Fail,
                    Verdict::Partial,
                ][choice as usize % 4];
                self.attest(id, &inspector, verdict, true);
            }
            State::Approved => self.release(id),
            _ => self.release(id),
        }
    }

    /// Moves time to `target + offset` if that is later than now.
    fn jump_to(&mut self, target: u64, offset: i64) {
        let t = (target as i64 + offset) as u64;
        if t > self.model.now {
            self.set_now(t);
        }
    }

    fn release(&mut self, id: u32) {
        self.call(
            format!("release {id}"),
            |md| md.release(id),
            |w| {
                w.env.set_auths(&[]);
                outcome(w.client.try_release(&id))
            },
        );
    }

    fn set_now(&mut self, t: u64) {
        self.w.env.ledger().set_timestamp(t);
        self.model.now = t;
        self.log.push(format!("time +{}", t - START));
    }

    /// Compares the contract with the model and checks the invariants. After a failed
    /// call, the contract must also be exactly as it was before.
    fn check(&mut self, failed: bool) {
        let w = &self.w;
        let m = &self.model;
        let snap = w.snapshot(m.ms.len() as u32);
        if failed {
            assert_eq!(
                snap,
                self.last,
                "a failed call changed something\n{}",
                self.trail()
            );
        }

        assert_eq!(
            snap.count as usize,
            m.ms.len(),
            "milestone count\n{}",
            self.trail()
        );
        for (id, (got, want)) in snap.milestones.iter().zip(&m.ms).enumerate() {
            assert_eq!(
                *got,
                m.expected_milestone(&w.env, want),
                "milestone {id}\n{}",
                self.trail()
            );
            assert!(want.payouts <= 1, "I-2: milestone {id} paid out twice");
        }
        assert_eq!(snap.paused, m.paused, "pause flag");
        assert_eq!(
            snap.parties,
            m.expected_parties(),
            "get_parties\n{}",
            self.trail()
        );

        // I-1, I-6: every token movement is one the model expects.
        for (addr, got) in w.tracked().iter().zip(&snap.balances) {
            assert_eq!(*got, m.balance(addr), "balance\n{}", self.trail());
        }

        // Conservation and I-3.
        let balance = w.token.balance(&w.id);
        assert_eq!(
            balance,
            m.funded - m.refunded - m.released + m.direct,
            "conservation\n{}",
            self.trail()
        );
        let held: i128 = snap
            .milestones
            .iter()
            .filter(|ms| holds_money(ms.state))
            .map(|ms| ms.input.amount)
            .sum();
        assert_eq!(balance - m.direct, held, "I-3\n{}", self.trail());

        self.last = snap;
    }

    /// Drives every milestone that still holds money to a final state, with every payee
    /// unblocked except one that has disappeared. Returns the milestones left in escrow,
    /// which must all belong to that payee (the documented gap).
    fn settle(&mut self) -> Vec<u32> {
        if self.model.paused {
            self.step(&Action::Pause {
                on: false,
                right: true,
            });
        }
        if self.model.factory_paused {
            self.step(&Action::FactoryPause(false));
        }
        for who in 0..5u8 {
            self.step(&Action::Block(who, false));
        }

        let mut stuck = Vec::new();
        for id in 0..self.model.ms.len() as u32 {
            // At most a few moves per milestone: Challenged -> Approved -> Released.
            for _ in 0..4 {
                let ms = self.model.ms[id as usize].clone();
                match ms.state {
                    State::Funded => self.refund_one(id),
                    State::Ready => {
                        let t = ms.ready_at + READY_TIMEOUT;
                        if t > self.model.now {
                            self.set_now(t);
                        }
                        self.refund_one(id);
                    }
                    State::InReview => {
                        if ms.window_end() > self.model.now {
                            self.set_now(ms.window_end());
                        }
                        self.release(id);
                    }
                    State::Challenged => {
                        let fresh = Address::generate(&self.w.env);
                        self.attest(id, &fresh, Verdict::Pass, true);
                    }
                    State::Approved => self.release(id),
                    _ => break,
                }
            }
            let state = self.model.ms[id as usize].state;
            if holds_money(state) {
                let payee = &self.model.ms[id as usize].input.payee;
                assert_eq!(
                    Some(payee),
                    self.model.lost.as_ref(),
                    "liveness: milestone {id} stuck in {state:?}\n{}",
                    self.trail()
                );
                assert!(needs_consent(state), "a stuck milestone past Ready");
                stuck.push(id);
            }
        }

        let left: i128 = stuck
            .iter()
            .map(|&id| self.model.ms[id as usize].input.amount)
            .sum();
        assert_eq!(
            self.w.token.balance(&self.w.id),
            self.model.direct + left,
            "liveness: escrow holds more than direct transfers and the documented gap\n{}",
            self.trail()
        );
        stuck
    }

    fn refund_one(&mut self, id: u32) {
        let auth = Auth::All;
        let sv = self.sv(&[id]);
        self.call(
            format!("refund [{id}] (settle)"),
            |m| m.refund(&[id], &auth),
            |w| {
                w.env.mock_all_auths();
                outcome(w.client.try_refund(&sv))
            },
        );
    }
}

fn run_case(case: &Case) -> Vec<u32> {
    let mut run = Run::new(case);
    for a in &case.actions {
        run.step(a);
    }
    let stuck = run.settle();
    for id in &stuck {
        run.log.push(format!(
            "documented gap: milestone {id} past Ready, its payee has disappeared"
        ));
    }
    stuck
}

// ------------------------------------------------------------------ the test

fn cases() -> u32 {
    std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(DEFAULT_CASES)
}

#[test]
fn random_sequences_match_the_model_and_every_milestone_can_settle() {
    let persist = std::env::var("VIKAPROOF_NO_PERSIST").is_err();
    let mut runner = TestRunner::new(RunnerConfig {
        cases: cases(),
        source_file: Some(file!()),
        failure_persistence: persist.then(|| {
            Box::new(FileFailurePersistence::SourceParallel(
                "proptest-regressions",
            )) as _
        }),
        ..RunnerConfig::default()
    });
    let result = runner.run(&case(), |case| {
        let n = CASES_RUN.fetch_add(1, Ordering::SeqCst) + 1;
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_case(&case)));
        match outcome {
            Ok(stuck) => {
                GAP_HITS.fetch_add(stuck.len(), Ordering::SeqCst);
                Ok(())
            }
            Err(e) => {
                let _ = FIRST_FAILURE_AT.compare_exchange(0, n, Ordering::SeqCst, Ordering::SeqCst);
                std::panic::resume_unwind(e)
            }
        }
    });
    if std::env::var("VIKAPROOF_STATS").is_ok() {
        for (k, v) in STATS.lock().unwrap().iter() {
            std::println!("  {v:>7}  {k}");
        }
    }
    std::println!(
        "invariants: {} cases run, documented gap hit {} times, first failure at case {}",
        CASES_RUN.load(Ordering::SeqCst),
        GAP_HITS.load(Ordering::SeqCst),
        FIRST_FAILURE_AT.load(Ordering::SeqCst),
    );
    if let Err(e) = result {
        panic!("{e}");
    }
}
