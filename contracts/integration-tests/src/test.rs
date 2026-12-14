use project_escrow::ProjectEscrowClient;

use crate::setup::{wasm, Setup};

#[test]
fn every_contract_reports_version_1() {
    let s = Setup::new();
    let escrow = s.env.register(wasm("project_escrow").as_slice(), ());
    assert_eq!(s.registry.version(), 1);
    assert_eq!(ProjectEscrowClient::new(&s.env, &escrow).version(), 1);
    assert_eq!(s.factory.version(), 1);
    assert_eq!(s.sites.version(), 1);
}
