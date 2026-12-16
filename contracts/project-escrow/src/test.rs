extern crate std;

use core::cell::Cell;

use soroban_sdk::{
    testutils::{
        storage::{Instance as _, Persistent as _},
        Address as _, AuthorizedFunction, AuthorizedInvocation, Events as _, IssuerFlags,
        Ledger as _, MockAuth, MockAuthInvoke, StellarAssetIssuer,
    },
    token::{StellarAssetClient, TokenClient},
    vec, Event as _, IntoVal, Symbol, Val,
};
use vikaproof_shared::limits::{
    MAX_CHALLENGE_WINDOW, MAX_DELAY, MAX_MILESTONES, MAX_REQUIRED_PASSES,
};
use vikaproof_shared::ttl::{BUMP_AMOUNT, BUMP_THRESHOLD, DAY_IN_LEDGERS};

use super::*;
use crate::events::{
    Approved, AttestationCounted, Challenged, Funded, MilestoneCancelled, MilestonesAdded, Paused,
    PayeeCancelled, PayeeChanged, PayeeProposed, Ready, Refunded, Released, ReviewReset,
    ReviewStarted, Unpaused,
};
use crate::mocks::{MockFactory, MockFactoryClient, MockRegistry, MockRegistryClient};
use crate::storage::DataKey;

/// One whole token with 7 decimals, as for USDC on Stellar.
const UNIT: i128 = 10_000_000;
const A0: i128 = 1_500 * UNIT;
const A1: i128 = 4_000 * UNIT;
const A2: i128 = 250 * UNIT;
const OWNER_BALANCE: i128 = 10_000 * UNIT;
const PAYEE_DELAY: u64 = 172_800;
const READY_TIMEOUT: u64 = 1_209_600;
const WINDOW: u64 = 259_200;
/// Ledger timestamp at the start of every test.
const START: u64 = 1_750_000_000;

/// States that hold money (spec I-3).
const ACTIVE: [State; 5] = [
    State::Funded,
    State::Ready,
    State::InReview,
    State::Challenged,
    State::Approved,
];

struct Setup<'a> {
    env: Env,
    id: Address,
    client: ProjectEscrowClient<'a>,
    owner: Address,
    governance: Address,
    registry: Address,
    factory: Address,
    token: TokenClient<'a>,
    issuer: StellarAssetIssuer,
    payees: [Address; 3],
    ready_signer: Address,
    inputs: soroban_sdk::Vec<MilestoneInput>,
    /// Totals moved by `fund`, `refund` and `release`, and tokens sent to the escrow
    /// directly.
    funded: Cell<i128>,
    refunded: Cell<i128>,
    released: Cell<i128>,
    direct: Cell<i128>,
    next_attestation: Cell<u64>,
}

impl Setup<'_> {
    /// Registered and not initialised, with no auths mocked. The owner holds
    /// `OWNER_BALANCE` of a real Stellar Asset Contract token.
    fn new() -> Self {
        Self::with_owner_balance(OWNER_BALANCE)
    }

    fn with_owner_balance(owner_balance: i128) -> Self {
        let env = Env::default();
        env.ledger().set_timestamp(START);
        let id = env.register(ProjectEscrow, ());
        let client = ProjectEscrowClient::new(&env, &id);
        let factory = env.register(MockFactory, ());
        let registry = env.register(MockRegistry, ());

        let owner = Address::generate(&env);
        let sac = env.register_stellar_asset_contract_v2(Address::generate(&env));
        env.mock_all_auths();
        StellarAssetClient::new(&env, &sac.address()).mint(&owner, &owner_balance);
        env.set_auths(&[]);

        let payees = [
            Address::generate(&env),
            Address::generate(&env),
            Address::generate(&env),
        ];
        let ready_signer = Address::generate(&env);
        let inputs = vec![
            &env,
            input(&env, Kind::Delivery, A0, &payees[0], &ready_signer, 1),
            input(&env, Kind::PhysicalWork, A1, &payees[1], &ready_signer, 2),
            input(&env, Kind::Document, A2, &payees[2], &ready_signer, 1),
        ];
        Setup {
            governance: Address::generate(&env),
            registry,
            token: TokenClient::new(&env, &sac.address()),
            issuer: sac.issuer(),
            env,
            id,
            client,
            owner,
            factory,
            payees,
            ready_signer,
            inputs,
            funded: Cell::new(0),
            refunded: Cell::new(0),
            released: Cell::new(0),
            direct: Cell::new(0),
            next_attestation: Cell::new(1),
        }
    }

    /// Initialised through the mock Factory with the default schedule, all auths mocked.
    fn initialized() -> Self {
        let s = Self::new();
        s.env.mock_all_auths();
        s.init_via_factory(&s.inputs);
        s
    }

    fn config(&self) -> Config {
        Config {
            owner: self.owner.clone(),
            token: self.token.address.clone(),
            registry: self.registry.clone(),
            factory: self.factory.clone(),
            governance: self.governance.clone(),
            site_id: BytesN::from_array(&self.env, &[9u8; 32]),
            payee_delay: PAYEE_DELAY,
            ready_timeout: READY_TIMEOUT,
            paused: false,
        }
    }

    fn init_via_factory(&self, inputs: &soroban_sdk::Vec<MilestoneInput>) {
        MockFactoryClient::new(&self.env, &self.factory).init_escrow(
            &self.id,
            &self.config(),
            inputs,
        );
    }

    fn try_init(&self, inputs: &soroban_sdk::Vec<MilestoneInput>) -> Result<(), Error> {
        flatten(self.client.try_init(&self.config(), inputs))
    }

    fn registry(&self) -> MockRegistryClient<'_> {
        MockRegistryClient::new(&self.env, &self.registry)
    }

    fn now(&self) -> u64 {
        self.env.ledger().timestamp()
    }

    fn set_now(&self, t: u64) {
        self.env.ledger().set_timestamp(t);
    }

    fn milestone(&self, id: u32) -> Milestone {
        self.client.get_milestone(&id)
    }

    /// Funds the milestone if it is still in Draft, then marks it ready.
    fn ready(&self, id: u32) {
        if self.state(id) == State::Draft {
            self.fund(&[id]);
        }
        self.client.mark_ready(&id);
    }

    /// The attestation ID the next `attest` call will use.
    fn peek_attestation(&self) -> u64 {
        self.next_attestation.get()
    }

    /// Delivers a verdict through the mock registry, as `submit_attestation` would.
    fn try_attest(
        &self,
        id: u32,
        inspector: &Address,
        verdict: Verdict,
        is_recheck: bool,
    ) -> Result<(), Error> {
        let attestation_id = self.next_attestation.get();
        self.next_attestation.set(attestation_id + 1);
        flatten(self.registry().try_attest(
            &self.id,
            &id,
            &attestation_id,
            inspector,
            &verdict,
            &is_recheck,
        ))
    }

    fn attest(&self, id: u32, inspector: &Address, verdict: Verdict, is_recheck: bool) {
        assert_eq!(self.try_attest(id, inspector, verdict, is_recheck), Ok(()));
    }

    /// Ready, then `required_passes` passes from new inspectors. Returns them.
    fn to_review(&self, id: u32) -> std::vec::Vec<Address> {
        self.ready(id);
        let passes = self.milestone(id).input.required_passes;
        let inspectors: std::vec::Vec<Address> =
            (0..passes).map(|_| Address::generate(&self.env)).collect();
        for inspector in &inspectors {
            self.attest(id, inspector, Verdict::Pass, false);
        }
        assert_eq!(self.state(id), State::InReview);
        inspectors
    }

    fn window_end(&self, id: u32) -> u64 {
        let m = self.milestone(id);
        m.review_started_at + m.input.challenge_window
    }

    fn reason(&self) -> BytesN<32> {
        BytesN::from_array(&self.env, &[7u8; 32])
    }

    fn release(&self, id: u32) {
        self.client.release(&id);
        self.record_released(id);
    }

    fn record_released(&self, id: u32) {
        self.released.set(self.released.get() + self.amount(id));
        self.assert_conserved();
    }

    fn try_release(&self, id: u32) -> Result<(), Error> {
        flatten(self.client.try_release(&id))
    }

    fn instance_ttl(&self) -> u32 {
        self.env
            .as_contract(&self.id, || self.env.storage().instance().get_ttl())
    }

    fn amount(&self, id: u32) -> i128 {
        self.milestone(id).input.amount
    }

    /// The stored milestone count, read directly so it doesn't replace the last invocation.
    fn count(&self) -> u32 {
        self.env.as_contract(&self.id, || {
            self.env
                .storage()
                .instance()
                .get(&DataKey::MilestoneCount)
                .unwrap()
        })
    }

    fn sum(&self, ids: &[u32]) -> i128 {
        ids.iter().map(|&id| self.amount(id)).sum()
    }

    fn fund(&self, ids: &[u32]) {
        self.client.fund(&self.ids(ids));
        self.record_funded(ids);
    }

    fn refund(&self, ids: &[u32]) {
        self.client.refund(&self.ids(ids));
        self.record_refunded(ids);
    }

    /// Records a successful `fund` and checks conservation. Tests that inspect
    /// `env.events()` or `env.auths()` call this afterwards, because the check reads
    /// milestones and so replaces the last invocation.
    fn record_funded(&self, ids: &[u32]) {
        self.funded.set(self.funded.get() + self.sum(ids));
        self.assert_conserved();
    }

    fn record_refunded(&self, ids: &[u32]) {
        self.refunded.set(self.refunded.get() + self.sum(ids));
        self.assert_conserved();
    }

    fn try_fund(&self, ids: &[u32]) -> Result<(), Error> {
        flatten(self.client.try_fund(&self.ids(ids)))
    }

    fn try_refund(&self, ids: &[u32]) -> Result<(), Error> {
        flatten(self.client.try_refund(&self.ids(ids)))
    }

    fn ids(&self, ids: &[u32]) -> soroban_sdk::Vec<u32> {
        let mut v = soroban_sdk::Vec::new(&self.env);
        for &id in ids {
            v.push_back(id);
        }
        v
    }

    fn balance(&self, addr: &Address) -> i128 {
        self.token.balance(addr)
    }

    fn state(&self, id: u32) -> State {
        self.client.get_milestone(&id).state
    }

    /// Writes a milestone state directly, for wrong-state checks.
    fn seed_state(&self, id: u32, state: State) {
        self.env.as_contract(&self.id, || {
            let key = DataKey::Milestone(id);
            let mut m: Milestone = self.env.storage().persistent().get(&key).unwrap();
            m.state = state;
            self.env.storage().persistent().set(&key, &m);
        });
    }

    /// Writes a pending payee change directly, for states `propose_payee` can't reach.
    fn seed_pending(&self, id: u32, pending: PendingPayee) {
        self.env.as_contract(&self.id, || {
            let key = DataKey::Milestone(id);
            let mut m: Milestone = self.env.storage().persistent().get(&key).unwrap();
            m.pending_payee = PayeeChange::Pending(pending);
            self.env.storage().persistent().set(&key, &m);
        });
    }

    fn payout_ref(&self, byte: u8) -> BytesN<32> {
        BytesN::from_array(&self.env, &[byte; 32])
    }

    fn propose(&self, id: u32, payee: &Address) {
        self.client
            .propose_payee(&id, payee, &self.payout_ref(0xAB));
    }

    fn try_propose(&self, id: u32, payee: &Address) -> Result<(), Error> {
        flatten(
            self.client
                .try_propose_payee(&id, payee, &self.payout_ref(0xAB)),
        )
    }

    fn try_execute(&self, id: u32) -> Result<(), Error> {
        flatten(self.client.try_execute_payee(&id))
    }

    fn try_cancel(&self, id: u32, by: &Address) -> Result<(), Error> {
        flatten(self.client.try_cancel_payee(&id, by))
    }

    fn pending(&self, id: u32) -> Option<PendingPayee> {
        self.client.get_pending_payee(&id)
    }

    /// Brings milestone `id` to `state` through real calls (Funded, Ready, InReview,
    /// Challenged or Approved).
    fn reach(&self, id: u32, state: State) {
        match state {
            State::Funded => self.fund(&[id]),
            State::Ready => self.ready(id),
            State::InReview => {
                self.to_review(id);
            }
            State::Challenged => {
                self.to_review(id);
                self.client.challenge(&id, &self.reason());
            }
            State::Approved => {
                self.to_review(id);
                self.client.approve_early(&id);
            }
            _ => panic!("can't reach {state:?}"),
        }
        assert_eq!(self.state(id), state);
    }

    /// Moves a Funded milestone on to `state` (Ready, InReview, Challenged or Approved).
    fn reach_from_funded(&self, id: u32, state: State) {
        self.client.mark_ready(&id);
        if state != State::Ready {
            self.attest(id, &Address::generate(&self.env), Verdict::Pass, false);
            match state {
                State::Challenged => self.client.challenge(&id, &self.reason()),
                State::Approved => self.client.approve_early(&id),
                _ => {}
            }
        }
        assert_eq!(self.state(id), state);
    }

    /// Balance conservation: the escrow holds exactly what was funded and not refunded or
    /// released (plus any tokens sent to it directly), and that equals the amounts of
    /// milestones in money-holding states (I-3).
    fn assert_conserved(&self) {
        let balance = self.balance(&self.id);
        let held = self.funded.get() - self.refunded.get() - self.released.get();
        assert_eq!(
            balance,
            held + self.direct.get(),
            "funded - refunded - released"
        );

        let mut active_sum = 0;
        for id in 0..self.count() {
            let m = self.client.get_milestone(&id);
            if ACTIVE.contains(&m.state) {
                active_sum += m.input.amount;
            }
        }
        assert_eq!(held, active_sum, "I-3: held == sum of active milestones");
    }

    /// Mocks a single authorisation by `signer` for `fn_name(args)` on the escrow,
    /// with optional nested invocations.
    fn sign_as(
        &self,
        signer: &Address,
        fn_name: &str,
        args: soroban_sdk::Vec<Val>,
        sub_invokes: &[MockAuthInvoke],
    ) {
        self.env.mock_auths(&[MockAuth {
            address: signer,
            invoke: &MockAuthInvoke {
                contract: &self.id,
                fn_name,
                args,
                sub_invokes,
            },
        }]);
    }

    /// Asserts the last invocation was authorised by `signer` alone, for `fn_name(args)`
    /// with the given nested invocations.
    fn assert_only_auth(
        &self,
        signer: &Address,
        fn_name: &str,
        args: soroban_sdk::Vec<Val>,
        sub_invocations: std::vec::Vec<AuthorizedInvocation>,
    ) {
        assert_eq!(
            self.env.auths(),
            std::vec![(
                signer.clone(),
                AuthorizedInvocation {
                    function: AuthorizedFunction::Contract((
                        self.id.clone(),
                        Symbol::new(&self.env, fn_name),
                        args,
                    )),
                    sub_invocations,
                }
            )]
        );
    }

    /// The token transfer nested inside `fund`, as it appears in the auth tree.
    fn transfer_invocation(&self, total: i128) -> AuthorizedInvocation {
        AuthorizedInvocation {
            function: AuthorizedFunction::Contract((
                self.token.address.clone(),
                Symbol::new(&self.env, "transfer"),
                (self.owner.clone(), self.id.clone(), total).into_val(&self.env),
            )),
            sub_invocations: std::vec![],
        }
    }

    fn milestone_ttl(&self, id: u32) -> u32 {
        self.env.as_contract(&self.id, || {
            self.env
                .storage()
                .persistent()
                .get_ttl(&DataKey::Milestone(id))
        })
    }
}

