//! Factory tests against the real Site Registry, the real Attestation Registry and the
//! real escrow Wasm (run `just build` first; `just test` does).
extern crate std;

use attestation_registry::{AttestationRegistry, AttestationRegistryClient, Tier};
use project_escrow::{Error as EscrowError, ProjectEscrowClient, State};
use site_registry::{SiteRegistry, SiteRegistryClient, Verdict};
use soroban_sdk::{
    testutils::{
        storage::{Instance as _, Persistent as _},
        Address as _, AuthorizedFunction, AuthorizedInvocation, Events as _, Ledger as _, MockAuth,
        MockAuthInvoke,
    },
    token::{StellarAssetClient, TokenClient},
    vec, Event as _, IntoVal, Symbol, Val,
};
use vikaproof_shared::limits::{MAX_DELAY, MAX_MILESTONES};
use vikaproof_shared::ttl::{BUMP_AMOUNT, BUMP_THRESHOLD, DAY_IN_LEDGERS};

use super::*;
use crate::events::{
    Initialized, Paused as PausedEvent, PayeeDelaySet, ProjectCreated, ReadyTimeoutSet,
    TokenAllowed, Unpaused,
};
use crate::storage::DataKey;
use crate::types::Kind;

const START: u64 = 1_750_000_000;
const PAYEE_DELAY: u64 = 172_800;
const READY_TIMEOUT: u64 = 1_209_600;
const UNIT: i128 = 10_000_000;

fn escrow_wasm() -> std::vec::Vec<u8> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../target/wasm32v1-none/release/project_escrow.wasm"
    );
    std::fs::read(path).unwrap_or_else(|_| panic!("{path} not found; run `just build` first"))
}

struct Setup<'a> {
    env: Env,
    id: Address,
    client: ProjectFactoryClient<'a>,
    governance: Address,
    registry: AttestationRegistryClient<'a>,
    sites: SiteRegistryClient<'a>,
    wasm_hash: BytesN<32>,
    token: TokenClient<'a>,
    owner: Address,
    builder: Address,
    /// Approved, owned by `owner`, with `builder` as a builder (after `initialized`).
    site_id: BytesN<32>,
}

