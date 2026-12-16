//! The scenarios. Each runs on the real contracts through `World`, which checks balances,
//! total supply and I-3 after every money-moving step.
extern crate std;

use attestation_registry::{Error as RegistryError, Verdict};
use project_escrow::{Error as EscrowError, State};
use project_factory::Error as FactoryError;
use site_registry::Grade;
use soroban_sdk::{testutils::IssuerFlags, token::StellarAssetClient, vec};

use super::{assert_aborted, escrow_result, Project, World, UNIT};
use crate::setup::{PAYEE_DELAY, READY_TIMEOUT};

const A0: i128 = 1_500 * UNIT;
const A1: i128 = 4_000 * UNIT;
const A2: i128 = 250 * UNIT;

/// Scenario 1. Also recorded as the `happy_path` fixture.
pub fn happy_path_two_inspectors(w: &World) {
    let owner = w.actor("owner");
    let payee = w.actor("payee");
    let contractor = w.actor("contractor");
    w.mint(&owner, 2 * A1);
    let site = w.approved_site(&owner);
    let p = w.create(
        "escrow",
        &owner,
        &site,
        &[w.milestone_with(A1, &payee, &contractor, 2)],
    );

    w.fund(&p, &[0]);
    w.mark_ready(&p, 0);
    let first = w.inspect(&p, 0, Verdict::Pass, false);
    assert_eq!(w.state(&p, 0), State::Ready, "one pass of two");
    let second = w.inspect(&p, 0, Verdict::Pass, false);
    assert_eq!(w.state(&p, 0), State::InReview);
    assert_eq!(
        p.escrow.get_milestone(&0).passed_by,
        vec![w.env(), first.clone(), second.clone()]
    );
    for inspector in [&first, &second] {
        assert_eq!(w.s.registry.get_inspector(inspector).jobs_done, 1);
    }

    w.close_window(&p, 0);
    w.release(&p, 0);
    assert_eq!(w.s.token.balance(&payee), A1);
    assert_eq!(w.s.token.balance(&owner), A1);
}

#[test]
fn scenario_1_happy_path_with_two_inspectors() {
    happy_path_two_inspectors(&World::new());
}

// ---------------------------------------------------------------- 2. refunds

fn project_with_three<'a>(
    w: &World<'a>,
) -> (Project<'a>, soroban_sdk::Address, soroban_sdk::Address) {
    let owner = w.actor("owner");
    let payee = w.actor("payee");
    let contractor = w.actor("contractor");
    w.mint(&owner, A0 + A1 + A2);
    let site = w.approved_site(&owner);
    let p = w.create(
        "escrow",
        &owner,
        &site,
        &[
            w.milestone(A0, &payee, &contractor),
            w.milestone(A1, &payee, &contractor),
            w.milestone(A2, &payee, &contractor),
        ],
    );
    (p, payee, contractor)
}

#[test]
fn scenario_2_refund_from_funded() {
    let w = World::new();
    let (p, _, _) = project_with_three(&w);
    w.fund(&p, &[0, 1, 2]);
    w.refund(&p, &[0, 2]);
    assert_eq!(w.state(&p, 0), State::Refunded);
    assert_eq!(w.state(&p, 1), State::Funded);
    assert_eq!(w.s.token.balance(&p.owner), A0 + A2);
    // A refunded milestone can't be refunded again.
    assert_eq!(w.try_refund(&p, &[0]), Err(EscrowError::WrongState));
}

#[test]
fn scenario_2_refund_from_ready_only_after_the_timeout() {
    let w = World::new();
    let (p, _, _) = project_with_three(&w);
    w.fund(&p, &[1]);
    w.mark_ready(&p, 1);
    let ready_at = p.escrow.get_milestone(&1).ready_at;
    w.set_now(ready_at + READY_TIMEOUT - 1);
    assert_eq!(w.try_refund(&p, &[1]), Err(EscrowError::DelayNotElapsed));
    w.set_now(ready_at + READY_TIMEOUT);
    w.refund(&p, &[1]);
    assert_eq!(w.state(&p, 1), State::Refunded);
}

