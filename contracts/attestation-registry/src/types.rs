//! Registry types. See spec "Attestation Registry > Types".

use soroban_sdk::{contracttype, Address, BytesN};

pub use vikaproof_shared::types::{Tier, Verdict};

/// Registry configuration, assembled from instance storage by `get_config`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RegistryConfig {
    pub governance: Address,
    pub operator: Address,
    pub factory: Address,
    pub site_registry: Address,
    /// Seconds an assignment stays valid.
    pub assignment_ttl: u64,
}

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

/// A recorded inspection.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Attestation {
    /// The Project Escrow or the Site Registry the attestation is for.
    pub target: Address,
    pub milestone_id: u32,
    pub inspector: Address,
    pub verdict: Verdict,
    /// Manifest of photos, video, notes on IPFS.
    pub evidence_hash: BytesN<32>,
    /// GPS readings checked against the site boundary.
    pub geo_proof_hash: BytesN<32>,
    /// One-time code shown on camera.
    pub challenge_hash: BytesN<32>,
    pub is_recheck: bool,
    pub timestamp: u64,
}