impl Setup<'_> {
    /// Every contract registered and the escrow Wasm uploaded. Both registries are
    /// initialised; the Factory isn't. No auths mocked.
    fn new() -> Self {
        let env = Env::default();
        env.ledger().set_timestamp(START);
        let id = env.register(ProjectFactory, ());
        let registry = AttestationRegistryClient::new(&env, &env.register(AttestationRegistry, ()));
        let sites = SiteRegistryClient::new(&env, &env.register(SiteRegistry, ()));
        let wasm_hash = env
            .deployer()
            .upload_contract_wasm(escrow_wasm().as_slice());
        let governance = Address::generate(&env);
        let operator = Address::generate(&env);
        let owner = Address::generate(&env);
        let sac = env.register_stellar_asset_contract_v2(Address::generate(&env));

        env.mock_all_auths();
        registry.init(&governance, &operator, &id, &sites.address, &604_800);
        sites.init(&governance, &operator, &registry.address);
        StellarAssetClient::new(&env, &sac.address()).mint(&owner, &(1_000_000 * UNIT));
        env.set_auths(&[]);

        Setup {
            client: ProjectFactoryClient::new(&env, &id),
            token: TokenClient::new(&env, &sac.address()),
            builder: Address::generate(&env),
            site_id: BytesN::from_array(&env, &[0u8; 32]),
            env,
            id,
            governance,
            registry,
            sites,
            wasm_hash,
            owner,
        }
    }

    /// Initialised, the token allowed, and an approved site owned by `owner` with
    /// `builder` added. All auths mocked.
    fn initialized() -> Self {
        let mut s = Self::new();
        s.env.mock_all_auths();
        s.init();
        s.client.set_token_allowed(&s.token.address, &true);
        s.site_id = s.site(&s.owner.clone(), Grade::Approved);
        s.sites.add_builder(&s.site_id, &s.builder);
        s
    }

    fn init(&self) {
        self.client.init(
            &self.governance,
            &self.registry.address,
            &self.sites.address,
            &self.wasm_hash,
            &PAYEE_DELAY,
            &READY_TIMEOUT,
        );
    }

    fn try_init_with(
        &self,
        hash: &BytesN<32>,
        payee_delay: u64,
        ready_timeout: u64,
    ) -> Result<(), Error> {
        flatten(self.client.try_init(
            &self.governance,
            &self.registry.address,
            &self.sites.address,
            hash,
            &payee_delay,
            &ready_timeout,
        ))
    }

    /// Registers a site for `owner` and, unless `grade` is Pending, grades it after a
    /// Pass through the real registry. Mocks all auths.
    fn site(&self, owner: &Address, grade: Grade) -> BytesN<32> {
        self.env.mock_all_auths();
        let n = self.sites_count();
        let site_id = self.sites.register_site(
            owner,
            &BytesN::from_array(&self.env, &[n as u8 + 1; 32]),
            &BytesN::from_array(&self.env, &[200; 32]),
        );
        if grade != Grade::Pending {
            let index = self.sites.get_site(&site_id).index;
            let inspector = Address::generate(&self.env);
            let h = BytesN::from_array(&self.env, &[7; 32]);
            self.registry
                .register_inspector(&inspector, &Tier::Professional, &h);
            self.registry
                .assign(&self.sites.address, &index, &inspector, &false);
            let pass = self.registry.submit_attestation(
                &inspector,
                &self.sites.address,
                &index,
                &Verdict::Pass,
                &h,
                &h,
                &h,
            );
            self.sites
                .record_grade(&site_id, &grade, &vec![&self.env, pass]);
        }
        site_id
    }

    fn sites_count(&self) -> u32 {
        // The next index, read through get_parties probing (sites are few in tests).
        let mut n = 0;
        while self.sites.try_get_parties(&n).is_ok() {
            n += 1;
        }
        n
    }

    fn salt(&self, n: u8) -> BytesN<32> {
        BytesN::from_array(&self.env, &[n; 32])
    }

    fn milestone(&self, amount: i128) -> MilestoneInput {
        MilestoneInput {
            kind: Kind::PhysicalWork,
            amount,
            payee: Address::generate(&self.env),
            payout_ref: BytesN::from_array(&self.env, &[3; 32]),
            ready_signer: Address::generate(&self.env),
            required_passes: 1,
            challenge_window: 259_200,
        }
    }

    fn schedule(&self, n: u32) -> Vec<MilestoneInput> {
        let mut v = Vec::new(&self.env);
        for i in 0..n {
            v.push_back(self.milestone(UNIT * (i as i128 + 1)));
        }
        v
    }

    fn create(&self, owner: &Address, salt: u8) -> Address {
        self.client.create_project(
            owner,
            &self.token.address,
            &self.site_id,
            &self.schedule(2),
            &self.salt(salt),
        )
    }

    fn try_create(
        &self,
        owner: &Address,
        token: &Address,
        site_id: &BytesN<32>,
        milestones: &Vec<MilestoneInput>,
        salt: u8,
    ) -> Result<Address, Error> {
        flatten(
            self.client
                .try_create_project(owner, token, site_id, milestones, &self.salt(salt)),
        )
    }

    /// `create_project` by `owner` on `site_id` with defaults otherwise.
    fn try_create_on(&self, owner: &Address, site_id: &BytesN<32>) -> Result<Address, Error> {
        self.try_create(owner, &self.token.address, site_id, &self.schedule(1), 1)
    }

    fn escrow(&self, address: &Address) -> ProjectEscrowClient<'_> {
        ProjectEscrowClient::new(&self.env, address)
    }

    fn sign_as(&self, signer: &Address, fn_name: &str, args: soroban_sdk::Vec<Val>) {
        self.env.mock_auths(&[MockAuth {
            address: signer,
            invoke: &MockAuthInvoke {
                contract: &self.id,
                fn_name,
                args,
                sub_invokes: &[],
            },
        }]);
    }

    fn assert_only_auth(&self, signer: &Address, fn_name: &str, args: soroban_sdk::Vec<Val>) {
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
                    sub_invocations: std::vec![],
                }
            )]
        );
    }

    fn events(&self) -> soroban_sdk::testutils::ContractEvents {
        self.env.events().all().filter_by_contract(&self.id)
    }

    /// The Factory's config and the flags for `addresses`, read directly.
    fn snapshot(&self, addresses: &[&Address]) -> std::string::String {
        self.env.as_contract(&self.id, || {
            let mut out = std::format!(
                "{:?}",
                self.env
                    .storage()
                    .instance()
                    .get::<_, FactoryConfig>(&DataKey::Config)
            );
            for a in addresses {
                let p = self.env.storage().persistent();
                out.push_str(&std::format!(
                    " {:?}/{:?}",
                    p.has(&DataKey::IsProject((*a).clone())),
                    p.has(&DataKey::AllowedToken((*a).clone())),
                ));
            }
            out
        })
    }

    fn instance_ttl(&self) -> u32 {
        self.env
            .as_contract(&self.id, || self.env.storage().instance().get_ttl())
    }

    fn flag_ttl(&self, key: &DataKey) -> u32 {
        self.env
            .as_contract(&self.id, || self.env.storage().persistent().get_ttl(key))
    }

    fn age(&self) {
        self.env
            .ledger()
            .with_mut(|l| l.sequence_number += 91 * DAY_IN_LEDGERS);
    }
}