#[test]
fn scenario_2_refunds_work_while_the_factory_and_the_escrow_are_paused() {
    let w = World::new();
    let (p, _, _) = project_with_three(&w);
    w.fund(&p, &[0, 1]);
    w.mark_ready(&p, 1);

    w.s.factory.pause();
    p.escrow.pause();
    assert_eq!(w.try_fund(&p, &[2]), Err(EscrowError::Paused));
    w.refund(&p, &[0]);
    w.set_now(p.escrow.get_milestone(&1).ready_at + READY_TIMEOUT);
    w.refund(&p, &[1]);

    // Only the escrow's flag left: still paused for funding.
    w.s.factory.unpause();
    assert_eq!(w.try_fund(&p, &[2]), Err(EscrowError::Paused));
    p.escrow.unpause();
    w.fund(&p, &[2]);
}

// ---------------------------------------------------------------- 3. challenge

/// Scenario 3. Also recorded as the `challenge` fixture. Milestone 0: challenged, a
/// re-check passes, released. Milestone 1: challenged, a re-check fails, back to Ready
/// with a new timeout, a new inspection passes, released.
pub fn challenge_then_recheck(w: &World) {
    let owner = w.actor("owner");
    let payee = w.actor("payee");
    let contractor = w.actor("contractor");
    w.mint(&owner, A0 + A1);
    let site = w.approved_site(&owner);
    let p = w.create(
        "escrow",
        &owner,
        &site,
        &[
            w.milestone(A0, &payee, &contractor),
            w.milestone(A1, &payee, &contractor),
        ],
    );
    w.fund(&p, &[0, 1]);
    for id in [0, 1] {
        w.mark_ready(&p, id);
        w.inspect(&p, id, Verdict::Pass, false);
        p.escrow.challenge(&id, &w.hash(77));
        w.rec("challenge");
        assert_eq!(w.state(&p, id), State::Challenged);
    }
    // Challenged can't be released, even after the window.
    w.set_now(w.now() + super::WINDOW);
    assert_eq!(w.try_release(&p, 0), Err(EscrowError::WrongState));

    w.inspect(&p, 0, Verdict::Pass, true);
    assert_eq!(w.state(&p, 0), State::Approved);
    w.release(&p, 0);

    w.inspect(&p, 1, Verdict::Fail, true);
    let m = p.escrow.get_milestone(&1);
    assert_eq!(m.state, State::Ready);
    assert_eq!(
        m.ready_at,
        w.now(),
        "the failed re-check restarts the timeout"
    );
    assert_eq!(m.passed_by.len(), 0);
    w.set_now(m.ready_at + READY_TIMEOUT - 1);
    assert_eq!(w.try_refund(&p, &[1]), Err(EscrowError::DelayNotElapsed));

    w.inspect(&p, 1, Verdict::Pass, false);
    w.close_window(&p, 1);
    w.release(&p, 1);
    assert_eq!(w.s.token.balance(&payee), A0 + A1);
}

#[test]
fn scenario_3_challenge_then_recheck_pass_or_fail() {
    challenge_then_recheck(&World::new());
}

// ---------------------------------------------------------------- 4. random re-check

#[test]
fn scenario_4_a_failed_random_recheck_in_review_blocks_release_until_it_passes_again() {
    let w = World::new();
    let (p, payee, _) = project_with_three(&w);
    w.fund(&p, &[0]);
    w.mark_ready(&p, 0);
    w.inspect(&p, 0, Verdict::Pass, false);
    assert_eq!(w.state(&p, 0), State::InReview);

    w.inspect(&p, 0, Verdict::Fail, true);
    assert_eq!(w.state(&p, 0), State::Ready);
    w.set_now(w.now() + super::WINDOW);
    assert_eq!(w.try_release(&p, 0), Err(EscrowError::WrongState));

    w.inspect(&p, 0, Verdict::Pass, false);
    w.close_window(&p, 0);
    w.release(&p, 0);
    assert_eq!(w.s.token.balance(&payee), A0);
}

