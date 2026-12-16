//! Site Registry: records each verified plot, its grade and who may build on it, so a
//! project cannot start on land that failed the check or on someone else's site. Acts as
//! an attestation target, with `milestone_id` set to the site's index.
//! See spec "Site Registry".
#![no_std]

pub mod errors;
pub mod events;
pub mod storage;
pub mod types;

#[cfg(test)]
mod mocks;
#[cfg(test)]
mod test;

use soroban_sdk::{contract, contractimpl, xdr::ToXdr, Address, Bytes, BytesN, Env, Vec};
use vikaproof_shared::limits::{MAX_BUILDERS, MAX_SITE_ATTESTATIONS};
use vikaproof_shared::ttl::bump_instance;

use events::{
    BuilderAdded, BuilderRemoved, DocumentsUpdated, Initialized, OperatorSet, SiteAttested,
    SiteGraded, SiteRegistered,
};
use storage::DataKey;

pub use errors::Error;
pub use types::{Grade, Site, SiteAttestation, Verdict};

#[contract]
pub struct SiteRegistry;

#[contractimpl]
impl SiteRegistry {
    /// Stores config. Governance auth, once. `NextSiteIndex` starts at 0.
    /// See spec "Site Registry".
    pub fn init(
        env: Env,
        governance: Address,
        operator: Address,
        registry: Address,
    ) -> Result<(), Error> {
        bump_instance(&env);
        if storage::is_initialized(&env) {
            return Err(Error::AlreadyInitialized);
        }
        governance.require_auth();

        let store = env.storage().instance();
        store.set(&DataKey::Governance, &governance);
        store.set(&DataKey::Operator, &operator);
        store.set(&DataKey::Registry, &registry);
        store.set(&DataKey::NextSiteIndex, &0u32);

        Initialized {
            governance,
            operator,
            registry,
        }
        .publish(&env);
        Ok(())
    }

    /// Creates a site in Pending with the next index. Returns `site_id`, which is
    /// `sha256(owner.to_xdr() ‖ boundary_hash)`. Owner auth. Both hashes must be non-zero.
    /// See spec "Site Registry".
    pub fn register_site(
        env: Env,
        owner: Address,
        boundary_hash: BytesN<32>,
        title_docs_hash: BytesN<32>,
    ) -> Result<BytesN<32>, Error> {
        bump_instance(&env);
        let index = storage::next_site_index(&env)?;
        owner.require_auth();
        if is_zero(&boundary_hash) || is_zero(&title_docs_hash) {
            return Err(Error::InvalidHash);
        }
        let site_id = site_id(&env, &owner, &boundary_hash);
        if env
            .storage()
            .persistent()
            .has(&DataKey::Site(site_id.clone()))
        {
            return Err(Error::SiteExists);
        }
        let next = index.checked_add(1).ok_or(Error::Overflow)?;

        let site = Site {
            owner: owner.clone(),
            index,
            boundary_hash,
            title_docs_hash,
            grade: Grade::Pending,
            attestations: Vec::new(&env),
            builders: Vec::new(&env),
            updated_at: env.ledger().timestamp(),
        };
        storage::set_site(&env, &site_id, &site);
        storage::set_site_id_at(&env, index, &site_id);
        env.storage().instance().set(&DataKey::NextSiteIndex, &next);

        SiteRegistered {
            site_id: site_id.clone(),
            owner,
            index,
        }
        .publish(&env);
        Ok(site_id)
    }

    /// Sets the grade, from any grade. `Pending` fails with `InvalidGrade`. Every ID passed
    /// must already be in the site's `attestations`; `Approved` and `ApprovedWithRisk`
    /// need at least one of them with verdict `Pass`. Operator auth.
    /// See spec "Site Registry".
    pub fn record_grade(
        env: Env,
        site_id: BytesN<32>,
        grade: Grade,
        attestation_ids: Vec<u64>,
    ) -> Result<(), Error> {
        bump_instance(&env);
        storage::instance_address(&env, &DataKey::Operator)?.require_auth();
        if grade == Grade::Pending {
            return Err(Error::InvalidGrade);
        }
        let mut site = storage::site(&env, &site_id)?;

        let mut has_pass = false;
        for id in attestation_ids.iter() {
            let recorded = site
                .attestations
                .iter()
                .find(|a| a.id == id)
                .ok_or(Error::UnknownAttestation)?;
            has_pass |= recorded.verdict == Verdict::Pass;
        }
        if grade != Grade::Rejected && !has_pass {
            return Err(Error::NoPassingAttestation);
        }

        site.grade = grade;
        site.updated_at = env.ledger().timestamp();
        storage::set_site(&env, &site_id, &site);

        SiteGraded {
            site_id,
            grade,
            attestation_ids,
        }
        .publish(&env);
        Ok(())
    }

    /// New documents (for example a perfected title) reset the grade to Pending and clear
    /// the recorded attestations, which were made against the old documents. Builders are
    /// kept. Owner auth. The hash must be non-zero. See spec "Site Registry".
    pub fn update_documents(
        env: Env,
        site_id: BytesN<32>,
        title_docs_hash: BytesN<32>,
    ) -> Result<(), Error> {
        bump_instance(&env);
        let mut site = storage::site(&env, &site_id)?;
        site.owner.require_auth();
        if is_zero(&title_docs_hash) {
            return Err(Error::InvalidHash);
        }

        site.title_docs_hash = title_docs_hash.clone();
        site.grade = Grade::Pending;
        site.attestations = Vec::new(&env);
        site.updated_at = env.ledger().timestamp();
        storage::set_site(&env, &site_id, &site);

        DocumentsUpdated {
            site_id,
            title_docs_hash,
        }
        .publish(&env);
        Ok(())
    }

