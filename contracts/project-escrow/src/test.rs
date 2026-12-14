extern crate std;

use core::cell::Cell;

use soroban_sdk::{
    testutils::{
        storage::Persistent as _, Address as _, AuthorizedFunction, AuthorizedInvocation,
        Events as _, Ledger as _, MockAuth, MockAuthInvoke,
    },
    token::{StellarAssetClient, TokenClient},
    vec, Event as _, IntoVal, Symbol, Val,
};
use vikaproof_shared::ttl::{BUMP_AMOUNT, BUMP_THRESHOLD, DAY_IN_LEDGERS};

use super::*;
use crate::events::{
    Funded, MilestoneCancelled, MilestonesAdded, Paused, PayeeChanged, Refunded, Unpaused,
};
use crate::mocks::{MockFactory, MockFactoryClient};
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
    payees: [Address; 3],
    ready_signer: Address,
    inputs: soroban_sdk::Vec<MilestoneInput>,
    /// Totals moved by `fund` and `refund`, and tokens sent to the escrow directly.
    funded: Cell<i128>,
    refunded: Cell<i128>,
    direct: Cell<i128>,
}

impl Setup<'_> {
    /// Registered and not initialised, with no auths mocked. The owner holds
    /// `OWNER_BALANCE` of a real Stellar Asset Contract token.
    fn new() -> Self {
        Self::with_owner_balance(OWNER_BALANCE)
    }

    fn with_owner_balance(owner_balance: i128) -> Self {
        let env = Env::default();
        let id = env.register(ProjectEscrow, ());
        let client = ProjectEscrowClient::new(&env, &id);
        let factory = env.register(MockFactory, ());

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
            registry: Address::generate(&env),
            token: TokenClient::new(&env, &sac.address()),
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
            direct: Cell::new(0),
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

    fn amount(&self, id: u32) -> i128 {
        self.inputs.get_unchecked(id).amount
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

    /// Writes a milestone state directly, for states this PR can't reach yet.
    fn seed_state(&self, id: u32, state: State) {
        self.env.as_contract(&self.id, || {
            let key = DataKey::Milestone(id);
            let mut m: Milestone = self.env.storage().persistent().get(&key).unwrap();
            m.state = state;
            self.env.storage().persistent().set(&key, &m);
        });
    }

    /// Balance conservation: the escrow holds exactly what was funded and not refunded
    /// (plus any tokens sent to it directly), and that equals the amounts of milestones in
    /// money-holding states (I-3).
    fn assert_conserved(&self) {
        let balance = self.balance(&self.id);
        let held = self.funded.get() - self.refunded.get();
        assert_eq!(balance, held + self.direct.get(), "funded - refunded");

        let mut active_sum = 0;
        for id in 0..self.inputs.len() {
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
fn refund_from_ready_succeeds() {
    let s = Setup::initialized();
    s.fund(&[0, 1]);
    s.seed_state(1, State::Ready);
    // Seeded with `ready_at = 0`; the Ready timeout has to pass first.
    s.env.ledger().set_timestamp(READY_TIMEOUT);
    s.refund(&[1]);
    assert_eq!(s.state(1), State::Refunded);
    assert_eq!(s.balance(&s.owner), OWNER_BALANCE - A0);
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
