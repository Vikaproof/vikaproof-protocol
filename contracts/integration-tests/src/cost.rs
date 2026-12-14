//! Resource cost of the conflict-of-interest check at the schedule limit: a project with
//! `MAX_MILESTONES` milestones, each with its own payee and ready signer, so
//! `get_parties` returns 129 addresses (193 when every milestone also has a pending payee
//! change). Measures the real Attestation Registry and
//! Project Escrow, loaded from their release Wasm, so VM and Wasm costs are included.
//!
//! Also measures a site check on a site holding `MAX_BUILDERS` builders and
//! `MAX_SITE_ATTESTATIONS - 1` attestations, so the Site Registry's `get_parties` and
//! `on_attestation` read the largest `Site` entry they can.
//!
//! Run with `just cost` (builds the Wasm first). Fails if any resource is above half of
//! the mainnet per-transaction limit.
extern crate std;

use attestation_registry::{AttestationRegistryClient, Tier, Verdict};
use project_escrow::{Config, Kind, MilestoneInput, ProjectEscrowClient};
use site_registry::SiteRegistryClient;
use soroban_sdk::{
    contract, contractimpl,
    testutils::{
        cost_estimate::{
            InvocationResourceLimits, InvocationResources, NetworkInvocationResourceLimits,
        },
        Address as _, Ledger as _,
    },
    token::StellarAssetClient,
    Address, BytesN, Env, Vec,
};
use vikaproof_shared::interfaces::{EscrowInitClient, ProjectIndex};
use vikaproof_shared::limits::{MAX_BUILDERS, MAX_MILESTONES, MAX_SITE_ATTESTATIONS};
use vikaproof_shared::ttl::DAY_IN_LEDGERS;

const WASM_DIR: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../target/wasm32v1-none/release/"
);

/// Stand-in for the Project Factory, which isn't implemented yet.
#[contract]
pub struct CostFactory;

#[contractimpl]
impl CostFactory {
    pub fn init_escrow(env: Env, escrow: Address, config: Config, milestones: Vec<MilestoneInput>) {
        EscrowInitClient::new(&env, &escrow).init(&config, &milestones);
    }
}

#[contractimpl]
impl ProjectIndex for CostFactory {
    fn is_project(_env: Env, _escrow: Address) -> bool {
        true
    }
    fn is_paused(_env: Env) -> bool {
        false
    }
}

fn wasm(name: &str) -> std::vec::Vec<u8> {
    let path = std::format!("{WASM_DIR}{name}.wasm");
    std::fs::read(&path).unwrap_or_else(|_| panic!("{path} not found; run `just build` first"))
}

fn report(what: &str, r: &InvocationResources, limits: &InvocationResourceLimits) -> f64 {
    let footprint = r.disk_read_entries + r.memory_read_entries + r.write_entries;
    let rows = [
        ("instructions", r.instructions, limits.instructions),
        ("memory bytes", r.mem_bytes, limits.mem_bytes),
        (
            "footprint entries",
            footprint as i64,
            limits.ledger_entries as i64,
        ),
        (
            "write entries",
            r.write_entries as i64,
            limits.write_entries as i64,
        ),
        (
            "disk read bytes",
            r.disk_read_bytes as i64,
            limits.disk_read_bytes as i64,
        ),
        (
            "write bytes",
            r.write_bytes as i64,
            limits.write_bytes as i64,
        ),
        (
            "event bytes",
            r.contract_events_size_bytes as i64,
            limits.contract_events_size_bytes as i64,
        ),
    ];
    std::println!("\n{what}");
    let mut worst: f64 = 0.0;
    for (name, used, limit) in rows {
        let pct = used as f64 * 100.0 / limit as f64;
        worst = worst.max(pct);
        std::println!("  {name:<18} {used:>12} / {limit:>12}  {pct:>6.2}%");
    }
    std::println!(
        "  (read entries: {} memory + {} disk; persistent TTL extensions: {})",
        r.memory_read_entries,
        r.disk_read_entries,
        r.persistent_entry_rent_bumps
    );
    worst
}

