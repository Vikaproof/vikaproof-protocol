extern crate std;

use soroban_sdk::{
    testutils::{
        storage::{Instance as _, Persistent as _},
        Address as _, AuthorizedFunction, AuthorizedInvocation, Events as _, Ledger as _, MockAuth,
        MockAuthInvoke,
    },
    vec, Event as _, IntoVal, Symbol, Val,
};
use vikaproof_shared::ttl::{BUMP_AMOUNT, BUMP_THRESHOLD, DAY_IN_LEDGERS};

use super::*;
use crate::events::{
    Assigned, Attested, Initialized, InspectorRegistered, InspectorStatus, OperatorSet,
};
use crate::mocks::{
    MockFactory, MockFactoryClient, MockTarget, MockTargetClient, OnAttestationCall,
};
use crate::storage::DataKey;

const ASSIGNMENT_TTL: u64 = 604_800;

struct Setup<'a> {
    env: Env,
    id: Address,
    client: AttestationRegistryClient<'a>,
    governance: Address,
    operator: Address,
    factory: Address,
    site_registry: Address,
}

impl Setup<'_> {
    /// Registered, not initialised, no auths mocked. The Factory is a `MockFactory` and the
    /// Site Registry a `MockTarget`.
    fn new() -> Self {
        let env = Env::default();
        let id = env.register(AttestationRegistry, ());
        let client = AttestationRegistryClient::new(&env, &id);
        Setup {
            governance: Address::generate(&env),
            operator: Address::generate(&env),
            factory: env.register(MockFactory, ()),
            site_registry: env.register(MockTarget, ()),
            env,
            id,
            client,
        }
    }

    /// Registered and initialised, with all auths mocked.
    fn initialized() -> Self {
        let s = Self::new();
        s.env.mock_all_auths();
        s.init();
        s
    }

    fn init(&self) {
        self.client.init(
            &self.governance,
            &self.operator,
            &self.factory,
            &self.site_registry,
            &ASSIGNMENT_TTL,
        );
    }

    fn try_init(&self) -> Result<(), Error> {
        flatten(self.client.try_init(
            &self.governance,
            &self.operator,
            &self.factory,
            &self.site_registry,
            &ASSIGNMENT_TTL,
        ))
    }

    /// Mocks a single authorisation by `signer` for `fn_name(args)` on the registry.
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

    fn register(&self, inspector: &Address) {
        self.client
            .register_inspector(inspector, &Tier::Professional, &license(&self.env));
    }

    /// A new active inspector.
    fn inspector(&self) -> Address {
        let inspector = Address::generate(&self.env);
        self.register(&inspector);
        inspector
    }

    /// A new `MockTarget` the Factory recognises as a project, with no parties.
    fn project(&self) -> Address {
        let target = self.env.register(MockTarget, ());
        MockFactoryClient::new(&self.env, &self.factory).set_project(&target, &true);
        target
    }

    fn set_parties(&self, target: &Address, parties: soroban_sdk::Vec<Address>) {
        MockTargetClient::new(&self.env, target).set_parties(&parties);
    }

    fn try_assign(
        &self,
        target: &Address,
        milestone_id: u32,
        inspector: &Address,
        is_recheck: bool,
    ) -> Result<(), Error> {
        flatten(
            self.client
                .try_assign(target, &milestone_id, inspector, &is_recheck),
        )
    }

    /// Stores an attestation by `inspector` on `(target, milestone_id)` as
    /// `submit_attestation` will, so the re-check rule can be tested before it exists.
    fn seed_attestation(&self, id: u64, target: &Address, milestone_id: u32, inspector: &Address) {
        let hash = license(&self.env);
        let attestation = Attestation {
            target: target.clone(),
            milestone_id,
            inspector: inspector.clone(),
            verdict: Verdict::Pass,
            evidence_hash: hash.clone(),
            geo_proof_hash: hash.clone(),
            challenge_hash: hash,
            is_recheck: false,
            timestamp: self.env.ledger().timestamp(),
        };
        self.env.as_contract(&self.id, || {
            let store = self.env.storage().persistent();
            store.set(&DataKey::Attestation(id), &attestation);
            let list_key = DataKey::MilestoneAttestations(target.clone(), milestone_id);
            let mut ids: soroban_sdk::Vec<u64> = store
                .get(&list_key)
                .unwrap_or(soroban_sdk::Vec::new(&self.env));
            ids.push_back(id);
            store.set(&list_key, &ids);
        });
    }

    fn assignment_ttl(&self, target: &Address, milestone_id: u32, inspector: &Address) -> u32 {
        self.env.as_contract(&self.id, || {
            self.env
                .storage()
                .persistent()
                .get_ttl(&DataKey::Assignment(
                    target.clone(),
                    milestone_id,
                    inspector.clone(),
                ))
        })
    }

    /// A new active inspector assigned to `(target, milestone_id)`.
    fn assigned(&self, target: &Address, milestone_id: u32, is_recheck: bool) -> Address {
        let inspector = self.inspector();
        self.client
            .assign(target, &milestone_id, &inspector, &is_recheck);
        inspector
    }

    fn submit(
        &self,
        inspector: &Address,
        target: &Address,
        milestone_id: u32,
        verdict: Verdict,
    ) -> u64 {
        let [e, g, c] = hashes(&self.env);
        self.client
            .submit_attestation(inspector, target, &milestone_id, &verdict, &e, &g, &c)
    }

    fn try_submit_with(
        &self,
        inspector: &Address,
        target: &Address,
        milestone_id: u32,
        [e, g, c]: [BytesN<32>; 3],
    ) -> Result<u64, Error> {
        flatten(self.client.try_submit_attestation(
            inspector,
            target,
            &milestone_id,
            &Verdict::Pass,
            &e,
            &g,
            &c,
        ))
    }

    fn try_submit(
        &self,
        inspector: &Address,
        target: &Address,
        milestone_id: u32,
    ) -> Result<u64, Error> {
        self.try_submit_with(inspector, target, milestone_id, hashes(&self.env))
    }

    fn next_attestation_id(&self) -> Option<u64> {
        self.env.as_contract(&self.id, || {
            self.env
                .storage()
                .instance()
                .get(&DataKey::NextAttestationId)
        })
    }

    fn attestation_ttl(&self, id: u64) -> u32 {
        self.env.as_contract(&self.id, || {
            self.env
                .storage()
                .persistent()
                .get_ttl(&DataKey::Attestation(id))
        })
    }

    fn list_ttl(&self, target: &Address, milestone_id: u32) -> u32 {
        self.env.as_contract(&self.id, || {
            self.env
                .storage()
                .persistent()
                .get_ttl(&DataKey::MilestoneAttestations(
                    target.clone(),
                    milestone_id,
                ))
        })
    }

    fn calls(&self, target: &Address) -> soroban_sdk::Vec<OnAttestationCall> {
        MockTargetClient::new(&self.env, target).calls()
    }

    fn inspector_ttl(&self, inspector: &Address) -> u32 {
        self.env.as_contract(&self.id, || {
            self.env
                .storage()
                .persistent()
                .get_ttl(&DataKey::Inspector(inspector.clone()))
        })
    }
}

