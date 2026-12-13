//! Events. Topics are `(CONTRACT_TAG, <name>)` and data is the struct's fields.
//! See spec "Attestation Registry > Events" and `vikaproof_shared::events`.

use soroban_sdk::{contractevent, Address};

use soroban_sdk::BytesN;

use crate::types::{Tier, Verdict};

pub use vikaproof_shared::events::TAG_REGISTRY as CONTRACT_TAG;

pub const INITIALIZED: &str = "initialized";
pub const OPERATOR_SET: &str = "operator_set";
pub const INSPECTOR_REGISTERED: &str = "inspector_registered";
pub const INSPECTOR_STATUS: &str = "inspector_status";
pub const ASSIGNED: &str = "assigned";
pub const ATTESTED: &str = "attested";

#[contractevent(topics = ["registry", "initialized"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Initialized {
    pub governance: Address,
    pub operator: Address,
    pub factory: Address,
    pub site_registry: Address,
    pub assignment_ttl: u64,
}

#[contractevent(topics = ["registry", "operator_set"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OperatorSet {
    pub old: Address,
    pub new: Address,
}

#[contractevent(topics = ["registry", "inspector_registered"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InspectorRegistered {
    pub inspector: Address,
    pub tier: Tier,
}

#[contractevent(topics = ["registry", "inspector_status"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InspectorStatus {
    pub inspector: Address,
    pub active: bool,
}

#[contractevent(topics = ["registry", "assigned"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Assigned {
    pub target: Address,
    pub milestone_id: u32,
    pub inspector: Address,
    pub is_recheck: bool,
}

#[contractevent(topics = ["registry", "attested"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Attested {
    pub attestation_id: u64,
    pub target: Address,
    pub milestone_id: u32,
    pub inspector: Address,
    pub verdict: Verdict,
    pub evidence_hash: BytesN<32>,
}
