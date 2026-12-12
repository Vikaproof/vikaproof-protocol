//! Event names. Topics are `(CONTRACT_TAG, <name>)`.
//! See spec "Site Registry" and `vikaproof_shared::events`.

pub use vikaproof_shared::events::TAG_SITES as CONTRACT_TAG;

pub const SITE_REGISTERED: &str = "site_registered";
pub const SITE_ATTESTED: &str = "site_attested";
pub const SITE_GRADED: &str = "site_graded";
pub const DOCUMENTS_UPDATED: &str = "documents_updated";