fn input(
    env: &Env,
    kind: Kind,
    amount: i128,
    payee: &Address,
    ready_signer: &Address,
    required_passes: u32,
) -> MilestoneInput {
    MilestoneInput {
        kind,
        amount,
        payee: payee.clone(),
        payout_ref: BytesN::from_array(env, &[amount as u8; 32]),
        ready_signer: ready_signer.clone(),
        required_passes,
        challenge_window: WINDOW,
    }
}

/// Collapses a `try_*` result into the contract's own `Result`. Panics on host errors
/// (such as failed auth) and conversion errors, which tests assert separately.
fn flatten<T, C: core::fmt::Debug, I: core::fmt::Debug>(
    r: Result<Result<T, C>, Result<Error, I>>,
) -> Result<T, Error> {
    match r {
        Ok(v) => Ok(v.expect("conversion")),
        Err(e) => Err(e.expect("expected a contract error, got a host error")),
    }
}

/// Asserts a `try_*` call aborted with a host error (failed auth, or a failing nested
/// call), not a contract error. Callers show the same call succeeding when it should.
fn assert_aborted<T: core::fmt::Debug, C: core::fmt::Debug>(
    r: Result<Result<T, C>, Result<Error, soroban_sdk::InvokeError>>,
) {
    assert_eq!(r.err(), Some(Err(soroban_sdk::InvokeError::Abort)));
}

#[test]
fn version_is_1() {
    let s = Setup::new();
    assert_eq!(s.client.version(), 1);
}

// ---------------------------------------------------------------- init

#[test]
fn init_through_factory_stores_config_and_draft_schedule() {
    let s = Setup::new();
    // No mocked auths: the Factory authorises by being the calling contract.
    s.init_via_factory(&s.inputs);

    assert_eq!(s.client.get_config(), s.config());
    for id in 0..3 {
        assert_eq!(
            s.client.get_milestone(&id),
            Milestone {
                input: s.inputs.get_unchecked(id),
                state: State::Draft,
                passed_by: soroban_sdk::Vec::new(&s.env),
                review_started_at: 0,
                ready_at: 0,
                pending_payee: PayeeChange::None,
            }
        );
    }
    let count: Option<u32> = s.env.as_contract(&s.id, || {
        s.env.storage().instance().get(&DataKey::MilestoneCount)
    });
    assert_eq!(count, Some(3));
    assert_eq!(
        flatten(s.client.try_get_milestone(&3)),
        Err(Error::MilestoneNotFound)
    );
}

#[test]
fn init_emits_milestones_added() {
    let s = Setup::new();
    s.env.mock_all_auths();
    s.client.init(&s.config(), &s.inputs);
    assert_eq!(
        s.env.events().all(),
        [MilestonesAdded {
            first_id: 0,
            count: 3
        }
        .to_xdr(&s.env, &s.id)]
    );
}

#[test]
fn init_is_authorised_by_factory_only() {
    let s = Setup::new();
    s.env.mock_all_auths();
    s.client.init(&s.config(), &s.inputs);
    s.assert_only_auth(
        &s.factory,
        "init",
        (s.config(), s.inputs.clone()).into_val(&s.env),
        std::vec![],
    );
}

#[test]
fn init_fails_when_wrong_address_signs() {
    let s = Setup::new();
    let args: soroban_sdk::Vec<Val> = (s.config(), s.inputs.clone()).into_val(&s.env);

    s.sign_as(&s.owner, "init", args.clone(), &[]);
    assert_aborted(s.client.try_init(&s.config(), &s.inputs));

    s.sign_as(&s.factory, "init", args, &[]);
    assert_eq!(s.try_init(&s.inputs), Ok(()));
}

#[test]
fn init_twice_fails_with_already_initialized_before_auth() {
    let s = Setup::initialized();
    assert_eq!(s.try_init(&s.inputs), Err(Error::AlreadyInitialized));
    s.env.set_auths(&[]);
    assert_eq!(s.try_init(&s.inputs), Err(Error::AlreadyInitialized));
}

#[test]
fn init_with_empty_schedule_fails_with_empty_input() {
    let s = Setup::new();
    s.env.mock_all_auths();
    assert_eq!(
        s.try_init(&soroban_sdk::Vec::new(&s.env)),
        Err(Error::EmptyInput)
    );
}

#[test]
fn init_with_non_positive_amount_fails_with_invalid_amount() {
    let s = Setup::new();
    s.env.mock_all_auths();
    for amount in [0, -1, i128::MIN] {
        let mut inputs = s.inputs.clone();
        let mut bad = inputs.get_unchecked(1);
        bad.amount = amount;
        inputs.set(1, bad);
        assert_eq!(s.try_init(&inputs), Err(Error::InvalidAmount), "{amount}");
    }
    assert_eq!(
        flatten(s.client.try_get_config()),
        Err(Error::NotInitialized)
    );
}

#[test]
fn init_with_invalid_milestone_fails_with_invalid_milestone() {
    let s = Setup::new();
    s.env.mock_all_auths();
    let cases: [fn(&mut MilestoneInput, &Address); 3] = [
        |m, _| m.required_passes = 0,
        |m, _| m.challenge_window = 0,
        |m, escrow| m.payee = escrow.clone(),
    ];
    for (i, break_input) in cases.iter().enumerate() {
        let mut inputs = s.inputs.clone();
        let mut bad = inputs.get_unchecked(2);
        break_input(&mut bad, &s.id);
        inputs.set(2, bad);
        assert_eq!(
            s.try_init(&inputs),
            Err(Error::InvalidMilestone),
            "case {i}"
        );
    }
    assert_eq!(
        flatten(s.client.try_get_config()),
        Err(Error::NotInitialized)
    );
}

#[test]
fn init_with_zero_payee_delay_or_ready_timeout_fails_with_invalid_config() {
    let s = Setup::new();
    s.env.mock_all_auths();
    let mut config = s.config();
    config.payee_delay = 0;
    assert_eq!(
        flatten(s.client.try_init(&config, &s.inputs)),
        Err(Error::InvalidConfig)
    );
    let mut config = s.config();
    config.ready_timeout = 0;
    assert_eq!(
        flatten(s.client.try_init(&config, &s.inputs)),
        Err(Error::InvalidConfig)
    );
    assert_eq!(
        flatten(s.client.try_get_config()),
        Err(Error::NotInitialized)
    );

    let mut config = s.config();
    config.payee_delay = 1;
    config.ready_timeout = 1;
    assert_eq!(flatten(s.client.try_init(&config, &s.inputs)), Ok(()));
}

#[test]
fn init_accepts_passes_and_window_exactly_at_their_limits() {
    let s = Setup::new();
    s.env.mock_all_auths();
    let mut inputs = s.inputs.clone();
    let mut m = inputs.get_unchecked(0);
    m.required_passes = MAX_REQUIRED_PASSES;
    m.challenge_window = MAX_CHALLENGE_WINDOW;
    inputs.set(0, m.clone());
    assert_eq!(s.try_init(&inputs), Ok(()));
    assert_eq!(s.milestone(0).input, m);
}

#[test]
fn init_with_passes_or_window_over_the_limit_fails_with_invalid_milestone() {
    let s = Setup::new();
    s.env.mock_all_auths();
    let cases: [fn(&mut MilestoneInput); 2] = [
        |m| m.required_passes = MAX_REQUIRED_PASSES + 1,
        |m| m.challenge_window = MAX_CHALLENGE_WINDOW + 1,
    ];
    for (i, break_input) in cases.iter().enumerate() {
        let mut inputs = s.inputs.clone();
        let mut bad = inputs.get_unchecked(1);
        break_input(&mut bad);
        inputs.set(1, bad);
        assert_eq!(
            s.try_init(&inputs),
            Err(Error::InvalidMilestone),
            "case {i}"
        );
    }
}

fn schedule(s: &Setup, count: u32) -> soroban_sdk::Vec<MilestoneInput> {
    let mut inputs = soroban_sdk::Vec::new(&s.env);
    for _ in 0..count {
        inputs.push_back(input(
            &s.env,
            Kind::Delivery,
            UNIT,
            &s.payees[0],
            &s.ready_signer,
            1,
        ));
    }
    inputs
}

#[test]
fn init_with_max_milestones_succeeds() {
    let s = Setup::new();
    s.env.mock_all_auths();
    assert_eq!(s.try_init(&schedule(&s, MAX_MILESTONES)), Ok(()));
    assert!(flatten(s.client.try_get_milestone(&(MAX_MILESTONES - 1))).is_ok());
}

#[test]
fn init_with_one_more_than_max_milestones_fails_with_too_many_milestones() {
    let s = Setup::new();
    s.env.mock_all_auths();
    assert_eq!(
        s.try_init(&schedule(&s, MAX_MILESTONES + 1)),
        Err(Error::TooManyMilestones)
    );
    assert_eq!(
        flatten(s.client.try_get_config()),
        Err(Error::NotInitialized)
    );
}

// ---------------------------------------------------------------- getters

#[test]
fn getters_before_init_fail_with_not_initialized() {
    let s = Setup::new();
    assert_eq!(
        flatten(s.client.try_get_config()),
        Err(Error::NotInitialized)
    );
    assert_eq!(
        flatten(s.client.try_get_milestone(&0)),
        Err(Error::NotInitialized)
    );
    assert_eq!(
        flatten(s.client.try_get_parties(&0)),
        Err(Error::NotInitialized)
    );
    assert_eq!(
        flatten(s.client.try_get_pending_payee(&0)),
        Err(Error::NotInitialized)
    );
}

#[test]
fn get_milestone_unknown_fails_with_milestone_not_found() {
    let s = Setup::initialized();
    assert_eq!(
        flatten(s.client.try_get_milestone(&u32::MAX)),
        Err(Error::MilestoneNotFound)
    );
}

#[test]
fn milestone_ttl_is_bumped_on_write_and_by_get_milestone() {
    let s = Setup::initialized();
    assert_eq!(s.milestone_ttl(1), BUMP_AMOUNT);

    let elapsed = 91 * DAY_IN_LEDGERS;
    s.env.ledger().with_mut(|l| l.sequence_number += elapsed);
    assert!(s.milestone_ttl(1) < BUMP_THRESHOLD);

    s.client.get_milestone(&1);
    assert_eq!(s.milestone_ttl(1), BUMP_AMOUNT);
}

// ---------------------------------------------------------------- set_payee

#[test]
fn set_payee_in_draft_replaces_payee_and_payout_ref() {
    let s = Setup::initialized();
    let new_payee = Address::generate(&s.env);
    let new_ref = BytesN::from_array(&s.env, &[42u8; 32]);

    s.client.set_payee(&1, &new_payee, &new_ref);

    let mut expected = s.inputs.get_unchecked(1);
    expected.payee = new_payee;
    expected.payout_ref = new_ref;
    let m = s.client.get_milestone(&1);
    assert_eq!(m.input, expected);
    assert_eq!(m.state, State::Draft);
    // Other milestones are untouched.
    assert_eq!(s.client.get_milestone(&0).input, s.inputs.get_unchecked(0));
}

#[test]
fn set_payee_emits_payee_changed() {
    let s = Setup::initialized();
    let new_payee = Address::generate(&s.env);
    s.client
        .set_payee(&0, &new_payee, &BytesN::from_array(&s.env, &[1u8; 32]));
    assert_eq!(
        s.env.events().all(),
        [PayeeChanged {
            id: 0,
            payee: new_payee
        }
        .to_xdr(&s.env, &s.id)]
    );
}

#[test]
fn set_payee_is_authorised_by_owner_only() {
    let s = Setup::initialized();
    let new_payee = Address::generate(&s.env);
    let new_ref = BytesN::from_array(&s.env, &[1u8; 32]);
    s.client.set_payee(&0, &new_payee, &new_ref);
    s.assert_only_auth(
        &s.owner,
        "set_payee",
        (0u32, new_payee, new_ref).into_val(&s.env),
        std::vec![],
    );
}

