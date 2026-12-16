extern crate std;

use attestation_registry::{AttestationRegistry, AttestationRegistryClient, Tier};
use soroban_sdk::{
    testutils::{
        storage::{Instance as _, Persistent as _},
        Address as _, AuthorizedFunction, AuthorizedInvocation, Events as _, Ledger as _, MockAuth,
        MockAuthInvoke,
    },
    vec, Event as _, IntoVal, Symbol, Val,
};
use vikaproof_shared::limits::{MAX_BUILDERS, MAX_SITE_ATTESTATIONS};
use vikaproof_shared::ttl::{BUMP_AMOUNT, BUMP_THRESHOLD, DAY_IN_LEDGERS};

use super::*;
use crate::events::{
    BuilderAdded, BuilderRemoved, DocumentsUpdated, Initialized, OperatorSet, SiteAttested,
    SiteGraded, SiteRegistered,
};
use crate::mocks::{MockCaller, MockCallerClient};
use crate::storage::DataKey;

/// Ledger timestamp at the start of every test.
const START: u64 = 1_750_000_000;
/// How long a registry assignment stays valid.
const ASSIGNMENT_TTL: u64 = 604_800;

struct Setup<'a> {
    env: Env,
    id: Address,
    client: SiteRegistryClient<'a>,
    governance: Address,
    operator: Address,
    /// The real Attestation Registry, initialised with this Site Registry as a target.
    registry: AttestationRegistryClient<'a>,
    owner: Address,
}

impl Setup<'_> {
    /// Both contracts registered; the Attestation Registry initialised, the Site Registry
    /// not. No auths mocked.
    fn new() -> Self {
        let env = Env::default();
        env.ledger().set_timestamp(START);
        let id = env.register(SiteRegistry, ());
        let registry = AttestationRegistryClient::new(&env, &env.register(AttestationRegistry, ()));
        let governance = Address::generate(&env);
        let operator = Address::generate(&env);

        env.mock_all_auths();
        // The registry never calls the Factory for a Site Registry target.
        registry.init(
            &governance,
            &operator,
            &Address::generate(&env),
            &id,
            &ASSIGNMENT_TTL,
        );
        env.set_auths(&[]);

        Setup {
            client: SiteRegistryClient::new(&env, &id),
            owner: Address::generate(&env),
            env,
            id,
            governance,
            operator,
            registry,
        }
    }

    /// Initialised, with all auths mocked.
    fn initialized() -> Self {
        let s = Self::new();
        s.env.mock_all_auths();
        s.client
            .init(&s.governance, &s.operator, &s.registry.address);
        s
    }

    /// Initialised, with one site registered by `owner` at index 0. All auths mocked.
    fn with_site() -> (Self, BytesN<32>) {
        let s = Self::initialized();
        let site_id = s.register(&s.owner, 1);
        (s, site_id)
    }

    /// Initialised with a `MockCaller` as the stored registry, so tests can deliver any
    /// attestation ID straight to `on_attestation`; one site registered at index 0.
    fn with_mock_registry() -> (Self, BytesN<32>, MockCallerClient<'static>) {
        let s = Self::new();
        let mock = MockCallerClient::new(&s.env, &s.env.register(MockCaller, ()));
        s.env.mock_all_auths();
        s.client.init(&s.governance, &s.operator, &mock.address);
        let site_id = s.register(&s.owner, 1);
        (s, site_id, mock)
    }

    fn register(&self, owner: &Address, boundary: u8) -> BytesN<32> {
        self.client
            .register_site(owner, &self.hash(boundary), &self.hash(100))
    }

    fn hash(&self, byte: u8) -> BytesN<32> {
        BytesN::from_array(&self.env, &[byte; 32])
    }

    fn zero(&self) -> BytesN<32> {
        BytesN::from_array(&self.env, &[0u8; 32])
    }

    fn site(&self, site_id: &BytesN<32>) -> Site {
        self.client.get_site(site_id)
    }

    fn ids(&self, ids: &[u64]) -> soroban_sdk::Vec<u64> {
        let mut v = soroban_sdk::Vec::new(&self.env);
        for id in ids {
            v.push_back(*id);
        }
        v
    }

    fn try_grade(&self, site_id: &BytesN<32>, grade: Grade, ids: &[u64]) -> Result<(), Error> {
        flatten(
            self.client
                .try_record_grade(site_id, &grade, &self.ids(ids)),
        )
    }

    /// A new inspector, registered and assigned to site `index` through the real
    /// registry, submits `verdict`. Returns the attestation ID. Mocks all auths.
    fn attest(&self, index: u32, verdict: Verdict) -> u64 {
        let inspector = Address::generate(&self.env);
        self.env.mock_all_auths();
        self.registry
            .register_inspector(&inspector, &Tier::FieldAgent, &self.hash(50));
        self.registry.assign(&self.id, &index, &inspector, &false);
        self.submit(&inspector, index, verdict)
    }

    fn submit(&self, inspector: &Address, index: u32, verdict: Verdict) -> u64 {
        self.registry.submit_attestation(
            inspector,
            &self.id,
            &index,
            &verdict,
            &self.hash(51),
            &self.hash(52),
            &self.hash(53),
        )
    }

    /// Sends `on_attestation` to the Site Registry from `caller`, through
    /// `AttestationTargetClient`.
    fn try_attest_from(
        &self,
        caller: &MockCallerClient,
        index: u32,
        attestation_id: u64,
        verdict: Verdict,
    ) -> Result<(), Error> {
        flatten(caller.try_attest(
            &self.id,
            &index,
            &attestation_id,
            &Address::generate(&self.env),
            &verdict,
            &false,
        ))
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

    /// Asserts the last invocation was authorised by `signer` alone, for `fn_name(args)`.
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

    /// Everything the contract stores, read directly so it doesn't replace the last
    /// invocation: config, the next index, and every site with its index entry.
    fn snapshot(&self) -> std::vec::Vec<std::string::String> {
        self.env.as_contract(&self.id, || {
            let instance = self.env.storage().instance();
            let persistent = self.env.storage().persistent();
            let next: Option<u32> = instance.get(&DataKey::NextSiteIndex);
            let mut out = std::vec![std::format!(
                "{:?} {:?} {:?} {:?}",
                instance.get::<_, Address>(&DataKey::Governance),
                instance.get::<_, Address>(&DataKey::Operator),
                instance.get::<_, Address>(&DataKey::Registry),
                next,
            )];
            for index in 0..next.unwrap_or(0).min(64) {
                let site_id: Option<BytesN<32>> = persistent.get(&DataKey::SiteByIndex(index));
                let site: Option<Site> = site_id
                    .clone()
                    .and_then(|site_id| persistent.get(&DataKey::Site(site_id)));
                out.push(std::format!("{index} {site_id:?} {site:?}"));
            }
            out
        })
    }

    /// Asserts a failed call changed nothing and emitted nothing.
    fn assert_unchanged(&self, before: &[std::string::String]) {
        assert_eq!(self.env.events().all().filter_by_contract(&self.id), []);
        assert_eq!(self.snapshot(), before);
    }

    fn events(&self) -> soroban_sdk::testutils::ContractEvents {
        self.env.events().all().filter_by_contract(&self.id)
    }

    fn instance_ttl(&self) -> u32 {
        self.env
            .as_contract(&self.id, || self.env.storage().instance().get_ttl())
    }

    fn persistent_ttl(&self, key: &DataKey) -> u32 {
        self.env
            .as_contract(&self.id, || self.env.storage().persistent().get_ttl(key))
    }

    fn set_index(&self, next: u32) {
        self.env.as_contract(&self.id, || {
            self.env
                .storage()
                .instance()
                .set(&DataKey::NextSiteIndex, &next)
        });
    }
}

