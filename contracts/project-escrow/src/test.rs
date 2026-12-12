use super::*;

#[test]
fn version_is_1() {
    let env = Env::default();
    let id = env.register(ProjectEscrow, ());
    let client = ProjectEscrowClient::new(&env, &id);
    assert_eq!(client.version(), 1);
}