fn license(env: &Env) -> BytesN<32> {
    BytesN::from_array(env, &[7u8; 32])
}

/// Distinct non-zero evidence, geo-proof and challenge hashes.
fn hashes(env: &Env) -> [BytesN<32>; 3] {
    [
        BytesN::from_array(env, &[1u8; 32]),
        BytesN::from_array(env, &[2u8; 32]),
        BytesN::from_array(env, &[3u8; 32]),
    ]
}

fn zero_hash(env: &Env) -> BytesN<32> {
    BytesN::from_array(env, &[0u8; 32])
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

/// Asserts a `try_*` call failed authorisation (host error, not a contract error).
fn assert_auth_failed<T: core::fmt::Debug, C: core::fmt::Debug>(
    r: Result<Result<T, C>, Result<Error, soroban_sdk::InvokeError>>,
) {
    // Failed `require_auth` aborts the invocation with a host error, not a contract error.
    // Each caller also shows the same call succeeds when the intended address signs.
    assert_eq!(r.err(), Some(Err(soroban_sdk::InvokeError::Abort)));
}

#[test]
fn version_is_1() {
    let s = Setup::new();
    assert_eq!(s.client.version(), 1);
}

// ---------------------------------------------------------------- init

#[test]
fn init_stores_config_and_next_attestation_id() {
    let s = Setup::initialized();

    assert_eq!(
        s.client.get_config(),
        RegistryConfig {
            governance: s.governance.clone(),
            operator: s.operator.clone(),
            factory: s.factory.clone(),
            site_registry: s.site_registry.clone(),
            assignment_ttl: ASSIGNMENT_TTL,
        }
    );
    let next_id: Option<u64> = s.env.as_contract(&s.id, || {
        s.env.storage().instance().get(&DataKey::NextAttestationId)
    });
    assert_eq!(next_id, Some(1));
}

#[test]
fn init_emits_initialized() {
    let s = Setup::new();
    s.env.mock_all_auths();
    s.init();
    assert_eq!(
        s.env.events().all(),
        [Initialized {
            governance: s.governance.clone(),
            operator: s.operator.clone(),
            factory: s.factory.clone(),
            site_registry: s.site_registry.clone(),
            assignment_ttl: ASSIGNMENT_TTL,
        }
        .to_xdr(&s.env, &s.id)]
    );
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
            s.operator.clone(),
            s.factory.clone(),
            s.site_registry.clone(),
            ASSIGNMENT_TTL,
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
        s.factory.clone(),
        s.site_registry.clone(),
        ASSIGNMENT_TTL,
    )
        .into_val(&s.env);
    s.sign_as(&s.operator, "init", args.clone());
    assert_auth_failed(s.client.try_init(
        &s.governance,
        &s.operator,
        &s.factory,
        &s.site_registry,
        &ASSIGNMENT_TTL,
    ));

    s.sign_as(&s.governance, "init", args);
    assert_eq!(s.try_init(), Ok(()));
}

#[test]
fn init_twice_fails_with_already_initialized() {
    let s = Setup::initialized();
    assert_eq!(s.try_init(), Err(Error::AlreadyInitialized));
}

#[test]
fn init_twice_fails_before_requiring_auth() {
    let s = Setup::initialized();
    s.env.set_auths(&[]);
    assert_eq!(s.try_init(), Err(Error::AlreadyInitialized));
}

#[test]
fn init_with_zero_assignment_ttl_fails_with_invalid_config() {
    let s = Setup::new();
    s.env.mock_all_auths();
    let r =
        flatten(
            s.client
                .try_init(&s.governance, &s.operator, &s.factory, &s.site_registry, &0),
        );
    assert_eq!(r, Err(Error::InvalidConfig));
    assert_eq!(
        flatten(s.client.try_get_config()),
        Err(Error::NotInitialized)
    );
}

// ---------------------------------------------------------------- set_operator

#[test]
fn set_operator_rotates_operator() {
    let s = Setup::initialized();
    let new = Address::generate(&s.env);
    s.client.set_operator(&new);
    assert_eq!(s.client.get_config().operator, new);

    // The old operator can no longer act; the new one can.
    let inspector = Address::generate(&s.env);
    let args = (inspector.clone(), Tier::Professional, license(&s.env)).into_val(&s.env);
    s.sign_as(&s.operator, "register_inspector", args);
    assert_auth_failed(s.client.try_register_inspector(
        &inspector,
        &Tier::Professional,
        &license(&s.env),
    ));
    s.env.mock_all_auths();
    s.register(&inspector);
    s.assert_only_auth(
        &new,
        "register_inspector",
        (inspector, Tier::Professional, license(&s.env)).into_val(&s.env),
    );
}