// ---------------------------------------------------------------- 5. payee changes

#[test]
fn scenario_5_owner_alone_changes_the_payee_in_funded() {
    let w = World::new();
    let (p, old, _) = project_with_three(&w);
    let new = w.actor("new_payee");
    w.fund(&p, &[0]);
    let r = w.hash(31);
    w.sign(
        &p.id,
        "propose_payee",
        w.propose_args(0, &new, &r),
        &[&p.owner],
    );
    p.escrow.propose_payee(&0, &new, &r);
    w.sign_all();
    let effective_at = w.now() + PAYEE_DELAY;
    w.set_now(effective_at - 1);
    assert_eq!(
        escrow_result(p.escrow.try_execute_payee(&0)),
        Err(EscrowError::DelayNotElapsed)
    );
    w.set_now(effective_at);
    p.escrow.execute_payee(&0);
    assert_eq!(p.escrow.get_milestone(&0).input.payee, new);

    w.mark_ready(&p, 0);
    w.inspect(&p, 0, Verdict::Pass, false);
    w.close_window(&p, 0);
    w.release(&p, 0);
    assert_eq!(w.s.token.balance(&new), A0);
    assert_eq!(w.s.token.balance(&old), 0);
}

#[test]
fn scenario_5_from_ready_the_payee_must_co_sign() {
    let w = World::new();
    let (p, old, _) = project_with_three(&w);
    let new = w.actor("new_payee");
    w.fund(&p, &[0]);
    w.mark_ready(&p, 0);
    let r = w.hash(31);
    let args = w.propose_args(0, &new, &r);

    w.sign(&p.id, "propose_payee", args.clone(), &[&p.owner]);
    assert_aborted(p.escrow.try_propose_payee(&0, &new, &r));
    w.sign(&p.id, "propose_payee", args.clone(), &[&old]);
    assert_aborted(p.escrow.try_propose_payee(&0, &new, &r));
    assert!(p.escrow.get_pending_payee(&0).is_none());

    w.sign(&p.id, "propose_payee", args, &[&p.owner, &old]);
    p.escrow.propose_payee(&0, &new, &r);
    w.sign_all();
    w.set_now(w.now() + PAYEE_DELAY);
    p.escrow.execute_payee(&0);

    w.inspect(&p, 0, Verdict::Pass, false);
    w.close_window(&p, 0);
    w.release(&p, 0);
    assert_eq!(w.s.token.balance(&new), A0);
    assert_eq!(w.s.token.balance(&old), 0);
}

#[test]
fn scenario_5_an_owner_only_change_from_funded_cannot_land_once_the_work_is_ready() {
    let w = World::new();
    let (p, old, _) = project_with_three(&w);
    let new = w.actor("new_payee");
    w.fund(&p, &[0]);
    let r = w.hash(31);
    w.sign(
        &p.id,
        "propose_payee",
        w.propose_args(0, &new, &r),
        &[&p.owner],
    );
    p.escrow.propose_payee(&0, &new, &r);
    w.sign_all();
    w.mark_ready(&p, 0);
    w.set_now(w.now() + PAYEE_DELAY);
    assert_eq!(
        escrow_result(p.escrow.try_execute_payee(&0)),
        Err(EscrowError::PayeeConsentRequired)
    );
    // The payee can cancel it; the work is paid to them.
    p.escrow.cancel_payee(&0, &old);
    w.inspect(&p, 0, Verdict::Pass, false);
    w.close_window(&p, 0);
    w.release(&p, 0);
    assert_eq!(w.s.token.balance(&old), A0);
    assert_eq!(w.s.token.balance(&new), 0);
}