fn flatten<T, C: core::fmt::Debug, I: core::fmt::Debug>(
    r: Result<Result<T, C>, Result<Error, I>>,
) -> Result<T, Error> {
    match r {
        Ok(v) => Ok(v.expect("conversion")),
        Err(e) => Err(e.expect("expected a contract error, got a host error")),
    }
}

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
fn init_stores_config_and_emits_initialized() {
    let s = Setup::new();
    s.env.mock_all_auths();
    s.init();
    assert_eq!(
        s.events(),
        [Initialized {
            governance: s.governance.clone(),
            registry: s.registry.address.clone(),
            site_registry: s.sites.address.clone(),
            escrow_wasm_hash: s.wasm_hash.clone(),
            payee_delay: PAYEE_DELAY,
            ready_timeout: READY_TIMEOUT,
        }
        .to_xdr(&s.env, &s.id)]
    );
    assert_eq!(
        s.client.get_config(),
        FactoryConfig {
            governance: s.governance.clone(),
            registry: s.registry.address.clone(),
            site_registry: s.sites.address.clone(),
            escrow_wasm_hash: s.wasm_hash.clone(),
            payee_delay: PAYEE_DELAY,
            ready_timeout: READY_TIMEOUT,
            paused: false,
        }
    );
    assert_eq!(s.instance_ttl(), BUMP_AMOUNT);
}

#[test]
fn init_is_authorised_by_governance_only() {
    let s = Setup::new();
    s.env.mock_all_auths();
    s.init();
    s.assert_only_auth(
        &s.governance,
        "init",
        (
            s.governance.clone(),
            s.registry.address.clone(),
            s.sites.address.clone(),
            s.wasm_hash.clone(),
            PAYEE_DELAY,
            READY_TIMEOUT,
        )
            .into_val(&s.env),
    );
}

#[test]
fn init_fails_when_wrong_address_signs() {
    let s = Setup::new();
    let args: soroban_sdk::Vec<Val> = (
        s.governance.clone(),
        s.registry.address.clone(),
        s.sites.address.clone(),
        s.wasm_hash.clone(),
        PAYEE_DELAY,
        READY_TIMEOUT,
    )
        .into_val(&s.env);
    for wrong in [&s.owner, &Address::generate(&s.env)] {
        s.sign_as(wrong, "init", args.clone());
        assert_aborted(s.client.try_init(
            &s.governance,
            &s.registry.address,
            &s.sites.address,
            &s.wasm_hash,
            &PAYEE_DELAY,
            &READY_TIMEOUT,
        ));
        assert_eq!(s.snapshot(&[]), "None");
    }
    s.sign_as(&s.governance, "init", args);
    s.init();
}

#[test]
fn init_twice_fails_with_already_initialized_before_auth() {
    let s = Setup::initialized();
    let before = s.snapshot(&[]);
    s.env.set_auths(&[]);
    assert_eq!(
        s.try_init_with(&s.wasm_hash, 1, 1),
        Err(Error::AlreadyInitialized)
    );
    assert_eq!(s.snapshot(&[]), before);
    assert_eq!(s.events(), []);
}

#[test]
fn init_delays_must_be_between_one_second_and_thirty_days() {
    for (payee_delay, ready_timeout, ok) in [
        (0, READY_TIMEOUT, false),
        (PAYEE_DELAY, 0, false),
        (MAX_DELAY + 1, READY_TIMEOUT, false),
        (PAYEE_DELAY, MAX_DELAY + 1, false),
        (u64::MAX, READY_TIMEOUT, false),
        (1, 1, true),
        (MAX_DELAY, MAX_DELAY, true),
    ] {
        let s = Setup::new();
        s.env.mock_all_auths();
        let result = s.try_init_with(&s.wasm_hash, payee_delay, ready_timeout);
        if ok {
            assert_eq!(result, Ok(()));
            let config = s.client.get_config();
            assert_eq!(
                (config.payee_delay, config.ready_timeout),
                (payee_delay, ready_timeout)
            );
        } else {
            assert_eq!(
                result,
                Err(Error::InvalidConfig),
                "{payee_delay} {ready_timeout}"
            );
            assert_eq!(s.snapshot(&[]), "None");
            assert_eq!(s.events(), []);
        }
    }
}

