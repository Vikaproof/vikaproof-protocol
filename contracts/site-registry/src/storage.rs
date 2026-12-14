//! Storage keys and typed accessors. See spec "Site Registry".

use soroban_sdk::{contracttype, Address, BytesN, Env};
use vikaproof_shared::ttl::bump_persistent;

use crate::errors::Error;
use crate::types::Site;

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DataKey {
    /// instance: Address
    Governance,
    /// instance: Address
    Operator,
    /// instance: Attestation Registry address
    Registry,
    /// instance: u32, the index the next site gets (starts at 0)
    NextSiteIndex,
    /// persistent: Site
    Site(BytesN<32>),
    /// persistent: site_id
    SiteByIndex(u32),
}

pub(crate) fn is_initialized(env: &Env) -> bool {
    env.storage().instance().has(&DataKey::Governance)
}

pub(crate) fn instance_address(env: &Env, key: &DataKey) -> Result<Address, Error> {
    env.storage()
        .instance()
        .get(key)
        .ok_or(Error::NotInitialized)
}

pub(crate) fn next_site_index(env: &Env) -> Result<u32, Error> {
    env.storage()
        .instance()
        .get(&DataKey::NextSiteIndex)
        .ok_or(Error::NotInitialized)
}

/// Reads a site if it exists, extending its TTL.
pub(crate) fn find_site(env: &Env, site_id: &BytesN<32>) -> Option<Site> {
    let key = DataKey::Site(site_id.clone());
    let site = env.storage().persistent().get(&key)?;
    bump_persistent(env, &key);
    Some(site)
}

/// Reads a site and extends its TTL.
pub(crate) fn site(env: &Env, site_id: &BytesN<32>) -> Result<Site, Error> {
    find_site(env, site_id).ok_or(Error::SiteNotFound)
}

/// Writes a site and extends its TTL.
pub(crate) fn set_site(env: &Env, site_id: &BytesN<32>, site: &Site) {
    let key = DataKey::Site(site_id.clone());
    env.storage().persistent().set(&key, site);
    bump_persistent(env, &key);
}

/// Reads the ID of the site at `index`, extending the index entry's TTL.
pub(crate) fn site_id_at(env: &Env, index: u32) -> Result<BytesN<32>, Error> {
    let key = DataKey::SiteByIndex(index);
    let site_id = env
        .storage()
        .persistent()
        .get(&key)
        .ok_or(Error::SiteNotFound)?;
    bump_persistent(env, &key);
    Ok(site_id)
}

/// Writes the index entry for a new site and extends its TTL.
pub(crate) fn set_site_id_at(env: &Env, index: u32, site_id: &BytesN<32>) {
    let key = DataKey::SiteByIndex(index);
    env.storage().persistent().set(&key, site_id);
    bump_persistent(env, &key);
}