#[test]
fn scenario_5_an_owner_who_is_the_payee_signs_once() {
    let w = World::new();
    let owner = w.actor("owner");
    let contractor = w.actor("contractor");
    let new = w.actor("new_payee");
    w.mint(&owner, A0);
    let site = w.approved_site(&owner);
    let p = w.create(
        "escrow",
        &owner,
        &site,
        &[w.milestone(A0, &owner, &contractor)],
    );
    w.fund(&p, &[0]);
    w.mark_ready(&p, 0);
    let r = w.hash(31);
    w.sign(
        &p.id,
        "propose_payee",
        w.propose_args(0, &new, &r),
        &[&owner],
    );
    p.escrow.propose_payee(&0, &new, &r);
    w.sign_all();
    assert!(p.escrow.get_pending_payee(&0).unwrap().payee_consented);
    w.set_now(w.now() + PAYEE_DELAY);
    p.escrow.execute_payee(&0);
    w.inspect(&p, 0, Verdict::Pass, false);
    w.close_window(&p, 0);
    w.release(&p, 0);
    assert_eq!(w.s.token.balance(&new), A0);
}

// ---------------------------------------------------------------- 6. unpayable payee

/// Scenario 6. Also recorded as the `unpayable_payee` fixture.
pub fn unpayable_payee(w: &World) {
    let owner = w.actor("owner");
    let payee = w.actor("payee");
    let contractor = w.actor("contractor");
    let new = w.actor("new_payee");
    w.mint(&owner, A0);
    w.mint(&payee, UNIT);
    let site = w.approved_site(&owner);
    let p = w.create(
        "escrow",
        &owner,
        &site,
        &[w.milestone(A0, &payee, &contractor)],
    );
    w.fund(&p, &[0]);
    w.mark_ready(&p, 0);
    w.inspect(&p, 0, Verdict::Pass, false);
    w.close_window(&p, 0);

    w.s.issuer.set_flag(IssuerFlags::RevocableFlag);
    StellarAssetClient::new(w.env(), &w.s.token.address).set_authorized(&payee, &false);
    w.rec("set_authorized");
    assert_eq!(w.try_release(&p, 0), Err(EscrowError::TransferFailed));
    assert_eq!(w.state(&p, 0), State::InReview);

    let r = w.hash(31);
    w.sign(
        &p.id,
        "propose_payee",
        w.propose_args(0, &new, &r),
        &[&owner, &payee],
    );
    p.escrow.propose_payee(&0, &new, &r);
    w.rec("propose_payee");
    w.sign_all();
    w.set_now(w.now() + PAYEE_DELAY);
    p.escrow.execute_payee(&0);
    w.rec("execute_payee");
    w.release(&p, 0);
    assert_eq!(w.s.token.balance(&new), A0);
    assert_eq!(w.s.token.balance(&payee), UNIT);
}

#[test]
fn scenario_6_a_blocked_payee_is_replaced_with_consent_and_the_release_goes_through() {
    unpayable_payee(&World::new());
}

// ---------------------------------------------------------------- 7. builders

#[test]
fn scenario_7_a_removed_builder_finishes_their_project_but_cannot_start_another() {
    let w = World::new();
    let owner = w.actor("site_owner");
    let builder = w.actor("builder");
    let payee = w.actor("payee");
    let contractor = w.actor("contractor");
    w.mint(&builder, A0 + A1);
    let site = w.approved_site(&owner);
    w.s.sites.add_builder(&site, &builder);

    let p = w.create(
        "escrow",
        &builder,
        &site,
        &[
            w.milestone(A0, &payee, &contractor),
            w.milestone(A1, &payee, &contractor),
        ],
    );
    w.fund(&p, &[0]);
    w.mark_ready(&p, 0);
    w.inspect(&p, 0, Verdict::Pass, false);
    w.close_window(&p, 0);
    w.release(&p, 0);

    w.s.sites.remove_builder(&site, &builder);
    assert_eq!(
        w.try_create(&builder, &site, &[w.milestone(A2, &payee, &contractor)]),
        Err(FactoryError::NotAuthorisedForSite)
    );

    w.fund(&p, &[1]);
    w.mark_ready(&p, 1);
    w.inspect(&p, 1, Verdict::Pass, false);
    w.close_window(&p, 1);
    w.release(&p, 1);
    assert_eq!(w.s.token.balance(&payee), A0 + A1);
}

