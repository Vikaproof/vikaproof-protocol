//! See spec "Attestation Registry > Errors". Codes are never reused.

use soroban_sdk::contracterror;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    AlreadyInitialized = 1,
    NotInitialized = 2,
    Unauthorized = 3,
    InspectorNotFound = 4,
    InspectorInactive = 5,
    InspectorExists = 6,
    UnknownProject = 7,
    ConflictOfInterest = 8,
    AlreadyAssigned = 9,
    NotAssigned = 10,
    AssignmentUsed = 11,
    AssignmentExpired = 12,
    InvalidHash = 13,
    InvalidConfig = 14,
    /// A counter would overflow. Unreachable in practice.
    Overflow = 15,
}