#[test]
fn set_payee_fails_when_wrong_address_signs() {
    let s = Setup::initialized();
    let new_payee = Address::generate(&s.env);
    let new_ref = BytesN::from_array(&s.env, &[1u8; 32]);
    let args: soroban_sdk::Vec<Val> = (0u32, new_payee.clone(), new_ref.clone()).into_val(&s.env);

    s.sign_as(&s.payees[0], "set_payee", args.clone(), &[]);
    assert_aborted(s.client.try_set_payee(&0, &new_payee, &new_ref));

    s.sign_as(&s.owner, "set_payee", args, &[]);
    assert_eq!(
        flatten(s.client.try_set_payee(&0, &new_payee, &new_ref)),
        Ok(())
    );
}

#[test]
fn set_payee_errors() {
    let s = Setup::new();
    s.env.mock_all_auths();
    let p = Address::generate(&s.env);
    let r = BytesN::from_array(&s.env, &[1u8; 32]);
    assert_eq!(
        flatten(s.client.try_set_payee(&0, &p, &r)),
        Err(Error::NotInitialized)
    );

    s.init_via_factory(&s.inputs);
    assert_eq!(
        flatten(s.client.try_set_payee(&9, &p, &r)),
        Err(Error::MilestoneNotFound)
    );
    assert_eq!(
        flatten(s.client.try_set_payee(&0, &s.id, &r)),
        Err(Error::InvalidMilestone)
    );

    s.fund(&[0]);
    assert_eq!(
        flatten(s.client.try_set_payee(&0, &p, &r)),
        Err(Error::WrongState)
    );
    s.client.cancel_milestone(&1);
    assert_eq!(
        flatten(s.client.try_set_payee(&1, &p, &r)),
        Err(Error::WrongState)
    );
    // The funded milestone still pays its original payee.
    assert_eq!(s.client.get_milestone(&0).input.payee, s.payees[0]);
}

// ---------------------------------------------------------------- cancel_milestone

#[test]
fn cancel_milestone_in_draft_cancels_and_emits() {
    let s = Setup::initialized();
    s.client.cancel_milestone(&2);
    assert_eq!(
        s.env.events().all(),
        [MilestoneCancelled { id: 2 }.to_xdr(&s.env, &s.id)]
    );
    assert_eq!(s.state(2), State::Cancelled);
    assert_eq!(s.state(0), State::Draft);
}

#[test]
fn cancel_milestone_is_authorised_by_owner_only() {
    let s = Setup::initialized();
    s.client.cancel_milestone(&0);
    s.assert_only_auth(
        &s.owner,
        "cancel_milestone",
        (0u32,).into_val(&s.env),
        std::vec![],
    );
}

#[test]
fn cancel_milestone_fails_when_wrong_address_signs() {
    let s = Setup::initialized();
    s.sign_as(
        &s.governance,
        "cancel_milestone",
        (0u32,).into_val(&s.env),
        &[],
    );
    assert_aborted(s.client.try_cancel_milestone(&0));

    s.sign_as(&s.owner, "cancel_milestone", (0u32,).into_val(&s.env), &[]);
    assert_eq!(flatten(s.client.try_cancel_milestone(&0)), Ok(()));
}

#[test]
fn cancel_milestone_errors() {
    let s = Setup::new();
    s.env.mock_all_auths();
    assert_eq!(
        flatten(s.client.try_cancel_milestone(&0)),
        Err(Error::NotInitialized)
    );

    s.init_via_factory(&s.inputs);
    assert_eq!(
        flatten(s.client.try_cancel_milestone(&3)),
        Err(Error::MilestoneNotFound)
    );
    s.fund(&[0]);
    assert_eq!(
        flatten(s.client.try_cancel_milestone(&0)),
        Err(Error::WrongState)
    );
    s.client.cancel_milestone(&1);
    assert_eq!(
        flatten(s.client.try_cancel_milestone(&1)),
        Err(Error::WrongState)
    );
}

#[test]
fn cancelled_milestone_cannot_be_funded() {
    let s = Setup::initialized();
    s.client.cancel_milestone(&1);
    assert_eq!(s.try_fund(&[1]), Err(Error::WrongState));
    s.assert_conserved();
}

// ---------------------------------------------------------------- pause / unpause

#[test]
fn pause_and_unpause_set_the_flag_and_emit() {
    let s = Setup::initialized();

    s.client.pause();
    assert_eq!(
        s.env.events().all(),
        [Paused {
            by: s.governance.clone()
        }
        .to_xdr(&s.env, &s.id)]
    );
    assert!(s.client.get_config().paused);

    // Pausing again is allowed and still emits.
    s.client.pause();
    assert_eq!(
        s.env.events().all(),
        [Paused {
            by: s.governance.clone()
        }
        .to_xdr(&s.env, &s.id)]
    );

    s.client.unpause();
    assert_eq!(
        s.env.events().all(),
        [Unpaused {
            by: s.governance.clone()
        }
        .to_xdr(&s.env, &s.id)]
    );
    assert!(!s.client.get_config().paused);
}

#[test]
fn pause_and_unpause_are_authorised_by_governance_only() {
    let s = Setup::initialized();
    s.client.pause();
    s.assert_only_auth(&s.governance, "pause", ().into_val(&s.env), std::vec![]);
    s.client.unpause();
    s.assert_only_auth(&s.governance, "unpause", ().into_val(&s.env), std::vec![]);
}

#[test]
fn pause_and_unpause_fail_when_wrong_address_signs() {
    let s = Setup::initialized();
    for fn_name in ["pause", "unpause"] {
        s.sign_as(&s.owner, fn_name, ().into_val(&s.env), &[]);
        let r = if fn_name == "pause" {
            s.client.try_pause()
        } else {
            s.client.try_unpause()
        };
        assert_aborted(r);

        s.sign_as(&s.governance, fn_name, ().into_val(&s.env), &[]);
        let r = if fn_name == "pause" {
            s.client.try_pause()
        } else {
            s.client.try_unpause()
        };
        assert_eq!(flatten(r), Ok(()), "{fn_name}");
    }
}

#[test]
fn pause_and_unpause_before_init_fail_with_not_initialized() {
    let s = Setup::new();
    s.env.mock_all_auths();
    assert_eq!(flatten(s.client.try_pause()), Err(Error::NotInitialized));
    assert_eq!(flatten(s.client.try_unpause()), Err(Error::NotInitialized));
}

// ---------------------------------------------------------------- fund

#[test]
fn fund_pulls_exact_total_and_marks_funded() {
    let s = Setup::initialized();
    s.fund(&[0, 2]);

    assert_eq!(s.balance(&s.owner), OWNER_BALANCE - A0 - A2);
    assert_eq!(s.balance(&s.id), A0 + A2);
    assert_eq!(s.state(0), State::Funded);
    assert_eq!(s.state(1), State::Draft);
    assert_eq!(s.state(2), State::Funded);

    s.fund(&[1]);
    assert_eq!(s.balance(&s.id), A0 + A1 + A2);
}

#[test]
fn fund_emits_funded() {
    let s = Setup::initialized();
    s.client.fund(&s.ids(&[2, 0]));
    assert_eq!(
        s.env.events().all().filter_by_contract(&s.id),
        [Funded {
            ids: vec![&s.env, 2u32, 0u32],
            total: A0 + A2,
        }
        .to_xdr(&s.env, &s.id)]
    );
    s.record_funded(&[2, 0]);
}

#[test]
fn fund_is_authorised_by_owner_including_the_token_transfer() {
    let s = Setup::initialized();
    s.client.fund(&s.ids(&[0, 1]));
    s.assert_only_auth(
        &s.owner,
        "fund",
        (s.ids(&[0, 1]),).into_val(&s.env),
        std::vec![s.transfer_invocation(A0 + A1)],
    );
    s.record_funded(&[0, 1]);
}

#[test]
fn fund_fails_when_wrong_address_signs() {
    let s = Setup::initialized();
    let args: soroban_sdk::Vec<Val> = (s.ids(&[0]),).into_val(&s.env);
    let transfer_args: soroban_sdk::Vec<Val> = (s.owner.clone(), s.id.clone(), A0).into_val(&s.env);
    let transfer = [MockAuthInvoke {
        contract: &s.token.address,
        fn_name: "transfer",
        args: transfer_args,
        sub_invokes: &[],
    }];

    s.sign_as(&s.governance, "fund", args.clone(), &transfer);
    assert_aborted(s.client.try_fund(&s.ids(&[0])));
    assert_eq!(s.state(0), State::Draft);

    s.sign_as(&s.owner, "fund", args, &transfer);
    assert_eq!(s.try_fund(&[0]), Ok(()));
    s.funded.set(A0);
    s.assert_conserved();
}

#[test]
fn fund_signed_without_the_token_transfer_fails_and_changes_nothing() {
    let s = Setup::initialized();
    let args: soroban_sdk::Vec<Val> = (s.ids(&[0]),).into_val(&s.env);
    s.sign_as(&s.owner, "fund", args, &[]);
    assert_eq!(s.try_fund(&[0]), Err(Error::TransferFailed));
    assert_eq!(s.env.events().all().events().len(), 0);
    assert_eq!(s.state(0), State::Draft);
    assert_eq!(s.balance(&s.owner), OWNER_BALANCE);
    s.assert_conserved();
}

#[test]
fn fund_basic_errors() {
    let s = Setup::new();
    s.env.mock_all_auths();
    assert_eq!(s.try_fund(&[0]), Err(Error::NotInitialized));

    s.init_via_factory(&s.inputs);
    assert_eq!(s.try_fund(&[]), Err(Error::EmptyInput));
    assert_eq!(s.try_fund(&[7]), Err(Error::MilestoneNotFound));
    s.fund(&[0]);
    assert_eq!(s.try_fund(&[0]), Err(Error::WrongState));
    s.assert_conserved();
}

#[test]
fn fund_with_repeated_id_fails_and_charges_nothing() {
    let s = Setup::initialized();
    assert_eq!(s.try_fund(&[1, 1]), Err(Error::WrongState));
    assert_eq!(s.try_fund(&[0, 2, 0]), Err(Error::WrongState));

    assert_eq!(s.state(0), State::Draft);
    assert_eq!(s.state(1), State::Draft);
    assert_eq!(s.state(2), State::Draft);
    assert_eq!(s.balance(&s.owner), OWNER_BALANCE);
    s.assert_conserved();
}

#[test]
fn fund_failing_partway_changes_nothing() {
    let s = Setup::initialized();
    s.client.cancel_milestone(&2);

    assert_eq!(s.try_fund(&[0, 99]), Err(Error::MilestoneNotFound));
    assert_eq!(s.try_fund(&[0, 1, 2]), Err(Error::WrongState));

    assert_eq!(s.state(0), State::Draft);
    assert_eq!(s.state(1), State::Draft);
    assert_eq!(s.balance(&s.owner), OWNER_BALANCE);
    s.assert_conserved();
}

#[test]
fn fund_total_overflow_fails_with_overflow() {
    let s = Setup::new();
    s.env.mock_all_auths();
    let half = i128::MAX / 2 + 1;
    let inputs = vec![
        &s.env,
        input(
            &s.env,
            Kind::Delivery,
            half,
            &s.payees[0],
            &s.ready_signer,
            1,
        ),
        input(
            &s.env,
            Kind::Delivery,
            half,
            &s.payees[1],
            &s.ready_signer,
            1,
        ),
    ];
    s.init_via_factory(&inputs);

    assert_eq!(s.try_fund(&[0, 1]), Err(Error::Overflow));
    assert_eq!(s.client.get_milestone(&0).state, State::Draft);
    assert_eq!(s.balance(&s.owner), OWNER_BALANCE);
}

#[test]
fn fund_with_insufficient_owner_balance_fails_and_changes_nothing() {
    let s = Setup::with_owner_balance(A0 + A2 - 1);
    s.env.mock_all_auths();
    s.init_via_factory(&s.inputs);

    // The token transfer fails inside `fund`; the escrow reports it as its own
    // `TransferFailed` and the whole call reverts.
    assert_eq!(s.try_fund(&[0, 2]), Err(Error::TransferFailed));
    assert_eq!(s.env.events().all().events().len(), 0);

    assert_eq!(s.state(0), State::Draft);
    assert_eq!(s.state(2), State::Draft);
    assert_eq!(s.balance(&s.owner), A0 + A2 - 1);
    assert_eq!(s.balance(&s.id), 0);
    s.assert_conserved();

    // Exactly enough succeeds.
    s.fund(&[0]);
}

#[test]
fn escrow_pause_blocks_fund() {
    let s = Setup::initialized();
    s.client.pause();
    assert_eq!(s.try_fund(&[0]), Err(Error::Paused));
    assert_eq!(s.state(0), State::Draft);
    assert_eq!(s.balance(&s.owner), OWNER_BALANCE);

    s.client.unpause();
    s.fund(&[0]);
}

#[test]
fn factory_pause_blocks_fund() {
    let s = Setup::initialized();
    let factory = MockFactoryClient::new(&s.env, &s.factory);
    factory.set_paused(&true);
    assert_eq!(s.try_fund(&[0]), Err(Error::Paused));
    assert_eq!(s.state(0), State::Draft);
    assert_eq!(s.balance(&s.owner), OWNER_BALANCE);

    factory.set_paused(&false);
    s.fund(&[0]);
}

// ---------------------------------------------------------------- refund

#[test]
fn refund_returns_exact_amounts_and_marks_refunded() {
    let s = Setup::initialized();
    s.fund(&[0, 1, 2]);
    s.refund(&[2, 0]);

    assert_eq!(s.balance(&s.owner), OWNER_BALANCE - A1);
    assert_eq!(s.balance(&s.id), A1);
    assert_eq!(s.state(0), State::Refunded);
    assert_eq!(s.state(1), State::Funded);
    assert_eq!(s.state(2), State::Refunded);

    s.refund(&[1]);
    assert_eq!(s.balance(&s.owner), OWNER_BALANCE);
    assert_eq!(s.balance(&s.id), 0);
}

