//! Limits on a project's schedule and delays, checked by the escrow (and, for delays,
//! the Factory), and on the lists a site holds, checked by the Site Registry.
//! See spec "Project Escrow > Milestone input rules" and "Site Registry".

/// Longest challenge window a milestone may have: 30 days, in seconds.
pub const MAX_CHALLENGE_WINDOW: u64 = 30 * 24 * 60 * 60;
/// Most passing inspections a milestone may require.
pub const MAX_REQUIRED_PASSES: u32 = 5;
/// Most milestones a project may have, across `init` and every `add_milestones`.
pub const MAX_MILESTONES: u32 = 64;
/// Longest `payee_delay` or `ready_timeout`: 30 days, in seconds.
pub const MAX_DELAY: u64 = 30 * 24 * 60 * 60;
/// Most attestations a site records while Pending.
pub const MAX_SITE_ATTESTATIONS: u32 = 32;
/// Most builders a site owner may authorise.
pub const MAX_BUILDERS: u32 = 5;
