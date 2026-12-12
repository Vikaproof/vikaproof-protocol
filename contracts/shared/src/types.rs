//! Types used by more than one contract. See `docs/spec.md`.

use soroban_sdk::{contracttype, Address, BytesN};

/// Default delay before a proposed payee change on a funded milestone takes effect
/// (48 hours). See spec "Project Escrow > Types".
pub const DEFAULT_PAYEE_DELAY: u64 = 172_800;

/// Inspector tier. See spec "Attestation Registry > Types".
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tier {
    FieldAgent,
    Professional,
}

/// Outcome of an inspection. See spec "Attestation Registry > Types".
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Verdict {
    Pass,
    Partial,
    Fail,
}

/// Kind of deliverable a milestone pays for. See spec "Project Escrow > Types".
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Document,
    PhysicalWork,
    Delivery,
}

/// Milestone lifecycle state. See spec "Project Escrow > Milestone lifecycle".
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
    Draft,
    Funded,
    Ready,
    InReview,
    Challenged,
    Approved,
    Released,
    Refunded,
    Cancelled,
}

/// Site grade. See spec "Site Registry".
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Grade {
    Pending,
    Approved,
    ApprovedWithRisk,
    Rejected,
}

/// A recorded inspection. Stored by the Attestation Registry, read by the Site Registry.
/// See spec "Attestation Registry > Types".
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Attestation {
    pub escrow: Address,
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

/// Per-project escrow configuration. Built by the Factory, stored by the escrow.
/// See spec "Project Escrow > Types".
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Config {
    /// Owner's smart wallet.
    pub owner: Address,
    /// SEP-41 token, e.g. the USDC Stellar Asset Contract.
    pub token: Address,
    /// Attestation Registry.
    pub registry: Address,
    /// Project Factory that deployed this escrow.
    pub factory: Address,
    pub governance: Address,
    pub site_id: BytesN<32>,
    /// Seconds, default [`DEFAULT_PAYEE_DELAY`].
    pub payee_delay: u64,
    pub paused: bool,
}

/// A milestone as supplied by the owner. See spec "Project Escrow > Types".
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MilestoneInput {
    pub kind: Kind,
    pub amount: i128,
    /// Licensed partner's payout address.
    pub payee: Address,
    /// Hash of the payout instruction (which bank account).
    pub payout_ref: BytesN<32>,
    /// Who may say "ready for inspection" (e.g. contractor).
    pub ready_signer: Address,
    /// 1, or 2 for large releases.
    pub required_passes: u32,
    /// Seconds, e.g. 259_200 (72 hours).
    pub challenge_window: u64,
}
