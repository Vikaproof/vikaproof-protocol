//! Factory types. The Factory builds the escrow's shared `Config` and passes
//! `MilestoneInput`s through. See spec "Project Factory".

use soroban_sdk::{contracttype, Address, BytesN};

pub use vikaproof_shared::types::{Config, Grade, Kind, MilestoneInput};

/// Everything the Factory stores in its instance, as returned by `get_config`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FactoryConfig {
    pub governance: Address,
    /// Attestation Registry.
    pub registry: Address,
    pub site_registry: Address,
    /// Fixed at `init`; every escrow this Factory deploys runs this code.
    pub escrow_wasm_hash: BytesN<32>,
    /// Seconds, copied into each new escrow's `Config`.
    pub payee_delay: u64,
    /// Seconds, copied into each new escrow's `Config`.
    pub ready_timeout: u64,
    pub paused: bool,
}