/// Collapses a `try_*` result into the contract's own `Result`. Panics on host errors
/// (such as failed auth), which tests assert separately with `assert_aborted`.
fn flatten<T, C: core::fmt::Debug, I: core::fmt::Debug>(
    r: Result<Result<T, C>, Result<Error, I>>,
) -> Result<T, Error> {
    match r {
        Ok(v) => Ok(v.expect("conversion")),
        Err(e) => Err(e.expect("expected a contract error, got a host error")),
    }
}

/// Asserts a `try_*` call aborted with a host error (failed auth), not a contract error.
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
    s.client
        .init(&s.governance, &s.operator, &s.registry.address);
    assert_eq!(
        s.events(),
        [Initialized {
            governance: s.governance.clone(),
            operator: s.operator.clone(),
            registry: s.registry.address.clone(),
        }
        .to_xdr(&s.env, &s.id)]
    );
    s.env.as_contract(&s.id, || {
        let store = s.env.storage().instance();
        assert_eq!(store.get(&DataKey::Governance), Some(s.governance.clone()));
        assert_eq!(store.get(&DataKey::Operator), Some(s.operator.clone()));
        assert_eq!(
            store.get(&DataKey::Registry),
            Some(s.registry.address.clone())
        );
        assert_eq!(store.get(&DataKey::NextSiteIndex), Some(0u32));
    });
    assert_eq!(s.instance_ttl(), BUMP_AMOUNT);
}

#[test]
fn init_is_authorised_by_governance_only() {
    let s = Setup::new();
    s.env.mock_all_auths();
    s.client
        .init(&s.governance, &s.operator, &s.registry.address);
    s.assert_only_auth(
        &s.governance,
        "init",
        (
            s.governance.clone(),
            s.operator.clone(),
            s.registry.address.clone(),
        )
            .into_val(&s.env),
    );
}

#[test]
fn init_fails_when_wrong_address_signs() {
    let s = Setup::new();
    let args: soroban_sdk::Vec<Val> = (
        s.governance.clone(),
        s.operator.clone(),
        s.registry.address.clone(),
    )
        .into_val(&s.env);
    for wrong in [&s.operator, &s.registry.address, &Address::generate(&s.env)] {
        s.sign_as(wrong, "init", args.clone());
        assert_aborted(
            s.client
                .try_init(&s.governance, &s.operator, &s.registry.address),
        );
    }
    s.sign_as(&s.governance, "init", args);
    s.client
        .init(&s.governance, &s.operator, &s.registry.address);
}

#[test]
fn init_twice_fails_with_already_initialized_before_auth() {
    let s = Setup::initialized();
    let before = s.snapshot();
    s.env.set_auths(&[]);
    assert_eq!(
        flatten(
            s.client
                .try_init(&Address::generate(&s.env), &s.operator, &s.registry.address)
        ),
        Err(Error::AlreadyInitialized)
    );
    s.assert_unchanged(&before);
}

#[test]
fn calls_before_init_fail_with_not_initialized() {
    let s = Setup::new();
    s.env.mock_all_auths();
    assert_eq!(
        flatten(s.client.try_register_site(&s.owner, &s.hash(1), &s.hash(2))),
        Err(Error::NotInitialized)
    );
    assert_eq!(
        s.try_grade(&s.hash(1), Grade::Rejected, &[]),
        Err(Error::NotInitialized)
    );
    assert_eq!(
        flatten(
            s.client
                .try_on_attestation(&0, &1, &s.owner, &Verdict::Pass, &false)
        ),
        Err(Error::NotInitialized)
    );
    assert_eq!(
        flatten(s.client.try_set_operator(&s.operator)),
        Err(Error::NotInitialized)
    );
    assert_eq!(
        flatten(s.client.try_get_parties(&0)),
        Err(Error::SiteNotFound)
    );
    assert_eq!(s.client.get_grade(&s.hash(1)), None);
    assert!(!s.client.can_build(&s.hash(1), &s.owner));
}

// ---------------------------------------------------------------- register_site

#[test]
fn register_site_creates_a_pending_site_at_index_0_and_emits_site_registered() {
    let s = Setup::initialized();
    let site_id = s.client.register_site(&s.owner, &s.hash(1), &s.hash(2));
    assert_eq!(
        s.events(),
        [SiteRegistered {
            site_id: site_id.clone(),
            owner: s.owner.clone(),
            index: 0,
        }
        .to_xdr(&s.env, &s.id)]
    );
    assert_eq!(
        s.site(&site_id),
        Site {
            owner: s.owner.clone(),
            index: 0,
            boundary_hash: s.hash(1),
            title_docs_hash: s.hash(2),
            grade: Grade::Pending,
            attestations: soroban_sdk::Vec::new(&s.env),
            builders: soroban_sdk::Vec::new(&s.env),
            updated_at: START,
        }
    );
    assert_eq!(s.client.get_grade(&site_id), Some(Grade::Pending));
    assert_eq!(s.client.get_parties(&0), vec![&s.env, s.owner.clone()]);
}

#[test]
fn site_id_is_sha256_of_owner_xdr_then_boundary_hash() {
    let s = Setup::initialized();
    let site_id = s.register(&s.owner, 1);
    let mut preimage = s.owner.clone().to_xdr(&s.env);
    preimage.append(&Bytes::from_array(&s.env, &[1u8; 32]));
    let expected: BytesN<32> = s.env.crypto().sha256(&preimage).into();
    assert_eq!(site_id, expected);
}

#[test]
fn sites_get_indexes_in_registration_order() {
    let s = Setup::initialized();
    let other = Address::generate(&s.env);
    let ids = [
        s.register(&s.owner, 1),
        s.register(&other, 1),
        s.register(&s.owner, 2),
    ];
    for (index, site_id) in ids.iter().enumerate() {
        assert_eq!(s.site(site_id).index, index as u32);
        s.env.as_contract(&s.id, || {
            assert_eq!(
                s.env
                    .storage()
                    .persistent()
                    .get::<_, BytesN<32>>(&DataKey::SiteByIndex(index as u32)),
                Some(site_id.clone())
            );
        });
    }
    assert_eq!(s.client.get_parties(&1), vec![&s.env, other]);
}

