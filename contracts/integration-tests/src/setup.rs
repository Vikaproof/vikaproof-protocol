extern crate std;

use attestation_registry::{AttestationRegistry, AttestationRegistryClient, Tier, Verdict};
use project_factory::{ProjectFactory, ProjectFactoryClient};
use site_registry::{Grade, SiteRegistry, SiteRegistryClient};
use soroban_sdk::{
    testutils::{Address as _, Ledger as _, StellarAssetIssuer},
    token::{StellarAssetClient, TokenClient},
    vec, Address, BytesN, Env,
};

const WASM_DIR: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../target/wasm32v1-none/release/"
);

/// Mainnet values.
pub const PAYEE_DELAY: u64 = 172_800;
pub const READY_TIMEOUT: u64 = 1_209_600;
pub const ASSIGNMENT_TTL: u64 = 604_800;
pub const START: u64 = 1_750_000_000;

/// A release Wasm from `target/wasm32v1-none/release` (`just build`, which `just test`
/// runs first).
pub fn wasm(name: &str) -> std::vec::Vec<u8> {
    let path = std::format!("{WASM_DIR}{name}.wasm");
    std::fs::read(&path).unwrap_or_else(|_| panic!("{path} not found; run `just build` first"))
}

/// The real Attestation Registry, Site Registry and Project Factory in one `Env`, each
/// initialised against the others, with the escrow Wasm uploaded and a Stellar Asset
/// Contract token on the Factory's allowlist. All auths are mocked; tests that check
/// auth set their own.
pub struct Setup<'a> {
    pub env: Env,
    pub registry: AttestationRegistryClient<'a>,
    pub factory: ProjectFactoryClient<'a>,
    pub sites: SiteRegistryClient<'a>,
    pub token: TokenClient<'a>,
    /// The token's issuer, to block and unblock holders.
    pub issuer: StellarAssetIssuer,
    pub governance: Address,
}

impl Setup<'_> {
    pub fn new() -> Self {
        let env = Env::default();
        env.ledger().set_timestamp(START);
        env.mock_all_auths();
        let registry = AttestationRegistryClient::new(&env, &env.register(AttestationRegistry, ()));
        let factory = ProjectFactoryClient::new(&env, &env.register(ProjectFactory, ()));
        let sites = SiteRegistryClient::new(&env, &env.register(SiteRegistry, ()));
        let governance = Address::generate(&env);
        let operator = Address::generate(&env);
        let escrow_wasm_hash = env
            .deployer()
            .upload_contract_wasm(wasm("project_escrow").as_slice());
        let sac = env.register_stellar_asset_contract_v2(Address::generate(&env));

        registry.init(
            &governance,
            &operator,
            &factory.address,
            &sites.address,
            &ASSIGNMENT_TTL,
        );
        sites.init(&governance, &operator, &registry.address);
        factory.init(
            &governance,
            &registry.address,
            &sites.address,
            &escrow_wasm_hash,
            &PAYEE_DELAY,
            &READY_TIMEOUT,
        );
        factory.set_token_allowed(&sac.address(), &true);

        Setup {
            token: TokenClient::new(&env, &sac.address()),
            issuer: sac.issuer(),
            env,
            registry,
            factory,
            sites,
            governance,
        }
    }

    pub fn hash(&self, byte: u8) -> BytesN<32> {
        BytesN::from_array(&self.env, &[byte; 32])
    }

    pub fn mint(&self, to: &Address, amount: i128) {
        StellarAssetClient::new(&self.env, &self.token.address).mint(to, &amount);
    }

    /// A new active inspector.
    pub fn inspector(&self) -> Address {
        let inspector = Address::generate(&self.env);
        self.registry
            .register_inspector(&inspector, &Tier::Professional, &self.hash(50));
        inspector
    }

    /// Assigns a new inspector to `(target, milestone_id)` and submits `verdict`.
    /// Returns the attestation ID.
    pub fn check(&self, target: &Address, milestone_id: u32, verdict: Verdict) -> u64 {
        let inspector = self.inspector();
        self.registry
            .assign(target, &milestone_id, &inspector, &false);
        self.submit(&inspector, target, milestone_id, verdict)
    }

    pub fn submit(
        &self,
        inspector: &Address,
        target: &Address,
        milestone_id: u32,
        verdict: Verdict,
    ) -> u64 {
        self.registry.submit_attestation(
            inspector,
            target,
            &milestone_id,
            &verdict,
            &self.hash(51),
            &self.hash(52),
            &self.hash(53),
        )
    }

    /// Registers a site for `owner` with boundary `boundary`, has it checked with a Pass
    /// and graded Approved. Returns its ID.
    pub fn approved_site(&self, owner: &Address, boundary: u8) -> BytesN<32> {
        let site_id = self
            .sites
            .register_site(owner, &self.hash(boundary), &self.hash(9));
        let index = self.sites.get_site(&site_id).index;
        let pass = self.check(&self.sites.address, index, Verdict::Pass);
        self.sites
            .record_grade(&site_id, &Grade::Approved, &vec![&self.env, pass]);
        site_id
    }
}
