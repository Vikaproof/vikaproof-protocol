//! Storage keys and typed accessors. See spec "Attestation Registry > Storage".

use soroban_sdk::{contracttype, Address, Env, Vec};

use vikaproof_shared::ttl::bump_persistent;

use crate::errors::Error;
use crate::types::{Assignment, Attestation, Inspector};

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DataKey {
    /// instance: Address
    Governance,
    /// instance: Address
    Operator,
    /// instance: Address, to recognise real projects
    Factory,
    /// instance: Address, accepted as an attestation target
    SiteRegistry,
    /// instance: u64 seconds an assignment stays valid
    AssignmentTtl,
    /// instance: u64, starts at 1 (0 is never a valid ID)
    NextAttestationId,
    /// persistent: Inspector
    Inspector(Address),
    /// persistent: (target, milestone or site index, inspector) -> Assignment
    Assignment(Address, u32, Address),
    /// persistent: Attestation
    Attestation(u64),
    /// persistent: Vec<u64>
    MilestoneAttestations(Address, u32),
}

/// First attestation ID handed out by `submit_attestation`.
pub const FIRST_ATTESTATION_ID: u64 = 1;

pub(crate) fn is_initialized(env: &Env) -> bool {
    env.storage().instance().has(&DataKey::Governance)
}

pub(crate) fn instance_address(env: &Env, key: &DataKey) -> Result<Address, Error> {
    env.storage()
        .instance()
        .get(key)
        .ok_or(Error::NotInitialized)
}

pub(crate) fn governance(env: &Env) -> Result<Address, Error> {
    instance_address(env, &DataKey::Governance)
}

pub(crate) fn operator(env: &Env) -> Result<Address, Error> {
    instance_address(env, &DataKey::Operator)
}

/// Reads an inspector and extends its TTL.
pub(crate) fn inspector(env: &Env, addr: &Address) -> Result<Inspector, Error> {
    let key = DataKey::Inspector(addr.clone());
    let inspector = env
        .storage()
        .persistent()
        .get(&key)
        .ok_or(Error::InspectorNotFound)?;
    bump_persistent(env, &key);
    Ok(inspector)
}

/// Writes an inspector and extends its TTL.
pub(crate) fn set_inspector(env: &Env, addr: &Address, inspector: &Inspector) {
    let key = DataKey::Inspector(addr.clone());
    env.storage().persistent().set(&key, inspector);
    bump_persistent(env, &key);
}

pub(crate) fn assignment_ttl(env: &Env) -> Result<u64, Error> {
    env.storage()
        .instance()
        .get(&DataKey::AssignmentTtl)
        .ok_or(Error::NotInitialized)
}

/// Reads an assignment and extends its TTL if present.
pub(crate) fn assignment(
    env: &Env,
    target: &Address,
    milestone_id: u32,
    inspector: &Address,
) -> Option<Assignment> {
    let key = DataKey::Assignment(target.clone(), milestone_id, inspector.clone());
    let assignment = env.storage().persistent().get(&key);
    if assignment.is_some() {
        bump_persistent(env, &key);
    }
    assignment
}

/// Writes an assignment and extends its TTL.
pub(crate) fn set_assignment(
    env: &Env,
    target: &Address,
    milestone_id: u32,
    inspector: &Address,
    assignment: &Assignment,
) {
    let key = DataKey::Assignment(target.clone(), milestone_id, inspector.clone());
    env.storage().persistent().set(&key, assignment);
    bump_persistent(env, &key);
}

/// The next attestation ID to hand out.
pub(crate) fn next_attestation_id(env: &Env) -> Result<u64, Error> {
    env.storage()
        .instance()
        .get(&DataKey::NextAttestationId)
        .ok_or(Error::NotInitialized)
}

pub(crate) fn set_next_attestation_id(env: &Env, id: u64) {
    env.storage()
        .instance()
        .set(&DataKey::NextAttestationId, &id);
}

/// Reads an attestation and extends its TTL if present.
pub(crate) fn attestation(env: &Env, id: u64) -> Option<Attestation> {
    let key = DataKey::Attestation(id);
    let attestation = env.storage().persistent().get(&key);
    if attestation.is_some() {
        bump_persistent(env, &key);
    }
    attestation
}

/// Writes an attestation and extends its TTL.
pub(crate) fn set_attestation(env: &Env, id: u64, attestation: &Attestation) {
    let key = DataKey::Attestation(id);
    env.storage().persistent().set(&key, attestation);
    bump_persistent(env, &key);
}

/// Attestation IDs on `(target, milestone_id)` in submission order, empty if none. Extends
/// the list's TTL if present.
pub(crate) fn milestone_attestations(env: &Env, target: &Address, milestone_id: u32) -> Vec<u64> {
    let key = DataKey::MilestoneAttestations(target.clone(), milestone_id);
    match env.storage().persistent().get(&key) {
        Some(ids) => {
            bump_persistent(env, &key);
            ids
        }
        None => Vec::new(env),
    }
}

/// Appends `id` to the attestations on `(target, milestone_id)` and extends the list's TTL.
pub(crate) fn push_milestone_attestation(env: &Env, target: &Address, milestone_id: u32, id: u64) {
    let mut ids = milestone_attestations(env, target, milestone_id);
    ids.push_back(id);
    let key = DataKey::MilestoneAttestations(target.clone(), milestone_id);
    env.storage().persistent().set(&key, &ids);
    bump_persistent(env, &key);
}

/// True if `inspector` already has an attestation on `(target, milestone_id)`. Extends the
/// TTL of every entry it reads.
pub(crate) fn has_attested(
    env: &Env,
    target: &Address,
    milestone_id: u32,
    inspector: &Address,
) -> bool {
    milestone_attestations(env, target, milestone_id)
        .iter()
        .filter_map(|id| attestation(env, id))
        .any(|a| a.inspector == *inspector)
}