#[test]
#[ignore = "needs the release Wasm; run with `just cost`"]
fn conflict_check_at_max_milestones_stays_under_half_of_mainnet_limits() {
    measure(false);
}

#[test]
#[ignore = "needs the release Wasm; run with `just cost`"]
fn conflict_check_with_every_milestone_pending_a_payee_change_stays_under_half() {
    measure(true);
}

/// Runs `assign` and `submit_attestation` on the last of `MAX_MILESTONES` milestones and
/// fails if either uses half of any mainnet limit. With `pending`, every milestone is
/// funded and has a pending payee change first.
fn measure(pending: bool) {
    std::println!(
        "\n=== {} ===",
        if pending {
            "every milestone with a pending payee change"
        } else {
            "no pending payee changes"
        }
    );
    let env = Env::default();
    env.mock_all_auths();
    let limits = InvocationResourceLimits::mainnet();

    let factory = env.register(CostFactory, ());
    let registry_id = env.register(wasm("attestation_registry").as_slice(), ());
    let escrow_id = env.register(wasm("project_escrow").as_slice(), ());
    let registry = AttestationRegistryClient::new(&env, &registry_id);
    let escrow = ProjectEscrowClient::new(&env, &escrow_id);

    let governance = Address::generate(&env);
    let owner = Address::generate(&env);
    let sac = env.register_stellar_asset_contract_v2(Address::generate(&env));
    StellarAssetClient::new(&env, &sac.address()).mint(&owner, &1_000_000_000);

    registry.init(
        &governance,
        &Address::generate(&env),
        &factory,
        &Address::generate(&env),
        &604_800,
    );
    let mut milestones = Vec::new(&env);
    for i in 0..MAX_MILESTONES {
        milestones.push_back(MilestoneInput {
            kind: Kind::PhysicalWork,
            amount: 1_000,
            payee: Address::generate(&env),
            payout_ref: BytesN::from_array(&env, &[i as u8 + 1; 32]),
            ready_signer: Address::generate(&env),
            required_passes: 1,
            challenge_window: 259_200,
        });
    }
    let config = Config {
        owner: owner.clone(),
        token: sac.address(),
        registry: registry_id.clone(),
        factory: factory.clone(),
        governance,
        site_id: BytesN::from_array(&env, &[9; 32]),
        payee_delay: 172_800,
        ready_timeout: 1_209_600,
        paused: false,
    };
    CostFactoryClient::new(&env, &factory).init_escrow(&escrow_id, &config, &milestones);
    assert_eq!(escrow.get_parties(&0).len(), 2 * MAX_MILESTONES + 1);

    let id = MAX_MILESTONES - 1;
    if pending {
        let mut all = Vec::new(&env);
        for i in 0..MAX_MILESTONES {
            all.push_back(i);
        }
        escrow.fund(&all);
        for i in 0..MAX_MILESTONES {
            escrow.propose_payee(
                &i,
                &Address::generate(&env),
                &BytesN::from_array(&env, &[7; 32]),
            );
        }
        assert_eq!(escrow.get_parties(&0).len(), 3 * MAX_MILESTONES + 1);
    } else {
        escrow.fund(&soroban_sdk::vec![&env, id]);
    }
    escrow.mark_ready(&id);
    let inspector = Address::generate(&env);
    registry.register_inspector(
        &inspector,
        &Tier::Professional,
        &BytesN::from_array(&env, &[1; 32]),
    );

    registry.assign(&escrow_id, &id, &inspector, &false);
    let worst_assign = report("assign", &env.cost_estimate().resources(), &limits);

    // Worst case for TTLs: age every entry until it is due for extension, so each
    // milestone `get_parties` reads is extended in this call.
    env.ledger()
        .with_mut(|l| l.sequence_number += 91 * DAY_IN_LEDGERS);
    let hash = BytesN::from_array(&env, &[2; 32]);
    registry.submit_attestation(
        &inspector,
        &escrow_id,
        &id,
        &Verdict::Pass,
        &hash,
        &hash,
        &hash,
    );
    let worst_submit = report(
        "submit_attestation (every entry due for TTL extension)",
        &env.cost_estimate().resources(),
        &limits,
    );

    let fee = env.cost_estimate().fee();
    std::println!(
        "  fee estimate: {} stroops total, {} of it persistent rent",
        fee.total,
        fee.persistent_entry_rent
    );

    escrow.get_parties(&0);
    report(
        "get_parties alone",
        &env.cost_estimate().resources(),
        &limits,
    );

    assert!(
        worst_assign < 50.0,
        "assign uses {worst_assign:.1}% of a limit"
    );
    assert!(
        worst_submit < 50.0,
        "submit_attestation uses {worst_submit:.1}% of a limit"
    );
}

