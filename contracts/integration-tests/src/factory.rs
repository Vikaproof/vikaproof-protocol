//! The Project Factory with the real Site Registry, Attestation Registry and escrow Wasm.
//! See spec "Project Factory" and "Attestation Registry > Assignment rules".
extern crate std;

use attestation_registry::Error as RegistryError;
use project_escrow::{Config, Kind, MilestoneInput, ProjectEscrowClient};
use soroban_sdk::{testutils::Address as _, vec, Address, BytesN, Vec};

use crate::setup::{wasm, Setup, PAYEE_DELAY, READY_TIMEOUT};

fn schedule(s: &Setup) -> Vec<MilestoneInput> {
    vec![
        &s.env,
        MilestoneInput {
            kind: Kind::PhysicalWork,
            amount: 1_000,
            payee: Address::generate(&s.env),
            payout_ref: s.hash(3),
            ready_signer: Address::generate(&s.env),
            required_passes: 1,
            challenge_window: 259_200,
        },
    ]
}

#[test]
fn the_registry_assigns_inspectors_to_factory_projects_only() {
    let s = Setup::new();
    let owner = Address::generate(&s.env);
    let site_id = s.approved_site(&owner, 1);
    let escrow = s.factory.create_project(
        &owner,
        &s.token.address,
        &site_id,
        &schedule(&s),
        &s.hash(1),
    );
    let inspector = s.inspector();
    s.registry.assign(&escrow, &0, &inspector, &false);
    assert!(s.registry.get_assignment(&escrow, &0, &inspector).is_some());

    // The same escrow code, deployed and initialised outside the Factory.
    let outside = s.env.register(wasm("project_escrow").as_slice(), ());
    ProjectEscrowClient::new(&s.env, &outside).init(
        &Config {
            owner: owner.clone(),
            token: s.token.address.clone(),
            registry: s.registry.address.clone(),
            factory: s.factory.address.clone(),
            governance: s.governance.clone(),
            site_id: site_id.clone(),
            payee_delay: PAYEE_DELAY,
            ready_timeout: READY_TIMEOUT,
            paused: false,
        },
        &schedule(&s),
    );
    assert!(!s.factory.is_project(&outside));
    assert_eq!(
        s.registry
            .try_assign(&outside, &0, &inspector, &false)
            .err(),
        Some(Ok(RegistryError::UnknownProject))
    );
}

#[test]
fn a_project_names_the_factory_registry_and_site_it_was_created_with() {
    let s = Setup::new();
    let owner = Address::generate(&s.env);
    let site_id = s.approved_site(&owner, 1);
    let escrow = s.factory.create_project(
        &owner,
        &s.token.address,
        &site_id,
        &schedule(&s),
        &s.hash(1),
    );
    let config = ProjectEscrowClient::new(&s.env, &escrow).get_config();
    assert_eq!(config.factory, s.factory.address);
    assert_eq!(config.registry, s.registry.address);
    assert_eq!(config.site_id, site_id);
    assert_eq!(
        escrow,
        s.factory
            .project_address(&owner, &BytesN::from_array(&s.env, &[1; 32]))
    );
}