// ---------------------------------------------------------------- 8. site downgrade

#[test]
fn scenario_8_a_downgraded_site_blocks_new_projects_but_not_existing_ones() {
    let w = World::new();
    let (p, payee, contractor) = project_with_three(&w);
    let site = p.escrow.get_config().site_id;
    w.fund(&p, &[0]);

    w.s.sites
        .record_grade(&site, &Grade::Rejected, &soroban_sdk::Vec::new(w.env()));
    assert_eq!(
        w.try_create(&p.owner, &site, &[w.milestone(A2, &payee, &contractor)]),
        Err(FactoryError::SiteRejected)
    );

    w.mark_ready(&p, 0);
    w.inspect(&p, 0, Verdict::Pass, false);
    w.close_window(&p, 0);
    w.release(&p, 0);
    w.fund(&p, &[1]);
    w.refund(&p, &[1]);
}

// ---------------------------------------------------------------- 9. conflicts

#[test]
fn scenario_9_parties_cannot_inspect_and_a_new_party_cannot_submit() {
    let w = World::new();
    let owner = w.actor("owner");
    let builder = w.actor("builder");
    let payee = w.actor("payee");
    let contractor = w.actor("contractor");
    let pending = w.actor("pending_payee");
    w.mint(&owner, A0 + A1);
    let site = w.approved_site(&owner);
    w.s.sites.add_builder(&site, &builder);
    let p = w.create(
        "escrow",
        &owner,
        &site,
        &[
            w.milestone(A0, &payee, &contractor),
            w.milestone(A1, &payee, &contractor),
        ],
    );
    w.fund(&p, &[0, 1]);
    p.escrow.propose_payee(&1, &pending, &w.hash(31));
    w.mark_ready(&p, 0);
    let index = w.s.sites.get_site(&site).index;

    for party in [&owner, &builder, &payee, &contractor, &pending] {
        w.s.registry.register_inspector(
            party,
            &attestation_registry::Tier::FieldAgent,
            &w.hash(50),
        );
    }
    for party in [&owner, &builder] {
        assert_eq!(
            w.try_assign(&w.s.sites.address, index, party),
            Err(RegistryError::ConflictOfInterest)
        );
    }
    for party in [&owner, &payee, &contractor, &pending] {
        assert_eq!(
            w.try_assign(&p.id, 0, party),
            Err(RegistryError::ConflictOfInterest)
        );
    }

    // Parties added after assignment: a new builder on the site, a pending payee on the
    // project. The submission is refused and the assignment stays unused.
    let site_inspector = w.inspector("site_inspector");
    let project_inspector = w.inspector("project_inspector");
    w.assign(&w.s.sites.address, index, &site_inspector, false);
    w.assign(&p.id, 0, &project_inspector, false);
    w.s.sites.add_builder(&site, &site_inspector);
    p.escrow.propose_payee(&1, &project_inspector, &w.hash(32));
    assert_eq!(
        w.try_submit(&site_inspector, &w.s.sites.address, index),
        Err(RegistryError::ConflictOfInterest)
    );
    assert_eq!(
        w.try_submit(&project_inspector, &p.id, 0),
        Err(RegistryError::ConflictOfInterest)
    );
    assert_eq!(w.state(&p, 0), State::Ready);
    assert!(
        !w.s.registry
            .get_assignment(&p.id, &0, &project_inspector)
            .unwrap()
            .used
    );
}

