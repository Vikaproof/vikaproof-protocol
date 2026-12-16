//! Event names. Topics are `(CONTRACT_TAG, <name>)`.
//! See spec "Project Escrow > Events" and `vikaproof_shared::events`.

use soroban_sdk::{contractevent, Address, BytesN, Vec};

use crate::types::Verdict;

pub use vikaproof_shared::events::TAG_ESCROW as CONTRACT_TAG;

pub const MILESTONES_ADDED: &str = "milestones_added";
pub const FUNDED: &str = "funded";
/// Data: id, ready_signer
pub const READY: &str = "ready";
/// Data: id, attestation_id, verdict, passes
pub const ATTESTATION_COUNTED: &str = "attestation_counted";
/// Data: id, window_ends_at
pub const REVIEW_STARTED: &str = "review_started";
/// Data: id, early
pub const APPROVED: &str = "approved";
/// Data: id, reason_hash
pub const CHALLENGED: &str = "challenged";
/// Data: id, payee, amount, payout_ref
pub const RELEASED: &str = "released";
pub const REFUNDED: &str = "refunded";
/// Data: id, payee, effective_at
pub const PAYEE_PROPOSED: &str = "payee_proposed";
pub const PAYEE_CHANGED: &str = "payee_changed";
/// Data: id, payee, by
pub const PAYEE_CANCELLED: &str = "payee_cancelled";
pub const PAUSED: &str = "paused";
pub const UNPAUSED: &str = "unpaused";
pub const MILESTONE_CANCELLED: &str = "milestone_cancelled";
/// Data: id, attestation_id
pub const REVIEW_RESET: &str = "review_reset";

#[contractevent(topics = ["escrow", "milestones_added"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MilestonesAdded {
    pub first_id: u32,
    pub count: u32,
}

#[contractevent(topics = ["escrow", "milestone_cancelled"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MilestoneCancelled {
    pub id: u32,
}

#[contractevent(topics = ["escrow", "payee_changed"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PayeeChanged {
    pub id: u32,
    pub payee: Address,
}

#[contractevent(topics = ["escrow", "paused"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Paused {
    pub by: Address,
}

#[contractevent(topics = ["escrow", "unpaused"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Unpaused {
    pub by: Address,
}

#[contractevent(topics = ["escrow", "funded"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Funded {
    pub ids: Vec<u32>,
    pub total: i128,
}

#[contractevent(topics = ["escrow", "refunded"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Refunded {
    pub ids: Vec<u32>,
    pub total: i128,
}

#[contractevent(topics = ["escrow", "ready"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Ready {
    pub id: u32,
    pub ready_signer: Address,
}

#[contractevent(topics = ["escrow", "attestation_counted"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AttestationCounted {
    pub id: u32,
    pub attestation_id: u64,
    pub verdict: Verdict,
    /// `passed_by.len()` after this attestation.
    pub passes: u32,
}

#[contractevent(topics = ["escrow", "review_started"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReviewStarted {
    pub id: u32,
    pub window_ends_at: u64,
}

/// A failed re-check sent the milestone back to Ready.
#[contractevent(topics = ["escrow", "review_reset"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReviewReset {
    pub id: u32,
    pub attestation_id: u64,
}

#[contractevent(topics = ["escrow", "approved"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Approved {
    pub id: u32,
    pub early: bool,
}

#[contractevent(topics = ["escrow", "challenged"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Challenged {
    pub id: u32,
    pub reason_hash: BytesN<32>,
}

#[contractevent(topics = ["escrow", "released"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Released {
    pub id: u32,
    pub payee: Address,
    pub amount: i128,
    pub payout_ref: BytesN<32>,
}

#[contractevent(topics = ["escrow", "payee_proposed"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PayeeProposed {
    pub id: u32,
    pub payee: Address,
    pub effective_at: u64,
}

#[contractevent(topics = ["escrow", "payee_cancelled"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PayeeCancelled {
    pub id: u32,
    /// The proposed payee whose change was cancelled.
    pub payee: Address,
    pub by: Address,
}