#[test]
fn init_with_a_zero_wasm_hash_fails_with_invalid_config() {
    let s = Setup::new();
    s.env.mock_all_auths();
    assert_eq!(
        s.try_init_with(&BytesN::from_array(&s.env, &[0; 32]), 1, 1),
        Err(Error::InvalidConfig)
    );
    assert_eq!(s.snapshot(&[]), "None");
}

#[test]
fn calls_before_init_fail_with_not_initialized() {
    let s = Setup::new();
    s.env.mock_all_auths();
    let token = s.token.address.clone();
    assert_eq!(
        s.try_create(&s.owner, &token, &s.site_id, &s.schedule(1), 1),
        Err(Error::NotInitialized)
    );
    assert_eq!(
        flatten(s.client.try_set_token_allowed(&token, &true)),
        Err(Error::NotInitialized)
    );
    assert_eq!(
        flatten(s.client.try_set_payee_delay(&1)),
        Err(Error::NotInitialized)
    );
    assert_eq!(
        flatten(s.client.try_set_ready_timeout(&1)),
        Err(Error::NotInitialized)
    );
    assert_eq!(flatten(s.client.try_pause()), Err(Error::NotInitialized));
    assert_eq!(flatten(s.client.try_unpause()), Err(Error::NotInitialized));
    assert_eq!(
        flatten(s.client.try_get_config()),
        Err(Error::NotInitialized)
    );
    assert!(!s.client.is_paused());
    assert!(!s.client.is_project(&s.owner));
    assert!(!s.client.is_token_allowed(&token));
}

// ---------------------------------------------------------------- governance setters

#[test]
fn set_token_allowed_adds_and_removes_and_emits_token_allowed() {
    let s = Setup::initialized();
    let other = Address::generate(&s.env);
    assert!(!s.client.is_token_allowed(&other));
    for allowed in [true, true, false, false, true] {
        s.client.set_token_allowed(&other, &allowed);
        assert_eq!(
            s.events(),
            [TokenAllowed {
                token: other.clone(),
                allowed,
            }
            .to_xdr(&s.env, &s.id)]
        );
        s.assert_only_auth(
            &s.governance,
            "set_token_allowed",
            (other.clone(), allowed).into_val(&s.env),
        );
        assert_eq!(s.client.is_token_allowed(&other), allowed);
    }
}

#[test]
fn set_token_allowed_fails_when_wrong_address_signs() {
    let s = Setup::initialized();
    let other = Address::generate(&s.env);
    let before = s.snapshot(&[&other]);
    for wrong in [&s.owner, &other, &Address::generate(&s.env)] {
        s.sign_as(
            wrong,
            "set_token_allowed",
            (other.clone(), true).into_val(&s.env),
        );
        assert_aborted(s.client.try_set_token_allowed(&other, &true));
        assert_eq!(s.snapshot(&[&other]), before);
    }
}

#[test]
fn delay_setters_accept_one_second_to_thirty_days_and_emit() {
    let s = Setup::initialized();
    for seconds in [1, PAYEE_DELAY, MAX_DELAY] {
        s.client.set_payee_delay(&seconds);
        assert_eq!(
            s.events(),
            [PayeeDelaySet { seconds }.to_xdr(&s.env, &s.id)]
        );
        s.assert_only_auth(
            &s.governance,
            "set_payee_delay",
            (seconds,).into_val(&s.env),
        );
        assert_eq!(s.client.get_config().payee_delay, seconds);

        s.client.set_ready_timeout(&seconds);
        assert_eq!(
            s.events(),
            [ReadyTimeoutSet { seconds }.to_xdr(&s.env, &s.id)]
        );
        s.assert_only_auth(
            &s.governance,
            "set_ready_timeout",
            (seconds,).into_val(&s.env),
        );
        assert_eq!(s.client.get_config().ready_timeout, seconds);
    }
}

#[test]
fn delay_setters_reject_zero_and_more_than_thirty_days() {
    let s = Setup::initialized();
    let before = s.snapshot(&[]);
    for seconds in [0, MAX_DELAY + 1, u64::MAX] {
        assert_eq!(
            flatten(s.client.try_set_payee_delay(&seconds)),
            Err(Error::InvalidConfig)
        );
        assert_eq!(s.events(), []);
        assert_eq!(
            flatten(s.client.try_set_ready_timeout(&seconds)),
            Err(Error::InvalidConfig)
        );
        assert_eq!(s.events(), []);
        assert_eq!(s.snapshot(&[]), before);
    }
}

