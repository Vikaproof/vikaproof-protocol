//! Registry types. See spec "Attestation Registry > Types".

use soroban_sdk::{contracttype, BytesN};

pub use vikaproof_shared::types::{Attestation, Tier, Verdict};

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Inspector {
    pub tier: Tier,
    /// Hash of the licence record kept off-chain.
    pub license_hash: BytesN<32>,
    pub active: bool,
    pub jobs_done: u32,
    pub registered_at: u64,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Assignment {
    pub assigned_at: u64,
    pub is_recheck: bool,
    pub used: bool,
}