#[test]
fn register_site_is_authorised_by_the_owner_only() {
    let s = Setup::initialized();
    s.client.register_site(&s.owner, &s.hash(1), &s.hash(2));
    s.assert_only_auth(
        &s.owner,
        "register_site",
        (s.owner.clone(), s.hash(1), s.hash(2)).into_val(&s.env),
    );
}

#[test]
fn register_site_fails_when_wrong_address_signs() {
    let s = Setup::initialized();
    let before = s.snapshot();
    let args: soroban_sdk::Vec<Val> = (s.owner.clone(), s.hash(1), s.hash(2)).into_val(&s.env);
    // The operator can't register a site on an owner's behalf.
    for wrong in [&s.operator, &s.governance, &Address::generate(&s.env)] {
        s.sign_as(wrong, "register_site", args.clone());
        assert_aborted(s.client.try_register_site(&s.owner, &s.hash(1), &s.hash(2)));
        assert_eq!(s.snapshot(), before);
    }
    s.sign_as(&s.owner, "register_site", args);
    s.client.register_site(&s.owner, &s.hash(1), &s.hash(2));
}

#[test]
fn register_site_with_a_zero_hash_fails_with_invalid_hash() {
    let s = Setup::initialized();
    let before = s.snapshot();
    for (boundary, docs) in [
        (s.zero(), s.hash(2)),
        (s.hash(1), s.zero()),
        (s.zero(), s.zero()),
    ] {
        assert_eq!(
            flatten(s.client.try_register_site(&s.owner, &boundary, &docs)),
            Err(Error::InvalidHash)
        );
        s.assert_unchanged(&before);
    }
}

#[test]
fn register_same_owner_and_boundary_fails_with_site_exists_and_uses_no_index() {
    let (s, _) = Setup::with_site();
    let before = s.snapshot();
    // Different documents don't make it a different site.
    assert_eq!(
        flatten(s.client.try_register_site(&s.owner, &s.hash(1), &s.hash(3))),
        Err(Error::SiteExists)
    );
    s.assert_unchanged(&before);
    let next = s.register(&s.owner, 2);
    assert_eq!(s.site(&next).index, 1);
}

#[test]
fn the_same_boundary_under_another_owner_is_a_separate_site() {
    let (s, first) = Setup::with_site();
    let buyer = Address::generate(&s.env);
    let second = s.register(&buyer, 1);
    assert_ne!(first, second);
    assert_eq!(s.site(&second).owner, buyer);
    assert_eq!(s.site(&second).index, 1);
}

#[test]
fn register_site_at_the_last_index_works_and_after_it_fails_with_overflow() {
    let s = Setup::initialized();
    s.set_index(u32::MAX - 1);
    let site_id = s.register(&s.owner, 1);
    assert_eq!(s.site(&site_id).index, u32::MAX - 1);
    assert_eq!(
        s.client.get_parties(&(u32::MAX - 1)),
        vec![&s.env, s.owner.clone()]
    );

    s.set_index(u32::MAX);
    let before = s.env.as_contract(&s.id, || {
        s.env
            .storage()
            .instance()
            .get::<_, u32>(&DataKey::NextSiteIndex)
    });
    assert_eq!(
        flatten(s.client.try_register_site(&s.owner, &s.hash(2), &s.hash(2))),
        Err(Error::Overflow)
    );
    assert_eq!(s.events(), []);
    s.env.as_contract(&s.id, || {
        let store = s.env.storage().instance();
        assert_eq!(store.get::<_, u32>(&DataKey::NextSiteIndex), before);
        assert!(!s
            .env
            .storage()
            .persistent()
            .has(&DataKey::SiteByIndex(u32::MAX)));
    });
    assert_eq!(
        flatten(s.client.try_get_parties(&u32::MAX)),
        Err(Error::SiteNotFound)
    );
}

// ---------------------------------------------------------------- on_attestation: auth

#[test]
fn on_attestation_from_the_registry_contract_succeeds_without_mocked_auths() {
    let (s, site_id) = Setup::with_site();
    let inspector = Address::generate(&s.env);
    s.registry
        .register_inspector(&inspector, &Tier::Professional, &s.hash(50));
    s.registry.assign(&s.id, &0, &inspector, &false);

    // Only the inspector signs; the Site Registry's `registry.require_auth()` is met
    // because the registry contract is the caller.
    let args: soroban_sdk::Vec<Val> = (
        inspector.clone(),
        s.id.clone(),
        0u32,
        Verdict::Pass,
        s.hash(51),
        s.hash(52),
        s.hash(53),
    )
        .into_val(&s.env);
    s.env.mock_auths(&[MockAuth {
        address: &inspector,
        invoke: &MockAuthInvoke {
            contract: &s.registry.address,
            fn_name: "submit_attestation",
            args,
            sub_invokes: &[],
        },
    }]);
    let attestation_id = s.submit(&inspector, 0, Verdict::Pass);
    assert_eq!(
        s.site(&site_id).attestations,
        vec![
            &s.env,
            SiteAttestation {
                id: attestation_id,
                verdict: Verdict::Pass
            }
        ]
    );
}

#[test]
fn on_attestation_from_another_contract_fails() {
    let (s, _) = Setup::with_site();
    let before = s.snapshot();
    s.env.set_auths(&[]);
    let impostor = MockCallerClient::new(&s.env, &s.env.register(MockCaller, ()));
    // Calls through `AttestationTargetClient` like the registry, from another address:
    // `registry.require_auth()` fails and the call aborts.
    assert_aborted(impostor.try_attest(
        &s.id,
        &0,
        &1,
        &Address::generate(&s.env),
        &Verdict::Pass,
        &false,
    ));
    assert_eq!(s.snapshot(), before);
}

#[test]
fn on_attestation_fails_when_anyone_but_the_registry_signs() {
    let (s, site_id) = Setup::with_site();
    let before = s.snapshot();
    // (Mocking a contract address's auth replaces that contract's code in the test
    // environment, so other contracts aren't used as wrong signers here.)
    for wrong in [
        &s.owner,
        &s.operator,
        &s.governance,
        &Address::generate(&s.env),
    ] {
        let inspector = Address::generate(&s.env);
        s.sign_as(
            wrong,
            "on_attestation",
            (0u32, 1u64, inspector.clone(), Verdict::Pass, false).into_val(&s.env),
        );
        assert_aborted(
            s.client
                .try_on_attestation(&0, &1, &inspector, &Verdict::Pass, &false),
        );
        assert_eq!(s.snapshot(), before);
    }
    s.attest(0, Verdict::Pass);
    assert_eq!(s.site(&site_id).attestations.len(), 1);
}

