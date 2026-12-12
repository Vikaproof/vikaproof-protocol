//! Event names. Topics are `(CONTRACT_TAG, <name>)`.
//! See spec "Attestation Registry > Events" and `vikaproof_shared::events`.

pub use vikaproof_shared::events::TAG_REGISTRY as CONTRACT_TAG;

/// Data: inspector, tier
pub const INSPECTOR_REGISTERED: &str = "inspector_registered";
/// Data: inspector, active
pub const INSPECTOR_STATUS: &str = "inspector_status";
/// Data: escrow, milestone_id, inspector, is_recheck
pub const ASSIGNED: &str = "assigned";
/// Data: attestation_id, escrow, milestone_id, inspector, verdict, evidence_hash
pub const ATTESTED: &str = "attested";
