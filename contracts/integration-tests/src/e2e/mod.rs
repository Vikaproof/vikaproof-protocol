//! End-to-end scenarios across every real contract: the Project Factory deploying the
//! release escrow Wasm, the Attestation Registry, the Site Registry and a Stellar Asset
//! Contract token. After every money-moving step the harness checks the balance of
//! every tracked address against what that step should have moved, the total supply,
//! and each escrow's conservation rule (I-3).
//!
//! Scenarios 1, 3 and 6 also record every event from every contract, in order, and
//! compare it with the fixtures in `sdk/fixtures/` (see `fixtures.rs`).
extern crate std;

mod fixtures;
mod scenarios;

use core::cell::{Cell, RefCell};
use std::{
    string::{String, ToString},
    vec::Vec as StdVec,
};

use attestation_registry::{Error as RegistryError, Verdict};
use project_escrow::{MilestoneInput, ProjectEscrowClient, State};
use soroban_sdk::{
    testutils::{Address as _, Events as _, Ledger as _, MockAuth, MockAuthInvoke},
    Address, BytesN, IntoVal, Val, Vec,
};

use soroban_sdk::xdr::{ContractEventBody, ScAddress};

use crate::setup::Setup;

/// One whole token with 7 decimals, as for USDC on Stellar.
pub const UNIT: i128 = 10_000_000;
/// Challenge window used by every scenario milestone: 72 hours.
pub const WINDOW: u64 = 259_200;

/// States whose milestones hold money in the escrow (I-3).
const ACTIVE: [State; 5] = [
    State::Funded,
    State::Ready,
    State::InReview,
    State::Challenged,
    State::Approved,
];

/// A project created through the real Factory.
pub struct Project<'a> {
    pub id: Address,
    pub escrow: ProjectEscrowClient<'a>,
    pub owner: Address,
    /// Milestones created so far (`init` plus every `add_milestones`).
    pub count: Cell<u32>,
}

/// The protocol plus the bookkeeping the scenarios check against.
pub struct World<'a> {
    pub s: Setup<'a>,
    /// Every address whose balance is checked, with the balance it should have.
    expected: RefCell<StdVec<(Address, i128)>>,
    /// Escrows whose conservation rule is checked after every money-moving step.
    escrows: RefCell<StdVec<(Address, u32)>>,
    minted: Cell<i128>,
    next_salt: Cell<u8>,
    next_boundary: Cell<u8>,
    /// Ordered events of every contract, when recording a fixture.
    recording: Cell<bool>,
    events: RefCell<StdVec<serde_json::Value>>,
    roles: RefCell<StdVec<(String, Address)>>,
}

impl<'a> World<'a> {
    pub fn new() -> Self {
        let s = Setup::new();
        let w = World {
            s,
            expected: RefCell::new(StdVec::new()),
            escrows: RefCell::new(StdVec::new()),
            minted: Cell::new(0),
            next_salt: Cell::new(1),
            next_boundary: Cell::new(1),
            recording: Cell::new(false),
            events: RefCell::new(StdVec::new()),
            roles: RefCell::new(StdVec::new()),
        };
        w.role("factory", &w.s.factory.address.clone());
        w.role("registry", &w.s.registry.address.clone());
        w.role("sites", &w.s.sites.address.clone());
        w.role("token", &w.s.token.address.clone());
        w.role("governance", &w.s.governance.clone());
        w
    }

    pub fn env(&self) -> &soroban_sdk::Env {
        &self.s.env
    }

    /// A new address with a role name (used in fixtures), tracked with balance 0.
    pub fn actor(&self, role: &str) -> Address {
        let a = Address::generate(self.env());
        self.role(role, &a);
        self.track(&a);
        a
    }

    fn role(&self, name: &str, a: &Address) {
        self.roles.borrow_mut().push((name.into(), a.clone()));
    }

