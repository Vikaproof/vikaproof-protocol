//! Event fixtures for the SDK and indexer: the full ordered event list, from every
//! contract, of scenarios 1, 3 and 6, saved under `sdk/fixtures/`. Each test fails if the
//! events change without the fixture being regenerated with `just fixtures`.
extern crate std;

use std::{format, string::String};

use super::{scenarios, World};

const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../sdk/fixtures/");

/// Runs `scenario` while recording and compares the events with `sdk/fixtures/<name>.json`.
/// With `VIKAPROOF_WRITE_FIXTURES=1` (what `just fixtures` sets) it rewrites the file.
fn check(name: &str, scenario: fn(&World)) {
    let w = World::new();
    w.start_recording();
    scenario(&w);
    let mut json = serde_json::to_string_pretty(&w.fixture(name)).unwrap();
    json.push('\n');
    let path = format!("{DIR}{name}.json");

    if std::env::var("VIKAPROOF_WRITE_FIXTURES").is_ok_and(|v| v == "1") {
        std::fs::create_dir_all(DIR).unwrap();
        std::fs::write(&path, &json).unwrap();
        return;
    }
    let saved: String = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("{path} is missing; run `just fixtures`"));
    assert!(
        saved == json,
        "the events of `{name}` changed; check the change, then run `just fixtures` to \
         regenerate {path}"
    );
}

#[test]
fn happy_path_events_match_the_fixture() {
    check("happy_path", scenarios::happy_path_two_inspectors);
}

#[test]
fn challenge_events_match_the_fixture() {
    check("challenge", scenarios::challenge_then_recheck);
}

#[test]
fn unpayable_payee_events_match_the_fixture() {
    check("unpayable_payee", scenarios::unpayable_payee);
}