#[test]
fn refund_emits_refunded() {
    let s = Setup::initialized();
    s.fund(&[0, 1]);
    s.client.refund(&s.ids(&[1, 0]));
    assert_eq!(
        s.env.events().all().filter_by_contract(&s.id),
        [Refunded {
            ids: vec![&s.env, 1u32, 0u32],
            total: A0 + A1,
        }
        .to_xdr(&s.env, &s.id)]
    );
    s.record_refunded(&[1, 0]);
}

#[test]
fn refund_is_authorised_by_owner_only() {
    let s = Setup::initialized();
    s.fund(&[0]);
    s.client.refund(&s.ids(&[0]));
    // The transfer out is authorised by the escrow itself, so the owner's tree has no
    // nested invocation.
    s.assert_only_auth(
        &s.owner,
        "refund",
        (s.ids(&[0]),).into_val(&s.env),
        std::vec![],
    );
    s.record_refunded(&[0]);
}

#[test]
fn refund_fails_when_wrong_address_signs() {
    let s = Setup::initialized();
    s.fund(&[0]);
    let args: soroban_sdk::Vec<Val> = (s.ids(&[0]),).into_val(&s.env);

    s.sign_as(&s.governance, "refund", args.clone(), &[]);
    assert_aborted(s.client.try_refund(&s.ids(&[0])));
    s.assert_conserved();

    s.sign_as(&s.owner, "refund", args, &[]);
    assert_eq!(s.try_refund(&[0]), Ok(()));
    s.refunded.set(A0);
    s.assert_conserved();
}

#[test]
fn refund_basic_errors() {
    let s = Setup::new();
    s.env.mock_all_auths();
    assert_eq!(s.try_refund(&[0]), Err(Error::NotInitialized));

    s.init_via_factory(&s.inputs);
    s.fund(&[0]);
    assert_eq!(s.try_refund(&[]), Err(Error::EmptyInput));
    assert_eq!(s.try_refund(&[5]), Err(Error::MilestoneNotFound));
    // Draft holds no money.
    assert_eq!(s.try_refund(&[1]), Err(Error::WrongState));
    s.client.cancel_milestone(&2);
    assert_eq!(s.try_refund(&[2]), Err(Error::WrongState));
    s.refund(&[0]);
    assert_eq!(s.try_refund(&[0]), Err(Error::WrongState));
    s.assert_conserved();
}

#[test]
fn refund_with_repeated_id_fails_and_pays_nothing() {
    let s = Setup::initialized();
    s.fund(&[0, 1]);
    assert_eq!(s.try_refund(&[0, 0]), Err(Error::WrongState));
    assert_eq!(s.try_refund(&[1, 0, 1]), Err(Error::WrongState));

    assert_eq!(s.state(0), State::Funded);
    assert_eq!(s.state(1), State::Funded);
    assert_eq!(s.balance(&s.id), A0 + A1);
    s.assert_conserved();
}

#[test]
fn refund_failing_partway_changes_nothing() {
    let s = Setup::initialized();
    s.fund(&[0, 1]);
    assert_eq!(s.try_refund(&[0, 2]), Err(Error::WrongState));
    assert_eq!(s.try_refund(&[1, 42]), Err(Error::MilestoneNotFound));

    assert_eq!(s.state(0), State::Funded);
    assert_eq!(s.state(1), State::Funded);
    assert_eq!(s.balance(&s.owner), OWNER_BALANCE - A0 - A1);
    s.assert_conserved();
}

#[test]
fn refund_from_review_approved_or_released_fails_with_wrong_state() {
    let s = Setup::initialized();
    s.fund(&[0]);
    for state in [
        State::InReview,
        State::Challenged,
        State::Approved,
        State::Released,
        State::Refunded,
        State::Cancelled,
        State::Draft,
    ] {
        s.seed_state(0, state);
        assert_eq!(s.try_refund(&[0]), Err(Error::WrongState), "{state:?}");
    }
    assert_eq!(s.balance(&s.id), A0);
}

#[test]
fn refund_works_while_escrow_and_factory_are_paused() {
    let s = Setup::initialized();
    s.fund(&[0, 1]);

    s.client.pause();
    s.refund(&[0]);

    MockFactoryClient::new(&s.env, &s.factory).set_paused(&true);
    s.refund(&[1]);

    assert_eq!(s.balance(&s.owner), OWNER_BALANCE);
}

#[test]
fn refund_pays_milestone_amounts_not_the_token_balance() {
    let s = Setup::initialized();
    s.fund(&[0]);

    // Someone sends tokens straight to the escrow, outside `fund`.
    let stranger = Address::generate(&s.env);
    let extra = 777 * UNIT;
    StellarAssetClient::new(&s.env, &s.token.address).mint(&stranger, &extra);
    s.token.transfer(&stranger, &s.id, &extra);
    s.direct.set(extra);
    s.assert_conserved();

    s.refund(&[0]);
    assert_eq!(s.balance(&s.owner), OWNER_BALANCE);
    // The stray tokens stay in the escrow; nothing pays them out.
    assert_eq!(s.balance(&s.id), extra);
}

#[test]
fn refund_paid_in_full_stays_conserved_with_releases() {
    let s = Setup::initialized();
    s.to_review(0);
    s.fund(&[2]);
    s.set_now(s.window_end(0));
    s.release(0);
    s.refund(&[2]);
    assert_eq!(s.balance(&s.owner), OWNER_BALANCE - A0);
    assert_eq!(s.balance(&s.payees[0]), A0);
}

// ---------------------------------------------------------------- Ready refund timeout

#[test]
fn refund_from_ready_fails_one_second_before_the_timeout_and_succeeds_exactly_at_it() {
    let s = Setup::initialized();
    s.ready(1);
    let ready_at = s.milestone(1).ready_at;
    assert_eq!(ready_at, START);

    s.set_now(ready_at + READY_TIMEOUT - 1);
    assert_eq!(s.try_refund(&[1]), Err(Error::DelayNotElapsed));
    assert_eq!(s.state(1), State::Ready);
    s.assert_conserved();

    s.set_now(ready_at + READY_TIMEOUT);
    s.refund(&[1]);
    assert_eq!(s.state(1), State::Refunded);
    assert_eq!(s.balance(&s.owner), OWNER_BALANCE);
}

#[test]
fn refund_from_ready_right_after_mark_ready_fails_with_delay_not_elapsed() {
    let s = Setup::initialized();
    s.ready(0);
    assert_eq!(s.try_refund(&[0]), Err(Error::DelayNotElapsed));
}

#[test]
fn refund_from_ready_after_the_timeout_works_while_paused() {
    let s = Setup::initialized();
    s.ready(0);
    s.ready(1);
    s.set_now(START + READY_TIMEOUT);

    s.client.pause();
    s.refund(&[0]);
    MockFactoryClient::new(&s.env, &s.factory).set_paused(&true);
    s.refund(&[1]);
    assert_eq!(s.balance(&s.owner), OWNER_BALANCE);
}

#[test]
fn refund_list_with_an_early_ready_milestone_reverts_entirely() {
    let s = Setup::initialized();
    s.fund(&[0]);
    s.ready(1);
    assert_eq!(s.try_refund(&[0, 1]), Err(Error::DelayNotElapsed));
    assert_eq!(s.state(0), State::Funded);
    assert_eq!(s.state(1), State::Ready);
    s.assert_conserved();
}

#[test]
fn refund_after_the_milestone_left_ready_fails_with_wrong_state() {
    let s = Setup::initialized();
    s.to_review(0);
    s.set_now(START + READY_TIMEOUT);
    assert_eq!(s.try_refund(&[0]), Err(Error::WrongState));
    assert_eq!(s.state(0), State::InReview);
}

#[test]
fn fail_in_ready_does_not_restart_the_timeout() {
    let s = Setup::initialized();
    s.ready(0);
    s.set_now(START + 1000);
    s.attest(0, &Address::generate(&s.env), Verdict::Fail, false);
    assert_eq!(s.milestone(0).ready_at, START);

    s.set_now(START + READY_TIMEOUT);
    s.refund(&[0]);
}

#[test]
fn failed_recheck_restarts_the_timeout() {
    let s = Setup::initialized();
    s.to_review(0);
    s.client.challenge(&0, &s.reason());
    let reset_at = START + 50_000;
    s.set_now(reset_at);
    s.attest(0, &Address::generate(&s.env), Verdict::Fail, true);
    assert_eq!(s.milestone(0).ready_at, reset_at);

    // The original timeout has passed, but the new one hasn't.
    s.set_now(START + READY_TIMEOUT);
    assert_eq!(s.try_refund(&[0]), Err(Error::DelayNotElapsed));
    s.set_now(reset_at + READY_TIMEOUT - 1);
    assert_eq!(s.try_refund(&[0]), Err(Error::DelayNotElapsed));
    s.set_now(reset_at + READY_TIMEOUT);
    s.refund(&[0]);
}

// ---------------------------------------------------------------- mark_ready

#[test]
fn mark_ready_moves_funded_to_ready_and_records_ready_at() {
    let s = Setup::initialized();
    s.fund(&[1]);
    s.set_now(START + 42);
    s.client.mark_ready(&1);
    let m = s.milestone(1);
    assert_eq!(m.state, State::Ready);
    assert_eq!(m.ready_at, START + 42);
    s.assert_conserved();
}

#[test]
fn mark_ready_emits_ready() {
    let s = Setup::initialized();
    s.fund(&[0]);
    s.client.mark_ready(&0);
    assert_eq!(
        s.env.events().all(),
        [Ready {
            id: 0,
            ready_signer: s.ready_signer.clone(),
        }
        .to_xdr(&s.env, &s.id)]
    );
}

#[test]
fn mark_ready_is_authorised_by_the_ready_signer_only() {
    let s = Setup::initialized();
    s.fund(&[0]);
    s.client.mark_ready(&0);
    s.assert_only_auth(
        &s.ready_signer,
        "mark_ready",
        (0u32,).into_val(&s.env),
        std::vec![],
    );
}

#[test]
fn mark_ready_fails_when_wrong_address_signs() {
    let s = Setup::initialized();
    s.fund(&[0]);
    let args: soroban_sdk::Vec<Val> = (0u32,).into_val(&s.env);
    for wrong in [&s.owner, &s.payees[0], &s.governance] {
        s.sign_as(wrong, "mark_ready", args.clone(), &[]);
        assert_aborted(s.client.try_mark_ready(&0));
        assert_eq!(s.state(0), State::Funded);
    }
    s.sign_as(&s.ready_signer, "mark_ready", args, &[]);
    assert_eq!(flatten(s.client.try_mark_ready(&0)), Ok(()));
}

#[test]
fn mark_ready_errors() {
    let s = Setup::new();
    s.env.mock_all_auths();
    assert_eq!(
        flatten(s.client.try_mark_ready(&0)),
        Err(Error::NotInitialized)
    );
    s.init_via_factory(&s.inputs);
    assert_eq!(
        flatten(s.client.try_mark_ready(&9)),
        Err(Error::MilestoneNotFound)
    );
    assert_eq!(flatten(s.client.try_mark_ready(&0)), Err(Error::WrongState));
    s.ready(0);
    assert_eq!(flatten(s.client.try_mark_ready(&0)), Err(Error::WrongState));
    s.client.cancel_milestone(&2);
    assert_eq!(flatten(s.client.try_mark_ready(&2)), Err(Error::WrongState));
}

#[test]
fn mark_ready_works_while_paused() {
    let s = Setup::initialized();
    s.fund(&[0, 1]);
    s.client.pause();
    s.client.mark_ready(&0);
    MockFactoryClient::new(&s.env, &s.factory).set_paused(&true);
    s.client.mark_ready(&1);
    assert_eq!(s.state(1), State::Ready);
}

// ---------------------------------------------------------------- get_parties

#[test]
fn get_parties_returns_owner_payees_and_ready_signers_once_each() {
    let s = Setup::initialized();
    let expected = vec![
        &s.env,
        s.owner.clone(),
        s.payees[0].clone(),
        s.ready_signer.clone(),
        s.payees[1].clone(),
        s.payees[2].clone(),
    ];
    // `milestone_id` is ignored: the check is project-wide.
    assert_eq!(s.client.get_parties(&0), expected);
    assert_eq!(s.client.get_parties(&u32::MAX), expected);
}

#[test]
fn get_parties_covers_every_milestone_state_and_follows_set_payee() {
    let s = Setup::initialized();
    let new_payee = Address::generate(&s.env);
    s.client
        .set_payee(&2, &new_payee, &BytesN::from_array(&s.env, &[1u8; 32]));
    s.client.cancel_milestone(&2);
    s.to_review(0);
    s.set_now(s.window_end(0));
    s.release(0);

    let parties = s.client.get_parties(&0);
    assert!(parties.contains(&s.payees[0]), "released milestone's payee");
    assert!(parties.contains(&new_payee), "cancelled milestone's payee");
    assert!(!parties.contains(&s.payees[2]), "replaced payee");
}

#[test]
fn get_parties_works_through_the_attestation_target_interface() {
    let s = Setup::initialized();
    assert_eq!(s.registry().parties(&s.id, &1), s.client.get_parties(&1));
}

// ---------------------------------------------------------------- on_attestation: auth

#[test]
fn on_attestation_from_the_registry_contract_succeeds_without_mocked_auths() {
    let s = Setup::initialized();
    s.ready(0);
    s.env.set_auths(&[]);
    s.attest(0, &Address::generate(&s.env), Verdict::Pass, false);
    assert_eq!(s.state(0), State::InReview);
}

#[test]
fn on_attestation_from_another_contract_fails() {
    let s = Setup::initialized();
    s.ready(0);
    s.env.set_auths(&[]);
    let impostor = MockRegistryClient::new(&s.env, &s.env.register(MockRegistry, ()));
    // Same code as the real registry, different address: the escrow's
    // `config.registry.require_auth()` fails and the call aborts.
    assert_aborted(impostor.try_attest(
        &s.id,
        &0,
        &1,
        &Address::generate(&s.env),
        &Verdict::Pass,
        &false,
    ));
    assert_eq!(s.state(0), State::Ready);
    assert_eq!(s.milestone(0).passed_by.len(), 0);
}

