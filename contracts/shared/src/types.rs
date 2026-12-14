//! Types used by more than one contract. See `docs/spec.md`.

use soroban_sdk::{contracttype, Address, BytesN};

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
    /// Seconds, copied from the Factory's `PayeeDelay` at creation (mainnet: 172_800).
    pub payee_delay: u64,
    /// Seconds a milestone must stay Ready before the owner may refund it, copied from the
    /// Factory's `ReadyTimeout` at creation (mainnet: 1_209_600, 14 days).
    pub ready_timeout: u64,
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
