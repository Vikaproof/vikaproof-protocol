//! The Factory has no types of its own; it builds the escrow's shared `Config` and passes
//! `MilestoneInput`s through. See spec "Project Factory".

pub use vikaproof_shared::types::{Config, Grade, Kind, MilestoneInput, DEFAULT_PAYEE_DELAY};
