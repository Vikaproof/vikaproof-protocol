//! Events. Topics are `(CONTRACT_TAG, <name>)` and data is the struct's fields.
//! See spec "Site Registry > Events" and `vikaproof_shared::events`.

use soroban_sdk::{contractevent, Address, BytesN, Vec};

use crate::types::{Grade, Verdict};

pub use vikaproof_shared::events::TAG_SITES as CONTRACT_TAG;

pub const INITIALIZED: &str = "initialized";
pub const OPERATOR_SET: &str = "operator_set";
pub const SITE_REGISTERED: &str = "site_registered";
pub const SITE_ATTESTED: &str = "site_attested";
pub const SITE_GRADED: &str = "site_graded";
pub const DOCUMENTS_UPDATED: &str = "documents_updated";
pub const BUILDER_ADDED: &str = "builder_added";
pub const BUILDER_REMOVED: &str = "builder_removed";

#[contractevent(topics = ["sites", "initialized"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Initialized {
    pub governance: Address,
    pub operator: Address,
    pub registry: Address,
}

#[contractevent(topics = ["sites", "operator_set"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OperatorSet {
    pub old: Address,
    pub new: Address,
}

#[contractevent(topics = ["sites", "site_registered"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SiteRegistered {
    pub site_id: BytesN<32>,
    pub owner: Address,
    pub index: u32,
}

/// `recorded` is true only if the attestation was appended (the site was Pending).
#[contractevent(topics = ["sites", "site_attested"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SiteAttested {
    pub site_id: BytesN<32>,
    pub attestation_id: u64,
    pub verdict: Verdict,
    pub recorded: bool,
}

#[contractevent(topics = ["sites", "site_graded"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SiteGraded {
    pub site_id: BytesN<32>,
    pub grade: Grade,
    pub attestation_ids: Vec<u64>,
}

/// Also means the grade went back to Pending and the recorded attestations were cleared.
#[contractevent(topics = ["sites", "documents_updated"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DocumentsUpdated {
    pub site_id: BytesN<32>,
    pub title_docs_hash: BytesN<32>,
}

#[contractevent(topics = ["sites", "builder_added"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BuilderAdded {
    pub site_id: BytesN<32>,
    pub builder: Address,
}

#[contractevent(topics = ["sites", "builder_removed"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BuilderRemoved {
    pub site_id: BytesN<32>,
    pub builder: Address,
}