#[test]
#[ignore = "needs the release Wasm; run with `just cost`"]
fn site_check_on_the_largest_site_stays_under_half_of_mainnet_limits() {
    std::println!(
        "\n=== site with {MAX_BUILDERS} builders and {} attestations ===",
        MAX_SITE_ATTESTATIONS - 1
    );
    let env = Env::default();
    env.mock_all_auths();
    let limits = InvocationResourceLimits::mainnet();

    let registry_id = env.register(wasm("attestation_registry").as_slice(), ());
    let sites_id = env.register(wasm("site_registry").as_slice(), ());
    let registry = AttestationRegistryClient::new(&env, &registry_id);
    let sites = SiteRegistryClient::new(&env, &sites_id);
    let governance = Address::generate(&env);
    let operator = Address::generate(&env);
    registry.init(
        &governance,
        &operator,
        &Address::generate(&env),
        &sites_id,
        &604_800,
    );
    sites.init(&governance, &operator, &registry_id);

    let hash = BytesN::from_array(&env, &[2; 32]);
    let site_id = sites.register_site(&Address::generate(&env), &hash, &hash);
    for _ in 0..MAX_BUILDERS {
        sites.add_builder(&site_id, &Address::generate(&env));
    }
    let new_inspector = || {
        let inspector = Address::generate(&env);
        registry.register_inspector(&inspector, &Tier::FieldAgent, &hash);
        inspector
    };
    for _ in 0..MAX_SITE_ATTESTATIONS - 1 {
        let inspector = new_inspector();
        registry.assign(&sites_id, &0, &inspector, &false);
        registry.submit_attestation(
            &inspector,
            &sites_id,
            &0,
            &Verdict::Pass,
            &hash,
            &hash,
            &hash,
        );
    }
    assert_eq!(
        sites.get_site(&site_id).attestations.len(),
        MAX_SITE_ATTESTATIONS - 1
    );
    assert_eq!(sites.get_parties(&0).len(), MAX_BUILDERS + 1);

    let inspector = new_inspector();
    registry.assign(&sites_id, &0, &inspector, &false);
    let worst_assign = report("assign", &env.cost_estimate().resources(), &limits);

    env.ledger()
        .with_mut(|l| l.sequence_number += 91 * DAY_IN_LEDGERS);
    registry.submit_attestation(
        &inspector,
        &sites_id,
        &0,
        &Verdict::Pass,
        &hash,
        &hash,
        &hash,
    );
    let worst_submit = report(
        "submit_attestation, the 32nd (every entry due for TTL extension)",
        &env.cost_estimate().resources(),
        &limits,
    );
    assert_eq!(
        sites.get_site(&site_id).attestations.len(),
        MAX_SITE_ATTESTATIONS
    );

    sites.get_parties(&0);
    report(
        "get_parties alone",
        &env.cost_estimate().resources(),
        &limits,
    );

    assert!(
        worst_assign < 50.0,
        "assign uses {worst_assign:.1}% of a limit"
    );
    assert!(
        worst_submit < 50.0,
        "submit_attestation uses {worst_submit:.1}% of a limit"
    );
}
