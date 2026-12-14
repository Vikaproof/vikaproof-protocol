//! Storage keys. See spec "Project Factory".

use soroban_sdk::{contracttype, Address};

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DataKey {
    /// instance: Address
    Governance,
    /// instance: Attestation Registry address
    Registry,
    /// instance: Address
    SiteRegistry,
    /// instance: BytesN<32>
    EscrowWasmHash,
    /// instance: u32
    EscrowVersion,
    /// instance: bool, global pause flag
    Paused,
    /// instance: u64 seconds, copied into each new escrow's Config
    PayeeDelay,
    /// instance: u64 seconds, copied into each new escrow's Config
    ReadyTimeout,
    /// persistent: bool, token allowlist
    AllowedToken(Address),
    /// persistent: bool
    IsProject(Address),
    /// persistent: Vec<Address>
    OwnerProjects(Address),
}