#[test]
fn on_attestation_is_authorised_by_the_registry_only() {
    let (s, _) = Setup::with_site();
    let inspector = Address::generate(&s.env);
    s.client
        .on_attestation(&0, &7, &inspector, &Verdict::Fail, &true);
    s.assert_only_auth(
        &s.registry.address,
        "on_attestation",
        (0u32, 7u64, inspector, Verdict::Fail, true).into_val(&s.env),
    );
}

// ---------------------------------------------------------------- on_attestation: effects

#[test]
fn on_attestation_records_every_verdict_while_pending_and_emits_recorded_true() {
    let (s, site_id) = Setup::with_site();
    let mut expected = soroban_sdk::Vec::new(&s.env);
    for verdict in [Verdict::Pass, Verdict::Partial, Verdict::Fail] {
        s.env.ledger().with_mut(|l| l.timestamp += 10);
        let attestation_id = s.attest(0, verdict);
        assert_eq!(
            s.events(),
            [SiteAttested {
                site_id: site_id.clone(),
                attestation_id,
                verdict,
                recorded: true,
            }
            .to_xdr(&s.env, &s.id)]
        );
        expected.push_back(SiteAttestation {
            id: attestation_id,
            verdict,
        });
        let site = s.site(&site_id);
        assert_eq!(site.attestations, expected);
        assert_eq!(site.updated_at, s.env.ledger().timestamp());
        assert_eq!(site.grade, Grade::Pending);
    }
}

#[test]
fn on_attestation_after_grading_is_not_recorded_and_emits_recorded_false() {
    for grade in [Grade::Approved, Grade::ApprovedWithRisk, Grade::Rejected] {
        let (s, site_id) = Setup::with_site();
        let pass = s.attest(0, Verdict::Pass);
        s.client.record_grade(&site_id, &grade, &s.ids(&[pass]));
        let before = s.snapshot();

        let late = s.attest(0, Verdict::Fail);
        assert_eq!(
            s.events(),
            [SiteAttested {
                site_id: site_id.clone(),
                attestation_id: late,
                verdict: Verdict::Fail,
                recorded: false,
            }
            .to_xdr(&s.env, &s.id)]
        );
        assert_eq!(s.snapshot(), before, "{grade:?}");
        // The late attestation is still public in the registry, under this site's index.
        assert_eq!(
            s.registry.get_milestone_attestations(&s.id, &0),
            s.ids(&[pass, late])
        );
    }
}

#[test]
fn on_attestation_for_an_unknown_index_fails_with_site_not_found() {
    let (s, _, mock) = Setup::with_mock_registry();
    let before = s.snapshot();
    assert_eq!(
        s.try_attest_from(&mock, 1, 1, Verdict::Pass),
        Err(Error::SiteNotFound)
    );
    s.assert_unchanged(&before);
}

#[test]
fn attestations_are_credited_to_the_site_at_their_index() {
    // Regression test for v0.1, which sent every site attestation with milestone_id 0.
    let s = Setup::initialized();
    let first = s.register(&s.owner, 1);
    let second = s.register(&Address::generate(&s.env), 2);
    let on_second = s.attest(1, Verdict::Fail);
    let on_first = s.attest(0, Verdict::Pass);
    assert_eq!(
        s.site(&first).attestations,
        vec![
            &s.env,
            SiteAttestation {
                id: on_first,
                verdict: Verdict::Pass
            }
        ]
    );
    assert_eq!(
        s.site(&second).attestations,
        vec![
            &s.env,
            SiteAttestation {
                id: on_second,
                verdict: Verdict::Fail
            }
        ]
    );
}

#[test]
fn on_attestation_records_up_to_the_limit_then_fails_with_too_many_attestations() {
    let (s, site_id, mock) = Setup::with_mock_registry();
    for n in 1..MAX_SITE_ATTESTATIONS {
        assert_eq!(
            s.try_attest_from(&mock, 0, n as u64, Verdict::Partial),
            Ok(())
        );
    }
    assert_eq!(
        s.site(&site_id).attestations.len(),
        MAX_SITE_ATTESTATIONS - 1
    );
    // The 32nd is recorded.
    let last = MAX_SITE_ATTESTATIONS as u64;
    assert_eq!(s.try_attest_from(&mock, 0, last, Verdict::Pass), Ok(()));
    assert_eq!(s.site(&site_id).attestations.len(), MAX_SITE_ATTESTATIONS);
    assert_eq!(
        s.site(&site_id).attestations.last(),
        Some(SiteAttestation {
            id: last,
            verdict: Verdict::Pass
        })
    );

    // The 33rd fails and changes nothing.
    let before = s.snapshot();
    assert_eq!(
        s.try_attest_from(&mock, 0, 99, Verdict::Pass),
        Err(Error::TooManyAttestations)
    );
    s.assert_unchanged(&before);

    // Once graded, a full site still accepts attestations without recording them.
    s.client
        .record_grade(&site_id, &Grade::Approved, &s.ids(&[last]));
    assert_eq!(s.try_attest_from(&mock, 0, 100, Verdict::Fail), Ok(()));
    assert_eq!(s.site(&site_id).attestations.len(), MAX_SITE_ATTESTATIONS);
}

#[test]
fn a_submission_to_a_full_site_reverts_in_the_registry() {
    let (s, site_id) = Setup::with_site();
    for _ in 0..MAX_SITE_ATTESTATIONS {
        s.attest(0, Verdict::Partial);
    }
    assert_eq!(s.site(&site_id).attestations.len(), MAX_SITE_ATTESTATIONS);

    let inspector = Address::generate(&s.env);
    s.registry
        .register_inspector(&inspector, &Tier::FieldAgent, &s.hash(50));
    s.registry.assign(&s.id, &0, &inspector, &false);
    let before = s.snapshot();
    let recorded_before = s.registry.get_milestone_attestations(&s.id, &0);
    assert!(s
        .registry
        .try_submit_attestation(
            &inspector,
            &s.id,
            &0,
            &Verdict::Pass,
            &s.hash(51),
            &s.hash(52),
            &s.hash(53),
        )
        .is_err());
    assert_eq!(s.snapshot(), before);
    assert_eq!(
        s.registry.get_milestone_attestations(&s.id, &0),
        recorded_before
    );
    assert!(
        !s.registry
            .get_assignment(&s.id, &0, &inspector)
            .unwrap()
            .used
    );
}

// ---------------------------------------------------------------- record_grade

