//! Project Factory: deploys one Project Escrow per project from a Wasm hash fixed at
//! `init`, is the source of truth for which escrows are genuine, keeps the token
//! allowlist and the delays new projects copy, and holds the global pause flag.
//! See spec "Project Factory".
#![no_std]

pub mod errors;
pub mod events;
pub mod storage;
pub mod types;

#[cfg(test)]
mod test;

use soroban_sdk::{
    contract, contractimpl, xdr::ToXdr, Address, Bytes, BytesN, ContractExecutable, Env, Vec,
};
use vikaproof_shared::interfaces::{EscrowInitClient, SiteReaderClient};
use vikaproof_shared::limits::{MAX_DELAY, MAX_MILESTONES};
use vikaproof_shared::ttl::bump_instance;

use events::{
    Initialized, Paused, PayeeDelaySet, ProjectCreated, ReadyTimeoutSet, TokenAllowed, Unpaused,
};
use storage::DataKey;

pub use errors::Error;
pub use types::{Config, FactoryConfig, Grade, MilestoneInput};

#[contract]
pub struct ProjectFactory;

#[contractimpl]
impl ProjectFactory {
    /// Stores config. Governance auth, once. Delays must be in `1..=MAX_DELAY` and the
    /// escrow Wasm hash non-zero, else `InvalidConfig`. The hash can't be changed later.
    /// See spec "Project Factory".
    pub fn init(
        env: Env,
        governance: Address,
        registry: Address,
        site_registry: Address,
        escrow_wasm_hash: BytesN<32>,
        payee_delay: u64,
        ready_timeout: u64,
    ) -> Result<(), Error> {
        bump_instance(&env);
        if storage::is_initialized(&env) {
            return Err(Error::AlreadyInitialized);
        }
        governance.require_auth();
        check_delay(payee_delay)?;
        check_delay(ready_timeout)?;
        if escrow_wasm_hash.to_array() == [0u8; 32] {
            return Err(Error::InvalidConfig);
        }

        storage::set_config(
            &env,
            &FactoryConfig {
                governance: governance.clone(),
                registry: registry.clone(),
                site_registry: site_registry.clone(),
                escrow_wasm_hash: escrow_wasm_hash.clone(),
                payee_delay,
                ready_timeout,
                paused: false,
            },
        );

        Initialized {
            governance,
            registry,
            site_registry,
            escrow_wasm_hash,
            payee_delay,
            ready_timeout,
        }
        .publish(&env);
        Ok(())
    }

    /// Checks the token, the schedule size and the site, deploys an escrow at
    /// `project_address(owner, salt)`, initialises it through `EscrowInit` and records
    /// it. Returns the escrow address. Owner auth. See spec "Project Factory".
    pub fn create_project(
        env: Env,
        owner: Address,
        token: Address,
        site_id: BytesN<32>,
        milestones: Vec<MilestoneInput>,
        salt: BytesN<32>,
    ) -> Result<Address, Error> {
        bump_instance(&env);
        let config = storage::config(&env)?;
        owner.require_auth();
        if config.paused {
            return Err(Error::Paused);
        }
        if !storage::has_flag(&env, &DataKey::AllowedToken(token.clone())) {
            return Err(Error::TokenNotAllowed);
        }
        if milestones.is_empty() {
            return Err(Error::EmptyMilestones);
        }
        if milestones.len() > MAX_MILESTONES {
            return Err(Error::TooManyMilestones);
        }

        let sites = SiteReaderClient::new(&env, &config.site_registry);
        match sites.get_grade(&site_id) {
            None => return Err(Error::SiteNotFound),
            Some(Grade::Rejected) => return Err(Error::SiteRejected),
            Some(Grade::Pending) => return Err(Error::SiteNotApproved),
            Some(Grade::Approved) | Some(Grade::ApprovedWithRisk) => {}
        }
        if !sites.can_build(&site_id, &owner) {
            return Err(Error::NotAuthorisedForSite);
        }

        let deployer = env
            .deployer()
            .with_current_contract(contract_salt(&env, &owner, &salt));
        if storage::has_flag(&env, &DataKey::IsProject(deployer.deployed_address())) {
            return Err(Error::ProjectExists);
        }
        // A plain Wasm executable, not an external reference, so nobody (including this
        // Factory) can change the escrow's code after deployment.
        let escrow = deployer.deploy_contract(
            ContractExecutable::Wasm(config.escrow_wasm_hash.clone()),
            (),
        );

        let escrow_config = Config {
            owner: owner.clone(),
            token: token.clone(),
            registry: config.registry,
            factory: env.current_contract_address(),
            governance: config.governance,
            site_id: site_id.clone(),
            payee_delay: config.payee_delay,
            ready_timeout: config.ready_timeout,
            paused: false,
        };
        // An error here returns from this call, which reverts the deployment as well.
        if EscrowInitClient::new(&env, &escrow)
            .try_init(&escrow_config, &milestones)
            .is_err()
        {
            return Err(Error::InvalidMilestones);
        }
        storage::set_flag(&env, &DataKey::IsProject(escrow.clone()));

        ProjectCreated {
            owner,
            escrow: escrow.clone(),
            site_id,
            token,
        }
        .publish(&env);
        Ok(escrow)
    }

