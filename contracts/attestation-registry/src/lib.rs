//! Attestation Registry: decides who may inspect, records what they found, and tells the
//! target (a Project Escrow or the Site Registry). One instance serves every project.
//! See spec "Attestation Registry".
#![no_std]

pub mod errors;
pub mod events;
pub mod storage;
pub mod types;

#[cfg(test)]
mod mocks;
#[cfg(test)]
mod test;

use soroban_sdk::{contract, contractimpl, Address, BytesN, Env, Vec};
use vikaproof_shared::interfaces::{AttestationTargetClient, ProjectIndexClient};
use vikaproof_shared::ttl::bump_instance;

use events::{Assigned, Attested, Initialized, InspectorRegistered, InspectorStatus, OperatorSet};
use storage::DataKey;

pub use errors::Error;
pub use types::{Assignment, Attestation, Inspector, RegistryConfig, Tier, Verdict};

#[contract]
pub struct AttestationRegistry;

#[contractimpl]
impl AttestationRegistry {
    /// Stores config. Governance auth, once. `assignment_ttl` must be positive.
    /// `NextAttestationId` starts at 1. A target is later accepted if
    /// `factory.is_project(target)` or `target == site_registry`.
    /// See spec "Attestation Registry > Functions".
    pub fn init(
        env: Env,
        governance: Address,
        operator: Address,
        factory: Address,
        site_registry: Address,
        assignment_ttl: u64,
    ) -> Result<(), Error> {
        bump_instance(&env);
        if storage::is_initialized(&env) {
            return Err(Error::AlreadyInitialized);
        }
        governance.require_auth();
        if assignment_ttl == 0 {
            return Err(Error::InvalidConfig);
        }

        let store = env.storage().instance();
        store.set(&DataKey::Governance, &governance);
        store.set(&DataKey::Operator, &operator);
        store.set(&DataKey::Factory, &factory);
        store.set(&DataKey::SiteRegistry, &site_registry);
        store.set(&DataKey::AssignmentTtl, &assignment_ttl);
        store.set(&DataKey::NextAttestationId, &storage::FIRST_ATTESTATION_ID);

        Initialized {
            governance,
            operator,
            factory,
            site_registry,
            assignment_ttl,
        }
        .publish(&env);
        Ok(())
    }

    /// Adds an active inspector. Operator auth. `license_hash` must be non-zero.
    /// See spec "Attestation Registry > Functions".
    pub fn register_inspector(
        env: Env,
        addr: Address,
        tier: Tier,
        license_hash: BytesN<32>,
    ) -> Result<(), Error> {
        bump_instance(&env);
        storage::operator(&env)?.require_auth();
        if is_zero(&license_hash) {
            return Err(Error::InvalidHash);
        }
        if env
            .storage()
            .persistent()
            .has(&DataKey::Inspector(addr.clone()))
        {
            return Err(Error::InspectorExists);
        }

        let inspector = Inspector {
            tier,
            license_hash,
            active: true,
            jobs_done: 0,
            registered_at: env.ledger().timestamp(),
        };
        storage::set_inspector(&env, &addr, &inspector);

        InspectorRegistered {
            inspector: addr,
            tier,
        }
        .publish(&env);
        Ok(())
    }

    /// Suspends or reinstates an inspector. Operator auth. Emits `inspector_status` even if
    /// the value is unchanged. See spec "Attestation Registry > Functions".
    pub fn set_inspector_active(env: Env, addr: Address, active: bool) -> Result<(), Error> {
        bump_instance(&env);
        storage::operator(&env)?.require_auth();
        let mut inspector = storage::inspector(&env, &addr)?;
        inspector.active = active;
        storage::set_inspector(&env, &addr, &inspector);

        InspectorStatus {
            inspector: addr,
            active,
        }
        .publish(&env);
        Ok(())
    }

    /// Assigns an inspector to a target's milestone (or site index). Operator auth.
    ///
    /// The target must be the Site Registry or a project the Factory recognises. The
    /// inspector must be active, must not be one of the target's parties, and for a
    /// re-check must not have attested on this milestone already. An existing assignment
    /// blocks a new one unless it is unused and expired
    /// (`now > assigned_at + assignment_ttl`), in which case it is overwritten.
    /// See spec "Attestation Registry > Functions".
    pub fn assign(
        env: Env,
        target: Address,
        milestone_id: u32,
        inspector: Address,
        is_recheck: bool,
    ) -> Result<(), Error> {
        bump_instance(&env);
        storage::operator(&env)?.require_auth();

        let site_registry = storage::instance_address(&env, &DataKey::SiteRegistry)?;
        if target != site_registry {
            let factory = storage::instance_address(&env, &DataKey::Factory)?;
            if !ProjectIndexClient::new(&env, &factory).is_project(&target) {
                return Err(Error::UnknownProject);
            }
        }

        if !storage::inspector(&env, &inspector)?.active {
            return Err(Error::InspectorInactive);
        }

        // A failing get_parties aborts the call; only recognised targets reach it.
        let parties = AttestationTargetClient::new(&env, &target).get_parties(&milestone_id);
        if parties.contains(&inspector) {
            return Err(Error::ConflictOfInterest);
        }
        if is_recheck && storage::has_attested(&env, &target, milestone_id, &inspector) {
            return Err(Error::ConflictOfInterest);
        }

        let now = env.ledger().timestamp();
        if let Some(existing) = storage::assignment(&env, &target, milestone_id, &inspector) {
            let expires_at = existing
                .assigned_at
                .saturating_add(storage::assignment_ttl(&env)?);
            if existing.used || now <= expires_at {
                return Err(Error::AlreadyAssigned);
            }
        }

        let assignment = Assignment {
            assigned_at: now,
            is_recheck,
            used: false,
        };
        storage::set_assignment(&env, &target, milestone_id, &inspector, &assignment);

        Assigned {
            target,
            milestone_id,
            inspector,
            is_recheck,
        }
        .publish(&env);
        Ok(())
    }

