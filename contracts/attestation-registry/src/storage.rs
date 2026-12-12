//! Storage keys and typed accessors. See spec "Attestation Registry > Storage".

use soroban_sdk::{contracttype, Address, Env};

use vikaproof_shared::ttl::bump_persistent;

use crate::errors::Error;
use crate::types::Inspector;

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