    fn track(&self, a: &Address) {
        let mut e = self.expected.borrow_mut();
        if !e.iter().any(|(x, _)| x == a) {
            e.push((a.clone(), 0));
        }
    }

    fn expect(&self, a: &Address, delta: i128) {
        self.track(a);
        let mut e = self.expected.borrow_mut();
        let entry = e.iter_mut().find(|(x, _)| x == a).unwrap();
        entry.1 += delta;
    }

    pub fn mint(&self, to: &Address, amount: i128) {
        self.s.mint(to, amount);
        self.rec("mint");
        self.expect(to, amount);
        self.minted.set(self.minted.get() + amount);
        self.check();
    }

    pub fn now(&self) -> u64 {
        self.env().ledger().timestamp()
    }

    pub fn set_now(&self, t: u64) {
        self.env().ledger().set_timestamp(t);
    }

    pub fn hash(&self, byte: u8) -> BytesN<32> {
        self.s.hash(byte)
    }

    // ------------------------------------------------------------ recording

    pub fn start_recording(&self) {
        self.recording.set(true);
        self.events.borrow_mut().clear();
    }

    /// Records the events of the last top-level call under `step`. Call it straight after
    /// the call, before any read (a read replaces the last invocation).
    pub fn rec(&self, step: &str) {
        if !self.recording.get() {
            return;
        }
        let all = self.env().events().all();
        for event in all.events() {
            let contract = event
                .contract_id
                .as_ref()
                .map(|id| self.role_of_strkey(&ScAddress::Contract(id.clone()).to_string()))
                .unwrap_or_default();
            let ContractEventBody::V0(body) = &event.body;
            self.events.borrow_mut().push(serde_json::json!({
                "step": step,
                "contract": contract,
                "topics": serde_json::to_value(&body.topics).unwrap(),
                "data": serde_json::to_value(&body.data).unwrap(),
            }));
        }
    }

    fn role_of(&self, a: &Address) -> String {
        self.role_of_strkey(&strkey(a))
    }

    fn role_of_strkey(&self, key: &str) -> String {
        self.roles
            .borrow()
            .iter()
            .find(|(_, x)| strkey(x) == key)
            .map(|(name, _)| name.clone())
            .unwrap_or_else(|| key.into())
    }

    /// The recorded fixture: every named address, then every event in order.
    pub fn fixture(&self, scenario: &str) -> serde_json::Value {
        let mut addresses = serde_json::Map::new();
        for (name, a) in self.roles.borrow().iter() {
            addresses.insert(name.clone(), strkey(a).into());
        }
        serde_json::json!({
            "scenario": scenario,
            "addresses": addresses,
            "events": *self.events.borrow(),
        })
    }

    // ------------------------------------------------------------ sites and inspectors

    /// A registered site for `owner`, checked with one Pass and graded Approved.
    pub fn approved_site(&self, owner: &Address) -> BytesN<32> {
        let boundary = self.next_boundary.get();
        self.next_boundary.set(boundary + 1);
        let site_id = self
            .s
            .sites
            .register_site(owner, &self.hash(boundary), &self.hash(9));
        self.rec("register_site");
        let index = self.s.sites.get_site(&site_id).index;
        let pass = self.check_target(&self.s.sites.address.clone(), index, Verdict::Pass);
        self.s.sites.record_grade(
            &site_id,
            &site_registry::Grade::Approved,
            &soroban_sdk::vec![self.env(), pass],
        );
        self.rec("record_grade");
        site_id
    }

    /// A new active inspector.
    pub fn inspector(&self, role: &str) -> Address {
        let inspector = Address::generate(self.env());
        self.role(role, &inspector);
        self.s.registry.register_inspector(
            &inspector,
            &attestation_registry::Tier::Professional,
            &self.hash(50),
        );
        self.rec("register_inspector");
        inspector
    }