#[test]
fn delay_setters_fail_when_wrong_address_signs() {
    let s = Setup::initialized();
    let before = s.snapshot(&[]);
    for wrong in [&s.owner, &Address::generate(&s.env)] {
        s.sign_as(wrong, "set_payee_delay", (10u64,).into_val(&s.env));
        assert_aborted(s.client.try_set_payee_delay(&10));
        s.sign_as(wrong, "set_ready_timeout", (10u64,).into_val(&s.env));
        assert_aborted(s.client.try_set_ready_timeout(&10));
        assert_eq!(s.snapshot(&[]), before);
    }
}

#[test]
fn new_delays_apply_to_new_projects_only() {
    let s = Setup::initialized();
    let first = s.create(&s.owner, 1);
    s.client.set_payee_delay(&60);
    s.client.set_ready_timeout(&120);
    let second = s.create(&s.owner, 2);

    let a = s.escrow(&first).get_config();
    assert_eq!(
        (a.payee_delay, a.ready_timeout),
        (PAYEE_DELAY, READY_TIMEOUT)
    );
    let b = s.escrow(&second).get_config();
    assert_eq!((b.payee_delay, b.ready_timeout), (60, 120));
}

#[test]
fn pause_and_unpause_set_the_flag_and_emit() {
    let s = Setup::initialized();
    for _ in 0..2 {
        s.client.pause();
        assert_eq!(
            s.events(),
            [PausedEvent {
                by: s.governance.clone()
            }
            .to_xdr(&s.env, &s.id)]
        );
        s.assert_only_auth(&s.governance, "pause", ().into_val(&s.env));
        assert!(s.client.is_paused());
        assert!(s.client.get_config().paused);
    }
    for _ in 0..2 {
        s.client.unpause();
        assert_eq!(
            s.events(),
            [Unpaused {
                by: s.governance.clone()
            }
            .to_xdr(&s.env, &s.id)]
        );
        s.assert_only_auth(&s.governance, "unpause", ().into_val(&s.env));
        assert!(!s.client.is_paused());
    }
}

#[test]
fn pause_and_unpause_fail_when_wrong_address_signs() {
    let s = Setup::initialized();
    let before = s.snapshot(&[]);
    for wrong in [&s.owner, &Address::generate(&s.env)] {
        s.sign_as(wrong, "pause", ().into_val(&s.env));
        assert_aborted(s.client.try_pause());
        assert_eq!(s.snapshot(&[]), before);
    }
    s.env.mock_all_auths();
    s.client.pause();
    let before = s.snapshot(&[]);
    s.sign_as(&s.owner, "unpause", ().into_val(&s.env));
    assert_aborted(s.client.try_unpause());
    assert_eq!(s.snapshot(&[]), before);
}

#[test]
fn the_global_pause_blocks_funding_in_existing_escrows() {
    let s = Setup::initialized();
    let escrow = s.create(&s.owner, 1);
    s.client.pause();
    assert_eq!(
        s.escrow(&escrow).try_fund(&vec![&s.env, 0u32]).err(),
        Some(Ok(EscrowError::Paused))
    );
    s.client.unpause();
    s.escrow(&escrow).fund(&vec![&s.env, 0u32]);
    assert_eq!(s.escrow(&escrow).get_milestone(&0).state, State::Funded);
}

// ---------------------------------------------------------------- create_project

#[test]
fn create_project_deploys_an_initialised_escrow_records_it_and_emits() {
    let s = Setup::initialized();
    let milestones = s.schedule(3);
    let expected = s.client.project_address(&s.owner, &s.salt(1));
    let escrow = s.client.create_project(
        &s.owner,
        &s.token.address,
        &s.site_id,
        &milestones,
        &s.salt(1),
    );
    assert_eq!(escrow, expected);
    assert_eq!(
        s.events(),
        [ProjectCreated {
            owner: s.owner.clone(),
            escrow: escrow.clone(),
            site_id: s.site_id.clone(),
            token: s.token.address.clone(),
        }
        .to_xdr(&s.env, &s.id)]
    );
    assert!(s.client.is_project(&escrow));

    let client = s.escrow(&escrow);
    assert_eq!(
        client.get_config(),
        Config {
            owner: s.owner.clone(),
            token: s.token.address.clone(),
            registry: s.registry.address.clone(),
            factory: s.id.clone(),
            governance: s.governance.clone(),
            site_id: s.site_id.clone(),
            payee_delay: PAYEE_DELAY,
            ready_timeout: READY_TIMEOUT,
            paused: false,
        }
    );
    for (i, input) in milestones.iter().enumerate() {
        let m = client.get_milestone(&(i as u32));
        assert_eq!(m.input, input);
        assert_eq!(m.state, State::Draft);
    }
    assert_eq!(client.version(), 1);
}

