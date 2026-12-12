//! Storage keys. See spec "Project Escrow > Storage".

use soroban_sdk::contracttype;

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DataKey {
    /// instance: Config
    Config,
    /// instance: u32
    MilestoneCount,
    /// persistent: Milestone
    Milestone(u32),
    /// persistent: PendingPayee
    PendingPayee(u32),
}