    /// Allows `builder` to create projects on the site, in any grade. The builder must not
    /// be the owner or this contract. Owner auth. See spec "Site Registry".
    pub fn add_builder(env: Env, site_id: BytesN<32>, builder: Address) -> Result<(), Error> {
        bump_instance(&env);
        let mut site = storage::site(&env, &site_id)?;
        site.owner.require_auth();
        if builder == site.owner || builder == env.current_contract_address() {
            return Err(Error::InvalidBuilder);
        }
        if site.builders.contains(&builder) {
            return Err(Error::BuilderExists);
        }
        if site.builders.len() >= MAX_BUILDERS {
            return Err(Error::TooManyBuilders);
        }

        site.builders.push_back(builder.clone());
        site.updated_at = env.ledger().timestamp();
        storage::set_site(&env, &site_id, &site);

        BuilderAdded { site_id, builder }.publish(&env);
        Ok(())
    }

    /// Removes `builder` from the site. Only blocks new projects; existing escrows never
    /// read the site. Owner auth. See spec "Site Registry".
    pub fn remove_builder(env: Env, site_id: BytesN<32>, builder: Address) -> Result<(), Error> {
        bump_instance(&env);
        let mut site = storage::site(&env, &site_id)?;
        site.owner.require_auth();
        let position = site
            .builders
            .first_index_of(&builder)
            .ok_or(Error::BuilderNotFound)?;

        site.builders.remove(position);
        site.updated_at = env.ledger().timestamp();
        storage::set_site(&env, &site_id, &site);

        BuilderRemoved { site_id, builder }.publish(&env);
        Ok(())
    }

    /// Records `(attestation_id, verdict)` on the site at index `milestone_id` while it is
    /// Pending, up to `MAX_SITE_ATTESTATIONS`. Emits `site_attested` either way. Registry
    /// auth only. Implements `AttestationTarget`. See spec "Site Registry".
    pub fn on_attestation(
        env: Env,
        milestone_id: u32,
        attestation_id: u64,
        inspector: Address,
        verdict: Verdict,
        is_recheck: bool,
    ) -> Result<(), Error> {
        // The registry has already checked the inspector and the re-check rules.
        let _ = (inspector, is_recheck);
        bump_instance(&env);
        storage::instance_address(&env, &DataKey::Registry)?.require_auth();
        let site_id = storage::site_id_at(&env, milestone_id)?;
        let mut site = storage::site(&env, &site_id)?;

        let recorded = site.grade == Grade::Pending;
        if recorded {
            if site.attestations.len() >= MAX_SITE_ATTESTATIONS {
                return Err(Error::TooManyAttestations);
            }
            site.attestations.push_back(SiteAttestation {
                id: attestation_id,
                verdict,
            });
            site.updated_at = env.ledger().timestamp();
            storage::set_site(&env, &site_id, &site);
        }

        SiteAttested {
            site_id,
            attestation_id,
            verdict,
            recorded,
        }
        .publish(&env);
        Ok(())
    }

    /// Rotates the operator key. Governance auth. Setting the current operator again is
    /// allowed and still emits `operator_set`. See spec "Site Registry".
    pub fn set_operator(env: Env, new: Address) -> Result<(), Error> {
        bump_instance(&env);
        storage::instance_address(&env, &DataKey::Governance)?.require_auth();
        let old = storage::instance_address(&env, &DataKey::Operator)?;
        env.storage().instance().set(&DataKey::Operator, &new);
        OperatorSet { old, new }.publish(&env);
        Ok(())
    }

    /// The owner, then the builders, of the site at index `milestone_id`. Implements
    /// `AttestationTarget`. See spec "Site Registry".
    pub fn get_parties(env: Env, milestone_id: u32) -> Result<Vec<Address>, Error> {
        bump_instance(&env);
        let site_id = storage::site_id_at(&env, milestone_id)?;
        let site = storage::site(&env, &site_id)?;
        let mut parties = Vec::from_array(&env, [site.owner]);
        parties.append(&site.builders);
        Ok(parties)
    }

    /// See spec "Site Registry".
    pub fn get_site(env: Env, site_id: BytesN<32>) -> Result<Site, Error> {
        bump_instance(&env);
        storage::site(&env, &site_id)
    }

    /// Implements `SiteReader`, for the Factory. See spec "Site Registry".
    pub fn get_grade(env: Env, site_id: BytesN<32>) -> Option<Grade> {
        bump_instance(&env);
        storage::find_site(&env, &site_id).map(|site| site.grade)
    }

    /// True if `who` is the site's owner or one of its builders; false for an unknown
    /// site. Implements `SiteReader`, for the Factory. See spec "Site Registry".
    pub fn can_build(env: Env, site_id: BytesN<32>, who: Address) -> bool {
        bump_instance(&env);
        storage::find_site(&env, &site_id)
            .is_some_and(|site| site.owner == who || site.builders.contains(&who))
    }

    /// See spec "Shared conventions".
    pub fn version(_env: Env) -> u32 {
        1
    }
}

/// `sha256(owner.to_xdr() ‖ boundary_hash)`. See spec "Site Registry".
fn site_id(env: &Env, owner: &Address, boundary_hash: &BytesN<32>) -> BytesN<32> {
    let mut preimage: Bytes = owner.clone().to_xdr(env);
    preimage.append(&Bytes::from(boundary_hash));
    env.crypto().sha256(&preimage).into()
}

/// True if every byte of `hash` is zero.
fn is_zero(hash: &BytesN<32>) -> bool {
    hash.to_array() == [0u8; 32]
}
