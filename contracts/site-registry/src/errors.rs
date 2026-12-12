//! See spec "Site Registry". Codes are never reused.

use soroban_sdk::contracterror;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    AlreadyInitialized = 1,
    NotInitialized = 2,
    Unauthorized = 3,
    SiteNotFound = 4,
    SiteExists = 5,
    UnknownAttestation = 6,
    InvalidHash = 7,
    NoPassingAttestation = 8,
}
