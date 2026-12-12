//! Storage keys. See spec "Attestation Registry > Storage".

use soroban_sdk::{contracttype, Address};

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
    /// instance: u64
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