#[test]
fn set_operator_emits_operator_set() {
    let s = Setup::initialized();
    let new = Address::generate(&s.env);
    s.client.set_operator(&new);
    assert_eq!(
        s.env.events().all(),
        [OperatorSet {
            old: s.operator.clone(),
            new,
        }
        .to_xdr(&s.env, &s.id)]
    );
}

#[test]
fn set_operator_to_current_operator_still_emits() {
    let s = Setup::initialized();
    s.client.set_operator(&s.operator);
    // `events().all()` covers the last invocation only, so check before reading config.
    assert_eq!(
        s.env.events().all(),
        [OperatorSet {
            old: s.operator.clone(),
            new: s.operator.clone(),
        }
        .to_xdr(&s.env, &s.id)]
    );
    assert_eq!(s.client.get_config().operator, s.operator);
}

#[test]
fn set_operator_is_authorised_by_governance_only() {
    let s = Setup::initialized();
    let new = Address::generate(&s.env);
    s.client.set_operator(&new);
    s.assert_only_auth(&s.governance, "set_operator", (new,).into_val(&s.env));
}

#[test]
fn set_operator_fails_when_wrong_address_signs() {
    let s = Setup::initialized();
    let new = Address::generate(&s.env);
    s.sign_as(&s.operator, "set_operator", (new.clone(),).into_val(&s.env));
    assert_auth_failed(s.client.try_set_operator(&new));

    s.sign_as(
        &s.governance,
        "set_operator",
        (new.clone(),).into_val(&s.env),
    );
    assert_eq!(flatten(s.client.try_set_operator(&new)), Ok(()));
}

#[test]
fn set_operator_before_init_fails_with_not_initialized() {
    let s = Setup::new();
    s.env.mock_all_auths();
    let new = Address::generate(&s.env);
    assert_eq!(
        flatten(s.client.try_set_operator(&new)),
        Err(Error::NotInitialized)
    );
}

// ---------------------------------------------------------------- get_config

#[test]
fn get_config_before_init_fails_with_not_initialized() {
    let s = Setup::new();
    assert_eq!(
        flatten(s.client.try_get_config()),
        Err(Error::NotInitialized)
    );
}

#[test]
fn reads_need_no_auth() {
    let s = Setup::initialized();
    let inspector = Address::generate(&s.env);
    s.register(&inspector);
    s.env.set_auths(&[]);

    s.client.get_config();
    assert_eq!(s.env.auths(), std::vec![]);
    s.client.get_inspector(&inspector);
    assert_eq!(s.env.auths(), std::vec![]);
}

// ---------------------------------------------------------------- register_inspector

#[test]
fn register_inspector_stores_active_inspector() {
    let s = Setup::initialized();
    s.env.ledger().set_timestamp(1_700_000_000);
    let inspector = Address::generate(&s.env);
    s.client
        .register_inspector(&inspector, &Tier::FieldAgent, &license(&s.env));

    assert_eq!(
        s.client.get_inspector(&inspector),
        Inspector {
            tier: Tier::FieldAgent,
            license_hash: license(&s.env),
            active: true,
            jobs_done: 0,
            registered_at: 1_700_000_000,
        }
    );
    assert_eq!(s.inspector_ttl(&inspector), BUMP_AMOUNT);
}

#[test]
fn register_inspector_emits_inspector_registered() {
    let s = Setup::initialized();
    let inspector = Address::generate(&s.env);
    s.client
        .register_inspector(&inspector, &Tier::FieldAgent, &license(&s.env));
    assert_eq!(
        s.env.events().all(),
        [InspectorRegistered {
            inspector,
            tier: Tier::FieldAgent,
        }
        .to_xdr(&s.env, &s.id)]
    );
}

#[test]
fn register_inspector_is_authorised_by_operator_only() {
    let s = Setup::initialized();
    let inspector = Address::generate(&s.env);
    s.register(&inspector);
    s.assert_only_auth(
        &s.operator,
        "register_inspector",
        (inspector, Tier::Professional, license(&s.env)).into_val(&s.env),
    );
}

#[test]
fn register_inspector_fails_when_wrong_address_signs() {
    let s = Setup::initialized();
    let inspector = Address::generate(&s.env);
    let args: soroban_sdk::Vec<Val> =
        (inspector.clone(), Tier::Professional, license(&s.env)).into_val(&s.env);
    s.sign_as(&s.governance, "register_inspector", args.clone());
    assert_auth_failed(s.client.try_register_inspector(
        &inspector,
        &Tier::Professional,
        &license(&s.env),
    ));

    s.sign_as(&s.operator, "register_inspector", args);
    let r = s
        .client
        .try_register_inspector(&inspector, &Tier::Professional, &license(&s.env));
    assert_eq!(flatten(r), Ok(()));
}

#[test]
fn register_inspector_twice_fails_with_inspector_exists() {
    let s = Setup::initialized();
    let inspector = Address::generate(&s.env);
    s.register(&inspector);
    let r = s
        .client
        .try_register_inspector(&inspector, &Tier::FieldAgent, &license(&s.env));
    assert_eq!(flatten(r), Err(Error::InspectorExists));
    // The original entry is untouched.
    assert_eq!(s.client.get_inspector(&inspector).tier, Tier::Professional);
}

