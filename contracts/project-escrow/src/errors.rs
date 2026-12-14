//! See spec "Project Escrow > Errors". Codes are never reused.

use soroban_sdk::contracterror;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    AlreadyInitialized = 1,
    Unauthorized = 2,
    MilestoneNotFound = 3,
    WrongState = 4,
    InvalidAmount = 5,
    Paused = 6,
    WindowOpen = 7,
    WindowClosed = 8,
    DuplicateInspector = 9,
    NoPendingPayee = 10,
    DelayNotElapsed = 11,
    EmptyInput = 12,
    NotInitialized = 13,
    /// An amount total would overflow `i128`.
    Overflow = 14,
    /// `required_passes` or `challenge_window` is zero or above its limit, or the payee is
    /// the escrow itself.
    InvalidMilestone = 15,
    /// A token transfer in `fund`, `refund` or `release` failed.
    TransferFailed = 16,
    /// `payee_delay` or `ready_timeout` is zero or above `MAX_DELAY`.
    InvalidConfig = 17,
    /// The schedule would exceed `MAX_MILESTONES`.
    TooManyMilestones = 18,
}
