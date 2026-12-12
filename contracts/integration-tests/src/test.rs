use crate::setup::Setup;

#[test]
fn every_contract_reports_version_1() {
    let s = Setup::new();
    assert_eq!(s.registry.version(), 1);
    assert_eq!(s.escrow.version(), 1);
    assert_eq!(s.factory.version(), 1);
    assert_eq!(s.sites.version(), 1);
}