#[test]
fn record_grade_approved_with_a_pass_sets_the_grade_and_emits_site_graded() {
    for grade in [Grade::Approved, Grade::ApprovedWithRisk] {
        let (s, site_id) = Setup::with_site();
        let fail = s.attest(0, Verdict::Fail);
        let pass = s.attest(0, Verdict::Pass);
        s.env.ledger().with_mut(|l| l.timestamp += 60);

        s.client
            .record_grade(&site_id, &grade, &s.ids(&[fail, pass]));
        assert_eq!(
            s.events(),
            [SiteGraded {
                site_id: site_id.clone(),
                grade,
                attestation_ids: s.ids(&[fail, pass]),
            }
            .to_xdr(&s.env, &s.id)]
        );
        let site = s.site(&site_id);
        assert_eq!(site.grade, grade);
        assert_eq!(site.updated_at, START + 60);
        assert_eq!(site.attestations.len(), 2, "attestations are kept");
        assert_eq!(s.client.get_grade(&site_id), Some(grade));
    }
}

#[test]
fn record_grade_rejected_needs_no_attestations() {
    let (s, site_id) = Setup::with_site();
    s.client
        .record_grade(&site_id, &Grade::Rejected, &s.ids(&[]));
    assert_eq!(s.client.get_grade(&site_id), Some(Grade::Rejected));

    let (s, site_id) = Setup::with_site();
    let partial = s.attest(0, Verdict::Partial);
    s.client
        .record_grade(&site_id, &Grade::Rejected, &s.ids(&[partial]));
    assert_eq!(s.client.get_grade(&site_id), Some(Grade::Rejected));
}

#[test]
fn record_grade_is_authorised_by_the_operator_only() {
    let (s, site_id) = Setup::with_site();
    s.client
        .record_grade(&site_id, &Grade::Rejected, &s.ids(&[]));
    s.assert_only_auth(
        &s.operator,
        "record_grade",
        (site_id, Grade::Rejected, s.ids(&[])).into_val(&s.env),
    );
}

#[test]
fn record_grade_fails_when_wrong_address_signs() {
    let (s, site_id) = Setup::with_site();
    let pass = s.attest(0, Verdict::Pass);
    let before = s.snapshot();
    let args: soroban_sdk::Vec<Val> =
        (site_id.clone(), Grade::Approved, s.ids(&[pass])).into_val(&s.env);
    for wrong in [
        &s.owner,
        &s.governance,
        &s.registry.address,
        &Address::generate(&s.env),
    ] {
        s.sign_as(wrong, "record_grade", args.clone());
        assert_aborted(
            s.client
                .try_record_grade(&site_id, &Grade::Approved, &s.ids(&[pass])),
        );
        assert_eq!(s.snapshot(), before);
    }
    s.sign_as(&s.operator, "record_grade", args);
    s.client
        .record_grade(&site_id, &Grade::Approved, &s.ids(&[pass]));
}

#[test]
fn record_grade_pending_fails_with_invalid_grade_before_the_site_lookup() {
    let (s, site_id) = Setup::with_site();
    let pass = s.attest(0, Verdict::Pass);
    let before = s.snapshot();
    assert_eq!(
        s.try_grade(&site_id, Grade::Pending, &[pass]),
        Err(Error::InvalidGrade)
    );
    assert_eq!(
        s.try_grade(&s.hash(9), Grade::Pending, &[]),
        Err(Error::InvalidGrade)
    );
    s.assert_unchanged(&before);
}

#[test]
fn record_grade_on_an_unknown_site_fails_with_site_not_found() {
    let (s, _) = Setup::with_site();
    let before = s.snapshot();
    assert_eq!(
        s.try_grade(&s.hash(9), Grade::Rejected, &[]),
        Err(Error::SiteNotFound)
    );
    s.assert_unchanged(&before);
}

#[test]
fn record_grade_with_an_id_not_recorded_on_the_site_fails_with_unknown_attestation() {
    let s = Setup::initialized();
    let site_id = s.register(&s.owner, 1);
    s.register(&Address::generate(&s.env), 2);
    let pass = s.attest(0, Verdict::Pass);
    let on_other_site = s.attest(1, Verdict::Pass);
    let before = s.snapshot();
    for ids in [
        std::vec![pass + 100],
        std::vec![on_other_site],
        std::vec![pass, on_other_site],
        std::vec![0],
    ] {
        for grade in [Grade::Approved, Grade::Rejected] {
            assert_eq!(
                s.try_grade(&site_id, grade, &ids),
                Err(Error::UnknownAttestation),
                "{ids:?} {grade:?}"
            );
            s.assert_unchanged(&before);
        }
    }
}

#[test]
fn record_grade_approved_without_a_pass_fails_with_no_passing_attestation() {
    let (s, site_id) = Setup::with_site();
    let partial = s.attest(0, Verdict::Partial);
    let fail = s.attest(0, Verdict::Fail);
    let pass = s.attest(0, Verdict::Pass);
    let before = s.snapshot();
    for grade in [Grade::Approved, Grade::ApprovedWithRisk] {
        // A Pass recorded on the site but not passed doesn't count.
        for ids in [std::vec![], std::vec![partial], std::vec![partial, fail]] {
            assert_eq!(
                s.try_grade(&site_id, grade, &ids),
                Err(Error::NoPassingAttestation),
                "{grade:?} {ids:?}"
            );
            s.assert_unchanged(&before);
        }
    }
    assert_eq!(s.try_grade(&site_id, Grade::Approved, &[pass]), Ok(()));
}

#[test]
fn record_grade_works_from_any_grade_with_repeated_ids_and_the_same_grade_again() {
    let (s, site_id) = Setup::with_site();
    let pass = s.attest(0, Verdict::Pass);
    s.client
        .record_grade(&site_id, &Grade::Approved, &s.ids(&[pass, pass]));
    // A later problem: downgrade without citing anything.
    s.client
        .record_grade(&site_id, &Grade::Rejected, &s.ids(&[]));
    assert_eq!(s.client.get_grade(&site_id), Some(Grade::Rejected));
    s.client
        .record_grade(&site_id, &Grade::ApprovedWithRisk, &s.ids(&[pass]));
    s.client
        .record_grade(&site_id, &Grade::ApprovedWithRisk, &s.ids(&[pass]));
    assert_eq!(
        s.events(),
        [SiteGraded {
            site_id: site_id.clone(),
            grade: Grade::ApprovedWithRisk,
            attestation_ids: s.ids(&[pass]),
        }
        .to_xdr(&s.env, &s.id)]
    );
    assert_eq!(s.client.get_grade(&site_id), Some(Grade::ApprovedWithRisk));
}

// ---------------------------------------------------------------- update_documents