#[test]
fn register_inspector_with_zero_hash_fails_with_invalid_hash() {
    let s = Setup::initialized();
    let inspector = Address::generate(&s.env);
    let r = s
        .client
        .try_register_inspector(&inspector, &Tier::FieldAgent, &zero_hash(&s.env));
    assert_eq!(flatten(r), Err(Error::InvalidHash));
    assert_eq!(
        flatten(s.client.try_get_inspector(&inspector)),
        Err(Error::InspectorNotFound)
    );
}

#[test]
fn register_inspector_before_init_fails_with_not_initialized() {
    let s = Setup::new();
    s.env.mock_all_auths();
    let inspector = Address::generate(&s.env);
    let r = s
        .client
        .try_register_inspector(&inspector, &Tier::FieldAgent, &license(&s.env));
    assert_eq!(flatten(r), Err(Error::NotInitialized));
}

// ---------------------------------------------------------------- set_inspector_active

#[test]
fn set_inspector_active_suspends_and_reinstates() {
    let s = Setup::initialized();
    let inspector = Address::generate(&s.env);
    s.register(&inspector);

    s.client.set_inspector_active(&inspector, &false);
    let suspended = s.client.get_inspector(&inspector);
    assert!(!suspended.active);
    assert_eq!(suspended.tier, Tier::Professional);
    assert_eq!(suspended.jobs_done, 0);

    s.client.set_inspector_active(&inspector, &true);
    assert!(s.client.get_inspector(&inspector).active);
}

#[test]
fn set_inspector_active_emits_inspector_status() {
    let s = Setup::initialized();
    let inspector = Address::generate(&s.env);
    s.register(&inspector);
    s.client.set_inspector_active(&inspector, &false);
    assert_eq!(
        s.env.events().all(),
        [InspectorStatus {
            inspector,
            active: false,
        }
        .to_xdr(&s.env, &s.id)]
    );
}

#[test]
fn set_inspector_active_unchanged_value_still_emits() {
    let s = Setup::initialized();
    let inspector = Address::generate(&s.env);
    s.register(&inspector);
    s.client.set_inspector_active(&inspector, &true);
    assert!(s.client.get_inspector(&inspector).active);
    // `events().all()` covers the last invocation only, so check right after the write.
    s.client.set_inspector_active(&inspector, &true);
    assert_eq!(
        s.env.events().all(),
        [InspectorStatus {
            inspector,
            active: true,
        }
        .to_xdr(&s.env, &s.id)]
    );
}

#[test]
fn set_inspector_active_is_authorised_by_operator_only() {
    let s = Setup::initialized();
    let inspector = Address::generate(&s.env);
    s.register(&inspector);
    s.client.set_inspector_active(&inspector, &false);
    s.assert_only_auth(
        &s.operator,
        "set_inspector_active",
        (inspector, false).into_val(&s.env),
    );
}

#[test]
fn set_inspector_active_fails_when_wrong_address_signs() {
    let s = Setup::initialized();
    let inspector = Address::generate(&s.env);
    s.register(&inspector);
    s.sign_as(
        &s.governance,
        "set_inspector_active",
        (inspector.clone(), false).into_val(&s.env),
    );
    assert_auth_failed(s.client.try_set_inspector_active(&inspector, &false));

    s.sign_as(
        &s.operator,
        "set_inspector_active",
        (inspector.clone(), false).into_val(&s.env),
    );
    assert_eq!(
        flatten(s.client.try_set_inspector_active(&inspector, &false)),
        Ok(())
    );
}

#[test]
fn set_inspector_active_unknown_fails_with_inspector_not_found() {
    let s = Setup::initialized();
    let unknown = Address::generate(&s.env);
    assert_eq!(
        flatten(s.client.try_set_inspector_active(&unknown, &false)),
        Err(Error::InspectorNotFound)
    );
}

#[test]
fn set_inspector_active_before_init_fails_with_not_initialized() {
    let s = Setup::new();
    s.env.mock_all_auths();
    let inspector = Address::generate(&s.env);
    assert_eq!(
        flatten(s.client.try_set_inspector_active(&inspector, &false)),
        Err(Error::NotInitialized)
    );
}

// ---------------------------------------------------------------- get_inspector

#[test]
fn get_inspector_unknown_fails_with_inspector_not_found() {
    let s = Setup::initialized();
    let unknown = Address::generate(&s.env);
    assert_eq!(
        flatten(s.client.try_get_inspector(&unknown)),
        Err(Error::InspectorNotFound)
    );
}

// ---------------------------------------------------------------- TTL

#[test]
fn get_inspector_extends_inspector_and_instance_ttl() {
    let s = Setup::initialized();
    let inspector = Address::generate(&s.env);
    s.register(&inspector);
    assert_eq!(s.inspector_ttl(&inspector), BUMP_AMOUNT);

    // Move forward until the remaining TTL is below the bump threshold.
    let elapsed = 91 * DAY_IN_LEDGERS;
    s.env.ledger().with_mut(|l| l.sequence_number += elapsed);
    assert!(s.inspector_ttl(&inspector) < BUMP_THRESHOLD);

    s.client.get_inspector(&inspector);

    assert_eq!(s.inspector_ttl(&inspector), BUMP_AMOUNT);
    let instance_ttl = s
        .env
        .as_contract(&s.id, || s.env.storage().instance().get_ttl());
    assert_eq!(instance_ttl, BUMP_AMOUNT);
}

// ---------------------------------------------------------------- assign

const MILESTONE: u32 = 0;
const T0: u64 = 1_700_000_000;

#[test]
fn assign_to_project_stores_assignment() {
    let s = Setup::initialized();
    s.env.ledger().set_timestamp(T0);
    let target = s.project();
    let inspector = s.inspector();

    s.client.assign(&target, &MILESTONE, &inspector, &false);

    assert_eq!(
        s.client.get_assignment(&target, &MILESTONE, &inspector),
        Some(Assignment {
            assigned_at: T0,
            is_recheck: false,
            used: false,
        })
    );
}

