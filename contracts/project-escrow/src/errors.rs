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
}