#[test]
fn update_documents_resets_to_pending_clears_attestations_keeps_builders_and_emits() {
    let (s, site_id) = Setup::with_site();
    let builder = Address::generate(&s.env);
    s.client.add_builder(&site_id, &builder);
    let pass = s.attest(0, Verdict::Pass);
    s.client
        .record_grade(&site_id, &Grade::Approved, &s.ids(&[pass]));
    s.env.ledger().with_mut(|l| l.timestamp += 5);

    s.client.update_documents(&site_id, &s.hash(77));
    assert_eq!(
        s.events(),
        [DocumentsUpdated {
            site_id: site_id.clone(),
            title_docs_hash: s.hash(77),
        }
        .to_xdr(&s.env, &s.id)]
    );
    let site = s.site(&site_id);
    assert_eq!(site.title_docs_hash, s.hash(77));
    assert_eq!(site.grade, Grade::Pending);
    assert_eq!(site.attestations.len(), 0);
    assert_eq!(site.builders, vec![&s.env, builder.clone()]);
    assert_eq!(site.boundary_hash, s.hash(1));
    assert_eq!(site.index, 0);
    assert_eq!(site.updated_at, START + 5);
    assert!(s.client.can_build(&site_id, &builder));

    // The same hash again is allowed.
    s.client.update_documents(&site_id, &s.hash(77));
}

#[test]
fn update_documents_is_authorised_by_the_owner_only() {
    let (s, site_id) = Setup::with_site();
    s.client.update_documents(&site_id, &s.hash(3));
    s.assert_only_auth(
        &s.owner,
        "update_documents",
        (site_id, s.hash(3)).into_val(&s.env),
    );
}

#[test]
fn update_documents_fails_when_wrong_address_signs() {
    let (s, site_id) = Setup::with_site();
    let builder = Address::generate(&s.env);
    s.client.add_builder(&site_id, &builder);
    let before = s.snapshot();
    let args: soroban_sdk::Vec<Val> = (site_id.clone(), s.hash(3)).into_val(&s.env);
    for wrong in [
        &builder,
        &s.operator,
        &s.governance,
        &Address::generate(&s.env),
    ] {
        s.sign_as(wrong, "update_documents", args.clone());
        assert_aborted(s.client.try_update_documents(&site_id, &s.hash(3)));
        assert_eq!(s.snapshot(), before);
    }
    s.sign_as(&s.owner, "update_documents", args);
    s.client.update_documents(&site_id, &s.hash(3));
}

#[test]
fn update_documents_with_a_zero_hash_or_unknown_site_fails() {
    let (s, site_id) = Setup::with_site();
    let before = s.snapshot();
    assert_eq!(
        flatten(s.client.try_update_documents(&site_id, &s.zero())),
        Err(Error::InvalidHash)
    );
    s.assert_unchanged(&before);
    assert_eq!(
        flatten(s.client.try_update_documents(&s.hash(9), &s.hash(3))),
        Err(Error::SiteNotFound)
    );
    s.assert_unchanged(&before);
}

#[test]
fn a_rejected_site_can_apply_again_with_new_documents() {
    let (s, site_id) = Setup::with_site();
    let old_pass = s.attest(0, Verdict::Pass);
    let fail = s.attest(0, Verdict::Fail);
    s.client
        .record_grade(&site_id, &Grade::Rejected, &s.ids(&[fail]));

    s.client.update_documents(&site_id, &s.hash(4));
    // Checks made against the old documents no longer count.
    assert_eq!(
        s.try_grade(&site_id, Grade::Approved, &[old_pass]),
        Err(Error::UnknownAttestation)
    );
    let new_pass = s.attest(0, Verdict::Pass);
    s.client
        .record_grade(&site_id, &Grade::Approved, &s.ids(&[new_pass]));
    assert_eq!(s.client.get_grade(&site_id), Some(Grade::Approved));
}

// ---------------------------------------------------------------- builders

#[test]
fn add_builder_adds_and_emits_builder_added() {
    let (s, site_id) = Setup::with_site();
    let builder = Address::generate(&s.env);
    s.env.ledger().with_mut(|l| l.timestamp += 3);
    s.client.add_builder(&site_id, &builder);
    assert_eq!(
        s.events(),
        [BuilderAdded {
            site_id: site_id.clone(),
            builder: builder.clone(),
        }
        .to_xdr(&s.env, &s.id)]
    );
    let site = s.site(&site_id);
    assert_eq!(site.builders, vec![&s.env, builder.clone()]);
    assert_eq!(site.updated_at, START + 3);
    assert!(s.client.can_build(&site_id, &builder));
    assert_eq!(
        s.client.get_parties(&0),
        vec![&s.env, s.owner.clone(), builder]
    );
}

#[test]
fn builders_can_be_managed_in_every_grade() {
    for grade in [Grade::Approved, Grade::ApprovedWithRisk, Grade::Rejected] {
        let (s, site_id) = Setup::with_site();
        let pass = s.attest(0, Verdict::Pass);
        s.client.record_grade(&site_id, &grade, &s.ids(&[pass]));
        let builder = Address::generate(&s.env);
        s.client.add_builder(&site_id, &builder);
        assert!(s.client.can_build(&site_id, &builder));
        s.client.remove_builder(&site_id, &builder);
        assert!(!s.client.can_build(&site_id, &builder));
        assert_eq!(s.client.get_grade(&site_id), Some(grade));
    }
}

#[test]
fn add_and_remove_builder_are_authorised_by_the_owner_only() {
    let (s, site_id) = Setup::with_site();
    let builder = Address::generate(&s.env);
    s.client.add_builder(&site_id, &builder);
    s.assert_only_auth(
        &s.owner,
        "add_builder",
        (site_id.clone(), builder.clone()).into_val(&s.env),
    );
    s.client.remove_builder(&site_id, &builder);
    s.assert_only_auth(
        &s.owner,
        "remove_builder",
        (site_id, builder).into_val(&s.env),
    );
}

#[test]
fn add_builder_fails_when_wrong_address_signs() {
    let (s, site_id) = Setup::with_site();
    let builder = Address::generate(&s.env);
    s.client.add_builder(&site_id, &builder);
    let before = s.snapshot();
    let newcomer = Address::generate(&s.env);
    let args: soroban_sdk::Vec<Val> = (site_id.clone(), newcomer.clone()).into_val(&s.env);
    // A builder can't add another builder, and a stranger can't add one, even themselves.
    for wrong in [
        &builder,
        &newcomer,
        &s.operator,
        &s.governance,
        &Address::generate(&s.env),
    ] {
        s.sign_as(wrong, "add_builder", args.clone());
        assert_aborted(s.client.try_add_builder(&site_id, &newcomer));
        assert_eq!(s.snapshot(), before);
    }
    s.sign_as(&s.owner, "add_builder", args);
    s.client.add_builder(&site_id, &newcomer);
}

#[test]
fn remove_builder_fails_when_wrong_address_signs() {
    let (s, site_id) = Setup::with_site();
    let builders = [Address::generate(&s.env), Address::generate(&s.env)];
    for b in &builders {
        s.client.add_builder(&site_id, b);
    }
    let before = s.snapshot();
    let args: soroban_sdk::Vec<Val> = (site_id.clone(), builders[0].clone()).into_val(&s.env);
    // Not even the builder being removed, or another builder.
    for wrong in [
        &builders[0],
        &builders[1],
        &s.operator,
        &s.governance,
        &Address::generate(&s.env),
    ] {
        s.sign_as(wrong, "remove_builder", args.clone());
        assert_aborted(s.client.try_remove_builder(&site_id, &builders[0]));
        assert_eq!(s.snapshot(), before);
    }
    s.sign_as(&s.owner, "remove_builder", args);
    s.client.remove_builder(&site_id, &builders[0]);
}

