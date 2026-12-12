//! Event conventions. See spec "Shared conventions".
//!
//! Every event has the topics `(contract_tag, event_name)` and a typed struct as data.
//! Define each event with soroban-sdk's `#[contractevent]`, which publishes exactly that
//! shape and adds the event to the contract spec for bindings:
//!
//! ```ignore
//! #[contractevent(topics = ["escrow", "funded"])]
//! pub struct Funded { pub ids: Vec<u32>, pub total: i128 }
//!
//! Funded { ids, total }.publish(&env);
//! ```
//!
//! The macro takes string literals, so the tags below are for tests, indexers and the SDK,
//! and each contract's `events.rs` lists its event names.

/// Topic 0 for Attestation Registry events.
pub const TAG_REGISTRY: &str = "registry";
/// Topic 0 for Project Escrow events.
pub const TAG_ESCROW: &str = "escrow";
/// Topic 0 for Project Factory events.
pub const TAG_FACTORY: &str = "factory";
/// Topic 0 for Site Registry events.
pub const TAG_SITES: &str = "sites";
