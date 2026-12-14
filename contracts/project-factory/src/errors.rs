//! See spec "Project Factory". Codes are never reused.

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
    SiteRejected = 5,
    Paused = 6,
    EmptyMilestones = 7,
    TokenNotAllowed = 8,
    InvalidConfig = 9,
    SiteNotApproved = 10,
    NotAuthorisedForSite = 11,
    ProjectExists = 12,
    TooManyMilestones = 13,
    /// The escrow's `init` rejected a milestone (amount, passes, window or payee).
    InvalidMilestones = 14,
}