#[test]
fn add_builder_up_to_the_limit_then_fails_with_too_many_builders() {
    let (s, site_id) = Setup::with_site();
    let builders: std::vec::Vec<Address> = (0..MAX_BUILDERS)
        .map(|_| Address::generate(&s.env))
        .collect();
    for b in &builders {
        s.client.add_builder(&site_id, b);
    }
    assert_eq!(s.site(&site_id).builders.len(), MAX_BUILDERS);

    let before = s.snapshot();
    let sixth = Address::generate(&s.env);
    assert_eq!(
        flatten(s.client.try_add_builder(&site_id, &sixth)),
        Err(Error::TooManyBuilders)
    );
    s.assert_unchanged(&before);
    // An existing builder on a full list is reported as a duplicate.
    assert_eq!(
        flatten(s.client.try_add_builder(&site_id, &builders[2])),
        Err(Error::BuilderExists)
    );
    s.assert_unchanged(&before);

    // Removing one frees a slot.
    s.client.remove_builder(&site_id, &builders[0]);
    s.client.add_builder(&site_id, &sixth);
    assert_eq!(s.site(&site_id).builders.len(), MAX_BUILDERS);
}

#[test]
fn the_owner_or_the_site_registry_as_a_builder_fails_with_invalid_builder() {
    let (s, site_id) = Setup::with_site();
    let before = s.snapshot();
    for wrong in [&s.owner, &s.id] {
        assert_eq!(
            flatten(s.client.try_add_builder(&site_id, wrong)),
            Err(Error::InvalidBuilder)
        );
        s.assert_unchanged(&before);
    }
}

#[test]
fn adding_a_builder_twice_fails_with_builder_exists() {
    let (s, site_id) = Setup::with_site();
    let builder = Address::generate(&s.env);
    s.client.add_builder(&site_id, &builder);
    let before = s.snapshot();
    assert_eq!(
        flatten(s.client.try_add_builder(&site_id, &builder)),
        Err(Error::BuilderExists)
    );
    s.assert_unchanged(&before);
}

#[test]
fn remove_builder_removes_keeps_the_order_and_emits_builder_removed() {
    let (s, site_id) = Setup::with_site();
    let builders: std::vec::Vec<Address> = (0..3).map(|_| Address::generate(&s.env)).collect();
    for b in &builders {
        s.client.add_builder(&site_id, b);
    }
    s.env.ledger().with_mut(|l| l.timestamp += 8);
    s.client.remove_builder(&site_id, &builders[1]);
    assert_eq!(
        s.events(),
        [BuilderRemoved {
            site_id: site_id.clone(),
            builder: builders[1].clone(),
        }
        .to_xdr(&s.env, &s.id)]
    );
    let site = s.site(&site_id);
    assert_eq!(
        site.builders,
        vec![&s.env, builders[0].clone(), builders[2].clone()]
    );
    assert_eq!(site.updated_at, START + 8);
    // A removed builder can be added back.
    s.client.add_builder(&site_id, &builders[1]);
    assert!(s.client.can_build(&site_id, &builders[1]));
}

#[test]
fn removing_someone_who_is_not_a_builder_fails_with_builder_not_found() {
    let (s, site_id) = Setup::with_site();
    let builder = Address::generate(&s.env);
    s.client.add_builder(&site_id, &builder);
    s.client.remove_builder(&site_id, &builder);
    let before = s.snapshot();
    for who in [&builder, &s.owner, &Address::generate(&s.env)] {
        assert_eq!(
            flatten(s.client.try_remove_builder(&site_id, who)),
            Err(Error::BuilderNotFound)
        );
        s.assert_unchanged(&before);
    }
}

#[test]
fn builder_functions_on_an_unknown_site_fail_with_site_not_found() {
    let (s, _) = Setup::with_site();
    let before = s.snapshot();
    let builder = Address::generate(&s.env);
    assert_eq!(
        flatten(s.client.try_add_builder(&s.hash(9), &builder)),
        Err(Error::SiteNotFound)
    );
    assert_eq!(
        flatten(s.client.try_remove_builder(&s.hash(9), &builder)),
        Err(Error::SiteNotFound)
    );
    s.assert_unchanged(&before);
}

// ---------------------------------------------------------------- set_operator

#[test]
fn set_operator_rotates_the_key_and_emits_operator_set() {
    let (s, site_id) = Setup::with_site();
    let new = Address::generate(&s.env);
    s.client.set_operator(&new);
    assert_eq!(
        s.events(),
        [OperatorSet {
            old: s.operator.clone(),
            new: new.clone(),
        }
        .to_xdr(&s.env, &s.id)]
    );
    s.assert_only_auth(
        &s.governance,
        "set_operator",
        (new.clone(),).into_val(&s.env),
    );

    // Only the new operator can grade now.
    let args: soroban_sdk::Vec<Val> =
        (site_id.clone(), Grade::Rejected, s.ids(&[])).into_val(&s.env);
    s.sign_as(&s.operator, "record_grade", args.clone());
    assert_aborted(
        s.client
            .try_record_grade(&site_id, &Grade::Rejected, &s.ids(&[])),
    );
    s.sign_as(&new, "record_grade", args);
    s.client
        .record_grade(&site_id, &Grade::Rejected, &s.ids(&[]));

    // Setting the same operator again is allowed and still emits.
    s.env.mock_all_auths();
    s.client.set_operator(&new);
    assert_eq!(
        s.events(),
        [OperatorSet {
            old: new.clone(),
            new,
        }
        .to_xdr(&s.env, &s.id)]
    );
}

#[test]
fn set_operator_fails_when_wrong_address_signs() {
    let s = Setup::initialized();
    let before = s.snapshot();
    let new = Address::generate(&s.env);
    for wrong in [&s.operator, &new, &s.registry.address] {
        s.sign_as(wrong, "set_operator", (new.clone(),).into_val(&s.env));
        assert_aborted(s.client.try_set_operator(&new));
        assert_eq!(s.snapshot(), before);
    }
}

// ---------------------------------------------------------------- reads

#[test]
fn get_parties_is_the_owner_then_the_builders_and_drops_removed_builders() {
    let (s, site_id) = Setup::with_site();
    let b: std::vec::Vec<Address> = (0..3).map(|_| Address::generate(&s.env)).collect();
    for builder in &b {
        s.client.add_builder(&site_id, builder);
    }
    assert_eq!(
        s.client.get_parties(&0),
        vec![
            &s.env,
            s.owner.clone(),
            b[0].clone(),
            b[1].clone(),
            b[2].clone()
        ]
    );
    s.client.remove_builder(&site_id, &b[0]);
    assert_eq!(
        s.client.get_parties(&0),
        vec![&s.env, s.owner.clone(), b[1].clone(), b[2].clone()]
    );
}