#[test]
fn on_attestation_fails_when_anyone_but_the_registry_signs() {
    let s = Setup::initialized();
    s.ready(0);
    let inspector = Address::generate(&s.env);
    let args: soroban_sdk::Vec<Val> =
        (0u32, 1u64, inspector.clone(), Verdict::Pass, false).into_val(&s.env);
    let stranger = Address::generate(&s.env);
    for wrong in [
        &s.owner,
        &inspector,
        &s.governance,
        &s.factory,
        &s.ready_signer,
        &stranger,
    ] {
        s.sign_as(wrong, "on_attestation", args.clone(), &[]);
        assert_aborted(
            s.client
                .try_on_attestation(&0, &1, &inspector, &Verdict::Pass, &false),
        );
        assert_eq!(s.state(0), State::Ready);
    }
    s.attest(0, &inspector, Verdict::Pass, false);
    assert_eq!(s.state(0), State::InReview);
}

// ---------------------------------------------------------------- on_attestation: Ready

#[test]
fn pass_in_ready_reaching_required_passes_starts_the_review() {
    let s = Setup::initialized();
    s.ready(0);
    s.set_now(START + 10);
    let inspector = Address::generate(&s.env);
    let aid = s.peek_attestation();
    s.attest(0, &inspector, Verdict::Pass, false);

    assert_eq!(
        s.env.events().all().filter_by_contract(&s.id),
        [
            AttestationCounted {
                id: 0,
                attestation_id: aid,
                verdict: Verdict::Pass,
                passes: 1,
            }
            .to_xdr(&s.env, &s.id),
            ReviewStarted {
                id: 0,
                window_ends_at: START + 10 + WINDOW,
            }
            .to_xdr(&s.env, &s.id),
        ]
    );
    let m = s.milestone(0);
    assert_eq!(m.state, State::InReview);
    assert_eq!(m.review_started_at, START + 10);
    assert_eq!(m.passed_by, vec![&s.env, inspector]);
    s.assert_conserved();
}

#[test]
fn passes_are_counted_by_distinct_inspectors() {
    let s = Setup::initialized();
    s.ready(1); // required_passes = 2
    let a = Address::generate(&s.env);
    let b = Address::generate(&s.env);
    let aid = s.peek_attestation();
    s.attest(1, &a, Verdict::Pass, false);
    assert_eq!(
        s.env.events().all().filter_by_contract(&s.id),
        [AttestationCounted {
            id: 1,
            attestation_id: aid,
            verdict: Verdict::Pass,
            passes: 1,
        }
        .to_xdr(&s.env, &s.id)]
    );
    assert_eq!(s.state(1), State::Ready);

    assert_eq!(
        s.try_attest(1, &a, Verdict::Pass, false),
        Err(Error::DuplicateInspector)
    );
    assert_eq!(
        s.try_attest(1, &a, Verdict::Pass, true),
        Err(Error::DuplicateInspector)
    );
    assert_eq!(s.state(1), State::Ready);
    assert_eq!(s.milestone(1).passed_by, vec![&s.env, a.clone()]);

    s.attest(1, &b, Verdict::Pass, false);
    assert_eq!(s.state(1), State::InReview);
    assert_eq!(s.milestone(1).passed_by, vec![&s.env, a, b]);
}

#[test]
fn partial_in_ready_changes_nothing_but_the_event() {
    let s = Setup::initialized();
    s.ready(1);
    s.attest(1, &Address::generate(&s.env), Verdict::Pass, false);
    let before = s.milestone(1);
    let aid = s.peek_attestation();
    s.attest(1, &Address::generate(&s.env), Verdict::Partial, false);
    assert_eq!(
        s.env.events().all().filter_by_contract(&s.id),
        [AttestationCounted {
            id: 1,
            attestation_id: aid,
            verdict: Verdict::Partial,
            passes: 1,
        }
        .to_xdr(&s.env, &s.id)]
    );
    assert_eq!(s.milestone(1), before);
}

#[test]
fn fail_in_ready_clears_passes_and_keeps_state_and_ready_at() {
    let s = Setup::initialized();
    s.ready(1);
    s.attest(1, &Address::generate(&s.env), Verdict::Pass, false);
    let aid = s.peek_attestation();
    s.set_now(START + 99);
    s.attest(1, &Address::generate(&s.env), Verdict::Fail, false);
    assert_eq!(
        s.env.events().all().filter_by_contract(&s.id),
        [AttestationCounted {
            id: 1,
            attestation_id: aid,
            verdict: Verdict::Fail,
            passes: 0,
        }
        .to_xdr(&s.env, &s.id)]
    );
    let m = s.milestone(1);
    assert_eq!(m.state, State::Ready);
    assert_eq!(m.passed_by.len(), 0);
    assert_eq!(m.ready_at, START);
}

#[test]
fn pass_fail_pass_with_two_required_stays_ready() {
    let s = Setup::initialized();
    s.ready(1);
    s.attest(1, &Address::generate(&s.env), Verdict::Pass, false);
    s.attest(1, &Address::generate(&s.env), Verdict::Fail, false);
    s.attest(1, &Address::generate(&s.env), Verdict::Pass, false);
    assert_eq!(s.state(1), State::Ready);
    assert_eq!(s.milestone(1).passed_by.len(), 1);
}

#[test]
fn recheck_pass_in_ready_counts_like_a_first_inspection() {
    let s = Setup::initialized();
    s.ready(0);
    s.attest(0, &Address::generate(&s.env), Verdict::Pass, true);
    assert_eq!(s.state(0), State::InReview);
}

// ---------------------------------------------------------------- on_attestation: InReview

#[test]
fn late_attestations_in_review_are_recorded_and_leave_the_window_unchanged() {
    let s = Setup::initialized();
    s.to_review(0);
    let before = s.milestone(0);
    let window_end = s.window_end(0);
    s.set_now(START + 100);
    for (verdict, is_recheck) in [
        (Verdict::Pass, false),
        (Verdict::Partial, false),
        (Verdict::Fail, false),
        (Verdict::Pass, true),
    ] {
        let aid = s.peek_attestation();
        s.attest(0, &Address::generate(&s.env), verdict, is_recheck);
        assert_eq!(
            s.env.events().all().filter_by_contract(&s.id),
            [AttestationCounted {
                id: 0,
                attestation_id: aid,
                verdict,
                passes: 1,
            }
            .to_xdr(&s.env, &s.id)],
            "{verdict:?} recheck={is_recheck}"
        );
        assert_eq!(s.milestone(0), before);
        assert_eq!(s.window_end(0), window_end);
    }
}

#[test]
fn failed_recheck_in_review_returns_to_ready_and_a_new_pass_flow_works() {
    let s = Setup::initialized();
    s.to_review(0);
    for verdict in [Verdict::Fail, Verdict::Partial] {
        let reset_at = s.now() + 500;
        s.set_now(reset_at);
        let aid = s.peek_attestation();
        s.attest(0, &Address::generate(&s.env), verdict, true);
        assert_eq!(
            s.env.events().all().filter_by_contract(&s.id),
            [
                AttestationCounted {
                    id: 0,
                    attestation_id: aid,
                    verdict,
                    passes: 0,
                }
                .to_xdr(&s.env, &s.id),
                ReviewReset {
                    id: 0,
                    attestation_id: aid,
                }
                .to_xdr(&s.env, &s.id),
            ]
        );
        let m = s.milestone(0);
        assert_eq!(m.state, State::Ready);
        assert_eq!(m.passed_by.len(), 0);
        assert_eq!(m.review_started_at, 0);
        assert_eq!(m.ready_at, reset_at);
        assert_eq!(s.try_refund(&[0]), Err(Error::DelayNotElapsed));

        // A new inspection starts a new review.
        s.attest(0, &Address::generate(&s.env), Verdict::Pass, false);
        assert_eq!(s.state(0), State::InReview);
        assert_eq!(s.milestone(0).review_started_at, reset_at);
    }
    s.set_now(s.window_end(0));
    s.release(0);
}

// ---------------------------------------------------------------- on_attestation: Challenged

#[test]
fn recheck_pass_in_challenged_approves() {
    let s = Setup::initialized();
    let first = s.to_review(0);
    s.client.challenge(&0, &s.reason());
    let rechecker = Address::generate(&s.env);
    let aid = s.peek_attestation();
    s.attest(0, &rechecker, Verdict::Pass, true);
    assert_eq!(
        s.env.events().all().filter_by_contract(&s.id),
        [
            AttestationCounted {
                id: 0,
                attestation_id: aid,
                verdict: Verdict::Pass,
                passes: 2,
            }
            .to_xdr(&s.env, &s.id),
            Approved {
                id: 0,
                early: false
            }
            .to_xdr(&s.env, &s.id),
        ]
    );
    let m = s.milestone(0);
    assert_eq!(m.state, State::Approved);
    assert_eq!(m.passed_by, vec![&s.env, first[0].clone(), rechecker]);
}

#[test]
fn recheck_pass_in_challenged_from_an_earlier_passer_fails_with_duplicate_inspector() {
    let s = Setup::initialized();
    let first = s.to_review(0);
    s.client.challenge(&0, &s.reason());
    assert_eq!(
        s.try_attest(0, &first[0], Verdict::Pass, true),
        Err(Error::DuplicateInspector)
    );
    assert_eq!(s.state(0), State::Challenged);
}

#[test]
fn failed_recheck_in_challenged_returns_to_ready() {
    for verdict in [Verdict::Fail, Verdict::Partial] {
        let s = Setup::initialized();
        s.to_review(0);
        s.client.challenge(&0, &s.reason());
        s.set_now(START + 7);
        let aid = s.peek_attestation();
        s.attest(0, &Address::generate(&s.env), verdict, true);
        assert_eq!(
            s.env.events().all().filter_by_contract(&s.id),
            [
                AttestationCounted {
                    id: 0,
                    attestation_id: aid,
                    verdict,
                    passes: 0,
                }
                .to_xdr(&s.env, &s.id),
                ReviewReset {
                    id: 0,
                    attestation_id: aid,
                }
                .to_xdr(&s.env, &s.id),
            ]
        );
        let m = s.milestone(0);
        assert_eq!(m.state, State::Ready);
        assert_eq!(m.passed_by.len(), 0);
        assert_eq!(m.review_started_at, 0);
        assert_eq!(m.ready_at, START + 7);
    }
}

#[test]
fn first_inspections_in_challenged_are_recorded_with_no_state_change() {
    let s = Setup::initialized();
    s.to_review(0);
    s.client.challenge(&0, &s.reason());
    let before = s.milestone(0);
    for verdict in [Verdict::Pass, Verdict::Partial, Verdict::Fail] {
        let aid = s.peek_attestation();
        s.attest(0, &Address::generate(&s.env), verdict, false);
        assert_eq!(
            s.env.events().all().filter_by_contract(&s.id),
            [AttestationCounted {
                id: 0,
                attestation_id: aid,
                verdict,
                passes: 1,
            }
            .to_xdr(&s.env, &s.id)]
        );
        assert_eq!(s.milestone(0), before);
    }
}

// ---------------------------------------------------------------- on_attestation: errors

#[test]
fn on_attestation_in_other_states_fails_with_wrong_state() {
    let s = Setup::initialized();
    let inspector = Address::generate(&s.env);
    assert_eq!(
        s.try_attest(0, &inspector, Verdict::Pass, false),
        Err(Error::WrongState),
        "Draft"
    );
    s.fund(&[0]);
    for state in [
        State::Funded,
        State::Approved,
        State::Released,
        State::Refunded,
        State::Cancelled,
    ] {
        s.seed_state(0, state);
        for is_recheck in [false, true] {
            assert_eq!(
                s.try_attest(0, &inspector, Verdict::Pass, is_recheck),
                Err(Error::WrongState),
                "{state:?}"
            );
        }
    }
}

#[test]
fn on_attestation_basic_errors() {
    let s = Setup::new();
    s.env.mock_all_auths();
    let inspector = Address::generate(&s.env);
    assert_eq!(
        s.try_attest(0, &inspector, Verdict::Pass, false),
        Err(Error::NotInitialized)
    );
    s.init_via_factory(&s.inputs);
    assert_eq!(
        s.try_attest(3, &inspector, Verdict::Pass, false),
        Err(Error::MilestoneNotFound)
    );
}

#[test]
fn on_attestation_works_while_paused() {
    let s = Setup::initialized();
    s.ready(0);
    s.client.pause();
    MockFactoryClient::new(&s.env, &s.factory).set_paused(&true);
    s.attest(0, &Address::generate(&s.env), Verdict::Pass, false);
    assert_eq!(s.state(0), State::InReview);
}

// ---------------------------------------------------------------- approve_early

#[test]
fn approve_early_approves_before_and_after_the_window_ends() {
    let s = Setup::initialized();
    s.to_review(0);
    s.client.approve_early(&0);
    assert_eq!(
        s.env.events().all(),
        [Approved { id: 0, early: true }.to_xdr(&s.env, &s.id)]
    );
    assert_eq!(s.state(0), State::Approved);

    s.to_review(2);
    s.set_now(s.window_end(2) + 1);
    s.client.approve_early(&2);
    assert_eq!(s.state(2), State::Approved);
    s.assert_conserved();
}

#[test]
fn approve_early_is_authorised_by_owner_only() {
    let s = Setup::initialized();
    s.to_review(0);
    s.client.approve_early(&0);
    s.assert_only_auth(
        &s.owner,
        "approve_early",
        (0u32,).into_val(&s.env),
        std::vec![],
    );
}

