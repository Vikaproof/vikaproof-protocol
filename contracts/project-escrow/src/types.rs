//! Escrow types. See spec "Project Escrow > Types".

use soroban_sdk::{contracttype, Address, BytesN, Vec};

pub use vikaproof_shared::types::{Config, Kind, MilestoneInput, State, Verdict};

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Milestone {
    pub input: MilestoneInput,
    pub state: State,
    /// Distinct inspectors who passed it.
    pub passed_by: Vec<Address>,
    pub review_started_at: u64,
    /// When it last became Ready (0 until then). Starts the Ready refund timeout.
    pub ready_at: u64,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PendingPayee {
    pub payee: Address,
    pub payout_ref: BytesN<32>,
    pub effective_at: u64,
}