    pub fn assign(&self, target: &Address, id: u32, inspector: &Address, is_recheck: bool) {
        self.s.registry.assign(target, &id, inspector, &is_recheck);
        self.rec("assign");
    }

    pub fn try_assign(
        &self,
        target: &Address,
        id: u32,
        inspector: &Address,
    ) -> Result<(), RegistryError> {
        match self.s.registry.try_assign(target, &id, inspector, &false) {
            Ok(_) => Ok(()),
            Err(Ok(e)) => Err(e),
            Err(Err(e)) => panic!("assign aborted: {e:?}"),
        }
    }

    pub fn submit(&self, inspector: &Address, target: &Address, id: u32, verdict: Verdict) -> u64 {
        let attestation_id = self.s.submit(inspector, target, id, verdict);
        self.rec("submit_attestation");
        attestation_id
    }

    pub fn try_submit(
        &self,
        inspector: &Address,
        target: &Address,
        id: u32,
    ) -> Result<u64, RegistryError> {
        let h = self.hash(51);
        match self.s.registry.try_submit_attestation(
            inspector,
            target,
            &id,
            &Verdict::Pass,
            &h,
            &self.hash(52),
            &self.hash(53),
        ) {
            Ok(r) => Ok(r.unwrap()),
            Err(Ok(e)) => Err(e),
            Err(Err(e)) => panic!("submit aborted: {e:?}"),
        }
    }

    /// A new inspector is assigned to `(target, id)` and submits `verdict`. Returns the
    /// attestation ID.
    fn check_target(&self, target: &Address, id: u32, verdict: Verdict) -> u64 {
        let name = if id == 0 {
            String::from("site_inspector")
        } else {
            std::format!("site{id}_inspector")
        };
        let inspector = self.inspector(&name);
        self.assign(target, id, &inspector, false);
        self.submit(&inspector, target, id, verdict)
    }

    /// `m<id>_inspector_<k>`: the k-th inspector on milestone `id` of `p`, prefixed with the
    /// project's name when it isn't the only `escrow`.
    fn inspector_name(&self, p: &Project, id: u32) -> String {
        let project = self.role_of(&p.id);
        let prefix = if project == "escrow" {
            String::new()
        } else {
            std::format!("{project}_")
        };
        let stem = std::format!("{prefix}m{id}_inspector_");
        let k = self
            .roles
            .borrow()
            .iter()
            .filter(|(name, _)| name.starts_with(&stem))
            .count()
            + 1;
        std::format!("{stem}{k}")
    }

    /// A new inspector inspects milestone `id` of `p`. Returns the inspector.
    pub fn inspect(&self, p: &Project, id: u32, verdict: Verdict, is_recheck: bool) -> Address {
        let inspector = self.inspector(&self.inspector_name(p, id));
        self.assign(&p.id, id, &inspector, is_recheck);
        self.submit(&inspector, &p.id, id, verdict);
        inspector
    }

    // ------------------------------------------------------------ projects

    pub fn milestone(
        &self,
        amount: i128,
        payee: &Address,
        ready_signer: &Address,
    ) -> MilestoneInput {
        self.milestone_with(amount, payee, ready_signer, 1)
    }

    pub fn milestone_with(
        &self,
        amount: i128,
        payee: &Address,
        ready_signer: &Address,
        required_passes: u32,
    ) -> MilestoneInput {
        MilestoneInput {
            kind: project_escrow::Kind::PhysicalWork,
            amount,
            payee: payee.clone(),
            payout_ref: self.hash(amount as u8 ^ 0x5a),
            ready_signer: ready_signer.clone(),
            required_passes,
            challenge_window: WINDOW,
        }
    }

