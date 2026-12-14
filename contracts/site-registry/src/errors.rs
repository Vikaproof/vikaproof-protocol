//! See spec "Site Registry". Codes are never reused.

use soroban_sdk::contracterror;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    AlreadyInitialized = 1,
    NotInitialized = 2,
    /// Reserved; a failed `require_auth` aborts the call instead of returning this.
    Unauthorized = 3,
    SiteNotFound = 4,
    SiteExists = 5,
    UnknownAttestation = 6,
    InvalidHash = 7,
    NoPassingAttestation = 8,
    TooManyAttestations = 9,
    InvalidGrade = 10,
    Overflow = 11,
    TooManyBuilders = 12,
    BuilderExists = 13,
    BuilderNotFound = 14,
    InvalidBuilder = 15,
}
