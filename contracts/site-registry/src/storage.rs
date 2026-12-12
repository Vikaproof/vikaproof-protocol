//! Storage keys. See spec "Site Registry".

use soroban_sdk::{contracttype, BytesN};

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DataKey {
    /// instance: Address
    Governance,
    /// instance: Address
    Operator,
    /// instance: Attestation Registry address
    Registry,
    /// instance: u32
    NextSiteIndex,
    /// persistent: Site
    Site(BytesN<32>),
    /// persistent: site_id
    SiteByIndex(u32),
}