#[test]
fn assign_to_site_registry_stores_assignment() {
    let s = Setup::initialized();
    s.env.ledger().set_timestamp(T0);
    let inspector = s.inspector();
    let site_index = 5;

    // The Factory doesn't list the Site Registry; it is accepted by address.
    s.client
        .assign(&s.site_registry, &site_index, &inspector, &false);

    assert_eq!(
        s.client
            .get_assignment(&s.site_registry, &site_index, &inspector),
        Some(Assignment {
            assigned_at: T0,
            is_recheck: false,
            used: false,
        })
    );
}

#[test]
fn assign_emits_assigned() {
    let s = Setup::initialized();
    let target = s.project();
    let inspector = s.inspector();
    s.client.assign(&target, &3, &inspector, &true);
    assert_eq!(
        s.env.events().all(),
        [Assigned {
            target,
            milestone_id: 3,
            inspector,
            is_recheck: true,
        }
        .to_xdr(&s.env, &s.id)]
    );
}

#[test]
fn assign_is_authorised_by_operator_only() {
    let s = Setup::initialized();
    let target = s.project();
    let inspector = s.inspector();
    s.client.assign(&target, &MILESTONE, &inspector, &false);
    s.assert_only_auth(
        &s.operator,
        "assign",
        (target, MILESTONE, inspector, false).into_val(&s.env),
    );
}

#[test]
fn assign_fails_when_wrong_address_signs() {
    let s = Setup::initialized();
    let target = s.project();
    let inspector = s.inspector();
    let args: soroban_sdk::Vec<Val> =
        (target.clone(), MILESTONE, inspector.clone(), false).into_val(&s.env);

    s.sign_as(&s.governance, "assign", args.clone());
    assert_auth_failed(s.client.try_assign(&target, &MILESTONE, &inspector, &false));

    s.sign_as(&s.operator, "assign", args);
    assert_eq!(s.try_assign(&target, MILESTONE, &inspector, false), Ok(()));
}

#[test]
fn assign_before_init_fails_with_not_initialized() {
    let s = Setup::new();
    s.env.mock_all_auths();
    let target = Address::generate(&s.env);
    let inspector = Address::generate(&s.env);
    assert_eq!(
        s.try_assign(&target, MILESTONE, &inspector, false),
        Err(Error::NotInitialized)
    );
}

#[test]
fn assign_to_unknown_target_fails_with_unknown_project() {
    let s = Setup::initialized();
    let inspector = s.inspector();

    let unregistered = Address::generate(&s.env);
    assert_eq!(
        s.try_assign(&unregistered, MILESTONE, &inspector, false),
        Err(Error::UnknownProject)
    );

    // A real target contract the Factory doesn't list is rejected too.
    let unlisted = s.env.register(MockTarget, ());
    assert_eq!(
        s.try_assign(&unlisted, MILESTONE, &inspector, false),
        Err(Error::UnknownProject)
    );
}

#[test]
fn assign_unknown_inspector_fails_with_inspector_not_found() {
    let s = Setup::initialized();
    let target = s.project();
    let unknown = Address::generate(&s.env);
    assert_eq!(
        s.try_assign(&target, MILESTONE, &unknown, false),
        Err(Error::InspectorNotFound)
    );
}

#[test]
fn assign_suspended_inspector_fails_with_inspector_inactive() {
    let s = Setup::initialized();
    let target = s.project();
    let inspector = s.inspector();
    s.client.set_inspector_active(&inspector, &false);
    assert_eq!(
        s.try_assign(&target, MILESTONE, &inspector, false),
        Err(Error::InspectorInactive)
    );
}

#[test]
fn assign_party_fails_with_conflict_of_interest() {
    let s = Setup::initialized();
    let target = s.project();
    let inspector = s.inspector();
    let other = Address::generate(&s.env);
    s.set_parties(&target, vec![&s.env, other, inspector.clone()]);

    assert_eq!(
        s.try_assign(&target, MILESTONE, &inspector, false),
        Err(Error::ConflictOfInterest)
    );
    assert_eq!(
        s.client.get_assignment(&target, &MILESTONE, &inspector),
        None
    );
}

#[test]
fn assign_site_owner_fails_with_conflict_of_interest() {
    let s = Setup::initialized();
    let owner = s.inspector();
    s.set_parties(&s.site_registry, vec![&s.env, owner.clone()]);
    assert_eq!(
        s.try_assign(&s.site_registry, 0, &owner, false),
        Err(Error::ConflictOfInterest)
    );
}

#[test]
fn recheck_by_inspector_who_attested_fails_with_conflict_of_interest() {
    let s = Setup::initialized();
    let target = s.project();
    let first = s.inspector();
    let other = s.inspector();
    s.seed_attestation(1, &target, MILESTONE, &other);
    s.seed_attestation(2, &target, MILESTONE, &first);

    assert_eq!(
        s.try_assign(&target, MILESTONE, &first, true),
        Err(Error::ConflictOfInterest)
    );
}

#[test]
fn recheck_by_fresh_inspector_succeeds() {
    let s = Setup::initialized();
    let target = s.project();
    let first = s.inspector();
    let fresh = s.inspector();
    s.seed_attestation(1, &target, MILESTONE, &first);
    // An attestation on another milestone doesn't count.
    s.seed_attestation(2, &target, MILESTONE + 1, &fresh);

    s.client.assign(&target, &MILESTONE, &fresh, &true);
    assert!(s
        .client
        .get_assignment(&target, &MILESTONE, &fresh)
        .is_some_and(|a| a.is_recheck));
}