#[test]
fn approve_early_fails_when_wrong_address_signs() {
    let s = Setup::initialized();
    s.to_review(0);
    let args: soroban_sdk::Vec<Val> = (0u32,).into_val(&s.env);
    for wrong in [&s.ready_signer, &s.payees[0], &s.governance, &s.registry] {
        s.sign_as(wrong, "approve_early", args.clone(), &[]);
        assert_aborted(s.client.try_approve_early(&0));
        assert_eq!(s.state(0), State::InReview);
    }
    s.sign_as(&s.owner, "approve_early", args, &[]);
    assert_eq!(flatten(s.client.try_approve_early(&0)), Ok(()));
}

#[test]
fn approve_early_errors() {
    let s = Setup::new();
    s.env.mock_all_auths();
    assert_eq!(
        flatten(s.client.try_approve_early(&0)),
        Err(Error::NotInitialized)
    );
    s.init_via_factory(&s.inputs);
    assert_eq!(
        flatten(s.client.try_approve_early(&3)),
        Err(Error::MilestoneNotFound)
    );
    assert_eq!(
        flatten(s.client.try_approve_early(&0)),
        Err(Error::WrongState),
        "Draft"
    );
    s.fund(&[0]);
    assert_eq!(
        flatten(s.client.try_approve_early(&0)),
        Err(Error::WrongState),
        "Funded"
    );
    s.client.mark_ready(&0);
    assert_eq!(
        flatten(s.client.try_approve_early(&0)),
        Err(Error::WrongState),
        "Ready"
    );
    s.attest(0, &Address::generate(&s.env), Verdict::Pass, false);
    s.client.challenge(&0, &s.reason());
    assert_eq!(
        flatten(s.client.try_approve_early(&0)),
        Err(Error::WrongState),
        "Challenged"
    );
    s.attest(0, &Address::generate(&s.env), Verdict::Pass, true);
    assert_eq!(
        flatten(s.client.try_approve_early(&0)),
        Err(Error::WrongState),
        "Approved"
    );
}

#[test]
fn approve_early_works_while_paused() {
    let s = Setup::initialized();
    s.to_review(0);
    s.client.pause();
    MockFactoryClient::new(&s.env, &s.factory).set_paused(&true);
    s.client.approve_early(&0);
    assert_eq!(s.state(0), State::Approved);
}

// ---------------------------------------------------------------- challenge

#[test]
fn challenge_one_second_before_the_window_ends_succeeds() {
    let s = Setup::initialized();
    s.to_review(0);
    s.set_now(s.window_end(0) - 1);
    s.client.challenge(&0, &s.reason());
    assert_eq!(
        s.env.events().all(),
        [Challenged {
            id: 0,
            reason_hash: s.reason(),
        }
        .to_xdr(&s.env, &s.id)]
    );
    assert_eq!(s.state(0), State::Challenged);
    s.assert_conserved();
}

#[test]
fn challenge_exactly_when_the_window_ends_fails_with_window_closed() {
    let s = Setup::initialized();
    s.to_review(0);
    s.set_now(s.window_end(0));
    assert_eq!(
        flatten(s.client.try_challenge(&0, &s.reason())),
        Err(Error::WindowClosed)
    );
    assert_eq!(s.state(0), State::InReview);
}

#[test]
fn challenge_is_authorised_by_owner_only() {
    let s = Setup::initialized();
    s.to_review(0);
    s.client.challenge(&0, &s.reason());
    s.assert_only_auth(
        &s.owner,
        "challenge",
        (0u32, s.reason()).into_val(&s.env),
        std::vec![],
    );
}

#[test]
fn challenge_fails_when_wrong_address_signs() {
    let s = Setup::initialized();
    s.to_review(0);
    let args: soroban_sdk::Vec<Val> = (0u32, s.reason()).into_val(&s.env);
    for wrong in [&s.ready_signer, &s.payees[0], &s.governance, &s.registry] {
        s.sign_as(wrong, "challenge", args.clone(), &[]);
        assert_aborted(s.client.try_challenge(&0, &s.reason()));
        assert_eq!(s.state(0), State::InReview);
    }
    s.sign_as(&s.owner, "challenge", args, &[]);
    assert_eq!(flatten(s.client.try_challenge(&0, &s.reason())), Ok(()));
}

#[test]
fn challenge_errors() {
    let s = Setup::new();
    s.env.mock_all_auths();
    let r = s.reason();
    assert_eq!(
        flatten(s.client.try_challenge(&0, &r)),
        Err(Error::NotInitialized)
    );
    s.init_via_factory(&s.inputs);
    assert_eq!(
        flatten(s.client.try_challenge(&3, &r)),
        Err(Error::MilestoneNotFound)
    );
    assert_eq!(
        flatten(s.client.try_challenge(&0, &r)),
        Err(Error::WrongState)
    );
    s.ready(0);
    assert_eq!(
        flatten(s.client.try_challenge(&0, &r)),
        Err(Error::WrongState)
    );
    s.attest(0, &Address::generate(&s.env), Verdict::Pass, false);
    s.client.challenge(&0, &r);
    assert_eq!(
        flatten(s.client.try_challenge(&0, &r)),
        Err(Error::WrongState),
        "already challenged"
    );
    s.attest(0, &Address::generate(&s.env), Verdict::Pass, true);
    assert_eq!(
        flatten(s.client.try_challenge(&0, &r)),
        Err(Error::WrongState),
        "Approved"
    );
}

#[test]
fn challenge_works_while_paused() {
    let s = Setup::initialized();
    s.to_review(0);
    s.client.pause();
    MockFactoryClient::new(&s.env, &s.factory).set_paused(&true);
    s.client.challenge(&0, &s.reason());
    assert_eq!(s.state(0), State::Challenged);
}

// ---------------------------------------------------------------- release

#[test]
fn release_pays_exactly_the_amount_to_the_stored_payee() {
    let s = Setup::initialized();
    s.fund(&[1]);
    s.to_review(0);
    s.set_now(s.window_end(0));
    s.release(0);

    assert_eq!(s.state(0), State::Released);
    assert_eq!(s.balance(&s.payees[0]), A0);
    assert_eq!(s.balance(&s.payees[1]), 0);
    assert_eq!(s.balance(&s.owner), OWNER_BALANCE - A0 - A1);
    assert_eq!(s.balance(&s.id), A1);
}

#[test]
fn release_emits_released() {
    let s = Setup::initialized();
    s.to_review(0);
    s.set_now(s.window_end(0));
    s.client.release(&0);
    let input = s.inputs.get_unchecked(0);
    assert_eq!(
        s.env.events().all().filter_by_contract(&s.id),
        [Released {
            id: 0,
            payee: input.payee,
            amount: A0,
            payout_ref: input.payout_ref,
        }
        .to_xdr(&s.env, &s.id)]
    );
    s.record_released(0);
}

#[test]
fn release_needs_no_signature() {
    let s = Setup::initialized();
    s.to_review(0);
    s.set_now(s.window_end(0));
    s.env.set_auths(&[]);
    s.client.release(&0);
    assert_eq!(s.env.auths(), std::vec![]);
    s.record_released(0);
}

#[test]
fn release_one_second_before_the_window_ends_fails_and_exactly_at_it_succeeds() {
    let s = Setup::initialized();
    s.to_review(0);
    s.set_now(s.window_end(0) - 1);
    assert_eq!(s.try_release(0), Err(Error::WindowOpen));
    assert_eq!(s.state(0), State::InReview);
    s.assert_conserved();

    s.set_now(s.window_end(0));
    s.release(0);
}

#[test]
fn release_after_approve_early_does_not_wait_for_the_window() {
    let s = Setup::initialized();
    s.to_review(0);
    s.client.approve_early(&0);
    s.release(0);
    assert_eq!(s.balance(&s.payees[0]), A0);
}

#[test]
fn release_of_a_challenged_milestone_fails_until_a_recheck_passes() {
    let s = Setup::initialized();
    s.to_review(0);
    s.client.challenge(&0, &s.reason());
    s.set_now(s.window_end(0) + 1);
    assert_eq!(s.try_release(0), Err(Error::WrongState));

    s.attest(0, &Address::generate(&s.env), Verdict::Pass, true);
    s.release(0);
}

#[test]
fn release_errors() {
    let s = Setup::new();
    s.env.mock_all_auths();
    assert_eq!(s.try_release(0), Err(Error::NotInitialized));
    s.init_via_factory(&s.inputs);
    assert_eq!(s.try_release(3), Err(Error::MilestoneNotFound));
    assert_eq!(s.try_release(0), Err(Error::WrongState), "Draft");
    s.fund(&[0, 1]);
    assert_eq!(s.try_release(0), Err(Error::WrongState), "Funded");
    s.client.mark_ready(&0);
    assert_eq!(s.try_release(0), Err(Error::WrongState), "Ready");
    s.client.cancel_milestone(&2);
    assert_eq!(s.try_release(2), Err(Error::WrongState), "Cancelled");
    s.refund(&[1]);
    assert_eq!(s.try_release(1), Err(Error::WrongState), "Refunded");

    s.attest(0, &Address::generate(&s.env), Verdict::Pass, false);
    s.client.approve_early(&0);
    s.release(0);
    assert_eq!(s.try_release(0), Err(Error::WrongState), "Released");
    assert_eq!(s.balance(&s.payees[0]), A0);
}

#[test]
fn escrow_pause_blocks_release() {
    let s = Setup::initialized();
    s.to_review(0);
    s.client.approve_early(&0);
    s.client.pause();
    assert_eq!(s.try_release(0), Err(Error::Paused));
    assert_eq!(s.state(0), State::Approved);
    s.assert_conserved();

    s.client.unpause();
    s.release(0);
}

#[test]
fn factory_pause_blocks_release() {
    let s = Setup::initialized();
    s.to_review(0);
    s.set_now(s.window_end(0));
    let factory = MockFactoryClient::new(&s.env, &s.factory);
    factory.set_paused(&true);
    assert_eq!(s.try_release(0), Err(Error::Paused));
    assert_eq!(s.state(0), State::InReview);

    factory.set_paused(&false);
    s.release(0);
}

#[test]
fn release_pays_the_milestone_amount_not_the_token_balance() {
    let s = Setup::initialized();
    s.to_review(2);
    let stranger = Address::generate(&s.env);
    let extra = 333 * UNIT;
    StellarAssetClient::new(&s.env, &s.token.address).mint(&stranger, &extra);
    s.token.transfer(&stranger, &s.id, &extra);
    s.direct.set(extra);

    s.set_now(s.window_end(2));
    s.release(2);
    assert_eq!(s.balance(&s.payees[2]), A2);
    assert_eq!(s.balance(&s.id), extra);
}

#[test]
fn release_to_a_payee_who_cannot_receive_fails_with_transfer_failed_and_changes_nothing() {
    let s = Setup::initialized();
    s.issuer.set_flag(IssuerFlags::RevocableFlag);
    let sac = StellarAssetClient::new(&s.env, &s.token.address);
    sac.set_authorized(&s.payees[0], &false);

    s.to_review(0);
    s.client.approve_early(&0);
    assert_eq!(s.try_release(0), Err(Error::TransferFailed));
    assert_eq!(
        s.env
            .events()
            .all()
            .filter_by_contract(&s.id)
            .events()
            .len(),
        0
    );
    assert_eq!(s.state(0), State::Approved);
    assert_eq!(s.balance(&s.id), A0);
    assert_eq!(s.balance(&s.payees[0]), 0);
    s.assert_conserved();

    // Once the payee can receive again (or PR 3's payee change replaces it), release works.
    sac.set_authorized(&s.payees[0], &true);
    s.release(0);
    assert_eq!(s.balance(&s.payees[0]), A0);
}

// ---------------------------------------------------------------- TTL

#[test]
fn inspection_and_release_functions_extend_instance_and_milestone_ttl() {
    let s = Setup::initialized();
    let elapsed = 91 * DAY_IN_LEDGERS;
    let age = |s: &Setup| s.env.ledger().with_mut(|l| l.sequence_number += elapsed);
    let check = |s: &Setup, what: &str| {
        assert_eq!(s.instance_ttl(), BUMP_AMOUNT, "instance after {what}");
        assert_eq!(s.milestone_ttl(0), BUMP_AMOUNT, "milestone after {what}");
    };
    s.fund(&[0]);

    age(&s);
    s.client.mark_ready(&0);
    check(&s, "mark_ready");

    age(&s);
    s.attest(0, &Address::generate(&s.env), Verdict::Pass, false);
    check(&s, "on_attestation");

    age(&s);
    s.client.challenge(&0, &s.reason());
    check(&s, "challenge");

    age(&s);
    s.attest(0, &Address::generate(&s.env), Verdict::Pass, true);
    age(&s);
    s.client.release(&0);
    check(&s, "release");
    s.record_released(0);

    s.to_review(2);
    age(&s);
    s.client.approve_early(&2);
    assert_eq!(s.milestone_ttl(2), BUMP_AMOUNT, "approve_early");

    age(&s);
    s.client.get_parties(&0);
    assert_eq!(s.instance_ttl(), BUMP_AMOUNT, "instance after get_parties");
    assert_eq!(
        s.milestone_ttl(1),
        BUMP_AMOUNT,
        "get_parties reads every milestone"
    );
}

// ---------------------------------------------------------------- init delays

#[test]
fn init_accepts_delays_of_exactly_30_days_and_rejects_one_second_more() {
    let s = Setup::new();
    s.env.mock_all_auths();
    for over in [
        |c: &mut Config| c.payee_delay = MAX_DELAY + 1,
        |c: &mut Config| c.ready_timeout = MAX_DELAY + 1,
    ] {
        let mut config = s.config();
        over(&mut config);
        assert_eq!(
            flatten(s.client.try_init(&config, &s.inputs)),
            Err(Error::InvalidConfig)
        );
    }
    let mut config = s.config();
    config.payee_delay = MAX_DELAY;
    config.ready_timeout = MAX_DELAY;
    assert_eq!(flatten(s.client.try_init(&config, &s.inputs)), Ok(()));
    assert_eq!(s.client.get_config(), config);
}