#[test]
fn create_project_is_authorised_by_the_owner_alone() {
    let s = Setup::initialized();
    let milestones = s.schedule(1);
    s.client.create_project(
        &s.owner,
        &s.token.address,
        &s.site_id,
        &milestones,
        &s.salt(1),
    );
    // The escrow's `init` is authorised by the Factory being its caller, so the owner's
    // signature covers only `create_project`.
    s.assert_only_auth(
        &s.owner,
        "create_project",
        (
            s.owner.clone(),
            s.token.address.clone(),
            s.site_id.clone(),
            milestones,
            s.salt(1),
        )
            .into_val(&s.env),
    );
}

#[test]
fn create_project_fails_when_wrong_address_signs() {
    let s = Setup::initialized();
    let milestones = s.schedule(1);
    let args: soroban_sdk::Vec<Val> = (
        s.owner.clone(),
        s.token.address.clone(),
        s.site_id.clone(),
        milestones.clone(),
        s.salt(1),
    )
        .into_val(&s.env);
    let address = s.client.project_address(&s.owner, &s.salt(1));
    let before = s.snapshot(&[&address]);
    for wrong in [&s.builder, &s.governance, &Address::generate(&s.env)] {
        s.sign_as(wrong, "create_project", args.clone());
        assert_aborted(s.client.try_create_project(
            &s.owner,
            &s.token.address,
            &s.site_id,
            &milestones,
            &s.salt(1),
        ));
        assert_eq!(s.snapshot(&[&address]), before);
    }
    s.sign_as(&s.owner, "create_project", args);
    s.client.create_project(
        &s.owner,
        &s.token.address,
        &s.site_id,
        &milestones,
        &s.salt(1),
    );
}

#[test]
fn the_site_owner_and_its_builders_can_create_projects_and_nobody_else() {
    let s = Setup::initialized();
    let by_owner = s.create(&s.owner, 1);
    assert_eq!(s.escrow(&by_owner).get_config().owner, s.owner);
    let by_builder = s.create(&s.builder, 1);
    assert_eq!(s.escrow(&by_builder).get_config().owner, s.builder);
    assert_ne!(by_owner, by_builder);

    let stranger = Address::generate(&s.env);
    assert_eq!(
        s.try_create_on(&stranger, &s.site_id),
        Err(Error::NotAuthorisedForSite)
    );
    // The owner of another approved site can't build on this one.
    let other_site = s.site(&stranger, Grade::Approved);
    assert!(s.try_create_on(&stranger, &other_site).is_ok());
    assert_eq!(
        s.try_create(&stranger, &s.token.address, &s.site_id, &s.schedule(1), 2),
        Err(Error::NotAuthorisedForSite)
    );

    // A removed builder can't create new projects; their existing escrow carries on.
    s.sites.remove_builder(&s.site_id, &s.builder);
    let before = s.snapshot(&[]);
    assert_eq!(
        s.try_create(&s.builder, &s.token.address, &s.site_id, &s.schedule(1), 2),
        Err(Error::NotAuthorisedForSite)
    );
    assert_eq!(s.events(), []);
    assert_eq!(s.snapshot(&[]), before);
    StellarAssetClient::new(&s.env, &s.token.address).mint(&s.builder, &UNIT);
    s.escrow(&by_builder).fund(&vec![&s.env, 0u32]);
    assert_eq!(s.token.balance(&by_builder), UNIT);
}

#[test]
fn create_project_accepts_only_approved_sites() {
    let s = Setup::initialized();
    let pending = s.site(&s.owner, Grade::Pending);
    let rejected = s.site(&s.owner, Grade::Rejected);
    let with_risk = s.site(&s.owner, Grade::ApprovedWithRisk);
    let unknown = BytesN::from_array(&s.env, &[99; 32]);
    let before = s.snapshot(&[]);

    assert_eq!(
        s.try_create_on(&s.owner, &pending),
        Err(Error::SiteNotApproved)
    );
    assert_eq!(
        s.try_create_on(&s.owner, &rejected),
        Err(Error::SiteRejected)
    );
    assert_eq!(
        s.try_create_on(&s.owner, &unknown),
        Err(Error::SiteNotFound)
    );
    assert_eq!(s.events(), []);
    assert_eq!(s.snapshot(&[]), before);
    assert!(s.try_create_on(&s.owner, &with_risk).is_ok());

    // New documents reopen an approved site as Pending, which blocks new projects.
    s.sites
        .update_documents(&s.site_id, &BytesN::from_array(&s.env, &[5; 32]));
    assert_eq!(
        s.try_create(&s.owner, &s.token.address, &s.site_id, &s.schedule(1), 9),
        Err(Error::SiteNotApproved)
    );
}