#[test]
fn get_parties_works_through_the_attestation_target_interface() {
    let (s, site_id) = Setup::with_site();
    s.client.add_builder(&site_id, &Address::generate(&s.env));
    let caller = MockCallerClient::new(&s.env, &s.env.register(MockCaller, ()));
    assert_eq!(caller.parties(&s.id, &0), s.client.get_parties(&0));
}

#[test]
fn get_parties_for_an_unknown_index_fails_with_site_not_found() {
    let (s, _) = Setup::with_site();
    assert_eq!(
        flatten(s.client.try_get_parties(&1)),
        Err(Error::SiteNotFound)
    );
}

#[test]
fn can_build_is_true_only_for_the_owner_and_current_builders() {
    let (s, site_id) = Setup::with_site();
    let builder = Address::generate(&s.env);
    let removed = Address::generate(&s.env);
    let stranger = Address::generate(&s.env);
    s.client.add_builder(&site_id, &builder);
    s.client.add_builder(&site_id, &removed);
    s.client.remove_builder(&site_id, &removed);

    assert!(s.client.can_build(&site_id, &s.owner));
    assert!(s.client.can_build(&site_id, &builder));
    assert!(!s.client.can_build(&site_id, &removed));
    assert!(!s.client.can_build(&site_id, &stranger));
    assert!(!s.client.can_build(&site_id, &s.operator));
    assert!(!s.client.can_build(&site_id, &s.id));
    assert!(!s.client.can_build(&s.hash(9), &s.owner));

    // Another site's owner can't build on this one.
    let other = s.register(&stranger, 2);
    assert!(s.client.can_build(&other, &stranger));
    assert!(!s.client.can_build(&site_id, &stranger));
}

#[test]
fn get_grade_follows_the_site_and_is_none_for_an_unknown_site() {
    let (s, site_id) = Setup::with_site();
    assert_eq!(s.client.get_grade(&s.hash(9)), None);
    assert_eq!(s.client.get_grade(&site_id), Some(Grade::Pending));
    s.client
        .record_grade(&site_id, &Grade::Rejected, &s.ids(&[]));
    assert_eq!(s.client.get_grade(&site_id), Some(Grade::Rejected));
}

#[test]
fn get_site_for_an_unknown_site_fails_with_site_not_found() {
    let (s, _) = Setup::with_site();
    assert_eq!(
        flatten(s.client.try_get_site(&s.hash(9))),
        Err(Error::SiteNotFound)
    );
}

#[test]
fn reads_work_through_the_site_reader_interface() {
    let (s, site_id) = Setup::with_site();
    let reader = vikaproof_shared::interfaces::SiteReaderClient::new(&s.env, &s.id);
    assert_eq!(reader.get_grade(&site_id), Some(Grade::Pending));
    assert_eq!(reader.get_grade(&s.hash(9)), None);
    assert!(reader.can_build(&site_id, &s.owner));
    assert!(!reader.can_build(&s.hash(9), &s.owner));
}

// ---------------------------------------------------------------- TTL

/// Ages every entry so its TTL drops below the bump threshold.
fn age(s: &Setup) {
    s.env
        .ledger()
        .with_mut(|l| l.sequence_number += 91 * DAY_IN_LEDGERS);
}

#[test]
fn writes_extend_the_instance_site_and_index_entries() {
    let (s, site_id) = Setup::with_site();
    let site_key = DataKey::Site(site_id.clone());
    let index_key = DataKey::SiteByIndex(0);
    assert_eq!(s.instance_ttl(), BUMP_AMOUNT);
    assert_eq!(s.persistent_ttl(&site_key), BUMP_AMOUNT);
    assert_eq!(s.persistent_ttl(&index_key), BUMP_AMOUNT);

    let pass_id = std::cell::Cell::new(0u64);
    let builder = Address::generate(&s.env);
    let writes: [(&str, &dyn Fn()); 5] = [
        ("add_builder", &|| s.client.add_builder(&site_id, &builder)),
        ("remove_builder", &|| {
            s.client.remove_builder(&site_id, &builder)
        }),
        ("record_grade", &|| {
            s.client
                .record_grade(&site_id, &Grade::Approved, &s.ids(&[pass_id.get()]))
        }),
        ("update_documents", &|| {
            s.client.update_documents(&site_id, &s.hash(5))
        }),
        ("set_operator", &|| s.client.set_operator(&s.operator)),
    ];
    // on_attestation, through the registry, extends the site and its index entry.
    age(&s);
    assert!(s.persistent_ttl(&index_key) < BUMP_THRESHOLD);
    pass_id.set(s.attest(0, Verdict::Pass));
    assert_eq!(s.instance_ttl(), BUMP_AMOUNT, "on_attestation");
    assert_eq!(s.persistent_ttl(&site_key), BUMP_AMOUNT, "on_attestation");
    assert_eq!(s.persistent_ttl(&index_key), BUMP_AMOUNT, "on_attestation");

    for (name, write) in writes {
        age(&s);
        assert!(s.instance_ttl() < BUMP_THRESHOLD);
        write();
        assert_eq!(s.instance_ttl(), BUMP_AMOUNT, "{name}");
        if name != "set_operator" {
            assert_eq!(s.persistent_ttl(&site_key), BUMP_AMOUNT, "{name}");
        }
        // Keep the index entry alive for later rounds.
        s.client.get_parties(&0);
    }
}

#[test]
fn reads_extend_the_entries_they_read() {
    let (s, site_id) = Setup::with_site();
    let site_key = DataKey::Site(site_id.clone());
    let index_key = DataKey::SiteByIndex(0);
    let reads: [(&str, &dyn Fn()); 4] = [
        ("get_site", &|| {
            s.client.get_site(&site_id);
        }),
        ("get_grade", &|| {
            s.client.get_grade(&site_id);
        }),
        ("can_build", &|| {
            s.client.can_build(&site_id, &s.owner);
        }),
        ("get_parties", &|| {
            s.client.get_parties(&0);
        }),
    ];
    for (name, read) in reads {
        age(&s);
        assert!(s.persistent_ttl(&site_key) < BUMP_THRESHOLD);
        read();
        assert_eq!(s.instance_ttl(), BUMP_AMOUNT, "{name}");
        assert_eq!(s.persistent_ttl(&site_key), BUMP_AMOUNT, "{name}");
        if name == "get_parties" {
            assert_eq!(s.persistent_ttl(&index_key), BUMP_AMOUNT, "{name}");
        } else {
            // Keep the index entry alive; only get_parties and on_attestation read it.
            s.client.get_parties(&0);
        }
    }
}