#[test]
fn assign_live_assignment_fails_with_already_assigned() {
    let s = Setup::initialized();
    let target = s.project();
    let inspector = s.inspector();
    s.client.assign(&target, &MILESTONE, &inspector, &false);
    assert_eq!(
        s.try_assign(&target, MILESTONE, &inspector, false),
        Err(Error::AlreadyAssigned)
    );
}

#[test]
fn assign_used_assignment_fails_with_already_assigned_even_after_expiry() {
    let s = Setup::initialized();
    s.env.ledger().set_timestamp(T0);
    let target = s.project();
    let inspector = s.inspector();
    s.env.as_contract(&s.id, || {
        s.env.storage().persistent().set(
            &DataKey::Assignment(target.clone(), MILESTONE, inspector.clone()),
            &Assignment {
                assigned_at: T0,
                is_recheck: false,
                used: true,
            },
        );
    });
    s.env.ledger().set_timestamp(T0 + ASSIGNMENT_TTL + 1);

    assert_eq!(
        s.try_assign(&target, MILESTONE, &inspector, false),
        Err(Error::AlreadyAssigned)
    );
}

#[test]
fn reassign_one_second_before_expiry_fails() {
    let s = Setup::initialized();
    s.env.ledger().set_timestamp(T0);
    let target = s.project();
    let inspector = s.inspector();
    s.client.assign(&target, &MILESTONE, &inspector, &false);

    // Still live at exactly assigned_at + assignment_ttl.
    s.env.ledger().set_timestamp(T0 + ASSIGNMENT_TTL);
    assert_eq!(
        s.try_assign(&target, MILESTONE, &inspector, false),
        Err(Error::AlreadyAssigned)
    );
}

#[test]
fn reassign_after_expiry_overwrites() {
    let s = Setup::initialized();
    s.env.ledger().set_timestamp(T0);
    let target = s.project();
    let inspector = s.inspector();
    s.client.assign(&target, &MILESTONE, &inspector, &false);

    let later = T0 + ASSIGNMENT_TTL + 1;
    s.env.ledger().set_timestamp(later);
    s.client.assign(&target, &MILESTONE, &inspector, &true);

    assert_eq!(
        s.client.get_assignment(&target, &MILESTONE, &inspector),
        Some(Assignment {
            assigned_at: later,
            is_recheck: true,
            used: false,
        })
    );
}

#[test]
fn two_inspectors_can_be_assigned_to_one_milestone() {
    let s = Setup::initialized();
    let target = s.project();
    let first = s.inspector();
    let second = s.inspector();

    s.client.assign(&target, &MILESTONE, &first, &false);
    s.client.assign(&target, &MILESTONE, &second, &false);

    assert!(s
        .client
        .get_assignment(&target, &MILESTONE, &first)
        .is_some());
    assert!(s
        .client
        .get_assignment(&target, &MILESTONE, &second)
        .is_some());
}

// ---------------------------------------------------------------- get_assignment

#[test]
fn get_assignment_unknown_returns_none() {
    let s = Setup::initialized();
    let target = s.project();
    let inspector = s.inspector();
    assert_eq!(
        s.client.get_assignment(&target, &MILESTONE, &inspector),
        None
    );
}

#[test]
fn assignment_ttl_is_bumped_on_write_and_by_get_assignment() {
    let s = Setup::initialized();
    let target = s.project();
    let inspector = s.inspector();
    s.client.assign(&target, &MILESTONE, &inspector, &false);
    assert_eq!(
        s.assignment_ttl(&target, MILESTONE, &inspector),
        BUMP_AMOUNT
    );

    let elapsed = 91 * DAY_IN_LEDGERS;
    s.env.ledger().with_mut(|l| l.sequence_number += elapsed);
    assert!(s.assignment_ttl(&target, MILESTONE, &inspector) < BUMP_THRESHOLD);

    s.client.get_assignment(&target, &MILESTONE, &inspector);
    assert_eq!(
        s.assignment_ttl(&target, MILESTONE, &inspector),
        BUMP_AMOUNT
    );
}

// ---------------------------------------------------------------- submit_attestation

#[test]
fn submit_stores_attestation_and_notifies_target() {
    let s = Setup::initialized();
    s.env.ledger().set_timestamp(T0);
    let target = s.project();
    let inspector = s.assigned(&target, MILESTONE, false);
    s.env.ledger().set_timestamp(T0 + 60);

    let id = s.submit(&inspector, &target, MILESTONE, Verdict::Pass);

    assert_eq!(id, 1);
    let [e, g, c] = hashes(&s.env);
    assert_eq!(
        s.client.get_attestation(&id),
        Some(Attestation {
            target: target.clone(),
            milestone_id: MILESTONE,
            inspector: inspector.clone(),
            verdict: Verdict::Pass,
            evidence_hash: e,
            geo_proof_hash: g,
            challenge_hash: c,
            is_recheck: false,
            timestamp: T0 + 60,
        })
    );
    assert_eq!(
        s.client.get_milestone_attestations(&target, &MILESTONE),
        vec![&s.env, 1u64]
    );
    assert_eq!(
        s.client.get_assignment(&target, &MILESTONE, &inspector),
        Some(Assignment {
            assigned_at: T0,
            is_recheck: false,
            used: true,
        })
    );
    assert_eq!(s.client.get_inspector(&inspector).jobs_done, 1);
    assert_eq!(s.next_attestation_id(), Some(2));
    assert_eq!(
        s.calls(&target),
        vec![
            &s.env,
            OnAttestationCall {
                milestone_id: MILESTONE,
                attestation_id: 1,
                inspector,
                verdict: Verdict::Pass,
                is_recheck: false,
            }
        ]
    );
}

