//! Events. Topics are `(CONTRACT_TAG, <name>)` and data is the struct's fields.
//! See spec "Project Factory > Events" and `vikaproof_shared::events`.

use soroban_sdk::{contractevent, Address, BytesN};

pub use vikaproof_shared::events::TAG_FACTORY as CONTRACT_TAG;

pub const INITIALIZED: &str = "initialized";
pub const PROJECT_CREATED: &str = "project_created";
pub const PAUSED: &str = "paused";
pub const UNPAUSED: &str = "unpaused";
pub const PAYEE_DELAY_SET: &str = "payee_delay_set";
pub const READY_TIMEOUT_SET: &str = "ready_timeout_set";
pub const TOKEN_ALLOWED: &str = "token_allowed";

#[contractevent(topics = ["factory", "initialized"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Initialized {
    pub governance: Address,
    pub registry: Address,
    pub site_registry: Address,
    pub escrow_wasm_hash: BytesN<32>,
    pub payee_delay: u64,
    pub ready_timeout: u64,
}

#[contractevent(topics = ["factory", "project_created"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectCreated {
    pub owner: Address,
    pub escrow: Address,
    pub site_id: BytesN<32>,
    pub token: Address,
}

#[contractevent(topics = ["factory", "paused"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Paused {
    pub by: Address,
}

#[contractevent(topics = ["factory", "unpaused"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Unpaused {
    pub by: Address,
}

#[contractevent(topics = ["factory", "payee_delay_set"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PayeeDelaySet {
    pub seconds: u64,
}

#[contractevent(topics = ["factory", "ready_timeout_set"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyTimeoutSet {
    pub seconds: u64,
}

#[contractevent(topics = ["factory", "token_allowed"])]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TokenAllowed {
    pub token: Address,
    pub allowed: bool,
}
