//! Event names. Topics are `(CONTRACT_TAG, <name>)`.
//! See spec "Site Registry" and `vikaproof_shared::events`.

pub use vikaproof_shared::events::TAG_SITES as CONTRACT_TAG;

/// Data: site_id, owner, index
pub const SITE_REGISTERED: &str = "site_registered";
/// Data: site_id, attestation_id, verdict, recorded
pub const SITE_ATTESTED: &str = "site_attested";
/// Data: site_id, grade
pub const SITE_GRADED: &str = "site_graded";
/// Data: site_id, title_docs_hash
pub const DOCUMENTS_UPDATED: &str = "documents_updated";
