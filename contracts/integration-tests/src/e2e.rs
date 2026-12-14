//! One project through every real contract: site check, project creation, funding,
//! inspection, the challenge window and release, with balances checked at each step.
//! See spec "Core flows".
extern crate std;

use project_escrow::{Error as EscrowError, Kind, MilestoneInput, ProjectEscrowClient, State};
use site_registry::Verdict;
use soroban_sdk::{
    testutils::{Address as _, Ledger as _},
    vec, Address,
};

use crate::setup::Setup;

const UNIT: i128 = 10_000_000;
const AMOUNT: i128 = 1_500 * UNIT;
const WINDOW: u64 = 259_200;

#[test]
fn a_milestone_goes_from_site_check_to_release() {
    let s = Setup::new();
    let owner = Address::generate(&s.env);
    let payee = Address::generate(&s.env);
    let contractor = Address::generate(&s.env);
    s.mint(&owner, 2 * AMOUNT);

    let site_id = s.approved_site(&owner, 1);
    let escrow_id = s.factory.create_project(
        &owner,
        &s.token.address,
        &site_id,
        &vec![
            &s.env,
            MilestoneInput {
                kind: Kind::Delivery,
                amount: AMOUNT,
                payee: payee.clone(),
                payout_ref: s.hash(3),
                ready_signer: contractor.clone(),
                required_passes: 1,
                challenge_window: WINDOW,
            },
        ],
        &s.hash(1),
    );
    let escrow = ProjectEscrowClient::new(&s.env, &escrow_id);
    assert_eq!(s.token.balance(&escrow_id), 0);

    escrow.fund(&vec![&s.env, 0u32]);
    assert_eq!(s.token.balance(&owner), AMOUNT);
    assert_eq!(s.token.balance(&escrow_id), AMOUNT);

    escrow.mark_ready(&0);
    assert_eq!(escrow.get_milestone(&0).state, State::Ready);

    let attestation = s.check(&escrow_id, 0, Verdict::Pass);
    let milestone = escrow.get_milestone(&0);
    assert_eq!(milestone.state, State::InReview);
    assert_eq!(milestone.review_started_at, s.env.ledger().timestamp());
    assert_eq!(
        s.registry.get_milestone_attestations(&escrow_id, &0),
        vec![&s.env, attestation]
    );

    let window_ends_at = milestone.review_started_at + WINDOW;
    s.env.ledger().set_timestamp(window_ends_at - 1);
    assert_eq!(
        escrow.try_release(&0).err(),
        Some(Ok(EscrowError::WindowOpen))
    );
    assert_eq!(s.token.balance(&escrow_id), AMOUNT);

    s.env.ledger().set_timestamp(window_ends_at);
    escrow.release(&0);
    assert_eq!(escrow.get_milestone(&0).state, State::Released);
    assert_eq!(s.token.balance(&payee), AMOUNT);
    assert_eq!(s.token.balance(&escrow_id), 0);
    assert_eq!(s.token.balance(&owner), AMOUNT);
    assert_eq!(s.token.balance(&contractor), 0);
}