    /// Extends the assignment entry's TTL if present.
    /// See spec "Attestation Registry > Functions".
    pub fn get_assignment(
        env: Env,
        target: Address,
        milestone_id: u32,
        inspector: Address,
    ) -> Option<Assignment> {
        bump_instance(&env);
        storage::assignment(&env, &target, milestone_id, &inspector)
    }

    /// Records an attestation, marks the assignment used and calls the target's
    /// `on_attestation`. Inspector auth. Returns the attestation ID.
    ///
    /// All state changes happen before the call to the target; if that call fails, the
    /// whole submission reverts. See spec "Attestation Registry > Submission rules".
    #[allow(clippy::too_many_arguments)]
    pub fn submit_attestation(
        env: Env,
        inspector: Address,
        target: Address,
        milestone_id: u32,
        verdict: Verdict,
        evidence_hash: BytesN<32>,
        geo_proof_hash: BytesN<32>,
        challenge_hash: BytesN<32>,
    ) -> Result<u64, Error> {
        bump_instance(&env);
        let id = storage::next_attestation_id(&env)?;
        inspector.require_auth();

        let mut inspector_entry = storage::inspector(&env, &inspector)?;
        if !inspector_entry.active {
            return Err(Error::InspectorInactive);
        }
        if is_zero(&evidence_hash) || is_zero(&geo_proof_hash) || is_zero(&challenge_hash) {
            return Err(Error::InvalidHash);
        }

        let now = env.ledger().timestamp();
        let mut assignment = storage::assignment(&env, &target, milestone_id, &inspector)
            .ok_or(Error::NotAssigned)?;
        if assignment.used {
            return Err(Error::AssignmentUsed);
        }
        let expires_at = assignment
            .assigned_at
            .saturating_add(storage::assignment_ttl(&env)?);
        if now > expires_at {
            return Err(Error::AssignmentExpired);
        }

        // Parties can change after assignment (e.g. set_payee or add_milestones), so the
        // conflict check runs again here.
        let target_client = AttestationTargetClient::new(&env, &target);
        if target_client
            .get_parties(&milestone_id)
            .contains(&inspector)
        {
            return Err(Error::ConflictOfInterest);
        }

        let next_id = id.checked_add(1).ok_or(Error::Overflow)?;
        storage::set_next_attestation_id(&env, next_id);

        let is_recheck = assignment.is_recheck;
        let attestation = Attestation {
            target: target.clone(),
            milestone_id,
            inspector: inspector.clone(),
            verdict,
            evidence_hash: evidence_hash.clone(),
            geo_proof_hash,
            challenge_hash,
            is_recheck,
            timestamp: now,
        };
        storage::set_attestation(&env, id, &attestation);
        storage::push_milestone_attestation(&env, &target, milestone_id, id);
        assignment.used = true;
        storage::set_assignment(&env, &target, milestone_id, &inspector, &assignment);
        inspector_entry.jobs_done = inspector_entry.jobs_done.saturating_add(1);
        storage::set_inspector(&env, &inspector, &inspector_entry);

        Attested {
            attestation_id: id,
            target: target.clone(),
            milestone_id,
            inspector: inspector.clone(),
            verdict,
            evidence_hash,
        }
        .publish(&env);

        target_client.on_attestation(&milestone_id, &id, &inspector, &verdict, &is_recheck);
        Ok(id)
    }

    /// Rotates the operator key. Governance auth. Setting the current operator again is
    /// allowed and still emits `operator_set`. See spec "Attestation Registry > Functions".
    pub fn set_operator(env: Env, new: Address) -> Result<(), Error> {
        bump_instance(&env);
        storage::governance(&env)?.require_auth();
        let old = storage::operator(&env)?;
        env.storage().instance().set(&DataKey::Operator, &new);
        OperatorSet { old, new }.publish(&env);
        Ok(())
    }

    /// See spec "Attestation Registry > Functions".
    pub fn get_config(env: Env) -> Result<RegistryConfig, Error> {
        bump_instance(&env);
        let store = env.storage().instance();
        Ok(RegistryConfig {
            governance: storage::governance(&env)?,
            operator: storage::operator(&env)?,
            factory: storage::instance_address(&env, &DataKey::Factory)?,
            site_registry: storage::instance_address(&env, &DataKey::SiteRegistry)?,
            assignment_ttl: store
                .get(&DataKey::AssignmentTtl)
                .ok_or(Error::NotInitialized)?,
        })
    }

    /// Extends the inspector entry's TTL. See spec "Attestation Registry > Functions".
    pub fn get_inspector(env: Env, addr: Address) -> Result<Inspector, Error> {
        bump_instance(&env);
        storage::inspector(&env, &addr)
    }

    /// Extends the attestation entry's TTL if present.
    /// See spec "Attestation Registry > Functions".
    pub fn get_attestation(env: Env, id: u64) -> Option<Attestation> {
        bump_instance(&env);
        storage::attestation(&env, id)
    }

    /// Attestation IDs in submission order, empty if none. Extends the list entry's TTL if
    /// present. See spec "Attestation Registry > Functions".
    pub fn get_milestone_attestations(env: Env, target: Address, milestone_id: u32) -> Vec<u64> {
        bump_instance(&env);
        storage::milestone_attestations(&env, &target, milestone_id)
    }

    /// See spec "Shared conventions".
    pub fn version(_env: Env) -> u32 {
        1
    }
}

/// True if every byte of `hash` is zero.
fn is_zero(hash: &BytesN<32>) -> bool {
    hash.to_array() == [0u8; 32]
}