    pub fn create(
        &self,
        role: &str,
        owner: &Address,
        site_id: &BytesN<32>,
        milestones: &[MilestoneInput],
    ) -> Project<'a> {
        let salt = self.next_salt.get();
        self.next_salt.set(salt + 1);
        let mut inputs = Vec::new(self.env());
        for m in milestones {
            inputs.push_back(m.clone());
        }
        let id = self.s.factory.create_project(
            owner,
            &self.s.token.address,
            site_id,
            &inputs,
            &self.hash(salt),
        );
        self.rec("create_project");
        self.role(role, &id);
        self.track(&id);
        self.escrows
            .borrow_mut()
            .push((id.clone(), milestones.len() as u32));
        Project {
            escrow: ProjectEscrowClient::new(self.env(), &id),
            id,
            owner: owner.clone(),
            count: Cell::new(milestones.len() as u32),
        }
    }

    pub fn try_create(
        &self,
        owner: &Address,
        site_id: &BytesN<32>,
        milestones: &[MilestoneInput],
    ) -> Result<Address, project_factory::Error> {
        let salt = self.next_salt.get();
        self.next_salt.set(salt + 1);
        let mut inputs = Vec::new(self.env());
        for m in milestones {
            inputs.push_back(m.clone());
        }
        match self.s.factory.try_create_project(
            owner,
            &self.s.token.address,
            site_id,
            &inputs,
            &self.hash(salt),
        ) {
            Ok(r) => Ok(r.unwrap()),
            Err(Ok(e)) => Err(e),
            Err(Err(e)) => panic!("create_project aborted: {e:?}"),
        }
    }

    pub fn amount(&self, p: &Project, id: u32) -> i128 {
        p.escrow.get_milestone(&id).input.amount
    }

    pub fn state(&self, p: &Project, id: u32) -> State {
        p.escrow.get_milestone(&id).state
    }

    fn ids(&self, ids: &[u32]) -> Vec<u32> {
        let mut v = Vec::new(self.env());
        for id in ids {
            v.push_back(*id);
        }
        v
    }

    // ------------------------------------------------------------ escrow steps

    pub fn fund(&self, p: &Project, ids: &[u32]) {
        p.escrow.fund(&self.ids(ids));
        self.rec("fund");
        let total: i128 = ids.iter().map(|&id| self.amount(p, id)).sum();
        self.expect(&p.owner, -total);
        self.expect(&p.id, total);
        self.check();
    }

    pub fn refund(&self, p: &Project, ids: &[u32]) {
        let total: i128 = ids.iter().map(|&id| self.amount(p, id)).sum();
        p.escrow.refund(&self.ids(ids));
        self.rec("refund");
        self.expect(&p.owner, total);
        self.expect(&p.id, -total);
        self.check();
    }

    pub fn release(&self, p: &Project, id: u32) {
        let m = p.escrow.get_milestone(&id);
        p.escrow.release(&id);
        self.rec("release");
        self.expect(&m.input.payee, m.input.amount);
        self.expect(&p.id, -m.input.amount);
        self.check();
        assert_eq!(self.state(p, id), State::Released);
    }

    pub fn try_release(&self, p: &Project, id: u32) -> Result<(), project_escrow::Error> {
        let r = escrow_result(p.escrow.try_release(&id));
        self.rec("release (failed)");
        self.check();
        r
    }

    pub fn try_refund(&self, p: &Project, ids: &[u32]) -> Result<(), project_escrow::Error> {
        let r = escrow_result(p.escrow.try_refund(&self.ids(ids)));
        self.check();
        r
    }

    pub fn try_fund(&self, p: &Project, ids: &[u32]) -> Result<(), project_escrow::Error> {
        let r = escrow_result(p.escrow.try_fund(&self.ids(ids)));
        self.check();
        r
    }

    pub fn mark_ready(&self, p: &Project, id: u32) {
        p.escrow.mark_ready(&id);
        self.rec("mark_ready");
        assert_eq!(self.state(p, id), State::Ready);
    }

    pub fn add_milestones(&self, p: &Project, milestones: &[MilestoneInput]) {
        let mut inputs = Vec::new(self.env());
        for m in milestones {
            inputs.push_back(m.clone());
        }
        p.escrow.add_milestones(&inputs);
        self.rec("add_milestones");
        p.count.set(p.count.get() + milestones.len() as u32);
        let mut escrows = self.escrows.borrow_mut();
        escrows.iter_mut().find(|(e, _)| *e == p.id).unwrap().1 = p.count.get();
    }

    /// Moves the clock to the end of milestone `id`'s challenge window.
    pub fn close_window(&self, p: &Project, id: u32) {
        let m = p.escrow.get_milestone(&id);
        assert_eq!(m.state, State::InReview);
        let end = m.review_started_at + m.input.challenge_window;
        self.set_now(end - 1);
        assert_eq!(
            self.try_release(p, id),
            Err(project_escrow::Error::WindowOpen)
        );
        self.set_now(end);
    }

    /// Signs the next call to `contract.fn_name(args)` as exactly `signers`.
    pub fn sign(
        &self,
        contract: &Address,
        fn_name: &str,
        args: soroban_sdk::Vec<Val>,
        signers: &[&Address],
    ) {
        let invoke = MockAuthInvoke {
            contract,
            fn_name,
            args,
            sub_invokes: &[],
        };
        let auths: StdVec<MockAuth> = signers
            .iter()
            .map(|a| MockAuth {
                address: a,
                invoke: &invoke,
            })
            .collect();
        self.env().mock_auths(&auths);
    }

    /// Goes back to mocking every signature.
    pub fn sign_all(&self) {
        self.env().mock_all_auths();
    }

    pub fn propose_args(
        &self,
        id: u32,
        payee: &Address,
        payout_ref: &BytesN<32>,
    ) -> soroban_sdk::Vec<Val> {
        (id, payee.clone(), payout_ref.clone()).into_val(self.env())
    }

    // ------------------------------------------------------------ checks

    /// Every tracked balance equals what the scenario's steps moved, nothing was created
    /// or lost, and each escrow holds exactly its active milestones' amounts (I-3).
    pub fn check(&self) {
        let token = &self.s.token;
        let mut total = 0;
        for (a, expected) in self.expected.borrow().iter() {
            let actual = token.balance(a);
            assert_eq!(actual, *expected, "balance of {}", self.role_of(a));
            total += actual;
        }
        assert_eq!(total, self.minted.get(), "tokens created or lost");
        for (escrow, count) in self.escrows.borrow().iter() {
            let client = ProjectEscrowClient::new(self.env(), escrow);
            let active: i128 = (0..*count)
                .map(|id| client.get_milestone(&id))
                .filter(|m| ACTIVE.contains(&m.state))
                .map(|m| m.input.amount)
                .sum();
            assert_eq!(
                token.balance(escrow),
                active,
                "I-3 for {}",
                self.role_of(escrow)
            );
        }
    }
}

/// The address in strkey form (`G...` or `C...`).
pub fn strkey(a: &Address) -> String {
    ScAddress::from(a).to_string()
}

/// Collapses an escrow `try_*` result, panicking on aborts (failed auth).
pub fn escrow_result<T, C: core::fmt::Debug, I: core::fmt::Debug>(
    r: Result<Result<T, C>, Result<project_escrow::Error, I>>,
) -> Result<(), project_escrow::Error> {
    match r {
        Ok(_) => Ok(()),
        Err(Ok(e)) => Err(e),
        Err(Err(e)) => panic!("aborted: {e:?}"),
    }
}

/// Asserts a `try_*` call aborted with a host error (failed auth), not a contract error.
pub fn assert_aborted<T: core::fmt::Debug, C: core::fmt::Debug, E: core::fmt::Debug>(
    r: Result<Result<T, C>, Result<E, soroban_sdk::InvokeError>>,
) {
    assert!(
        matches!(r, Err(Err(soroban_sdk::InvokeError::Abort))),
        "expected an aborted call, got {r:?}"
    );
}