    /// The address `create_project(owner, .., salt)` deploys to. See spec "Project Factory".
    pub fn project_address(env: Env, owner: Address, salt: BytesN<32>) -> Address {
        bump_instance(&env);
        env.deployer()
            .with_current_contract(contract_salt(&env, &owner, &salt))
            .deployed_address()
    }

    /// True only for escrows this Factory deployed. Implements `ProjectIndex`.
    /// See spec "Project Factory".
    pub fn is_project(env: Env, escrow: Address) -> bool {
        bump_instance(&env);
        storage::has_flag(&env, &DataKey::IsProject(escrow))
    }

    /// Global pause flag, checked by every escrow in `fund` and `release`; false before
    /// `init`. Implements `ProjectIndex`. See spec "Project Factory" and "Governance > Pause".
    pub fn is_paused(env: Env) -> bool {
        bump_instance(&env);
        storage::config(&env).is_ok_and(|config| config.paused)
    }

    /// Adds or removes a token from the allowlist. Governance auth. Emits `token_allowed`
    /// even if unchanged. See spec "Project Factory".
    pub fn set_token_allowed(env: Env, token: Address, allowed: bool) -> Result<(), Error> {
        bump_instance(&env);
        storage::config(&env)?.governance.require_auth();
        let key = DataKey::AllowedToken(token.clone());
        if allowed {
            storage::set_flag(&env, &key);
        } else {
            env.storage().persistent().remove(&key);
        }
        TokenAllowed { token, allowed }.publish(&env);
        Ok(())
    }

    /// Sets `payee_delay` for new projects; existing projects keep theirs. Governance auth.
    /// See spec "Project Factory".
    pub fn set_payee_delay(env: Env, seconds: u64) -> Result<(), Error> {
        bump_instance(&env);
        let mut config = storage::config(&env)?;
        config.governance.require_auth();
        check_delay(seconds)?;
        config.payee_delay = seconds;
        storage::set_config(&env, &config);
        PayeeDelaySet { seconds }.publish(&env);
        Ok(())
    }

    /// Sets `ready_timeout` for new projects; existing projects keep theirs. Governance
    /// auth. See spec "Project Factory".
    pub fn set_ready_timeout(env: Env, seconds: u64) -> Result<(), Error> {
        bump_instance(&env);
        let mut config = storage::config(&env)?;
        config.governance.require_auth();
        check_delay(seconds)?;
        config.ready_timeout = seconds;
        storage::set_config(&env, &config);
        ReadyTimeoutSet { seconds }.publish(&env);
        Ok(())
    }

    /// Sets the global pause flag. Governance auth.
    /// See spec "Project Factory" and "Governance > Pause".
    pub fn pause(env: Env) -> Result<(), Error> {
        set_paused(&env, true)
    }

    /// Clears the global pause flag. Governance auth.
    /// See spec "Project Factory" and "Governance > Pause".
    pub fn unpause(env: Env) -> Result<(), Error> {
        set_paused(&env, false)
    }

    /// See spec "Project Factory".
    pub fn get_config(env: Env) -> Result<FactoryConfig, Error> {
        bump_instance(&env);
        storage::config(&env)
    }

    /// See spec "Project Factory".
    pub fn is_token_allowed(env: Env, token: Address) -> bool {
        bump_instance(&env);
        storage::has_flag(&env, &DataKey::AllowedToken(token))
    }

    /// See spec "Shared conventions".
    pub fn version(_env: Env) -> u32 {
        1
    }
}

/// `payee_delay` and `ready_timeout` must be in `1..=MAX_DELAY`.
fn check_delay(seconds: u64) -> Result<(), Error> {
    if seconds == 0 || seconds > MAX_DELAY {
        return Err(Error::InvalidConfig);
    }
    Ok(())
}

/// `sha256(owner.to_xdr() ‖ salt)`, so one owner can't take another's escrow address.
/// See spec "Project Factory".
fn contract_salt(env: &Env, owner: &Address, salt: &BytesN<32>) -> BytesN<32> {
    let mut preimage: Bytes = owner.clone().to_xdr(env);
    preimage.append(&Bytes::from(salt));
    env.crypto().sha256(&preimage).into()
}

fn set_paused(env: &Env, paused: bool) -> Result<(), Error> {
    bump_instance(env);
    let mut config = storage::config(env)?;
    config.governance.require_auth();
    config.paused = paused;
    storage::set_config(env, &config);

    let by = config.governance;
    if paused {
        Paused { by }.publish(env);
    } else {
        Unpaused { by }.publish(env);
    }
    Ok(())
}