#[test]
fn attestation_ids_are_sequential_and_listed_in_order() {
    let s = Setup::initialized();
    let target = s.project();
    let first = s.assigned(&target, MILESTONE, false);
    let second = s.assigned(&target, MILESTONE, false);

    assert_eq!(s.submit(&first, &target, MILESTONE, Verdict::Pass), 1);
    assert_eq!(s.submit(&second, &target, MILESTONE, Verdict::Fail), 2);

    assert_eq!(
        s.client.get_milestone_attestations(&target, &MILESTONE),
        vec![&s.env, 1u64, 2u64]
    );
    let calls = s.calls(&target);
    assert_eq!(calls.len(), 2);
    assert_eq!(calls.get_unchecked(0).inspector, first);
    assert_eq!(calls.get_unchecked(1).attestation_id, 2);
    assert_eq!(calls.get_unchecked(1).verdict, Verdict::Fail);
}

#[test]
fn recheck_attestation_carries_is_recheck() {
    let s = Setup::initialized();
    let target = s.project();
    let inspector = s.assigned(&target, MILESTONE, true);

    let id = s.submit(&inspector, &target, MILESTONE, Verdict::Partial);

    assert!(s.client.get_attestation(&id).is_some_and(|a| a.is_recheck));
    assert!(s.calls(&target).get_unchecked(0).is_recheck);
}

#[test]
fn submit_on_site_registry_notifies_site_registry() {
    let s = Setup::initialized();
    let site_index = 4;
    let inspector = s.assigned(&s.site_registry, site_index, false);

    let id = s.submit(&inspector, &s.site_registry, site_index, Verdict::Pass);

    assert_eq!(
        s.client
            .get_milestone_attestations(&s.site_registry, &site_index),
        vec![&s.env, id]
    );
    assert_eq!(
        s.calls(&s.site_registry).get_unchecked(0).milestone_id,
        site_index
    );
}

#[test]
fn jobs_done_counts_every_verdict() {
    let s = Setup::initialized();
    let target = s.project();
    let inspector = s.inspector();
    for (milestone_id, verdict) in [
        (0, Verdict::Fail),
        (1, Verdict::Partial),
        (2, Verdict::Pass),
    ] {
        s.client.assign(&target, &milestone_id, &inspector, &false);
        s.submit(&inspector, &target, milestone_id, verdict);
    }
    assert_eq!(s.client.get_inspector(&inspector).jobs_done, 3);
}

#[test]
fn submit_emits_attested() {
    let s = Setup::initialized();
    let target = s.project();
    let inspector = s.assigned(&target, MILESTONE, false);
    s.submit(&inspector, &target, MILESTONE, Verdict::Pass);
    assert_eq!(
        s.env.events().all(),
        [Attested {
            attestation_id: 1,
            target,
            milestone_id: MILESTONE,
            inspector,
            verdict: Verdict::Pass,
            evidence_hash: hashes(&s.env)[0].clone(),
        }
        .to_xdr(&s.env, &s.id)]
    );
}

#[test]
fn submit_is_authorised_by_inspector_only() {
    let s = Setup::initialized();
    let target = s.project();
    let inspector = s.assigned(&target, MILESTONE, false);
    s.submit(&inspector, &target, MILESTONE, Verdict::Pass);
    let [e, g, c] = hashes(&s.env);
    s.assert_only_auth(
        &inspector,
        "submit_attestation",
        (inspector.clone(), target, MILESTONE, Verdict::Pass, e, g, c).into_val(&s.env),
    );
}

#[test]
fn submit_fails_when_wrong_address_signs() {
    let s = Setup::initialized();
    let target = s.project();
    let inspector = s.assigned(&target, MILESTONE, false);
    let [e, g, c] = hashes(&s.env);
    let args: soroban_sdk::Vec<Val> = (
        inspector.clone(),
        target.clone(),
        MILESTONE,
        Verdict::Pass,
        e.clone(),
        g.clone(),
        c.clone(),
    )
        .into_val(&s.env);

    s.sign_as(&s.operator, "submit_attestation", args.clone());
    assert_auth_failed(s.client.try_submit_attestation(
        &inspector,
        &target,
        &MILESTONE,
        &Verdict::Pass,
        &e,
        &g,
        &c,
    ));

    s.sign_as(&inspector, "submit_attestation", args);
    assert_eq!(s.try_submit(&inspector, &target, MILESTONE), Ok(1));
}

#[test]
fn submit_before_init_fails_with_not_initialized() {
    let s = Setup::new();
    s.env.mock_all_auths();
    let target = Address::generate(&s.env);
    let inspector = Address::generate(&s.env);
    assert_eq!(
        s.try_submit(&inspector, &target, MILESTONE),
        Err(Error::NotInitialized)
    );
}

#[test]
fn submit_unknown_inspector_fails_with_inspector_not_found() {
    let s = Setup::initialized();
    let target = s.project();
    let unknown = Address::generate(&s.env);
    assert_eq!(
        s.try_submit(&unknown, &target, MILESTONE),
        Err(Error::InspectorNotFound)
    );
}

#[test]
fn suspended_inspector_cannot_submit_on_existing_assignment() {
    let s = Setup::initialized();
    let target = s.project();
    let inspector = s.assigned(&target, MILESTONE, false);
    s.client.set_inspector_active(&inspector, &false);
    assert_eq!(
        s.try_submit(&inspector, &target, MILESTONE),
        Err(Error::InspectorInactive)
    );
}

#[test]
fn submit_with_any_zero_hash_fails_with_invalid_hash() {
    let s = Setup::initialized();
    let target = s.project();
    let inspector = s.assigned(&target, MILESTONE, false);
    for position in 0..3 {
        let mut hs = hashes(&s.env);
        hs[position] = zero_hash(&s.env);
        assert_eq!(
            s.try_submit_with(&inspector, &target, MILESTONE, hs),
            Err(Error::InvalidHash),
            "zero hash at position {position}"
        );
    }
}