#[test]
fn create_project_while_paused_fails_with_paused() {
    let s = Setup::initialized();
    s.client.pause();
    let before = s.snapshot(&[]);
    assert_eq!(s.try_create_on(&s.owner, &s.site_id), Err(Error::Paused));
    assert_eq!(s.events(), []);
    assert_eq!(s.snapshot(&[]), before);
    s.client.unpause();
    assert!(s.try_create_on(&s.owner, &s.site_id).is_ok());
}

#[test]
fn create_project_with_a_token_not_on_the_allowlist_fails_with_token_not_allowed() {
    let s = Setup::initialized();
    let other = Address::generate(&s.env);
    assert_eq!(
        s.try_create(&s.owner, &other, &s.site_id, &s.schedule(1), 1),
        Err(Error::TokenNotAllowed)
    );
    s.client.set_token_allowed(&s.token.address, &false);
    assert_eq!(
        s.try_create_on(&s.owner, &s.site_id),
        Err(Error::TokenNotAllowed)
    );
    s.client.set_token_allowed(&s.token.address, &true);
    assert!(s.try_create_on(&s.owner, &s.site_id).is_ok());
}

#[test]
fn create_project_schedule_size_boundaries() {
    let s = Setup::initialized();
    let token = s.token.address.clone();
    assert_eq!(
        s.try_create(&s.owner, &token, &s.site_id, &Vec::new(&s.env), 1),
        Err(Error::EmptyMilestones)
    );
    assert_eq!(
        s.try_create(
            &s.owner,
            &token,
            &s.site_id,
            &s.schedule(MAX_MILESTONES + 1),
            1
        ),
        Err(Error::TooManyMilestones)
    );
    assert_eq!(s.events(), []);
    let escrow = s
        .try_create(&s.owner, &token, &s.site_id, &s.schedule(MAX_MILESTONES), 1)
        .unwrap();
    assert!(s
        .escrow(&escrow)
        .try_get_milestone(&(MAX_MILESTONES - 1))
        .is_ok());
}

#[test]
fn a_milestone_the_escrow_rejects_fails_with_invalid_milestones_and_deploys_nothing() {
    let s = Setup::initialized();
    let address = s.client.project_address(&s.owner, &s.salt(1));
    let mut paying_itself = s.milestone(UNIT);
    paying_itself.payee = address.clone();
    let mut no_passes = s.milestone(UNIT);
    no_passes.required_passes = 0;
    let before = s.snapshot(&[&address]);

    for bad in [s.milestone(0), s.milestone(-1), paying_itself, no_passes] {
        let schedule = vec![&s.env, s.milestone(UNIT), bad];
        assert_eq!(
            s.try_create(&s.owner, &s.token.address, &s.site_id, &schedule, 1),
            Err(Error::InvalidMilestones)
        );
        assert_eq!(s.events(), []);
        assert_eq!(s.snapshot(&[&address]), before);
        assert!(
            s.escrow(&address).try_version().is_err(),
            "nothing deployed"
        );
    }
    // The same salt works once the schedule is valid: the failed attempts left nothing.
    assert_eq!(s.create(&s.owner, 1), address);
}

#[test]
fn the_same_owner_and_salt_twice_fails_with_project_exists() {
    let s = Setup::initialized();
    let first = s.create(&s.owner, 1);
    let before = s.snapshot(&[&first]);
    assert_eq!(
        s.try_create_on(&s.owner, &s.site_id),
        Err(Error::ProjectExists)
    );
    assert_eq!(s.events(), []);
    assert_eq!(s.snapshot(&[&first]), before);
    // Another salt, or the same salt from another owner, gives another address.
    assert_ne!(s.create(&s.owner, 2), first);
    assert_ne!(s.create(&s.builder, 1), first);
}

#[test]
fn project_address_mixes_the_owner_into_the_salt() {
    let s = Setup::initialized();
    let mut preimage = s.owner.clone().to_xdr(&s.env);
    preimage.append(&Bytes::from_array(&s.env, &[1; 32]));
    let salt: BytesN<32> = s.env.crypto().sha256(&preimage).into();
    let expected = s
        .env
        .deployer()
        .with_address(s.id.clone(), salt)
        .deployed_address();
    assert_eq!(s.client.project_address(&s.owner, &s.salt(1)), expected);
    assert_ne!(s.client.project_address(&s.builder, &s.salt(1)), expected);
    assert_eq!(s.create(&s.owner, 1), expected);
}

