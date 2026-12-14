//! The real Attestation Registry and Site Registry together: site checks go through
//! `assign` and `submit_attestation` with the Site Registry as the target and the site's
//! index as the milestone ID. See spec "Site Registry".
extern crate std;

use attestation_registry::{Error as RegistryError, Tier};
use site_registry::{Grade, SiteAttestation, Verdict};
use soroban_sdk::{testutils::Address as _, vec, Address, BytesN, Env, Vec};

use crate::setup::Setup;

const ASSIGNMENT_TTL: u64 = 604_800;

fn hash(env: &Env, byte: u8) -> BytesN<32> {
    BytesN::from_array(env, &[byte; 32])
}

/// Both registries initialised against each other, all auths mocked.
fn setup() -> Setup<'static> {
    let s = Setup::new();
    s.env.mock_all_auths();
    let governance = Address::generate(&s.env);
    let operator = Address::generate(&s.env);
    s.registry.init(
        &governance,
        &operator,
        &s.factory.address,
        &s.sites.address,
        &ASSIGNMENT_TTL,
    );
    s.sites.init(&governance, &operator, &s.registry.address);
    s
}

fn inspector(s: &Setup) -> Address {
    let inspector = Address::generate(&s.env);
    s.registry
        .register_inspector(&inspector, &Tier::Professional, &hash(&s.env, 50));
    inspector
}

fn submit(s: &Setup, inspector: &Address, index: u32, verdict: Verdict) -> u64 {
    s.registry.submit_attestation(
        inspector,
        &s.sites.address,
        &index,
        &verdict,
        &hash(&s.env, 51),
        &hash(&s.env, 52),
        &hash(&s.env, 53),
    )
}

fn check(s: &Setup, index: u32, verdict: Verdict) -> u64 {
    let inspector = inspector(s);
    s.registry
        .assign(&s.sites.address, &index, &inspector, &false);
    submit(s, &inspector, index, verdict)
}

#[test]
fn a_site_is_checked_graded_rejected_and_approved_after_new_documents() {
    let s = setup();
    let owner = Address::generate(&s.env);
    let site_id = s
        .sites
        .register_site(&owner, &hash(&s.env, 1), &hash(&s.env, 2));
    let index = s.sites.get_site(&site_id).index;

    let lawyer = check(&s, index, Verdict::Fail);
    let surveyor = check(&s, index, Verdict::Pass);
    assert_eq!(
        s.sites.get_site(&site_id).attestations,
        vec![
            &s.env,
            SiteAttestation {
                id: lawyer,
                verdict: Verdict::Fail
            },
            SiteAttestation {
                id: surveyor,
                verdict: Verdict::Pass
            },
        ]
    );
    // The registry holds the same records, under the Site Registry and the site's index.
    let attestation = s.registry.get_attestation(&lawyer).unwrap();
    assert_eq!(attestation.target, s.sites.address);
    assert_eq!(attestation.milestone_id, index);

    s.sites
        .record_grade(&site_id, &Grade::Rejected, &vec![&s.env, lawyer]);
    assert_eq!(s.sites.get_grade(&site_id), Some(Grade::Rejected));

    s.sites.update_documents(&site_id, &hash(&s.env, 3));
    let lawyer_again = check(&s, index, Verdict::Pass);
    s.sites
        .record_grade(&site_id, &Grade::Approved, &vec![&s.env, lawyer_again]);
    assert_eq!(s.sites.get_grade(&site_id), Some(Grade::Approved));
    assert!(s.sites.can_build(&site_id, &owner));
}

#[test]
fn the_owner_or_a_builder_cannot_be_assigned_to_inspect_their_site() {
    let s = setup();
    let owner = Address::generate(&s.env);
    let builder = Address::generate(&s.env);
    let site_id = s
        .sites
        .register_site(&owner, &hash(&s.env, 1), &hash(&s.env, 2));
    s.sites.add_builder(&site_id, &builder);
    for party in [&owner, &builder] {
        s.registry
            .register_inspector(party, &Tier::FieldAgent, &hash(&s.env, 50));
        assert_eq!(
            s.registry
                .try_assign(&s.sites.address, &0, party, &false)
                .err(),
            Some(Ok(RegistryError::ConflictOfInterest))
        );
    }

    // Once removed, the former builder is no longer a party.
    s.sites.remove_builder(&site_id, &builder);
    s.registry.assign(&s.sites.address, &0, &builder, &false);
}

#[test]
fn an_inspector_made_a_builder_after_assignment_cannot_submit() {
    let s = setup();
    let owner = Address::generate(&s.env);
    let site_id = s
        .sites
        .register_site(&owner, &hash(&s.env, 1), &hash(&s.env, 2));
    let inspector = inspector(&s);
    s.registry.assign(&s.sites.address, &0, &inspector, &false);

    s.sites.add_builder(&site_id, &inspector);
    assert_eq!(
        s.registry
            .try_submit_attestation(
                &inspector,
                &s.sites.address,
                &0,
                &Verdict::Pass,
                &hash(&s.env, 51),
                &hash(&s.env, 52),
                &hash(&s.env, 53),
            )
            .err(),
        Some(Ok(RegistryError::ConflictOfInterest))
    );
    assert_eq!(s.sites.get_site(&site_id).attestations.len(), 0);
}

#[test]
fn assigning_to_an_unknown_site_index_aborts() {
    let s = setup();
    s.sites.register_site(
        &Address::generate(&s.env),
        &hash(&s.env, 1),
        &hash(&s.env, 2),
    );
    let inspector = inspector(&s);
    // get_parties fails with SiteNotFound, which aborts `assign`.
    assert!(s
        .registry
        .try_assign(&s.sites.address, &1, &inspector, &false)
        .is_err());
    assert_eq!(
        s.registry.get_assignment(&s.sites.address, &1, &inspector),
        None
    );
}

#[test]
fn each_site_receives_only_the_attestations_sent_to_its_index() {
    let s = setup();
    let ids: std::vec::Vec<BytesN<32>> = (0..3u8)
        .map(|i| {
            s.sites.register_site(
                &Address::generate(&s.env),
                &hash(&s.env, i + 1),
                &hash(&s.env, 9),
            )
        })
        .collect();
    let sent: std::vec::Vec<u64> = [2u32, 0, 2]
        .iter()
        .map(|&index| check(&s, index, Verdict::Pass))
        .collect();

    let recorded = |site: &BytesN<32>| -> Vec<u64> {
        let mut out = Vec::new(&s.env);
        for a in s.sites.get_site(site).attestations.iter() {
            out.push_back(a.id);
        }
        out
    };
    assert_eq!(recorded(&ids[0]), vec![&s.env, sent[1]]);
    assert_eq!(recorded(&ids[1]), Vec::new(&s.env));
    assert_eq!(recorded(&ids[2]), vec![&s.env, sent[0], sent[2]]);
}