#[test]
fn submit_without_assignment_fails_with_not_assigned() {
    let s = Setup::initialized();
    let target = s.project();
    let inspector = s.inspector();
    assert_eq!(
        s.try_submit(&inspector, &target, MILESTONE),
        Err(Error::NotAssigned)
    );
}

#[test]
fn second_submit_fails_with_assignment_used() {
    let s = Setup::initialized();
    let target = s.project();
    let inspector = s.assigned(&target, MILESTONE, false);
    s.submit(&inspector, &target, MILESTONE, Verdict::Pass);
    assert_eq!(
        s.try_submit(&inspector, &target, MILESTONE),
        Err(Error::AssignmentUsed)
    );
}

#[test]
fn submit_at_expiry_boundary_succeeds() {
    let s = Setup::initialized();
    s.env.ledger().set_timestamp(T0);
    let target = s.project();
    let inspector = s.assigned(&target, MILESTONE, false);

    s.env.ledger().set_timestamp(T0 + ASSIGNMENT_TTL);
    assert_eq!(s.try_submit(&inspector, &target, MILESTONE), Ok(1));
}

#[test]
fn submit_one_second_after_expiry_fails_with_assignment_expired() {
    let s = Setup::initialized();
    s.env.ledger().set_timestamp(T0);
    let target = s.project();
    let inspector = s.assigned(&target, MILESTONE, false);

    s.env.ledger().set_timestamp(T0 + ASSIGNMENT_TTL + 1);
    assert_eq!(
        s.try_submit(&inspector, &target, MILESTONE),
        Err(Error::AssignmentExpired)
    );
}

/// Asserts no submission by `inspector` on `(target, MILESTONE)` left any trace.
fn assert_nothing_recorded(s: &Setup, target: &Address, inspector: &Address) {
    assert_eq!(s.client.get_attestation(&1), None);
    assert_eq!(
        s.client.get_milestone_attestations(target, &MILESTONE),
        soroban_sdk::Vec::<u64>::new(&s.env)
    );
    assert!(s
        .client
        .get_assignment(target, &MILESTONE, inspector)
        .is_some_and(|a| !a.used));
    assert_eq!(s.client.get_inspector(inspector).jobs_done, 0);
    assert_eq!(s.next_attestation_id(), Some(1));
    assert_eq!(s.calls(target).len(), 0);
}

#[test]
fn failing_target_callback_reverts_the_whole_submission() {
    let s = Setup::initialized();
    let target = s.project();
    let inspector = s.assigned(&target, MILESTONE, false);
    MockTargetClient::new(&s.env, &target).set_fail(&true);

    let [e, g, c] = hashes(&s.env);
    let r = s.client.try_submit_attestation(
        &inspector,
        &target,
        &MILESTONE,
        &Verdict::Pass,
        &e,
        &g,
        &c,
    );
    assert_eq!(r.err(), Some(Err(soroban_sdk::InvokeError::Abort)));
    // The `attested` event published before the callback is rolled back too.
    assert_eq!(s.env.events().all().events().len(), 0);

    assert_nothing_recorded(&s, &target, &inspector);
}

#[test]
fn inspector_who_became_a_party_cannot_submit() {
    let s = Setup::initialized();
    let target = s.project();
    let inspector = s.assigned(&target, MILESTONE, false);
    // E.g. the owner named the inspector as a payee after assignment.
    s.set_parties(&target, vec![&s.env, inspector.clone()]);

    assert_eq!(
        s.try_submit(&inspector, &target, MILESTONE),
        Err(Error::ConflictOfInterest)
    );
    assert_nothing_recorded(&s, &target, &inspector);
}

#[test]
fn unrelated_party_added_after_assignment_does_not_block_submit() {
    let s = Setup::initialized();
    let target = s.project();
    let inspector = s.assigned(&target, MILESTONE, false);
    s.set_parties(&target, vec![&s.env, Address::generate(&s.env)]);

    assert_eq!(s.try_submit(&inspector, &target, MILESTONE), Ok(1));
}

// ---------------------------------------------------------------- attestation reads

#[test]
fn attestation_reads_for_unknown_inputs_are_empty() {
    let s = Setup::initialized();
    let target = s.project();
    assert_eq!(s.client.get_attestation(&0), None);
    assert_eq!(s.client.get_attestation(&1), None);
    assert_eq!(
        s.client.get_milestone_attestations(&target, &MILESTONE),
        soroban_sdk::Vec::<u64>::new(&s.env)
    );
}

#[test]
fn attestation_and_list_ttls_are_bumped_on_write_and_by_getters() {
    let s = Setup::initialized();
    let target = s.project();
    let inspector = s.assigned(&target, MILESTONE, false);
    let id = s.submit(&inspector, &target, MILESTONE, Verdict::Pass);
    assert_eq!(s.attestation_ttl(id), BUMP_AMOUNT);
    assert_eq!(s.list_ttl(&target, MILESTONE), BUMP_AMOUNT);

    let elapsed = 91 * DAY_IN_LEDGERS;
    s.env.ledger().with_mut(|l| l.sequence_number += elapsed);
    assert!(s.attestation_ttl(id) < BUMP_THRESHOLD);
    assert!(s.list_ttl(&target, MILESTONE) < BUMP_THRESHOLD);

    s.client.get_attestation(&id);
    assert_eq!(s.attestation_ttl(id), BUMP_AMOUNT);
    assert!(s.list_ttl(&target, MILESTONE) < BUMP_THRESHOLD);

    s.client.get_milestone_attestations(&target, &MILESTONE);
    assert_eq!(s.list_ttl(&target, MILESTONE), BUMP_AMOUNT);
}
