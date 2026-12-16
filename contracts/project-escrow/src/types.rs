//! Escrow types. See spec "Project Escrow > Types".

use soroban_sdk::{contracttype, Address, BytesN, Vec};

pub use vikaproof_shared::types::{Config, Kind, MilestoneInput, State, Verdict};

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PendingPayee {
    pub payee: Address,
    pub payout_ref: BytesN<32>,
    pub effective_at: u64,
    /// True if the current payee also signed the proposal (required from Ready onwards).
    pub payee_consented: bool,
}

/// A milestone's pending payee change. A contract enum rather than `Option`, which
/// `#[contracttype]` struct fields can't hold for custom types.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PayeeChange {
    None,
    Pending(PendingPayee),
}

impl PayeeChange {
    /// The pending change, if any, leaving `None` in its place.
    pub fn take(&mut self) -> Option<PendingPayee> {
        match core::mem::replace(self, PayeeChange::None) {
            PayeeChange::None => None,
            PayeeChange::Pending(p) => Some(p),
        }
    }

    pub fn get(&self) -> Option<PendingPayee> {
        match self {
            PayeeChange::None => None,
            PayeeChange::Pending(p) => Some(p.clone()),
        }
    }
}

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
    /// A proposed payee change, if any. Cleared by `execute_payee`, `cancel_payee`,
    /// `refund` and `release`.
    pub pending_payee: PayeeChange,
}
