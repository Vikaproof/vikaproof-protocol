//! See spec "Project Factory". Codes are never reused.

use soroban_sdk::contracterror;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    AlreadyInitialized = 1,
    NotInitialized = 2,
    Unauthorized = 3,
    SiteNotFound = 4,
    SiteRejected = 5,
    Paused = 6,
    EmptyMilestones = 7,
    TokenNotAllowed = 8,
}