// ---------------------------------------------------------------- add_milestones

/// Makes one input invalid; gets the escrow's address for the payee case.
type BreakInput = fn(&mut MilestoneInput, &Address);

fn extra_inputs(s: &Setup, n: u32) -> soroban_sdk::Vec<MilestoneInput> {
    let mut inputs = soroban_sdk::Vec::new(&s.env);
    for i in 0..n {
        inputs.push_back(input(
            &s.env,
            Kind::Delivery,
            (10 + i as i128) * UNIT,
            &Address::generate(&s.env),
            &s.ready_signer,
            1,
        ));
    }
    inputs
}

#[test]
fn add_milestones_appends_drafts_with_ids_continuing_from_the_count() {
    let s = Setup::initialized();
    let added = extra_inputs(&s, 2);
    s.client.add_milestones(&added);
    assert_eq!(
        s.env.events().all(),
        [MilestonesAdded {
            first_id: 3,
            count: 2,
        }
        .to_xdr(&s.env, &s.id)]
    );
    assert_eq!(s.count(), 5);
    for (i, id) in [3u32, 4].iter().enumerate() {
        assert_eq!(
            s.milestone(*id),
            Milestone {
                input: added.get_unchecked(i as u32),
                state: State::Draft,
                passed_by: soroban_sdk::Vec::new(&s.env),
                review_started_at: 0,
                ready_at: 0,
                pending_payee: PayeeChange::None,
            }
        );
    }
    assert_eq!(
        flatten(s.client.try_get_milestone(&5)),
        Err(Error::MilestoneNotFound)
    );
    // The earlier milestones are untouched.
    assert_eq!(s.milestone(2).input, s.inputs.get_unchecked(2));
}

#[test]
fn add_milestones_is_authorised_by_owner_only() {
    let s = Setup::initialized();
    let added = extra_inputs(&s, 1);
    s.client.add_milestones(&added);
    s.assert_only_auth(
        &s.owner,
        "add_milestones",
        (added,).into_val(&s.env),
        std::vec![],
    );
}

#[test]
fn add_milestones_fails_when_wrong_address_signs() {
    let s = Setup::initialized();
    let added = extra_inputs(&s, 1);
    let args: soroban_sdk::Vec<Val> = (added.clone(),).into_val(&s.env);
    for wrong in [&s.governance, &s.factory, &s.payees[0], &s.ready_signer] {
        s.sign_as(wrong, "add_milestones", args.clone(), &[]);
        assert_aborted(s.client.try_add_milestones(&added));
        assert_eq!(s.count(), 3);
    }
    s.sign_as(&s.owner, "add_milestones", args, &[]);
    assert_eq!(flatten(s.client.try_add_milestones(&added)), Ok(()));
    assert_eq!(s.count(), 4);
}

#[test]
fn add_milestones_errors_change_nothing() {
    let s = Setup::new();
    s.env.mock_all_auths();
    assert_eq!(
        flatten(s.client.try_add_milestones(&extra_inputs(&s, 1))),
        Err(Error::NotInitialized)
    );
    s.init_via_factory(&s.inputs);
    assert_eq!(
        flatten(s.client.try_add_milestones(&soroban_sdk::Vec::new(&s.env))),
        Err(Error::EmptyInput)
    );

    let cases: [(BreakInput, Error); 7] = [
        (|m, _| m.amount = 0, Error::InvalidAmount),
        (|m, _| m.amount = -5, Error::InvalidAmount),
        (|m, _| m.required_passes = 0, Error::InvalidMilestone),
        (
            |m, _| m.required_passes = MAX_REQUIRED_PASSES + 1,
            Error::InvalidMilestone,
        ),
        (|m, _| m.challenge_window = 0, Error::InvalidMilestone),
        (
            |m, _| m.challenge_window = MAX_CHALLENGE_WINDOW + 1,
            Error::InvalidMilestone,
        ),
        (
            |m, escrow| m.payee = escrow.clone(),
            Error::InvalidMilestone,
        ),
    ];
    for (i, (break_input, error)) in cases.iter().enumerate() {
        // The bad input is last, so the valid one before it must not be stored either.
        let mut inputs = extra_inputs(&s, 2);
        let mut bad = inputs.get_unchecked(1);
        break_input(&mut bad, &s.id);
        inputs.set(1, bad);
        assert_eq!(
            flatten(s.client.try_add_milestones(&inputs)),
            Err(*error),
            "case {i}"
        );
        assert_eq!(s.count(), 3, "case {i}");
    }
    assert_eq!(
        flatten(s.client.try_get_milestone(&3)),
        Err(Error::MilestoneNotFound)
    );
}

#[test]
fn add_milestones_up_to_max_succeeds_and_one_more_fails() {
    let s = Setup::initialized();
    assert_eq!(
        flatten(
            s.client
                .try_add_milestones(&extra_inputs(&s, MAX_MILESTONES - 2))
        ),
        Err(Error::TooManyMilestones),
        "3 + 62 = 65"
    );
    s.client
        .add_milestones(&extra_inputs(&s, MAX_MILESTONES - 3));
    assert_eq!(s.count(), MAX_MILESTONES);
    assert_eq!(
        flatten(s.client.try_add_milestones(&extra_inputs(&s, 1))),
        Err(Error::TooManyMilestones)
    );
    assert_eq!(s.count(), MAX_MILESTONES);
}

#[test]
fn added_milestone_is_funded_inspected_and_released() {
    let s = Setup::initialized();
    s.fund(&[0]);
    let added = extra_inputs(&s, 1);
    let payee = added.get_unchecked(0).payee;
    s.client.add_milestones(&added);
    s.to_review(3);
    s.set_now(s.window_end(3));
    s.release(3);
    assert_eq!(s.balance(&payee), 10 * UNIT);
    assert!(s.client.get_parties(&0).contains(&payee));
}

#[test]
fn add_milestones_works_while_paused_and_after_releases() {
    let s = Setup::initialized();
    s.to_review(0);
    s.client.approve_early(&0);
    s.release(0);
    s.client.pause();
    MockFactoryClient::new(&s.env, &s.factory).set_paused(&true);
    s.client.add_milestones(&extra_inputs(&s, 1));
    assert_eq!(s.state(3), State::Draft);
}

// ---------------------------------------------------------------- propose_payee

#[test]
fn propose_in_funded_stores_the_change_and_emits() {
    let s = Setup::initialized();
    s.fund(&[1]);
    let new = Address::generate(&s.env);
    s.propose(1, &new);
    assert_eq!(
        s.env.events().all(),
        [PayeeProposed {
            id: 1,
            payee: new.clone(),
            effective_at: START + PAYEE_DELAY,
        }
        .to_xdr(&s.env, &s.id)]
    );
    assert_eq!(
        s.pending(1),
        Some(PendingPayee {
            payee: new,
            payout_ref: s.payout_ref(0xAB),
            effective_at: START + PAYEE_DELAY,
            payee_consented: false,
        })
    );
    // The current payee is unchanged until execution.
    assert_eq!(s.milestone(1).input.payee, s.payees[1]);
    s.assert_conserved();
}

#[test]
fn propose_in_funded_is_authorised_by_owner_alone() {
    let s = Setup::initialized();
    s.fund(&[1]);
    let new = Address::generate(&s.env);
    s.propose(1, &new);
    s.assert_only_auth(
        &s.owner,
        "propose_payee",
        (1u32, new, s.payout_ref(0xAB)).into_val(&s.env),
        std::vec![],
    );
}

fn propose_invocation(s: &Setup, id: u32, new: &Address) -> AuthorizedInvocation {
    AuthorizedInvocation {
        function: AuthorizedFunction::Contract((
            s.id.clone(),
            Symbol::new(&s.env, "propose_payee"),
            (id, new.clone(), s.payout_ref(0xAB)).into_val(&s.env),
        )),
        sub_invocations: std::vec![],
    }
}

#[test]
fn propose_from_ready_onwards_is_authorised_by_owner_and_current_payee() {
    for state in [
        State::Ready,
        State::InReview,
        State::Challenged,
        State::Approved,
    ] {
        let s = Setup::initialized();
        s.reach(0, state);
        let new = Address::generate(&s.env);
        s.propose(0, &new);
        let inv = propose_invocation(&s, 0, &new);
        assert_eq!(
            s.env.auths(),
            std::vec![(s.owner.clone(), inv.clone()), (s.payees[0].clone(), inv)],
            "{state:?}"
        );
        assert!(s.pending(0).unwrap().payee_consented, "{state:?}");
    }
}

fn sign_propose(s: &Setup, signers: &[&Address], id: u32, new: &Address) {
    let args: soroban_sdk::Vec<Val> = (id, new.clone(), s.payout_ref(0xAB)).into_val(&s.env);
    let invoke = MockAuthInvoke {
        contract: &s.id,
        fn_name: "propose_payee",
        args,
        sub_invokes: &[],
    };
    let auths: std::vec::Vec<MockAuth> = signers
        .iter()
        .map(|a| MockAuth {
            address: a,
            invoke: &invoke,
        })
        .collect();
    s.env.mock_auths(&auths);
}

#[test]
fn propose_from_ready_onwards_fails_with_the_owner_alone_or_the_payee_alone() {
    for state in [
        State::Ready,
        State::InReview,
        State::Challenged,
        State::Approved,
    ] {
        let s = Setup::initialized();
        s.reach(0, state);
        let new = Address::generate(&s.env);
        let refs = s.payout_ref(0xAB);

        sign_propose(&s, &[&s.owner], 0, &new);
        assert_aborted(s.client.try_propose_payee(&0, &new, &refs));
        sign_propose(&s, &[&s.payees[0]], 0, &new);
        assert_aborted(s.client.try_propose_payee(&0, &new, &refs));
        sign_propose(&s, &[&s.owner, &s.ready_signer], 0, &new);
        assert_aborted(s.client.try_propose_payee(&0, &new, &refs));
        assert_eq!(s.pending(0), None, "{state:?}");

        sign_propose(&s, &[&s.owner, &s.payees[0]], 0, &new);
        assert_eq!(
            flatten(s.client.try_propose_payee(&0, &new, &refs)),
            Ok(()),
            "{state:?}"
        );
    }
}

#[test]
fn propose_in_funded_fails_when_wrong_address_signs() {
    let s = Setup::initialized();
    s.fund(&[0]);
    let new = Address::generate(&s.env);
    let refs = s.payout_ref(0xAB);
    for wrong in [&s.payees[0], &s.ready_signer, &s.governance, &new] {
        sign_propose(&s, &[wrong], 0, &new);
        assert_aborted(s.client.try_propose_payee(&0, &new, &refs));
    }
    assert_eq!(s.pending(0), None);
    sign_propose(&s, &[&s.owner], 0, &new);
    assert_eq!(flatten(s.client.try_propose_payee(&0, &new, &refs)), Ok(()));
}

#[test]
fn propose_when_the_owner_is_also_the_payee_needs_one_signature() {
    let s = Setup::initialized();
    s.client.set_payee(&0, &s.owner, &s.payout_ref(1));
    s.ready(0);
    let new = Address::generate(&s.env);
    sign_propose(&s, &[&s.owner], 0, &new);
    assert_eq!(s.try_propose(0, &new), Ok(()));
    assert!(s.pending(0).unwrap().payee_consented);
}

#[test]
fn propose_errors() {
    let s = Setup::new();
    s.env.mock_all_auths();
    let new = Address::generate(&s.env);
    assert_eq!(s.try_propose(0, &new), Err(Error::NotInitialized));
    s.init_via_factory(&s.inputs);
    assert_eq!(s.try_propose(3, &new), Err(Error::MilestoneNotFound));
    assert_eq!(s.try_propose(0, &new), Err(Error::WrongState), "Draft");

    s.fund(&[0, 1]);
    assert_eq!(s.try_propose(0, &s.id), Err(Error::InvalidMilestone));
    assert_eq!(s.pending(0), None);

    s.refund(&[1]);
    assert_eq!(s.try_propose(1, &new), Err(Error::WrongState), "Refunded");
    s.client.cancel_milestone(&2);
    assert_eq!(s.try_propose(2, &new), Err(Error::WrongState), "Cancelled");
    s.to_review(0);
    s.client.approve_early(&0);
    s.release(0);
    assert_eq!(s.try_propose(0, &new), Err(Error::WrongState), "Released");
}

#[test]
fn a_new_proposal_replaces_the_old_one_and_restarts_the_delay() {
    let s = Setup::initialized();
    s.fund(&[0]);
    let first = Address::generate(&s.env);
    let second = Address::generate(&s.env);
    s.propose(0, &first);
    s.set_now(START + 1_000);
    s.propose(0, &second);
    let pending = s.pending(0).unwrap();
    assert_eq!(pending.payee, second);
    assert_eq!(pending.effective_at, START + 1_000 + PAYEE_DELAY);

    s.set_now(START + PAYEE_DELAY);
    assert_eq!(s.try_execute(0), Err(Error::DelayNotElapsed));
    s.set_now(START + 1_000 + PAYEE_DELAY);
    s.client.execute_payee(&0);
    assert_eq!(s.milestone(0).input.payee, second);
    assert!(!s.client.get_parties(&0).contains(&first));
}

#[test]
fn replacing_a_proposal_after_ready_needs_the_payee_too() {
    let s = Setup::initialized();
    s.fund(&[0]);
    let new = Address::generate(&s.env);
    s.propose(0, &new);
    s.client.mark_ready(&0);

    sign_propose(&s, &[&s.owner], 0, &new);
    assert_aborted(s.client.try_propose_payee(&0, &new, &s.payout_ref(0xAB)));
    assert!(!s.pending(0).unwrap().payee_consented);

    s.env.mock_all_auths();
    s.propose(0, &new);
    assert!(s.pending(0).unwrap().payee_consented);
}

