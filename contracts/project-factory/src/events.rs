//! Event names. Topics are `(CONTRACT_TAG, <name>)`.
//! See spec "Project Factory" and `vikaproof_shared::events`.

pub use vikaproof_shared::events::TAG_FACTORY as CONTRACT_TAG;

/// Data: owner, escrow, site_id
pub const PROJECT_CREATED: &str = "project_created";
/// Data: by
pub const PAUSED: &str = "paused";
/// Data: by
pub const UNPAUSED: &str = "unpaused";
/// Data: hash, version
pub const ESCROW_WASM_SET: &str = "escrow_wasm_set";
/// Data: seconds
pub const PAYEE_DELAY_SET: &str = "payee_delay_set";
/// Data: seconds
pub const READY_TIMEOUT_SET: &str = "ready_timeout_set";
/// Data: token, allowed
pub const TOKEN_ALLOWED: &str = "token_allowed";
