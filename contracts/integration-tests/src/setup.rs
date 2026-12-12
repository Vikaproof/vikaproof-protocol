use attestation_registry::{AttestationRegistry, AttestationRegistryClient};
use project_escrow::{ProjectEscrow, ProjectEscrowClient};
use project_factory::{ProjectFactory, ProjectFactoryClient};
use site_registry::{SiteRegistry, SiteRegistryClient};
use soroban_sdk::Env;

/// All four contracts registered in one `Env`, not yet initialised.
///
/// The escrow is registered directly for now; once `create_project` is implemented it
/// should be deployed through the Factory from an uploaded Wasm hash.
pub struct Setup<'a> {
    #[expect(dead_code, reason = "read by feature tests as they land")]
    pub env: Env,
    pub registry: AttestationRegistryClient<'a>,
    pub escrow: ProjectEscrowClient<'a>,
    pub factory: ProjectFactoryClient<'a>,
    pub sites: SiteRegistryClient<'a>,
}

impl Setup<'_> {
    pub fn new() -> Self {
        let env = Env::default();
        let registry = AttestationRegistryClient::new(&env, &env.register(AttestationRegistry, ()));
        let escrow = ProjectEscrowClient::new(&env, &env.register(ProjectEscrow, ()));
        let factory = ProjectFactoryClient::new(&env, &env.register(ProjectFactory, ()));
        let sites = SiteRegistryClient::new(&env, &env.register(SiteRegistry, ()));
        Setup {
            env,
            registry,
            escrow,
            factory,
            sites,
        }
    }
}