#[test]
fn proposing_the_current_payee_with_a_new_payout_ref_is_allowed() {
    let s = Setup::initialized();
    s.fund(&[0]);
    s.client
        .propose_payee(&0, &s.payees[0], &s.payout_ref(0x42));
    s.set_now(START + PAYEE_DELAY);
    s.client.execute_payee(&0);
    let input = s.milestone(0).input;
    assert_eq!(input.payee, s.payees[0]);
    assert_eq!(input.payout_ref, s.payout_ref(0x42));
}

#[test]
fn propose_works_while_paused() {
    let s = Setup::initialized();
    s.fund(&[0]);
    s.client.pause();
    MockFactoryClient::new(&s.env, &s.factory).set_paused(&true);
    s.propose(0, &Address::generate(&s.env));
    assert!(s.pending(0).is_some());
}

// ---------------------------------------------------------------- execute_payee

#[test]
fn execute_one_second_before_the_delay_fails_and_exactly_at_it_succeeds() {
    let s = Setup::initialized();
    s.fund(&[1]);
    let new = Address::generate(&s.env);
    s.propose(1, &new);

    s.set_now(START + PAYEE_DELAY - 1);
    assert_eq!(s.try_execute(1), Err(Error::DelayNotElapsed));
    assert!(s.pending(1).is_some());

    s.set_now(START + PAYEE_DELAY);
    s.env.set_auths(&[]);
    s.client.execute_payee(&1);
    assert_eq!(s.env.auths(), std::vec![], "anyone may execute");
    assert_eq!(
        s.env.events().all(),
        [PayeeChanged {
            id: 1,
            payee: new.clone(),
        }
        .to_xdr(&s.env, &s.id)]
    );
    let m = s.milestone(1);
    assert_eq!(m.input.payee, new);
    assert_eq!(m.input.payout_ref, s.payout_ref(0xAB));
    assert_eq!(m.pending_payee, PayeeChange::None);
    assert_eq!(m.state, State::Funded);
    s.assert_conserved();
}

#[test]
fn execute_errors() {
    let s = Setup::new();
    s.env.mock_all_auths();
    assert_eq!(s.try_execute(0), Err(Error::NotInitialized));
    s.init_via_factory(&s.inputs);
    assert_eq!(s.try_execute(3), Err(Error::MilestoneNotFound));
    assert_eq!(s.try_execute(0), Err(Error::WrongState), "Draft");
    s.fund(&[0, 1]);
    assert_eq!(s.try_execute(0), Err(Error::NoPendingPayee));
    s.client.cancel_milestone(&2);
    assert_eq!(s.try_execute(2), Err(Error::WrongState), "Cancelled");
    s.refund(&[1]);
    assert_eq!(s.try_execute(1), Err(Error::WrongState), "Refunded");
    s.to_review(0);
    s.client.approve_early(&0);
    s.release(0);
    assert_eq!(s.try_execute(0), Err(Error::WrongState), "Released");
}

#[test]
fn execute_on_a_milestone_that_no_longer_holds_money_fails_even_with_a_pending_change() {
    let s = Setup::initialized();
    s.to_review(0);
    s.client.approve_early(&0);
    s.release(0);
    s.fund(&[1]);
    s.refund(&[1]);
    s.client.cancel_milestone(&2);
    let pending = PendingPayee {
        payee: Address::generate(&s.env),
        payout_ref: s.payout_ref(1),
        effective_at: START,
        payee_consented: true,
    };
    for id in [0, 1, 2] {
        s.seed_pending(id, pending.clone());
        assert_eq!(s.try_execute(id), Err(Error::WrongState), "milestone {id}");
    }
}

#[test]
fn an_owner_only_proposal_from_funded_cannot_be_executed_once_the_work_is_ready() {
    for state in [
        State::Ready,
        State::InReview,
        State::Challenged,
        State::Approved,
    ] {
        let s = Setup::initialized();
        s.fund(&[0]);
        let new = Address::generate(&s.env);
        s.propose(0, &new);
        s.reach_from_funded(0, state);
        s.set_now(START + PAYEE_DELAY);
        assert_eq!(
            s.try_execute(0),
            Err(Error::PayeeConsentRequired),
            "{state:?}"
        );
        assert_eq!(s.milestone(0).input.payee, s.payees[0]);

        // With the payee's signature it goes through.
        s.propose(0, &new);
        s.set_now(s.now() + PAYEE_DELAY);
        s.client.execute_payee(&0);
        assert_eq!(s.milestone(0).input.payee, new, "{state:?}");
    }
}

#[test]
fn after_a_consented_change_release_pays_the_new_payee() {
    let s = Setup::initialized();
    s.reach(0, State::Approved);
    let new = Address::generate(&s.env);
    s.propose(0, &new);
    s.set_now(START + PAYEE_DELAY);
    s.client.execute_payee(&0);
    s.release(0);
    assert_eq!(s.balance(&new), A0);
    assert_eq!(s.balance(&s.payees[0]), 0);
}

#[test]
fn execute_works_while_paused() {
    let s = Setup::initialized();
    s.fund(&[0]);
    s.propose(0, &Address::generate(&s.env));
    s.client.pause();
    MockFactoryClient::new(&s.env, &s.factory).set_paused(&true);
    s.set_now(START + PAYEE_DELAY);
    s.client.execute_payee(&0);
    assert_eq!(s.pending(0), None);
}

// ---------------------------------------------------------------- cancel_payee

#[test]
fn owner_can_cancel_in_funded_and_after_ready() {
    for state in [State::Funded, State::Approved] {
        let s = Setup::initialized();
        s.reach(0, state);
        let new = Address::generate(&s.env);
        s.propose(0, &new);
        s.client.cancel_payee(&0, &s.owner);
        assert_eq!(
            s.env.events().all(),
            [PayeeCancelled {
                id: 0,
                payee: new.clone(),
                by: s.owner.clone(),
            }
            .to_xdr(&s.env, &s.id)]
        );
        s.assert_only_auth(
            &s.owner,
            "cancel_payee",
            (0u32, s.owner.clone()).into_val(&s.env),
            std::vec![],
        );
        assert_eq!(s.pending(0), None, "{state:?}");
        assert_eq!(s.milestone(0).input.payee, s.payees[0]);
    }
}

#[test]
fn current_payee_can_cancel_from_ready_onwards() {
    for state in [
        State::Ready,
        State::InReview,
        State::Challenged,
        State::Approved,
    ] {
        let s = Setup::initialized();
        s.reach(0, state);
        let new = Address::generate(&s.env);
        s.propose(0, &new);
        s.client.cancel_payee(&0, &s.payees[0]);
        assert_eq!(
            s.env.events().all(),
            [PayeeCancelled {
                id: 0,
                payee: new,
                by: s.payees[0].clone(),
            }
            .to_xdr(&s.env, &s.id)]
        );
        assert_eq!(s.pending(0), None, "{state:?}");
    }
}

#[test]
fn current_payee_cannot_cancel_in_funded() {
    let s = Setup::initialized();
    s.fund(&[0]);
    s.propose(0, &Address::generate(&s.env));
    assert_eq!(s.try_cancel(0, &s.payees[0]), Err(Error::Unauthorized));
    assert!(s.pending(0).is_some());
}

#[test]
fn anyone_else_cannot_cancel() {
    let s = Setup::initialized();
    s.reach(0, State::Approved);
    let new = Address::generate(&s.env);
    s.propose(0, &new);
    let stranger = Address::generate(&s.env);
    for who in [
        &new,
        &s.ready_signer,
        &s.governance,
        &s.payees[1],
        &stranger,
    ] {
        assert_eq!(s.try_cancel(0, who), Err(Error::Unauthorized));
    }
    assert!(s.pending(0).is_some());
}

#[test]
fn cancel_fails_unless_by_signs() {
    let s = Setup::initialized();
    s.fund(&[0]);
    s.propose(0, &Address::generate(&s.env));
    let args: soroban_sdk::Vec<Val> = (0u32, s.owner.clone()).into_val(&s.env);
    for wrong in [&s.payees[0], &s.governance, &s.ready_signer] {
        s.sign_as(wrong, "cancel_payee", args.clone(), &[]);
        assert_aborted(s.client.try_cancel_payee(&0, &s.owner));
    }
    assert!(s.pending(0).is_some());
    s.sign_as(&s.owner, "cancel_payee", args, &[]);
    assert_eq!(s.try_cancel(0, &s.owner), Ok(()));
}

#[test]
fn cancel_errors() {
    let s = Setup::new();
    s.env.mock_all_auths();
    assert_eq!(s.try_cancel(0, &s.owner), Err(Error::NotInitialized));
    s.init_via_factory(&s.inputs);
    assert_eq!(s.try_cancel(3, &s.owner), Err(Error::MilestoneNotFound));
    assert_eq!(s.try_cancel(0, &s.owner), Err(Error::NoPendingPayee));
    s.fund(&[0]);
    s.propose(0, &Address::generate(&s.env));
    s.client.cancel_payee(&0, &s.owner);
    assert_eq!(s.try_cancel(0, &s.owner), Err(Error::NoPendingPayee));
}

#[test]
fn cancel_works_while_paused() {
    let s = Setup::initialized();
    s.fund(&[0]);
    s.propose(0, &Address::generate(&s.env));
    s.client.pause();
    MockFactoryClient::new(&s.env, &s.factory).set_paused(&true);
    s.client.cancel_payee(&0, &s.owner);
    assert_eq!(s.pending(0), None);
}

// ---------------------------------------------------------------- pending changes and money

#[test]
fn refund_clears_a_pending_change_and_stays_conserved() {
    let s = Setup::initialized();
    s.fund(&[0, 1]);
    s.propose(0, &Address::generate(&s.env));
    s.client.refund(&s.ids(&[0]));
    // Only `refunded`; clearing the change emits nothing of its own.
    assert_eq!(
        s.env.events().all().filter_by_contract(&s.id),
        [Refunded {
            ids: vec![&s.env, 0u32],
            total: A0,
        }
        .to_xdr(&s.env, &s.id)]
    );
    s.record_refunded(&[0]);
    assert_eq!(s.pending(0), None);
    s.set_now(START + PAYEE_DELAY);
    assert_eq!(s.try_execute(0), Err(Error::WrongState));
}

#[test]
fn release_clears_a_pending_change_and_pays_the_current_payee() {
    let s = Setup::initialized();
    s.reach(0, State::Approved);
    let new = Address::generate(&s.env);
    s.propose(0, &new);
    s.client.release(&0);
    let input = s.inputs.get_unchecked(0);
    assert_eq!(
        s.env.events().all().filter_by_contract(&s.id),
        [Released {
            id: 0,
            payee: input.payee,
            amount: A0,
            payout_ref: input.payout_ref,
        }
        .to_xdr(&s.env, &s.id)]
    );
    s.record_released(0);
    assert_eq!(s.balance(&s.payees[0]), A0);
    assert_eq!(s.balance(&new), 0);
    assert_eq!(s.pending(0), None);
}

#[test]
fn unpayable_release_recovers_through_a_consented_payee_change() {
    let s = Setup::initialized();
    s.issuer.set_flag(IssuerFlags::RevocableFlag);
    StellarAssetClient::new(&s.env, &s.token.address).set_authorized(&s.payees[0], &false);
    s.reach(0, State::Approved);
    assert_eq!(s.try_release(0), Err(Error::TransferFailed));

    let new = Address::generate(&s.env);
    s.propose(0, &new);
    s.set_now(START + PAYEE_DELAY);
    s.client.execute_payee(&0);
    s.release(0);
    assert_eq!(s.balance(&new), A0);
}

// ---------------------------------------------------------------- get_parties and TTL

#[test]
fn get_parties_includes_pending_payees_until_cancelled_or_executed() {
    let s = Setup::initialized();
    s.fund(&[0, 1]);
    let a = Address::generate(&s.env);
    let b = Address::generate(&s.env);
    s.propose(0, &a);
    s.propose(1, &b);
    let parties = s.client.get_parties(&0);
    assert!(parties.contains(&a) && parties.contains(&b));
    assert_eq!(parties.len(), 7);

    s.client.cancel_payee(&0, &s.owner);
    assert!(!s.client.get_parties(&0).contains(&a));

    s.set_now(START + PAYEE_DELAY);
    s.client.execute_payee(&1);
    let parties = s.client.get_parties(&0);
    assert!(parties.contains(&b));
    assert!(!parties.contains(&s.payees[1]), "replaced payee");
}

#[test]
fn payee_change_functions_extend_instance_and_milestone_ttl() {
    let s = Setup::initialized();
    let elapsed = 91 * DAY_IN_LEDGERS;
    let age = |s: &Setup| s.env.ledger().with_mut(|l| l.sequence_number += elapsed);
    let check = |s: &Setup, id: u32, what: &str| {
        assert_eq!(s.instance_ttl(), BUMP_AMOUNT, "instance after {what}");
        assert_eq!(s.milestone_ttl(id), BUMP_AMOUNT, "milestone after {what}");
    };
    s.fund(&[0]);

    age(&s);
    s.propose(0, &Address::generate(&s.env));
    check(&s, 0, "propose_payee");

    age(&s);
    s.client.get_pending_payee(&0);
    check(&s, 0, "get_pending_payee");

    age(&s);
    s.client.cancel_payee(&0, &s.owner);
    check(&s, 0, "cancel_payee");

    s.propose(0, &Address::generate(&s.env));
    s.set_now(START + PAYEE_DELAY);
    age(&s);
    s.client.execute_payee(&0);
    check(&s, 0, "execute_payee");

    age(&s);
    s.client.add_milestones(&extra_inputs(&s, 1));
    check(&s, 3, "add_milestones");
}
