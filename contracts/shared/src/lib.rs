//! Shared types, cross-contract interfaces and helpers for the Vikaproof Protocol.
//!
//! This crate is a plain library, not a contract. Contracts depend on it instead of on
//! each other, which keeps the crate graph acyclic. See `docs/spec.md`.
#![no_std]

pub mod events;
pub mod interfaces;
pub mod limits;
pub mod ttl;
pub mod types;