// ---------------------------------------------------------------- 10. growing schedule

#[test]
fn scenario_10_milestones_added_after_releases_are_funded_and_finished() {
    let w = World::new();
    let owner = w.actor("owner");
    let payee = w.actor("payee");
    let contractor = w.actor("contractor");
    w.mint(&owner, 2 * A0 + A1 + A2);
    let site = w.approved_site(&owner);
    let p = w.create(
        "escrow",
        &owner,
        &site,
        &[
            w.milestone(A0, &payee, &contractor),
            w.milestone(A2, &payee, &contractor),
        ],
    );
    w.fund(&p, &[0, 1]);
    for id in [0, 1] {
        w.mark_ready(&p, id);
        w.inspect(&p, id, Verdict::Pass, false);
        w.close_window(&p, id);
        w.release(&p, id);
    }

    w.add_milestones(
        &p,
        &[
            w.milestone(A1, &payee, &contractor),
            w.milestone(A0, &payee, &contractor),
        ],
    );
    assert_eq!(w.state(&p, 2), State::Draft);
    w.fund(&p, &[2, 3]);
    for id in [2, 3] {
        w.mark_ready(&p, id);
        w.inspect(&p, id, Verdict::Pass, false);
    }
    w.close_window(&p, 3);
    w.release(&p, 2);
    w.release(&p, 3);
    assert_eq!(w.s.token.balance(&payee), 2 * A0 + A1 + A2);
    assert_eq!(w.s.token.balance(&p.id), 0);
}

// ---------------------------------------------------------------- 11. two projects

#[test]
fn scenario_11_two_projects_on_one_token_keep_their_balances_apart() {
    let w = World::new();
    let alice = w.actor("owner_a");
    let bola = w.actor("owner_b");
    let payee = w.actor("shared_payee");
    let contractor = w.actor("contractor");
    w.mint(&alice, A0 + A1);
    w.mint(&bola, A1 + A2);
    let site_a = w.approved_site(&alice);
    let site_b = w.approved_site(&bola);
    let a = w.create(
        "escrow_a",
        &alice,
        &site_a,
        &[
            w.milestone(A0, &payee, &contractor),
            w.milestone(A1, &payee, &contractor),
        ],
    );
    let b = w.create(
        "escrow_b",
        &bola,
        &site_b,
        &[
            w.milestone(A1, &payee, &contractor),
            w.milestone(A2, &payee, &contractor),
        ],
    );
    assert_ne!(a.id, b.id);

    w.fund(&a, &[0, 1]);
    w.fund(&b, &[0]);
    assert_eq!(w.s.token.balance(&a.id), A0 + A1);
    assert_eq!(w.s.token.balance(&b.id), A1);

    w.mark_ready(&a, 0);
    w.mark_ready(&b, 0);
    w.inspect(&a, 0, Verdict::Pass, false);
    w.inspect(&b, 0, Verdict::Pass, false);
    w.close_window(&b, 0);
    w.release(&b, 0);
    assert_eq!(
        w.s.token.balance(&a.id),
        A0 + A1,
        "b's release leaves a alone"
    );
    assert_eq!(w.s.token.balance(&b.id), 0);

    w.release(&a, 0);
    w.refund(&a, &[1]);
    w.fund(&b, &[1]);
    assert_eq!(w.s.token.balance(&a.id), 0);
    assert_eq!(w.s.token.balance(&b.id), A2);
    assert_eq!(w.s.token.balance(&alice), A1);
    assert_eq!(w.s.token.balance(&payee), A0 + A1);

    // An assignment on one project's milestone doesn't carry over to the other's.
    let inspector = w.inspector("inspector_x");
    w.assign(&a.id, 1, &inspector, false);
    assert_eq!(
        w.try_submit(&inspector, &b.id, 1),
        Err(RegistryError::NotAssigned)
    );
}