#[test]
fn create_project_checks_in_order() {
    let s = Setup::initialized();
    let other_token = Address::generate(&s.env);
    let pending = s.site(&s.owner, Grade::Pending);
    let stranger = Address::generate(&s.env);
    let empty = Vec::new(&s.env);
    s.create(&s.owner, 1);

    // Paused before the token, the token before the schedule, the schedule before the
    // site, the grade before the builder check, the builder check before the salt.
    s.client.pause();
    assert_eq!(
        s.try_create(&stranger, &other_token, &pending, &empty, 1),
        Err(Error::Paused)
    );
    s.client.unpause();
    assert_eq!(
        s.try_create(&stranger, &other_token, &pending, &empty, 1),
        Err(Error::TokenNotAllowed)
    );
    let token = s.token.address.clone();
    assert_eq!(
        s.try_create(&stranger, &token, &pending, &empty, 1),
        Err(Error::EmptyMilestones)
    );
    let one = s.schedule(1);
    assert_eq!(
        s.try_create(&stranger, &token, &pending, &one, 1),
        Err(Error::SiteNotApproved)
    );
    assert_eq!(
        s.try_create(&stranger, &token, &s.site_id, &one, 1),
        Err(Error::NotAuthorisedForSite)
    );
    let mut bad = one.clone();
    bad.set(0, s.milestone(0));
    assert_eq!(
        s.try_create(&s.owner, &token, &s.site_id, &bad, 1),
        Err(Error::ProjectExists)
    );
}

#[test]
fn is_project_is_false_for_anything_the_factory_did_not_deploy() {
    let s = Setup::initialized();
    let escrow = s.create(&s.owner, 1);
    assert!(s.client.is_project(&escrow));
    let outside = s.env.register(escrow_wasm().as_slice(), ());
    assert!(!s.client.is_project(&outside));
    assert!(!s.client.is_project(&s.owner));
    assert!(!s.client.is_project(&s.id));
    assert!(!s
        .client
        .is_project(&s.client.project_address(&s.owner, &s.salt(2))));
}

// ---------------------------------------------------------------- TTL

/// A named call and the persistent flags it must extend.
type Call<'a> = (&'a str, &'a dyn Fn(), &'a [&'a DataKey]);

#[test]
fn calls_extend_the_instance_and_the_flags_they_touch() {
    let s = Setup::initialized();
    let escrow = s.create(&s.owner, 1);
    let project = DataKey::IsProject(escrow.clone());
    let token = DataKey::AllowedToken(s.token.address.clone());
    assert_eq!(s.flag_ttl(&project), BUMP_AMOUNT);
    assert_eq!(s.flag_ttl(&token), BUMP_AMOUNT);

    let calls: [Call; 9] = [
        (
            "is_project",
            &|| {
                s.client.is_project(&escrow);
            },
            &[&project],
        ),
        (
            "is_token_allowed",
            &|| {
                s.client.is_token_allowed(&s.token.address);
            },
            &[&token],
        ),
        (
            "create_project",
            &|| {
                s.create(&s.owner, 7);
            },
            &[&token],
        ),
        (
            "is_paused",
            &|| {
                s.client.is_paused();
            },
            &[],
        ),
        (
            "get_config",
            &|| {
                s.client.get_config();
            },
            &[],
        ),
        (
            "project_address",
            &|| {
                s.client.project_address(&s.owner, &s.salt(3));
            },
            &[],
        ),
        (
            "set_payee_delay",
            &|| s.client.set_payee_delay(&PAYEE_DELAY),
            &[],
        ),
        ("pause", &|| s.client.pause(), &[]),
        (
            "set_token_allowed",
            &|| s.client.set_token_allowed(&s.token.address, &true),
            &[&token],
        ),
    ];
    for (name, call, flags) in calls {
        s.age();
        assert!(s.instance_ttl() < BUMP_THRESHOLD, "{name}");
        // Keep the other contracts' entries and the escrow code alive; their own calls
        // and the keeper do this in practice.
        s.sites.get_site(&s.site_id);
        s.sites.get_parties(&0);
        s.env
            .deployer()
            .extend_ttl_for_code(escrow.clone(), BUMP_THRESHOLD, BUMP_AMOUNT);
        call();
        assert_eq!(s.instance_ttl(), BUMP_AMOUNT, "{name}");
        for flag in flags {
            assert_eq!(s.flag_ttl(flag), BUMP_AMOUNT, "{name}");
        }
        // Keep every flag alive for the next round.
        s.client.is_project(&escrow);
        s.client.is_token_allowed(&s.token.address);
    }
}
