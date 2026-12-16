# Vikaproof Protocol: On-chain Specification v0.3

Dec 15, 2026 · @McDavid Ojukwu

## Overview

The Vikaproof Protocol is a set of Soroban contracts that releases money for a physical project only after independent inspectors attest that each stage is done. **Status: v0 contracts implemented and tested.** Nothing is deployed to mainnet, and nothing is audited; the spec will be frozen as v1.0 for the audit. This document is what you build, test and audit against. Vikaproof is the product, and the Vikaproof Protocol is its open-source on-chain layer.

**What the protocol guarantees**

- Money for a milestone leaves escrow only to that milestone's payee, or back to the owner.
- A release needs a set number of passing attestations from assigned, distinct inspectors, plus a closed challenge window.
- Nobody, including the platform and governance, can withdraw or redirect escrowed funds.
- Once a milestone is funded, a payee change needs the owner's signature and a waiting period.
- Every inspection, release and refund is recorded on-chain and visible to anyone.

**Scope**

| Version | Contracts | Purpose |
| --- | --- | --- |
| v0 (build first) | Attestation Registry, Project Escrow, Project Factory, Site Registry | Working protocol on testnet, then mainnet after audit |
| v1 (after pilot data) | Bond Vault, Dispute Module | Inspector bonds, slashing, on-chain dispute votes |

The protocol speaks of generic deliverables and payees, not houses. Any app that pays for physical work after verification (farms, school buildings, NGO projects) can use it.

## Protocol architecture

Four contracts make up v0, and only the Project Escrow ever holds tokens. The others decide who may act and record what happened.

&#91;embedded content: protocol architecture · 4 contracts, 4 actors\]

The Factory deploys an escrow per project. The Attestation Registry checks with the Factory that an escrow is genuine before assigning inspectors, then notifies the escrow of each verdict. The Site Registry blocks projects on rejected land. Releases go from the escrow, through the USDC token contract, to the licensed partner's address. Anyone can call `release` once the rules are met, and in practice the platform's keeper does it.

## Actors and permissions

Six actors touch the protocol, and none of the platform-side actors can move funds.

| Actor | Address type | Can | Cannot |
| --- | --- | --- | --- |
| Owner | Smart wallet (C-address) controlled by the owner's passkeys | Register a site, update its documents and choose who else may build on it. Create a project on a site they own or are a builder on, fund milestones, approve early, challenge, refund unreleased milestones, propose payee changes (with the payee's co-signature once the milestone is Ready), cancel them, add milestones, order a re-check | Release without the required passes. Refund a milestone in review or approved, or a Ready milestone before the Ready timeout |
| Payee | Licensed payout partner's Stellar address, with a payout reference per milestone | Receive releases. Mark a milestone ready (through a signer the owner names at creation). Co-sign, or cancel, a payee change once the milestone is Ready | Change amounts or destinations |
| Inspector | Inspector's passkey smart wallet | Submit an attestation for a milestone assigned to them | Attest without an assignment. Attest on a project where they are owner, payee or ready-signer, or on a site where they are its owner or a builder. Attest twice for one milestone |
| Operator | Platform backend key (multisig recommended) | Register and suspend inspectors, assign inspectors, order re-checks, record site grades | Transfer tokens. Change payees, amounts or states except through the functions listed |
| Governance | Multisig of team and outside signers | Pause and unpause releases, rotate the operator, propose and execute timelocked upgrades | Transfer tokens. Bypass the upgrade timelock |
| Anyone | Any address | Call `release` and `execute_payee` once conditions are met, read all state, extend TTLs | Anything else |

**Why `release` is open to anyone:** once the rules are satisfied, nobody should be able to block payment. A keeper bot run by the platform calls it in practice, but if the platform disappears, the owner, the payee or anyone else can still trigger it.

**Operator power and its limits:** the operator decides which inspector is assigned. That is its most sensitive power. The owner can always order an extra re-check, assignments are public events, and v1 adds verifiable randomness.

## Shared conventions

All contracts follow the same rules for tokens, time, IDs, hashes, authorization and storage, so they compose cleanly.

| Topic | Convention |
| --- | --- |
| Token | A SEP-41 token through its Stellar Asset Contract, on the Factory's allowlist (`set_token_allowed`). v0 allows only the USDC Stellar Asset Contract. The token address is fixed per project at creation |
| Amounts | `i128` in the token's smallest unit (USDC on Stellar uses 7 decimals). Every amount must be greater than zero |
| Time | Windows and delays use the ledger timestamp in seconds (`env.ledger().timestamp()`). TTLs use ledger sequence numbers |
| Project ID | The address of the project's escrow contract |
| Milestone ID | `u32`, its index in the project's schedule, starting at 0 |
| Attestation ID | `u64`, a counter in the Attestation Registry |
| Hashes | `BytesN<32>`, SHA-256 of a canonical manifest (sorted-key JSON). Files stay off-chain; the hash proves they were not changed |
| Authorization | Every state-changing call starts with `require_auth()` on the acting address. Contract-to-contract trust is checked by calling `require_auth()` on the stored address of the expected caller contract |
| Errors | One `#[contracterror]` enum per contract, `u32` codes, never reused |
| Events | Topics `(contract_tag, event_name)`, data is a typed struct, defined with `#[contractevent(topics = ["<tag>", "<name>"])]`. Tags: `"registry"`, `"escrow"`, `"factory"`, `"sites"`. Every state change emits one event |
| Version | Every contract exposes `version() -> u32` |
| Shared crate | Types used by more than one contract (`Tier`, `Verdict`, `Kind`, `State`, `Grade`, `Config`, `MilestoneInput`) live in `vikaproof-shared::types` and are re-exported by each contract. Contract-only types stay in their contract. Schedule, delay and site list limits (`MAX_CHALLENGE_WINDOW`, `MAX_REQUIRED_PASSES`, `MAX_MILESTONES`, `MAX_DELAY`, `MAX_SITE_ATTESTATIONS`, `MAX_BUILDERS`) live in `vikaproof-shared::limits` |

**Cross-contract interfaces**

Contracts never depend on each other's crates. They call each other through client traits in `vikaproof-shared::interfaces`. A contract that implements an interface exposes functions with the same names and argument types; it may return `Result<T, Error>` where the trait returns `T`.

| Trait | Functions | Implemented by | Called by |
| --- | --- | --- | --- |
| `AttestationTarget` | `on_attestation(milestone_id: u32, attestation_id: u64, inspector: Address, verdict: Verdict, is_recheck: bool)`, `get_parties(milestone_id: u32) -> Vec<Address>` | Project Escrow, Site Registry | Attestation Registry |
| `ProjectIndex` | `is_project(escrow: Address) -> bool`, `is_paused() -> bool` | Project Factory | Attestation Registry, Project Escrow |
| `SiteReader` | `get_grade(site_id: BytesN<32>) -> Option<Grade>`, `can_build(site_id: BytesN<32>, who: Address) -> bool` | Site Registry | Project Factory |
| `EscrowInit` | `init(config: Config, milestones: Vec<MilestoneInput>)` | Project Escrow | Project Factory |

**Storage and TTL**

Soroban entries expire unless their time-to-live (TTL) is extended. A build can run for one to three years, so this matters.

| Data | Storage type | TTL rule |
| --- | --- | --- |
| Config (owner, token, registry address, site, pause flag) | Instance | Extended on every call except `version()`, which reads no storage. Extending the instance also extends the contract code |
| Milestones, attestations, inspectors, sites | Persistent, one entry per item | Extended whenever read or written |
| Short-lived locks, if any | Temporary | Allowed to expire; never used for money or records |

Persistent and instance entries are archived, not deleted, when the TTL runs out, and can be restored. Temporary entries are deleted for good. Anyone can extend any entry's TTL, so the platform runs a keeper that extends every active project's entries well before expiry. Check current TTL limits at lab.stellar.org/network-limits rather than hard-coding them.

The contracts expose no `extend_*` functions. The keeper extends TTLs directly by submitting `ExtendFootprintTTL` transactions for each active entry, and so can anyone else, without the contracts' involvement. Contracts also extend entries themselves whenever they are accessed, as described above, so active entries stay live even if the keeper stops.

## Attestation Registry

The Attestation Registry is the core of the protocol: it decides who may inspect, records what they found, and tells the escrow. One instance serves every project.

### Storage

```rust
#[contracttype]
pub enum DataKey {
    Governance,                          // instance: Address
    Operator,                            // instance: Address
    Factory,                             // instance: Address, to recognise real projects
    SiteRegistry,                        // instance: Address, accepted as an attestation target
    AssignmentTtl,                       // instance: u64 seconds an assignment stays valid
    NextAttestationId,                   // instance: u64, starts at 1 (0 is never a valid ID)
    Inspector(Address),                  // persistent: Inspector
    Assignment(Address, u32, Address),   // persistent: (target, milestone or site index, inspector) -> Assignment
    Attestation(u64),                    // persistent: Attestation
    MilestoneAttestations(Address, u32), // persistent: Vec<u64>
}
```

### Types

`Tier` and `Verdict` are defined in `vikaproof-shared::types`. `Inspector`, `Assignment` and `Attestation` are local.

```rust
#[contracttype] pub enum Tier { FieldAgent, Professional }
#[contracttype] pub enum Verdict { Pass, Partial, Fail }

#[contracttype]
pub struct Inspector {
    pub tier: Tier,
    pub license_hash: BytesN<32>,  // hash of the licence record kept off-chain
    pub active: bool,
    pub jobs_done: u32,
    pub registered_at: u64,
}

#[contracttype]
pub struct RegistryConfig {             // returned by get_config, assembled from instance storage
    pub governance: Address,
    pub operator: Address,
    pub factory: Address,
    pub site_registry: Address,
    pub assignment_ttl: u64,
}

#[contracttype]
pub struct Assignment {
    pub assigned_at: u64,
    pub is_recheck: bool,
    pub used: bool,
}

#[contracttype]
pub struct Attestation {
    pub target: Address,             // the Project Escrow or the Site Registry
    pub milestone_id: u32,
    pub inspector: Address,
    pub verdict: Verdict,
    pub evidence_hash: BytesN<32>,   // manifest of photos, video, notes on IPFS
    pub geo_proof_hash: BytesN<32>,  // GPS readings checked against the site boundary
    pub challenge_hash: BytesN<32>,  // one-time code shown on camera
    pub is_recheck: bool,
    pub timestamp: u64,
}
```

### Functions

| Function | Auth | Checks | Effect |
| --- | --- | --- | --- |
| `init(governance, operator, factory, site_registry, assignment_ttl)` | Governance, once | Not already initialised (checked before auth). `assignment_ttl > 0`, else `InvalidConfig` | Stores config. `NextAttestationId` starts at 1. Emits `initialized` |
| `register_inspector(addr, tier, license_hash)` | Operator | Initialised. `license_hash` non-zero, else `InvalidHash`. Not already registered | Adds an inspector with `active: true`, `jobs_done: 0`, `registered_at` = ledger timestamp. Emits `inspector_registered` |
| `set_inspector_active(addr, active)` | Operator | Initialised. Inspector exists | Suspends or reinstates. Emits `inspector_status` even if the value is unchanged |
| `assign(target, milestone_id, inspector, is_recheck)` | Operator | In order (see *Assignment rules* below): initialised; operator auth; target accepted; inspector exists and is active; no conflict of interest; re-check rule; no blocking assignment | Stores `Assignment { assigned_at: now, is_recheck, used: false }`. Emits `assigned` |
| `submit_attestation(inspector, target, milestone_id, verdict, evidence_hash, geo_proof_hash, challenge_hash) -> u64` | Inspector | In order (see *Submission rules* below): initialised; inspector auth; inspector exists and is active; hashes non-zero; assignment exists, unused and live (`now <= assigned_at + assignment_ttl`, matching `assign`); no conflict of interest | Stores the attestation, appends it to the milestone's list, marks the assignment used, increments `jobs_done`, emits `attested`, then calls `target.on_attestation(milestone_id, id, inspector, verdict, is_recheck)` with `is_recheck` from the assignment. Returns the attestation ID |
| `set_operator(new)` | Governance | Initialised | Rotates the operator key. Setting the current operator again is allowed. Emits `operator_set` |
| `get_config() -> RegistryConfig` (fails `NotInitialized`), `get_inspector(addr) -> Inspector` (fails `InspectorNotFound`), `get_attestation(id) -> Option<Attestation>`, `get_milestone_attestations(target, milestone_id) -> Vec<u64>` (in submission order, empty if none), `get_assignment(target, milestone_id, inspector) -> Option<Assignment>` | None |  | Read-only. `get_attestation`, `get_milestone_attestations` and `get_assignment` extend their entry's TTL if present |
| `version()` | None |  | Returns the version |

**Assignment rules**

`assign` runs its checks in this order and stops at the first failure:

1. Extend the instance TTL. `NotInitialized` if the registry isn't initialised.
2. Operator auth.
3. **Target:** accepted if `target == site_registry`, or if `factory.is_project(target)` (through `ProjectIndex`) is true. Otherwise `UnknownProject`.
4. **Inspector:** `InspectorNotFound` if unknown, `InspectorInactive` if suspended. The inspector entry's TTL is extended.
5. **Conflict of interest:** if `target.get_parties(milestone_id)` (through `AttestationTarget`) contains the inspector, `ConflictOfInterest`. If the target's `get_parties` fails, the whole `assign` call aborts; only factory-approved projects and the Site Registry reach this call.
6. **Re-check rule:** if `is_recheck` is true and the inspector already has an attestation on `(target, milestone_id)` (in `MilestoneAttestations`), `ConflictOfInterest`. A re-check must come from a fresh inspector: one who still holds a live, unused normal assignment on the milestone gets `AlreadyAssigned` from step 7.
7. **Existing assignment** for `(target, milestone_id, inspector)`: if it is used, `AlreadyAssigned`. If it is unused and still live (`now <= assigned_at + assignment_ttl`), `AlreadyAssigned`. If it is unused and expired (`now > assigned_at + assignment_ttl`), it is overwritten.
8. Store the new assignment and extend its TTL, then emit `assigned`.

An assignment is live while `now <= assigned_at + assignment_ttl`; the same rule decides whether `submit_attestation` accepts it. Different inspectors can be assigned to the same milestone at once, which `required_passes = 2` needs.

**Submission rules**

`submit_attestation` runs its checks in this order and stops at the first failure:

1. Extend the instance TTL. `NotInitialized` if the registry isn't initialised.
2. Inspector auth.
3. **Inspector:** `InspectorNotFound` if unknown, `InspectorInactive` if suspended. A suspended inspector can't submit, even on an existing assignment.
4. **Hashes:** `evidence_hash`, `geo_proof_hash` and `challenge_hash` must all be non-zero, otherwise `InvalidHash`.
5. **Assignment** for `(target, milestone_id, inspector)`: missing → `NotAssigned`; used → `AssignmentUsed`; expired (`now > assigned_at + assignment_ttl`) → `AssignmentExpired`.
6. **Conflict of interest, again:** if `target.get_parties(milestone_id)` contains the inspector, `ConflictOfInterest`. Parties can change after assignment (for example through `set_payee` or `add_milestones`), so the check from `assign` is repeated here for escrow and Site Registry targets alike. The assignment stays unused, so the operator can assign someone else.
7. Take `id = NextAttestationId` and store `id + 1` (`Overflow` if it would wrap, unreachable in practice).

Then the effects, **all before any external call**: store the `Attestation` (with `is_recheck` from the assignment and `timestamp = now`), append `id` to `MilestoneAttestations(target, milestone_id)`, mark the assignment used, increment the inspector's `jobs_done` (saturating, for any verdict), and extend the TTL of every entry touched. Emit `attested`.

**Interaction last:** call `target.on_attestation(milestone_id, id, inspector, verdict, is_recheck)` and return `id`. If that call fails, the whole submission reverts: no attestation, the assignment stays unused, and `jobs_done` and `NextAttestationId` are unchanged. Soroban also forbids a contract re-entering itself, so the target can't call back into the registry during `on_attestation`.


### Errors

| Code | Name |
| --- | --- |
| 1 | AlreadyInitialized |
| 2 | NotInitialized |
| 3 | Unauthorized (reserved; signature failures abort the call instead of returning this) |
| 4 | InspectorNotFound |
| 5 | InspectorInactive |
| 6 | InspectorExists |
| 7 | UnknownProject |
| 8 | ConflictOfInterest |
| 9 | AlreadyAssigned |
| 10 | NotAssigned |
| 11 | AssignmentUsed |
| 12 | AssignmentExpired |
| 13 | InvalidHash |
| 14 | InvalidConfig |
| 15 | Overflow (unreachable in practice) |

### Events

| Event | Data |
| --- | --- |
| `initialized` | governance, operator, factory, site\_registry, assignment\_ttl |
| `operator_set` | old, new |
| `inspector_registered` | inspector, tier |
| `inspector_status` | inspector, active |
| `assigned` | target, milestone\_id, inspector, is\_recheck |
| `attested` | attestation\_id, target, milestone\_id, inspector, verdict, evidence\_hash |

## Project Escrow

Each project gets its own escrow contract, deployed by the Factory. It holds only the milestones the owner has funded, and can send each one to exactly two places: its payee or the owner.

### Storage

```rust
#[contracttype]
pub enum DataKey {
    Config,                // instance: Config
    MilestoneCount,        // instance: u32
    Milestone(u32),        // persistent: Milestone, including any pending payee change
}
```

### Types

`Config`, `MilestoneInput`, `Kind` and `State` are defined in `vikaproof-shared::types` (the Factory builds `Config` and passes `MilestoneInput`s through). `Milestone`, `PayeeChange` and `PendingPayee` are local. A pending payee change lives inside its `Milestone`, so `get_parties` reads no extra entries for it and every write that ends a milestone also clears it.

```rust
#[contracttype]
pub struct Config {
    pub owner: Address,          // owner's smart wallet
    pub token: Address,          // e.g. USDC Stellar Asset Contract
    pub registry: Address,       // Attestation Registry
    pub factory: Address,        // Project Factory that deployed this escrow
    pub governance: Address,
    pub site_id: BytesN<32>,
    pub payee_delay: u64,        // seconds, copied from the Factory's PayeeDelay at creation (mainnet: 172_800, 48 hours)
    pub ready_timeout: u64,      // seconds, copied from the Factory's ReadyTimeout at creation (mainnet: 1_209_600, 14 days)
    pub paused: bool,
}

#[contracttype] pub enum Kind { Document, PhysicalWork, Delivery }
#[contracttype] pub enum State { Draft, Funded, Ready, InReview, Challenged, Approved, Released, Refunded, Cancelled }

#[contracttype]
pub struct MilestoneInput {
    pub kind: Kind,
    pub amount: i128,
    pub payee: Address,           // licensed partner's payout address
    pub payout_ref: BytesN<32>,   // hash of the payout instruction (which bank account)
    pub ready_signer: Address,    // who may say "ready for inspection" (e.g. contractor)
    pub required_passes: u32,     // 1, or 2 for large releases
    pub challenge_window: u64,    // seconds, e.g. 259_200 (72 hours)
}

#[contracttype]
pub struct Milestone {
    pub input: MilestoneInput,
    pub state: State,
    pub passed_by: Vec<Address>,  // distinct inspectors who passed it
    pub review_started_at: u64,
    pub ready_at: u64,            // when it last became Ready (0 until then); starts the Ready timeout
    pub pending_payee: PayeeChange,
}

// A contract enum rather than Option, which #[contracttype] struct fields can't hold for custom types.
#[contracttype]
pub enum PayeeChange { None, Pending(PendingPayee) }

#[contracttype]
pub struct PendingPayee {
    pub payee: Address,
    pub payout_ref: BytesN<32>,
    pub effective_at: u64,
    pub payee_consented: bool,    // true if the current payee also signed (required from Ready onwards)
}
```

### Functions

| Function | Auth | Allowed from | Effect |
| --- | --- | --- | --- |
| `init(config, milestones)` | `config.factory`, once |  | `AlreadyInitialized` is checked before auth. Requires `config.factory.require_auth()`. A `payee_delay` or `ready_timeout` of 0 or above `MAX_DELAY` (30 days) fails with `InvalidConfig`. An empty schedule fails with `EmptyInput`, more than `MAX_MILESTONES` inputs with `TooManyMilestones`, and every input is validated (see *Milestone input rules*). Stores config and the schedule. Every milestone starts in Draft. Emits `milestones_added { first_id: 0, count }` |
| `add_milestones(inputs)` | Owner | Any time. Works while paused | Appends milestones in Draft (for BOQ revisions), with ids continuing from the current count. `EmptyInput` for an empty list; `TooManyMilestones` if the project would exceed `MAX_MILESTONES` (the sum uses checked addition, so it can't wrap); every input is validated as in `init`. All or nothing. Emits `milestones_added { first_id, count }` |
| `cancel_milestone(id)` | Owner | Draft | Cancelled. Emits `milestone_cancelled` |
| `set_payee(id, payee, payout_ref)` | Owner | Draft | Replaces payee and payout reference at once, since no money is at risk. The payee can't be the escrow itself (`InvalidMilestone`); `payout_ref` is not checked. Emits `payee_changed` |
| `fund(ids)` | Owner | Draft, not paused | Fails with `Paused` if the escrow's own `paused` flag or `factory.is_paused()` is true, then `EmptyInput` for an empty list. Each milestone becomes Funded, then the exact total is pulled from the owner's wallet with `token.transfer`. A repeated id fails with `WrongState`. Emits `funded` (see *Money movement rules*) |
| `mark_ready(id)` | Milestone's ready signer | Funded | Checks config, reads the milestone (`MilestoneNotFound`), requires the ready signer's auth, then `WrongState` unless Funded. Ready, with `ready_at = now`. Emits `ready`. The backend sees the event and assigns an inspector. Works while paused |
| `on_attestation(milestone_id, attestation_id, inspector, verdict, is_recheck)` | Attestation Registry only | Ready, InReview, Challenged | Requires `config.registry.require_auth()` before reading the milestone. `WrongState` in any other state. See *Attestation rules* below. Works while paused |
| `approve_early(id)` | Owner | InReview | Approved, before or after the window closes. Emits `approved { early: true }`. Works while paused |
| `challenge(id, reason_hash)` | Owner | InReview, while `now < window_ends_at` | `WrongState` unless InReview, then `WindowClosed` once `now >= window_ends_at`. Challenged. `reason_hash` is not checked. Emits `challenged`. The backend assigns a re-check. Works while paused |
| `release(id)` | Anyone | Approved, or InReview once `now >= window_ends_at`. Not paused | Fails with `Paused` if the escrow's own `paused` flag or `factory.is_paused()` is true, then `MilestoneNotFound`, then `WindowOpen` (InReview before the window ends) or `WrongState` (any other state). Released (clearing any pending payee change), then exactly the recorded amount is transferred to the stored payee. Emits `released`. If the transfer fails, `TransferFailed` and nothing changes (see *Unpayable release*) |
| `refund(ids)` | Owner | Funded; Ready once the Ready timeout has passed. Works while paused | `EmptyInput` for an empty list. Each milestone becomes Refunded (clearing any pending payee change), then the total of their recorded amounts is transferred back to the owner. A Ready milestone before its timeout fails with `DelayNotElapsed` (see *Ready timeout*). A repeated id fails with `WrongState`. Emits `refunded` (see *Money movement rules*) |
| `propose_payee(id, payee, payout_ref)` | Owner in Funded; owner **and** current payee in Ready, InReview, Challenged, Approved | Funded, Ready, InReview, Challenged, Approved. Works while paused | Checks config, requires the owner's auth, reads the milestone, then `WrongState` in any other state, then the current payee's auth from Ready onwards (once, if the owner is the payee), then `InvalidMilestone` if the new payee is the escrow. Stores a pending change with `effective_at = now + payee_delay` and `payee_consented`, replacing any existing one and restarting the delay. Emits `payee_proposed` (see *Payee change rules*) |
| `execute_payee(id)` | Anyone | Funded, Ready, InReview, Challenged, Approved, once `now >= effective_at`. Works while paused | `WrongState` in any other state, `NoPendingPayee`, `DelayNotElapsed`, then `PayeeConsentRequired` if the milestone is now Ready or later and the change wasn't signed by the payee. Replaces payee and payout reference, clears the change. Emits `payee_changed` |
| `cancel_payee(id, by)` | `by`: the owner, or the current payee from Ready onwards | While pending. Works while paused | Requires `by.require_auth()`, then `NoPendingPayee`, then `Unauthorized` if `by` is neither the owner nor (in Ready, InReview, Challenged or Approved) the current payee. Clears the change. Emits `payee_cancelled { id, payee, by }` |
| `pause()`, `unpause()` | Governance |  | Blocks or allows `fund` and `release` for this escrow (see also the Factory's global pause). Setting the current value again is allowed and still emits the event. Moves no tokens |
| `get_config() -> Config`, `get_milestone(id) -> Milestone` (fails `MilestoneNotFound`), `get_pending_payee(id) -> Option<PendingPayee>` (fails `MilestoneNotFound`), `get_parties(milestone_id) -> Vec<Address>`, `version()` | None |  | Read-only. Every getter except `version` fails with `NotInitialized` if config is missing. `get_parties` ignores `milestone_id` and returns the owner, then each milestone's payee, ready signer and pending payee (if any) in milestone order, each address once, for milestones in every state (project-wide conflict check). It reads, and so extends the TTL of, every milestone |

**Milestone input rules**

Every `MilestoneInput`, in `init` and later in `add_milestones`, must have `amount > 0` (else `InvalidAmount`), `1 <= required_passes <= MAX_REQUIRED_PASSES` and `1 <= challenge_window <= MAX_CHALLENGE_WINDOW` (else `InvalidMilestone`), and a payee that isn't the escrow's own address (else `InvalidMilestone`). The same payee rule applies to `set_payee` and `propose_payee`. A project has at most `MAX_MILESTONES` milestones in total (else `TooManyMilestones`).

| Constant (`vikaproof-shared::limits`) | Value |
| --- | --- |
| `MAX_CHALLENGE_WINDOW` | 2\_592\_000 seconds (30 days) |
| `MAX_REQUIRED_PASSES` | 5 |
| `MAX_MILESTONES` | 64 per project |
| `MAX_DELAY` | 2\_592\_000 seconds (30 days), the largest `payee_delay` or `ready_timeout` |
| `MAX_SITE_ATTESTATIONS` | 32 recorded attestations per site (Site Registry) |
| `MAX_BUILDERS` | 5 builders per site (Site Registry) |

The window ends at `window_ends_at = review_started_at + challenge_window`, computed with saturating addition. Saturation is unreachable while the window is capped at 30 days.

**Money movement rules**

- **Effects before interactions.** Every milestone's new state is written before any token transfer. The only cross-contract call made before writing is the read-only `factory.is_paused()` precondition in `fund` and `release`.
- **Repeated ids.** `fund` and `refund` write each milestone before reading the next id, so a repeated id sees the new state and fails with `WrongState` instead of being charged or paid twice.
- **All or nothing.** Any error, including a failing token transfer (for example an owner balance below the total), reverts the whole call: no state change, no event, no tokens moved. The escrow calls the token with `try_transfer` and reports any failure as its own `TransferFailed`, so a token's error code is never mistaken for one of the escrow's. This includes an owner who signs `fund` but not the token transfer nested inside it.
- **Checked arithmetic.** Totals use checked `i128` addition and fail with `Overflow`.
- **Recorded amounts only.** `refund` and `release` pay the amounts recorded on the milestones. The escrow never reads its own token balance to decide what to pay, so tokens sent to it directly, outside `fund`, stay where they are.

**Attestation rules in `on_attestation`**

Every accepted call emits `attestation_counted { id, attestation_id, verdict, passes }`, where `passes` is `passed_by.len()` afterwards, followed by one event for any state change. Passes are counted by distinct inspectors: a Pass from an inspector already in `passed_by` fails with `DuplicateInspector` (the registry already prevents this; the escrow checks again).

| State | Attestation | Effect |
| --- | --- | --- |
| Ready | Pass (first inspection or re-check) | Inspector added to `passed_by`. When `passed_by.len() >= required_passes`, InReview with `review_started_at = now`, and `review_started { id, window_ends_at }` |
| Ready | Fail | Clears `passed_by`. State and `ready_at` unchanged. The work is fixed and inspected again |
| Ready | Partial | Nothing but the event |
| InReview | Re-check Fail or Partial | Back to Ready: clears `passed_by`, `review_started_at = 0`, `ready_at = now`. Emits `review_reset { id, attestation_id }` |
| InReview | Re-check Pass, or any first inspection | Recorded (the registry keeps it; the escrow emits the event). No state change; the window is unchanged |
| Challenged | Re-check Pass | Inspector added to `passed_by`. Approved, and `approved { id, early: false }` |
| Challenged | Re-check Fail or Partial | Back to Ready, as for a failed re-check in InReview, with `review_reset` |
| Challenged | Any first inspection | Recorded, no state change |
| Any other state | Any | `WrongState`, which reverts the registry's submission |

**Ready timeout**

Once a contractor has marked a milestone Ready, the work is done and waiting for inspection. To protect the contractor, the owner can't pull the money back at that point: `refund` from Ready succeeds only once `now >= ready_at + ready_timeout` (saturating), and fails with `DelayNotElapsed` before that. The timeout lets the owner exit if no inspection ever happens. `ready_at` is set by `mark_ready` and reset to `now` when a failed re-check sends the milestone back to Ready, so the contractor gets a fresh timeout to fix the work. A Fail in Ready doesn't restart it. Refund from Funded is unaffected, and pause never blocks either refund.

**Unpayable release**

If the payee can't receive the token (for example the Stellar Asset Contract has deauthorized it, or it has no trustline), `release` fails with `TransferFailed` and the milestone stays Approved (or InReview), with its money still in escrow. The recovery path is a payee change through `propose_payee` and `execute_payee`, after which `release` pays the new payee. From Ready onwards that change needs the current payee's co-signature, so a payee who can sign but can't receive (for example a deauthorized account) can recover; one who has disappeared can't (see the threat model's known gaps).

**Payee change rules**

- **Who proposes.** In Funded, the owner alone. In Ready, InReview, Challenged or Approved, the owner and the current payee together. Once the contractor has said the work is done, the payment for it can't be redirected without the payee's consent. This protects contractors, for the same reason as the Ready timeout. In any other state, `WrongState`; a Draft milestone uses `set_payee`.
- **Replacing.** A new proposal replaces the pending one, needs the same signatures as a fresh proposal in the current state, and restarts the delay.
- **Executing.** Anyone may call `execute_payee` once `now >= effective_at`, while the milestone still holds money. A change proposed in Funded by the owner alone can't be executed once the milestone is Ready or later (`PayeeConsentRequired`), so an owner can't propose early, wait for the work, and then redirect the payment. The owner and payee can re-propose it together.
- **Cancelling.** The owner can cancel any time. The current payee can cancel from Ready onwards, withdrawing consent; in Funded, an owner-only change is the owner's call. Anyone else gets `Unauthorized`.
- **Ending.** `refund` and `release` clear a pending change on the milestones they touch, in the same write as the state change. No separate event is emitted; `refunded` or `released` implies it.
- **Parties.** `get_parties` includes every pending payee, so an inspector can't be assigned to a project they're about to become payee of.
- **Pause.** Pause blocks none of these, since no money moves.

### Milestone lifecycle

&#91;embedded content: milestone states · 9 states\]

Refund also works from Ready once the Ready timeout has passed, and approve\_early moves InReview straight to Approved. A failed first inspection leaves the milestone in Ready. A failed re-check, in InReview or Challenged, returns it to Ready.

### Why payees are locked

The payee is the address that receives a milestone's money. It is written into the milestone when the project is created, so the escrow already knows exactly where the cement money goes before any money arrives. Nobody can change it at the moment of release.

While a milestone is still in Draft, with no money in it, the owner can edit its payee instantly. Once it is funded, changing the payee is a deliberate two-step action: the owner proposes the change with their passkey, and it takes effect only after 48 hours while alerts go out by email, SMS and push. If someone steals the owner's unlocked phone and proposes their own address, the owner sees the alert and cancels it. The money never moves.

Once the contractor has marked the milestone Ready, the work is done and the payee is owed the money, so the payee must co-sign any change, and can cancel one. Without this, an owner could redirect the payment for finished work, the same risk the Ready timeout addresses for refunds.

### Errors

| Code | Name |
| --- | --- |
| 1 | AlreadyInitialized |
| 2 | Unauthorized (`cancel_payee` by someone who is neither the owner nor the consenting payee; signature failures still abort the call) |
| 3 | MilestoneNotFound |
| 4 | WrongState |
| 5 | InvalidAmount |
| 6 | Paused |
| 7 | WindowOpen |
| 8 | WindowClosed |
| 9 | DuplicateInspector |
| 10 | NoPendingPayee |
| 11 | DelayNotElapsed (payee change before `effective_at`, or refund from Ready before the Ready timeout) |
| 12 | EmptyInput |
| 13 | NotInitialized |
| 14 | Overflow |
| 15 | InvalidMilestone |
| 16 | TransferFailed |
| 17 | InvalidConfig |
| 18 | TooManyMilestones |
| 19 | PayeeConsentRequired |

### Events

| Event | Data |
| --- | --- |
| `milestones_added` | first\_id, count |
| `funded` | ids, total |
| `ready` | id, ready\_signer |
| `attestation_counted` | id, attestation\_id, verdict, passes |
| `review_started` | id, window\_ends\_at |
| `review_reset` | id, attestation\_id |
| `approved` | id, early (bool) |
| `challenged` | id, reason\_hash |
| `released` | id, payee, amount, payout\_ref |
| `refunded` | ids, total |
| `payee_proposed` | id, payee, effective\_at |
| `payee_changed` | id, payee |
| `payee_cancelled` | id, payee (the proposed one), by |
| `milestone_cancelled` | id |
| `paused` / `unpaused` | by |

## Project Factory

The Factory deploys one Project Escrow per project from an escrow Wasm hash fixed at `init`, is the source of truth for which escrows are genuine, keeps the token allowlist and the delays new projects copy, and holds the global pause flag.

```rust
#[contracttype]
pub enum DataKey {
    Config,                   // instance: FactoryConfig
    AllowedToken(Address),    // persistent: present only for allowed tokens
    IsProject(Address),       // persistent: present only for escrows this Factory deployed
}

#[contracttype]
pub struct FactoryConfig {
    pub governance: Address,
    pub registry: Address,          // Attestation Registry
    pub site_registry: Address,
    pub escrow_wasm_hash: BytesN<32>, // fixed at init; no setter
    pub payee_delay: u64,           // seconds, copied into each new escrow's Config
    pub ready_timeout: u64,         // seconds, copied into each new escrow's Config
    pub paused: bool,               // global pause flag
}
```

**Escrow code is fixed.** The escrow Wasm hash is set once in `init` and no function changes it, so governance can't swap the code new projects run. Escrows are deployed as a plain Wasm executable (not an external reference), so nobody, including the Factory, can change an escrow's code after deployment. A new escrow version means a new Factory and, until the timelock adds `add_factory` to the registry, a new Attestation Registry; the old ones keep serving the projects created through them, because each escrow names its Factory (for the pause) and registry for good. A timelocked upgrade of the Factory itself could still change the hash, which is why the timelock spec must cover it (see Governance).

**Project addresses.** `create_project` deploys at `project_address(owner, salt)`: the Factory deploys with contract salt `sha256(owner.to_xdr() ‖ salt)`, so the address is deterministic and computable in advance, and another account can't take an owner's address by submitting the same `salt` first.

Every function except `version` extends the instance TTL, and extends `AllowedToken` and `IsProject` entries when it reads or writes them.

| Function | Auth | Order of checks | Effect |
| --- | --- | --- | --- |
| `init(governance, registry, site_registry, escrow_wasm_hash, payee_delay, ready_timeout)` | Governance, once | `AlreadyInitialized` (checked before auth), governance auth, then `InvalidConfig` if `payee_delay` or `ready_timeout` is 0 or above `MAX_DELAY` (30 days), or the hash is all zeros | Stores config, not paused. Emits `initialized` |
| `create_project(owner, token, site_id, milestones, salt) -> Address` | Owner | `NotInitialized`, owner auth, `Paused`, `TokenNotAllowed` unless `token` is on the allowlist, `EmptyMilestones`, `TooManyMilestones` above `MAX_MILESTONES`, then the site through `SiteReader::get_grade`: missing → `SiteNotFound`, Rejected → `SiteRejected`, Pending → `SiteNotApproved` (only Approved and ApprovedWithRisk are accepted), then `SiteReader::can_build(site_id, owner)` or `NotAuthorisedForSite`, then `ProjectExists` if `project_address(owner, salt)` is already a project | Deploys the escrow at `project_address(owner, salt)` and calls its `init` through `EscrowInit` with `Config { owner, token, registry, factory: this Factory, governance, site_id, payee_delay, ready_timeout, paused: false }`, the registry, governance and delays copied from `FactoryConfig`. Any error from the escrow's `init` (a milestone's amount, passes, window or payee) becomes `InvalidMilestones` and reverts the deployment. Records `IsProject(escrow)`. Emits `project_created`. Returns the escrow address. The grade and builders are checked only here: a later downgrade or a removed builder blocks new projects but never touches existing escrows, which don't read the site |
| `project_address(owner, salt) -> Address` | None |  | The address `create_project` deploys to for this owner and salt |
| `is_project(escrow) -> bool` | None |  | `ProjectIndex`. True only for escrows this Factory deployed; used by the Attestation Registry to reject fake escrows |
| `is_paused() -> bool` | None |  | `ProjectIndex`. The global pause flag, checked by every escrow in `fund` and `release`; false before `init` |
| `set_token_allowed(token, allowed)` | Governance | `NotInitialized`, governance auth | Adds or removes the token. Emits `token_allowed`, even if unchanged |
| `set_payee_delay(seconds)`, `set_ready_timeout(seconds)` | Governance | `NotInitialized`, governance auth, `InvalidConfig` for 0 or above `MAX_DELAY` | Sets the value for new projects; existing projects keep the copy in their `Config`. Emits `payee_delay_set` or `ready_timeout_set` |
| `pause()`, `unpause()` | Governance | `NotInitialized`, governance auth | Sets or clears the global pause flag, which also blocks `create_project`. Emits `paused` or `unpaused`, even if unchanged |
| `get_config() -> FactoryConfig` (fails `NotInitialized`), `is_token_allowed(token) -> bool`, `version()` | None |  | Read-only |

There is no per-owner or per-site listing; indexers build listings from `project_created`.

**Errors**

| Code | Name |
| --- | --- |
| 1 | AlreadyInitialized |
| 2 | NotInitialized |
| 3 | Unauthorized (reserved; signature failures abort the call instead of returning this) |
| 4 | SiteNotFound |
| 5 | SiteRejected |
| 6 | Paused |
| 7 | EmptyMilestones |
| 8 | TokenNotAllowed |
| 9 | InvalidConfig |
| 10 | SiteNotApproved |
| 11 | NotAuthorisedForSite |
| 12 | ProjectExists |
| 13 | TooManyMilestones |
| 14 | InvalidMilestones |

**Events**

| Event | Data |
| --- | --- |
| `initialized` | governance, registry, site\_registry, escrow\_wasm\_hash, payee\_delay, ready\_timeout |
| `project_created` | owner, escrow, site\_id, token |
| `paused` / `unpaused` | by |
| `payee_delay_set` | seconds |
| `ready_timeout_set` | seconds |
| `token_allowed` | token, allowed |

## Site Registry

The Site Registry records each verified plot, its grade and who may build on it, so a project cannot start on land that failed the check or on someone else's site.

```rust
#[contracttype]
pub enum DataKey {
    Governance,               // instance: Address
    Operator,                 // instance: Address
    Registry,                 // instance: Attestation Registry address
    NextSiteIndex,            // instance: u32, starts at 0
    Site(BytesN<32>),         // persistent: Site
    SiteByIndex(u32),         // persistent: site_id
}

#[contracttype] pub enum Grade { Pending, Approved, ApprovedWithRisk, Rejected }

#[contracttype]
pub struct Site {
    pub owner: Address,               // the applicant whose right to build was verified (see below)
    pub index: u32,                   // registration order; the milestone_id in attestation calls
    pub boundary_hash: BytesN<32>,    // surveyed coordinates (used for geofencing)
    pub title_docs_hash: BytesN<32>,  // title documents bundle
    pub grade: Grade,
    pub attestations: Vec<SiteAttestation>, // checks recorded while Pending, at most MAX_SITE_ATTESTATIONS
    pub builders: Vec<Address>,       // who else may create projects here, at most MAX_BUILDERS
    pub updated_at: u64,
}

#[contracttype]
pub struct SiteAttestation {
    pub id: u64,          // Attestation Registry ID
    pub verdict: Verdict,
}
```

**Who the owner is.** `Site.owner` is the applicant whose right to build on this land was verified by the land check. That right can come from their own title, inheritance papers (for example letters of administration), or a signed consent from the title holder, uploaded with the title documents and confirmed by the inspector. The owner isn't necessarily the legal title holder. The contract doesn't decide who owns land; disputes, including family land disputes, are resolved off-chain.

**Site ID.** `site_id = sha256(owner.to_xdr() ‖ boundary_hash)`: the XDR encoding of the owner's `ScVal` address followed by the 32 bytes of the boundary hash. Clients can compute it before registering. The same boundary under another owner is a different site, so two buyers can each have the same plot checked; the registry doesn't decide between them.

**Builders.** The owner can name up to `MAX_BUILDERS` other addresses that may create projects on the site, for example a relative building on family land with the owner's consent. Builders can be managed in any grade, so the owner can set them up before approval, and new documents keep them. Builders are parties to the site, so they can't inspect it.

Every function except `version` extends the instance TTL and every persistent entry it reads or writes. Storage is written before the event; no function calls another contract.

| Function | Auth | Order of checks | Effect |
| --- | --- | --- | --- |
| `init(governance, operator, registry)` | Governance, once | `AlreadyInitialized` (checked before auth), then governance auth | Stores config; `NextSiteIndex = 0`. Emits `initialized` |
| `register_site(owner, boundary_hash, title_docs_hash) -> BytesN<32>` | Owner | `NotInitialized`, owner auth, `InvalidHash` if either hash is all zeros, `SiteExists`, `Overflow` if the next index would pass `u32::MAX` | Creates a site in Pending at index `NextSiteIndex`, with no attestations or builders, writes `SiteByIndex(index)` and increments `NextSiteIndex`. Returns `site_id`. Emits `site_registered` |
| `update_documents(site_id, title_docs_hash)` | Site owner | `SiteNotFound`, owner auth, `InvalidHash` | New documents (for example a perfected title) reset the grade to Pending and clear `attestations`, which were made against the old documents; builders are kept. The same hash again is allowed. Emits `documents_updated`, which also signals the reset. This is how a Rejected site applies again; a new boundary is a new site |
| `add_builder(site_id, builder)` | Site owner | `SiteNotFound`, owner auth, `InvalidBuilder` if `builder` is the owner or the Site Registry itself, `BuilderExists`, `TooManyBuilders` | Appends `builder`. Any grade. Emits `builder_added` |
| `remove_builder(site_id, builder)` | Site owner | `SiteNotFound`, owner auth, `BuilderNotFound` | Removes `builder`, keeping the order of the rest. Blocks only new projects. Emits `builder_removed` |
| `on_attestation(milestone_id, attestation_id, inspector, verdict, is_recheck)` | Attestation Registry only (`registry.require_auth()`) | `NotInitialized`, registry auth, `SiteNotFound` for an unknown index, then `TooManyAttestations` if the site is Pending and already holds `MAX_SITE_ATTESTATIONS` | Looks up the site at index `milestone_id`. If its grade is Pending, appends `SiteAttestation { id: attestation_id, verdict }`. Emits `site_attested` either way, with `recorded` true only if it was appended. `inspector` and `is_recheck` are ignored (the registry has checked them). A failure reverts the whole submission in the registry |
| `record_grade(site_id, grade, attestation_ids)` | Operator | `NotInitialized`, operator auth, `InvalidGrade` for Pending, `SiteNotFound`, `UnknownAttestation` unless every ID is in the site's `attestations`, then `NoPassingAttestation` if the grade is Approved or ApprovedWithRisk and none of the IDs has verdict `Pass` | Sets the grade from any grade (so the operator can downgrade when a later problem shows up; Rejected needs no IDs). Repeated IDs and the same grade again are allowed. Emits `site_graded` |
| `set_operator(new)` | Governance | `NotInitialized`, governance auth | Rotates the operator key. Emits `operator_set`, even if unchanged |
| `get_parties(milestone_id) -> Vec<Address>` | None | `SiteNotFound` | The owner, then the builders, of the site at index `milestone_id`. An unknown index therefore makes the registry's `assign` abort |
| `get_site(site_id) -> Site` | None | `SiteNotFound` | Read-only |
| `get_grade(site_id) -> Option<Grade>` | None |  | `SiteReader`. `None` for an unknown site |
| `can_build(site_id, who) -> bool` | None |  | `SiteReader`. True if `who` is the owner or a builder; false for an unknown site |
| `version()` | None |  | Returns 1; reads no storage |

`can_build` lets the Factory make the authorisation check in one cross-contract read that returns a single boolean. Returning the owner and builders instead would copy up to six addresses into the Factory and put the rule (owner or builder) in two contracts. The Factory still reads the grade separately through `get_grade`.

Site checks use the same Attestation Registry, with the `target` argument set to the Site Registry's address and the milestone ID set to the site's `index`, so every attestation names exactly one site. The Site Registry implements `on_attestation` and `get_parties` so the Attestation Registry can treat it like an escrow. The registry's `init` therefore also takes the Site Registry address.

**Errors**

| Code | Name |
| --- | --- |
| 1 | AlreadyInitialized |
| 2 | NotInitialized |
| 3 | Unauthorized (reserved; signature failures abort the call instead of returning this) |
| 4 | SiteNotFound |
| 5 | SiteExists |
| 6 | UnknownAttestation |
| 7 | InvalidHash |
| 8 | NoPassingAttestation |
| 9 | TooManyAttestations |
| 10 | InvalidGrade |
| 11 | Overflow |
| 12 | TooManyBuilders |
| 13 | BuilderExists |
| 14 | BuilderNotFound |
| 15 | InvalidBuilder |

**Events**

| Event | Data |
| --- | --- |
| `initialized` | governance, operator, registry |
| `operator_set` | old, new |
| `site_registered` | site\_id, owner, index |
| `site_attested` | site\_id, attestation\_id, verdict, recorded (bool) |
| `site_graded` | site\_id, grade, attestation\_ids |
| `documents_updated` | site\_id, title\_docs\_hash |
| `builder_added` | site\_id, builder |
| `builder_removed` | site\_id, builder |

## Core flows

Every flow follows one pattern: the owner locks money, an assigned inspector verifies, the escrow releases to a fixed payee, and the licensed partner pays naira.

&#91;embedded content: happy path · 8 steps from funding to naira payout\]

Steps 1 to 7 happen on-chain. Step 8 is the licensed partner's bank transfer, confirmed back to the backend for reconciliation.

### Funding: getting USDC into the owner's wallet

The owner needs USDC in their own smart wallet before funding any milestone. There are three routes, and the app should offer the first two:

| Route | How it works | Limits and checks |
| --- | --- | --- |
| In-app on-ramp | A licensed on-ramp provider (SEP-24 anchor) in the owner's country takes a card or bank payment and delivers USDC to the smart wallet | Confirm the provider can deliver to a contract (C-) address. Provider limits and fees apply |
| Transfer from an existing account | The owner already holds USDC on a regulated exchange or wallet that supports Stellar USDC, and sends it to their smart wallet address | Must be Stellar USDC, sent to the exact address |
| Cash at a MoneyGram location | MoneyGram Ramps lets a wallet take cash in and receive USDC on Stellar | Cash only for now, 5 to 950 USDC per transaction, so better suited to Site Check or small milestones |

The company never receives the money in any route. It goes from the provider straight to the owner's wallet.

### Funding: putting USDC into escrow

1. The owner picks the next one or two milestones in the app.
2. The app builds a `fund(ids)` call and simulates it.
3. The owner approves with their passkey. The signature covers both the `fund` call and the token transfer inside it.
4. The relayer wraps the transaction, pays the network fee, and submits it.
5. The escrow pulls the exact total from the owner's wallet. The milestones become Funded, and a `funded` event fires.

The owner can refund any Funded or Ready milestone back to their wallet at any time.

### Inspection and release

1. The contractor (the milestone's ready signer) calls `mark_ready`.
2. The backend sees the `ready` event and calls `assign` with a randomly chosen, conflict-free inspector.
3. The inspector visits, captures evidence in the app, and signs `submit_attestation`.
4. The registry calls the escrow's `on_attestation`. Once enough distinct passes arrive, the challenge window starts.
5. After the window closes, anyone calls `release`. The platform's keeper does this automatically.
6. The escrow sends USDC to the partner's address with the payout reference. The partner pays naira into the payee's bank account and confirms. The backend reconciles it.

### Challenge

1. During the window, the owner calls `challenge` with a hash of their reason.
2. The backend assigns a different inspector with `is_recheck = true`.
3. A passing re-check moves the milestone to Approved, ready for release. A failing one returns it to Ready.

### Payee change

For a milestone still in Draft, the owner calls `set_payee` and the change takes effect at once, because no money is at risk. For a funded milestone:

1. The owner calls `propose_payee` with their passkey. From Ready onwards, the current payee co-signs the same call.
2. The backend sends alerts on every channel. The change is visible on-chain.
3. After 48 hours, anyone (in practice the keeper) calls `execute_payee`. Until then, the owner can `cancel_payee`, and so can the current payee from Ready onwards.
4. A release during the waiting period still goes to the current payee, and clears the pending change.

## Wallets, signing and fee sponsorship

Owners and inspectors use passkey smart accounts built on audited OpenZeppelin contracts, and a relayer pays every network fee.

**Smart accounts**

- Use the OpenZeppelin Smart Account contract with the Smart Account Kit SDK. Stellar's docs describe Smart Account Kit as built on the audited OpenZeppelin stellar-contracts account, while the older Passkey Kit wallet contract has not been independently audited.
- Each owner and inspector gets one smart account (a C-address). Its signers are their passkeys (secp256r1, verified natively on Stellar).
- A second passkey (second device) and a recovery signer can be added as extra signers. Adding a signer is a sensitive action, so the app enforces a re-confirmation and a 48-hour delay before it takes effect.

**How a call is signed**

1. The app builds the contract call and simulates it, which returns the authorization entries the call needs.
2. The user approves with their passkey. The smart account's `__check_auth` verifies the WebAuthn signature on-chain.
3. The signed authorization goes into the transaction, which the relayer submits.

**Fee sponsorship**

- A smart account cannot pay its own fees. Use OpenZeppelin Relayer, self-hosted, or OpenZeppelin's managed Stellar Channels service. Stellar's docs list it as the replacement for Launchtube, which has been discontinued.
- The relayer wraps each transaction in a fee-bump and pays the XLM. Users never hold XLM.
- Rate-limit the relayer per user and per contract so nobody can drain its XLM balance.
- Cap the fee the relayer sponsors: it refuses any transaction whose simulated fee is above the cap (start at 5 XLM). Ordinary calls cost well under 1 XLM on testnet, but the first call that finds a contract's code or instance entry under 30 days extends it and pays the rent, tens of XLM for a code entry (see `docs/fees.md`). When a transaction trips the cap because code or instance entries are due, the relayer runs the keeper first, so the extension is paid by the keeper, and retries the simulation.

**Operator and governance keys**

- Operator: a multisig account, with keys held in a hardware or cloud key-management service, never in application code.
- Governance: a multisig with signers outside the core team, for example two of three, rising to three of five at mainnet.

## Governance

Governance can stop releases and upgrade shared contracts after a public delay, but it can never touch escrowed funds.

**Pause**

- A global pause flag lives in the Factory (`DataKey::Paused`, set by `pause()`/`unpause()`, read with `is_paused()`). Every escrow checks it, together with its own `paused` flag, in `fund` and `release`, and fails with `Paused` if either is set. The Factory's `create_project` also fails while paused.
- Pause blocks new funding and releases. Refunds to owners always keep working, so owners can exit during an incident.
- Pausing takes effect immediately. Unpausing should need the same multisig threshold.

**Upgrades**

| Contract | Upgradable | Path |
| --- | --- | --- |
| Project Escrow | No, in v0 | Immutable once deployed. A bug is handled by pausing, letting owners refund, and moving to new escrows from a new Factory |
| Attestation Registry | Yes | Timelocked upgrade |
| Project Factory | Yes | Timelocked upgrade. The escrow Wasm hash is fixed at `init`; a new escrow version means a new Factory |
| Site Registry | Yes | Timelocked upgrade |

Keeping the escrow immutable is deliberate. Nobody, including us, can ever change the code that holds the money. That's the strongest technical protection and the strongest argument that the company does not control customer funds. Stage-by-stage funding keeps the cost of this choice small: only one or two milestones are ever in an escrow.

**Timelock**

*Planned, not yet specified in detail.* The storage keys, function signatures, errors and events for the timelock are not part of v0.3 and will be specified in their own change. Until then, no contract exposes `propose_upgrade`, `execute_upgrade` or `cancel_upgrade`. The intended flow:

1. Governance calls `propose_upgrade(new_wasm_hash)`. The contract stores the hash with `eta = now + 7 days` and emits `upgrade_proposed`.
2. During the delay, anyone can inspect the new code and owners can refund if they disagree.
3. After `eta`, governance calls `execute_upgrade()`, which calls `env.deployer().update_current_contract_wasm(hash)`.
4. `cancel_upgrade()` is available until execution.

The timelock spec must cover, before mainnet:

- Storage for the pending upgrade (hash and `eta`), with one pending upgrade at a time per contract.
- `propose_upgrade`, `execute_upgrade` and `cancel_upgrade`: who may call them, their errors and events.
- The delay (7 days) and whether it can change; if it can, the change is itself timelocked.
- Storage migration across versions (a `migrate` step, version bumps), tested with real Wasm.
- A timelocked `add_factory` (and possibly `remove_factory`) on the Attestation Registry, so one registry can accept projects from several Factories and a new escrow version doesn't need a new registry.
- That the Factory's fixed escrow Wasm hash can change only through a timelocked Factory upgrade, and how that is announced.
- Governance key rotation, which is handled at the account level (see Keys), reviewed together with upgrades.
- Whether there is any emergency path besides pause (the current answer is no).
- Compare testnet's and mainnet's network fee settings (read-only, `stellar network settings`) and re-estimate the fee table in `docs/fees.md` and the keeper's budget for mainnet.
- The Attestation Registry, Site Registry and Project Factory move from `init` to `__constructor`, so deployment and initialisation are one atomic step and nobody can initialise a freshly deployed contract with their own governance address. Their addresses are precomputed from the deployer and salts, so each constructor can take the others' addresses. The escrow is unaffected: only the Factory can initialise it, and does so in the same call that deploys it.

**Keys**

- Mainnet governance must be a multisig account: for example a Stellar account with a 2-of-3 signer threshold whose keys are held by different people, or an audited smart account. A lost or compromised key is replaced by changing the account's signers, which keeps the address, so every contract (including every escrow, which stores the governance address for good) keeps working. No contract has a `set_governance` function, by design: it couldn't reach existing escrows anyway.
- Testnet may use a single key.
- Governance multisig: signers outside the core team, keys on hardware devices, a written signing procedure.
- Operator rotation: governance can replace the operator at once if its key is suspected compromised. The operator can't move funds, so a stolen key can cause bad assignments, not theft.

## Invariants and test plan

The protocol is ready when every invariant below is checked by automated tests, including randomized ones, and none can be broken.

**Invariants**

| ID | Invariant |
| --- | --- |
| I-1 | Tokens leave an escrow only to a milestone's current payee or to the owner |
| I-2 | For every milestone, released plus refunded never exceeds its funded amount, and each happens at most once |
| I-3 | The escrow's token balance always equals the sum of amounts of milestones in Funded, Ready, InReview, Challenged or Approved |
| I-4 | A release needs at least `required_passes` Pass attestations from distinct inspectors, each assigned to that milestone |
| I-5 | A release from InReview happens only after the challenge window has closed |
| I-6 | No function callable by the operator or governance transfers tokens |
| I-7 | A funded milestone's payee changes only after `payee_delay`, only through a proposal the owner signed, and, once the milestone is Ready or later, only through one the current payee also signed |
| I-8 | An inspector can't attest on a project where they are the owner, a payee or a ready signer. The conflict check runs at `assign` **and** at `submit_attestation`, because a project's parties can change after assignment (for example through `set_payee` or `add_milestones`) |
| I-9 | Only escrows deployed by the Factory, or the Site Registry, receive attestations |
| I-10 | Refunds work while paused; funding and releases do not |
| I-11 | The owner can refund a Ready milestone only once `ready_timeout` has passed since it last became Ready |

**Test layers**

| Layer | What | Tooling |
| --- | --- | --- |
| Unit | Every function: happy path, every error code, every wrong-state call, every unauthorized caller | `soroban-sdk` test utilities, `mock_all_auths` only where auth isn't the subject |
| Auth | Each function rejects every address except the intended one | Explicit auth mocks per address, checking the recorded auth tree |
| State machine | Random sequences of up to 40 actions across every escrow function, with right and wrong signers, an owner who is also a payee, blocked payees, direct token transfers, both pauses and time jumps to one second either side of every window and delay. After every step the contract must match a reference model exactly (the result of each call, every milestone, every balance, `get_parties`, the pause flag), a failed call must change nothing and emit nothing, and I-1 to I-7 and I-9 to I-11 are checked (I-8's conflict check itself is covered by the registry tests; the escrow side, `get_parties`, is compared with the model). At the end of each sequence every milestone holding money is driven to a final state and the escrow must hold only direct transfers, apart from the documented gap of a payee who has disappeared | `proptest`, `contracts/project-escrow/src/invariants.rs`: 256 cases in `just test` and CI, `just fuzz` for 5,000; failures are saved in `proptest-regressions/` and re-run first |
| Time | Windows and delays at exactly the boundary, one second before, one second after | Ledger timestamp manipulation in tests |
| Integration | Factory, escrow, registry and site registry together, with a real token contract; projects are created through the real Factory from the release escrow Wasm. End-to-end scenarios (happy path, refunds, challenges, re-checks, payee changes, an unpayable payee, builders, a site downgrade, conflicts of interest, a growing schedule, two projects) check every balance, the total supply and I-3 after each money-moving step, and three of them are recorded as event fixtures for the SDK in `sdk/fixtures/` | Integration test crate in the workspace. `just test` and CI build the Wasm first, so no test is skipped; `just fixtures` regenerates the event fixtures |
| Testnet | Scenario 1 with real accounts and fee measurement now; later the full flow with passkey accounts, the relayer and a mock partner | `just smoke-testnet`, `just fees-testnet` (`scripts/testnet/`), results in `docs/fees.md` |
| Budget | CPU and memory use of each function, with a regression check in CI | Soroban budget reports. `just cost` (in CI) runs `create_project` with `MAX_MILESTONES` milestones, and `assign` and `submit_attestation` on a project with `MAX_MILESTONES` milestones, with and without a pending payee change on each, against the release Wasm, plus a site check on a site holding `MAX_BUILDERS` builders and `MAX_SITE_ATTESTATIONS - 1` attestations, and fails above 50% of any mainnet per-transaction limit |

Aim for full branch coverage of the escrow and registry before the audit.

## Build, deploy and operate

The protocol runs with the standard Stellar toolchain; the steps below take it from an empty machine to a running testnet deployment.

**Toolchain**

- Rust (stable) with the Wasm target that the current Stellar docs specify (`wasm32v1-none`)
- Stellar CLI (`stellar`) v30 or later; `soroban-sdk` 30 refuses to build with older versions
- Node.js for the SDK, scripts and backend
- Docker for a local network (Stellar Quickstart) when offline

**Build and test**

```bash
stellar contract build          # builds every contract in the workspace
cargo test --workspace          # unit, property and integration tests
```

**Deploy to testnet**

`just deploy-testnet` (`scripts/testnet/deploy.sh`, see `deployments/README.md`) runs these steps, records the result in `deployments/testnet.json` and checks every config. The contracts reference each other, so deploy all four first, then initialise them with each other's addresses. Until the shared contracts use constructors (see Governance > Timelock), anyone can call `init` on a freshly deployed contract and name their own governance, so a deployment must treat a failed `init` as fatal, use fresh salts, and record nothing until every config has been read back.

```bash
stellar keys generate deployer --network testnet --fund

# 1. upload escrow code (the Factory deploys copies of it)
stellar contract upload --wasm target/wasm32v1-none/release/project_escrow.wasm \
  --source deployer --network testnet          # -> ESCROW_WASM_HASH

# 2. deploy the shared contracts
stellar contract deploy --wasm target/wasm32v1-none/release/attestation_registry.wasm --source deployer --network testnet   # -> REGISTRY
stellar contract deploy --wasm target/wasm32v1-none/release/project_factory.wasm      --source deployer --network testnet   # -> FACTORY
stellar contract deploy --wasm target/wasm32v1-none/release/site_registry.wasm        --source deployer --network testnet   # -> SITES

# 3. initialise with each other's addresses (every init requires the governance signature)
stellar contract invoke --id $REGISTRY --source governance --network testnet -- init \
  --governance $GOV --operator $OPERATOR --factory $FACTORY --site_registry $SITES --assignment_ttl 604800
stellar contract invoke --id $FACTORY  --source governance --network testnet -- init \
  --governance $GOV --registry $REGISTRY --site_registry $SITES --escrow_wasm_hash $ESCROW_WASM_HASH \
  --payee_delay 300 --ready_timeout 600   # short for testnet; mainnet uses 172800 (48 hours) and 1209600 (14 days)
stellar contract invoke --id $SITES    --source governance --network testnet -- init \
  --governance $GOV --operator $OPERATOR --registry $REGISTRY

# allow the USDC Stellar Asset Contract (the only token allowed in v0)
stellar contract invoke --id $FACTORY  --source governance --network testnet -- set_token_allowed \
  --token $USDC --allowed true

# 4. generate TypeScript bindings for the SDK
stellar contract bindings typescript --network testnet --contract-id $REGISTRY --output-dir sdk/src/generated/registry
```

Protect `init` from being called first by someone else: require the governance address's signature inside `init`, or deploy and initialise in a single scripted step and verify the stored config right after.

**Mainnet checklist**

- [ ] Audit complete, every finding fixed or accepted in writing
- [ ] Governance and operator multisigs created, signers confirmed
- [ ] Contracts deployed from a tagged release with reproducible builds; Wasm hashes published
- [ ] Contract source verified and linked from the docs
- [ ] Relayer funded, with alerts on low balance
- [ ] Keeper running for releases and TTL extension
- [ ] Bug bounty live

**Monitoring runbook**

| Alert | Trigger | Action |
| --- | --- | --- |
| Unreconciled release | `released` event with no partner confirmation within the agreed time | Contact the partner, hold new releases to that partner |
| TTL running low | Any active project entry below the TTL threshold | Keeper extends it; page on-call if it fails |
| Relayer balance low | XLM below the threshold | Top up; fees otherwise stop |
| Unusual attestations | One inspector passing far more than average, or attestations at impossible speeds | Order re-checks, suspend if confirmed |
| Contract error spike | Many failed calls of one type | Investigate; pause if funds could be at risk |
| Pause procedure | Suspected exploit | Governance pauses, owners notified, refunds stay open, post-mortem published |

## Developer integration

Outside developers use the protocol through a TypeScript SDK that wraps the generated contract bindings, so they never assemble Soroban transactions by hand.

**SDK surface (v0)**

| Module | Functions |
| --- | --- |
| `projects` | `create(owner, token, siteId, milestones)`, `get(escrow)`, `list(owner)` |
| `milestones` | `add`, `fund`, `markReady`, `approveEarly`, `challenge`, `release`, `refund`, `get` |
| `payees` | `propose`, `execute`, `cancel`, `getPending` |
| `attestations` | `assign`, `submit`, `listForMilestone`, `get` |
| `inspectors` | `register`, `setActive`, `get` |
| `sites` | `register`, `recordGrade`, `updateDocuments`, `get` |
| `events` | `subscribe(escrow, handler)`, typed event decoders |
| `config` | Network presets (testnet, mainnet) with every contract address |

Every write function returns an unsigned transaction plus its authorization entries, so the integrator can sign with any wallet (passkey smart account, Freighter, a server key) and submit through any relayer.

**Integration steps for a new app**

1. Install the SDK and pick a network preset.
2. Decide who your payees are (your licensed payout partner's address) and who your ready signers are.
3. Register sites. If your use case has no land, register one site per app and have the operator grade it.
4. Run your own inspectors through `register_inspector` with your own operator, or use ours under an agreement. The protocol doesn't care who the inspectors are.
5. Create projects, fund milestones, and listen for events to drive your UI.

**Example**

```ts
import { VikaproofProtocol } from "@vikaproof/sdk";

const vp = new VikaproofProtocol({ network: "testnet" });

// create a project with two milestones
const { escrow, tx } = await vp.projects.create({
  owner: ownerAddress,
  token: vp.config.usdc,
  siteId,
  milestones: [
    { kind: "Delivery", amount: 1_500_0000000n, payee: partnerAddress,
      payoutRef: hash("cement-dealer-account"), readySigner: contractorAddress,
      requiredPasses: 1, challengeWindow: 72 * 3600 },
    { kind: "PhysicalWork", amount: 4_000_0000000n, payee: partnerAddress,
      payoutRef: hash("contractor-account"), readySigner: contractorAddress,
      requiredPasses: 2, challengeWindow: 72 * 3600 },
  ],
});
await wallet.signAndSubmit(tx);

// fund the first milestone
await wallet.signAndSubmit(await vp.milestones.fund(escrow, [0]));

// react to progress
vp.events.subscribe(escrow, (e) => console.log(e.name, e.data));
```

The package name is a placeholder until the npm name is secured, and the amounts are examples (amounts use USDC's 7 decimals: 1,500 USDC = `1_500_0000000n`).

**Docs to ship with the SDK:** quickstart, contract reference (generated from this spec), flows with diagrams, a testnet faucet guide, and an example app.

## Security and audit readiness

An auditor should receive a frozen spec, complete tests and a threat model, so the audit finds real issues instead of missing paperwork.

**Threats the contracts must resist**

| Threat | Defence in the contracts |
| --- | --- |
| Fake escrow receives attestations or impersonates a project | Registry accepts a target only if `factory.is_project(target)` or it is the stored Site Registry; escrow and Site Registry check the caller is the stored registry |
| Replayed or double-counted attestation | Assignment marked used; `passed_by` holds distinct inspectors only |
| Inspector attests on their own project or site | Conflict check against `get_parties(milestone_id)` at assignment and again at submission |
| Attestation credited to the wrong site | Site checks use the site's unique `index` as `milestone_id` |
| Project created on rejected, unchecked or unknown land | Factory accepts only Approved or ApprovedWithRisk sites (`SiteNotFound`, `SiteRejected`, `SiteNotApproved`); new documents reset a site to Pending and clear its attestations |
| Project created on someone else's approved site | Factory requires `can_build(site_id, owner)`: the site's owner or one of the builders the owner named (`NotAuthorisedForSite`) |
| Release before the window closes | Timestamp check in `release`; tested at the exact boundary |
| Payee swapped at release time | Payee read from storage only; changes after funding go through the delay |
| Re-entrancy through the token | State updated before `token.transfer`; only tokens on the Factory's allowlist accepted |
| Malicious or non-standard token (re-entrancy hooks, fee-on-transfer) | Factory token allowlist; `create_project` fails with `TokenNotAllowed` for anything else |
| Funds stuck forever | Refund path for every funded state before review; refunds work while paused |
| State archived mid-project | Bump-on-access plus a keeper; archived entries are restorable |
| Front-run initialisation | Governance signature required inside `init` (the Factory's signature for escrows) |
| Malicious upgrade | Escrow immutable; the Factory's escrow Wasm hash fixed at `init`; other contracts behind a 7-day timelock (planned, see Governance) |
| Escrow address taken by someone else's deployment | The Factory mixes the owner into the deployment salt (`project_address(owner, salt)`); only the Factory can deploy at its addresses |
| Governance key lost or compromised | Mainnet governance is a multisig account; signers are replaced at the account level, keeping the address every contract stores |

**Before the audit**

- [ ] Spec frozen at a tagged version, with every change since recorded
- [ ] All invariants covered by tests, property tests passing on long runs
- [ ] Threat model written (this table, extended with off-chain threats)
- [ ] No `unwrap()` on user input; every failure returns a named error
- [ ] Arithmetic checked for overflow; amounts validated as positive
- [ ] Clippy clean, formatted, dependencies pinned
- [ ] Budget report for each function, all within network limits

**After the audit**

- [ ] Findings fixed and re-reviewed
- [ ] Audit report published in the repo
- [ ] Bug bounty opened with clear scope and rewards

Funding for the audit can come from Stellar ecosystem programmes; check current Stellar Community Fund terms when applying.

## Open source plan

The contracts, SDK and docs are public so anyone can read, verify, use and improve them, while the business app, operations and inspector network stay private.

| Public (open source) | Private (the business) |
| --- | --- |
| All Soroban contracts | Owner web app, inspector app, partner portal, ops console |
| TypeScript SDK and bindings | Backend services, assignment logic, fraud signals |
| Protocol docs and this spec | Inspector, supplier and partner relationships |
| Example app, test suites, deployment scripts | Customer data, pricing, brand |

**Why open source the protocol**

- **Trust.** Owners, partners and regulators can check that the escrow does what we say and that we cannot take funds.
- **Adoption.** Other developers can build on it, which is the point of the protocol layer.
- **Funding and reach.** Stellar ecosystem grants favour open-source infrastructure, and visible code builds your reputation.
- **No real loss.** The value of the business is the verification network on the ground, which can't be copied by forking code.

**Setup**

- Licence: Apache-2.0 (permissive, with an explicit patent grant). MIT is the simpler alternative.
- Public repo containing `contracts/`, `sdk/`, `scripts/`, `deployments/`. The docs site lives in a separate repo later.
- `README` with what it is and a quickstart; `CONTRIBUTING` with branch, commit and review rules; `SECURITY.md` with a private disclosure address; `CODE_OF_CONDUCT`.
- Issue labels such as `good first issue` and `help wanted`, and a public roadmap.
- Releases tagged with changelogs, Wasm hashes and deployed addresses per network.

## Implementation order and definition of done

Build in this order. Each step ends with passing tests, so you always have a working protocol, just a smaller one.

1. **Workspace and shared crate.** Cargo workspace, shared types, error and event conventions, CI running build, tests and lint.
2. **Trustless Work spike (time-boxed).** Check whether its escrow can enforce attestation-gated release with locked payees. If yes, adapt steps 4 and 5 to integrate it. If no, continue as written.
3. **Attestation Registry.** Inspectors, assignments, attestations, conflict checks against a mock escrow.
4. **Project Escrow.** Config, milestones, funding, refunds, then `on_attestation`, the challenge window, release, payee changes, pause.
5. **Project Factory.** Deployment from a Wasm hash, `is_project`, global pause.
6. **Site Registry.** Sites, grades, its `on_attestation` and `get_parties`.
7. **Integration and property tests.** All invariants across all four contracts.
8. **Testnet deployment and bindings.** Scripts from Build, deploy and operate.
9. **SDK v0.** Wrapper over the bindings, network presets, event decoding.
10. **End-to-end demo.** Passkey smart accounts, relayer, mock payout partner, one full project from creation to release.
11. **Docs and example app.** Quickstart and reference published.
12. **Audit, then mainnet.**

**Definition of done for v0**

- [ ] Four contracts implemented exactly to this spec (or the spec updated first)
- [ ] Invariants I-1 to I-10 covered by passing tests
- [ ] Deployed on testnet with published addresses and Wasm hashes
- [ ] SDK published with a working quickstart
- [ ] An outside developer can create a project, fund it, attest and release on testnet using only the docs
- [ ] Audit complete before any mainnet funds

## Open questions

- [x] Trustless Work: integrate or build our own escrow (step 2 of the implementation order)? **Decided: build our own** ([ADR 0001](adr/0001-project-escrow.md)).
- [ ] Which on-ramp providers deliver USDC directly to a contract (C-) address in the UK, US and Canada?
- [ ] Which licensed Nigerian payout partner, and does it accept a payout reference per payment?
- [ ] Default challenge window and the release size above which two passes are required.
- [ ] Assignment TTL (proposed: 7 days) and the timelock length (proposed: 7 days).
- [ ] How v1 makes inspector assignment verifiably random.
- [ ] Lawyer review of the escrow design, especially the immutable escrow and the refund rules.

## Changes since v0.1

v0.2 resolves the gaps found while scaffolding the contracts. From v0.2, `docs/spec.md` in the repository is the source of truth.

**Shared conventions**

1. Added the cross-contract interface table (`AttestationTarget`, `ProjectIndex`, `SiteReader`, `EscrowInit`) and the rule that contracts call each other only through these client traits.
2. Types used by more than one contract (`Tier`, `Verdict`, `Kind`, `State`, `Grade`, `Config`, `MilestoneInput`) live in `vikaproof-shared::types`.
3. Fixed the contract tags: `"registry"`, `"escrow"`, `"factory"`, `"sites"`. Events are defined with `#[contractevent]`.

**Attestation Registry**

4. `init` takes `site_registry` and requires governance auth (matching the front-run defence in "Security and audit readiness"). Added `DataKey::SiteRegistry`.
5. A target is accepted if `factory.is_project(target)` is true or `target == site_registry`.
6. `on_attestation` has one signature everywhere, with 5 arguments: `(milestone_id, attestation_id, inspector, verdict, is_recheck)`. v0.1 had a 4-argument call in this section.
7. The conflict check calls `get_parties(milestone_id)`.
8. Stated return types: `submit_attestation -> u64`, `get_inspector -> Inspector`, `get_attestation -> Option<Attestation>`, `get_milestone_attestations -> Vec<u64>`.
9. Added `get_config() -> RegistryConfig` (`governance`, `operator`, `factory`, `site_registry`, `assignment_ttl`), error 14 `InvalidConfig` (`init` with `assignment_ttl == 0`), and the events `initialized` (governance, operator, factory, site\_registry, assignment\_ttl) and `operator_set` (old, new). `NextAttestationId` starts at 1, so 0 is never a valid attestation ID. `init` checks `AlreadyInitialized` before requiring auth.
10. `version()` is pure and reads no storage, so it is the one call that doesn't extend the instance TTL.
11. Error `Unauthorized` is reserved and never returned in every contract (code 3 in the registry, Factory and Site Registry, code 2 in the escrow): a failed `require_auth` aborts the call instead. (The escrow later returns code 2 from `cancel_payee`; see the escrow items below.) Documented that the keeper extends TTLs with `ExtendFootprintTTL` transactions, so the contracts need no `extend_*` functions.
12. **Interface change:** in the Attestation Registry, the parameter and field named `escrow` is renamed `target` wherever it can mean a Project Escrow or the Site Registry: `assign`, `submit_attestation`, `get_milestone_attestations`, `Attestation.target` and the `assigned` and `attested` events.
13. Specified the assignment rules: the order of checks in `assign`, expiry and overwrite of unused assignments (live while `now <= assigned_at + assignment_ttl`, the same rule `submit_attestation` uses), and the re-check rule (an inspector who already attested on a milestone can't be assigned its re-check). A failing `get_parties` aborts `assign`. Added `get_assignment(target, milestone_id, inspector) -> Option<Assignment>`.
14. Specified the submission rules for `submit_attestation`: the order of checks (a suspended inspector can't submit even on an existing assignment), effects before the external `on_attestation` call, and atomicity (a failing callback reverts the whole submission). `jobs_done` is incremented for any verdict. The read functions `get_attestation` and `get_milestone_attestations` extend their entry's TTL. A re-check by an inspector who holds a live normal assignment on the milestone gets `AlreadyAssigned`.
15. The conflict-of-interest check runs at `submit_attestation` as well as at `assign` (I-8 updated), because Draft parties can change through `set_payee` or `add_milestones` after an inspector is assigned.
16. Added error 15 `Overflow` (unreachable in practice) for the `NextAttestationId` counter.

**Project Escrow**

17. `Config` gains `factory: Address`. `init` requires `config.factory.require_auth()`.
18. `fund` and `release` fail with `Paused` if the escrow's own flag or `factory.is_paused()` is set. Refunds always work.
19. Added `get_pending_payee(id) -> Option<PendingPayee>`.
20. `get_parties(milestone_id)` takes the milestone ID, ignores it, and returns the owner, all payees and all ready signers.
21. Added error 13 `NotInitialized`, returned by every getter (`get_config`, `get_milestone`, `get_pending_payee`, `get_parties`) when config is missing.

22. Specified `init`, `set_payee`, `cancel_milestone`, `pause`/`unpause`, `fund` and `refund` in full: the order of checks, milestone input rules (`amount > 0`, `required_passes >= 1`, `challenge_window >= 1`, payee not the escrow), an empty schedule rejected with `EmptyInput`, repeated ids rejected with `WrongState`, all-or-nothing calls, effects before token transfers, checked totals, and refunds that pay recorded amounts and never the token balance. Added errors 14 `Overflow` and 15 `InvalidMilestone`, the `milestone_cancelled { id }` event, and `milestones_added { first_id: 0, count }` from `init`.
23. Specified `mark_ready`, `on_attestation`, `approve_early`, `challenge`, `release` and `get_parties` in full. `on_attestation` requires the stored registry's auth, accepts calls in Ready, InReview and Challenged (else `WrongState`), and counts passes by distinct inspectors (`DuplicateInspector` otherwise). New rules: a Fail in Ready clears `passed_by`; a failed re-check in InReview, as in Challenged, returns the milestone to Ready; late first inspections in InReview or Challenged are recorded with no state change. Added the `review_reset { id, attestation_id }` event and `window_ends_at` boundaries (`challenge` while `now < window_ends_at`, `release` from InReview once `now >= window_ends_at`). `get_parties` returns each address once, for milestones in every state.
24. **Ready timeout**, to protect contractors after they've done the work: `Config` gains `ready_timeout` (mainnet 1\_209\_600, 14 days) and `Milestone` gains `ready_at`. `refund` from Ready succeeds only once `now >= ready_at + ready_timeout`, else `DelayNotElapsed`. A failed re-check restarts the timeout. New invariant I-11.
25. Token transfers use `try_transfer`; any failure is reported as new error 16 `TransferFailed` instead of the token's own error code (which collided with the escrow's codes). A release the payee can't receive fails with `TransferFailed` and leaves the milestone Approved; a payee change is the recovery path.
26. `init` rejects a zero `payee_delay` or `ready_timeout` with new error 17 `InvalidConfig`. Schedule limits in `vikaproof-shared::limits`: `MAX_CHALLENGE_WINDOW` (30 days) and `MAX_REQUIRED_PASSES` (5), else `InvalidMilestone`, and `MAX_MILESTONES` (64), else new error 18 `TooManyMilestones`.
27. Specified `add_milestones`: owner auth, ids continuing from the current count, the same input checks and limits as `init` (`MAX_MILESTONES` across the whole project, with checked addition), `EmptyInput` for an empty list, `milestones_added { first_id, count }`. `init` also rejects `payee_delay` or `ready_timeout` above `MAX_DELAY` (30 days).
28. **Payee changes after funding:** from Ready onwards, `propose_payee` needs the current payee's signature as well as the owner's, to protect contractors after they've done the work (the same reason as the Ready timeout). `execute_payee` is open to anyone after the delay (v0.1: owner), only while the milestone holds money, and fails with new error 19 `PayeeConsentRequired` for an owner-only change proposed in Funded once the milestone is Ready or later. A new proposal replaces the old one and restarts the delay. I-7 updated.
29. **Interface change:** `cancel_payee(id, by)` gains `by`. The owner can always cancel; the current payee can cancel from Ready onwards. Anyone else gets `Unauthorized` (code 2), which the escrow now returns. `payee_cancelled` gains `by`.
30. The pending payee change is stored inside `Milestone` (`pending_payee: PayeeChange`), replacing `DataKey::PendingPayee(u32)`; `PendingPayee` gains `payee_consented`. `refund` and `release` clear it without a separate event. `get_parties` includes pending payees.

**Project Factory**

31. `init` requires governance auth.
32. Added the global pause: `DataKey::Paused`, `pause()`, `unpause()` (governance) and `is_paused() -> bool`. `create_project` fails with `Paused` while paused.
33. `create_project` reads the site through `SiteReader::get_grade`: missing → `SiteNotFound`, Rejected → `SiteRejected`. It calls the escrow through `EscrowInit`.
34. Added errors (codes 1–7) and events with data (`project_created`, `paused`, `unpaused`, `escrow_wasm_set`).
35. `payee_delay` is not set per project. The Factory stores `DataKey::PayeeDelay`, set by a new `init` parameter and changed by governance with `set_payee_delay(seconds)` (event `payee_delay_set`). New projects copy it into their `Config`; existing projects keep theirs. Testnet can use short values; mainnet uses 172\_800.
36. Added `ReadyTimeout` the same way as `PayeeDelay`: a `DataKey::ReadyTimeout`, an `init` parameter, `set_ready_timeout(seconds)` (governance, event `ready_timeout_set`), and a copy into each new escrow's `Config`. Mainnet uses 1\_209\_600 (14 days).
37. `init`, `set_payee_delay` and `set_ready_timeout` reject 0 and anything above 30 days with new error 9 `InvalidConfig`, so a bad value fails at the Factory rather than in every new escrow's `init`.
38. Added a token allowlist: `DataKey::AllowedToken(Address)`, managed by governance with `set_token_allowed(token, allowed)` (event `token_allowed`). `create_project` fails with new error 8 `TokenNotAllowed` for any other token. v0 allows only the USDC Stellar Asset Contract. This blocks malicious tokens such as re-entrancy or fee-on-transfer tokens.
39. Added `version()` to the function table.

**Site Registry**

40. Added `init(governance, operator, registry)` (governance auth), the `DataKey` enum, errors (codes 1–7) and events with data.
41. **Bug fix:** v0.1 sent site attestations with `milestone_id = 0`, which didn't identify the site. Each site now has an `index`, assigned at registration and looked up through `SiteByIndex`, and attestations use it as `milestone_id`.
42. Specified `on_attestation`: registry auth only. It records the attestation ID and verdict while the site is Pending, and emits `site_attested` either way, with `recorded` saying whether it was stored.
43. `Site.attestation_ids: Vec<u64>` is replaced by `attestations: Vec<SiteAttestation>` (`id`, `verdict`), filled by `on_attestation`. `record_grade` requires every ID passed to already be recorded on the site (v0.1 checked that it existed in the Attestation Registry). Grading `Approved` or `ApprovedWithRisk` needs at least one passed ID with verdict `Pass` (new error 8 `NoPassingAttestation`). The Site Registry no longer reads the Attestation Registry, so there is no `AttestationReader` interface and `Attestation` is local to the registry.
44. Added `set_operator(new)` (governance), `get_parties(milestone_id)`, `get_grade(site_id) -> Option<Grade>` and `version()`.

**Governance, build and repository**

45. The timelock is marked *planned, not yet specified in detail*. `set_escrow_wasm` is governance-only until the timelock is specified.
46. The toolchain requires `wasm32v1-none` and Stellar CLI v30 or later. The deploy script uses concrete Wasm paths, signs `init` calls as governance, passes a short testnet `payee_delay`, and allowlists the USDC Stellar Asset Contract.
47. Repository paths: `sdk/` at the repo root instead of `packages/sdk`, plus `deployments/`. The docs site moves to a separate repo later.
48. Open question on Trustless Work resolved: build our own Project Escrow (ADR 0001).
49. The test plan's state-machine layer is specified: randomised sequences compared with a reference model after every step, plus a liveness check that every milestone holding money can settle (the documented exception is a payee who has disappeared).

## Changes since v0.2

v0.3 records the decisions made while implementing the Site Registry and the Project Factory. Numbering continues from v0.2.

**Site Registry: builders, grading rules and the Factory site checks**

50. `Site.owner` is defined as the applicant whose right to build was verified by the land check (own title, inheritance papers or the title holder's signed consent), not necessarily the title holder. The owner registers sites (owner auth); the Actors table no longer lists site registration under the operator. `site_id` is defined exactly as `sha256(owner.to_xdr() ‖ boundary_hash)`.
51. Added builders: `Site.builders` (at most `MAX_BUILDERS = 5`), `add_builder` and `remove_builder` (owner auth, any grade), errors 12 `TooManyBuilders`, 13 `BuilderExists`, 14 `BuilderNotFound` and 15 `InvalidBuilder` (the owner or the Site Registry itself), and events `builder_added` and `builder_removed`. `get_parties` returns the owner and the builders. `SiteReader` gains `can_build(site_id, who) -> bool`.
52. `on_attestation` records at most `MAX_SITE_ATTESTATIONS = 32` attestations per site (new error 9 `TooManyAttestations`, which reverts the submission). `record_grade` rejects Pending with new error 10 `InvalidGrade` and works from any other grade, so the operator can downgrade. `update_documents` also clears the recorded attestations and keeps the builders. New error 11 `Overflow` for `NextSiteIndex`.
53. Added the events `initialized` (governance, operator, registry) and `operator_set` (old, new), and `attestation_ids` to `site_graded`. Events are typed `#[contractevent]` structs with the `"sites"` tag.
54. **Factory:** `create_project` accepts only Approved or ApprovedWithRisk sites (new Factory error 10 `SiteNotApproved` for Pending, so new documents can't reopen a Rejected site for building) and requires `can_build(site_id, owner)` (new Factory error 11 `NotAuthorisedForSite`). The integration note no longer suggests a fixed site ID. To be built in the Factory PR.

**Project Factory: implementation decisions**

55. The escrow Wasm hash is fixed at `init` (an all-zero hash fails with `InvalidConfig`). Removed `set_escrow_wasm`, `DataKey::EscrowVersion` and the `escrow_wasm_set` event. A new escrow version means a new Factory (and, until the timelock adds `add_factory`, a new registry). Escrows are deployed as a plain Wasm executable.
56. `create_project` deploys at `project_address(owner, salt)`, using contract salt `sha256(owner.to_xdr() ‖ salt)`, and fails with new error 12 `ProjectExists` if that address is already a project. It checks the schedule size itself (new error 13 `TooManyMilestones`) and turns any error from the escrow's `init` into new error 14 `InvalidMilestones`, which reverts the deployment. The order of checks is specified.
57. Removed `DataKey::OwnerProjects` and `list_projects`; indexers build listings from `project_created`, which gains `token`. The instance config is one `FactoryConfig` entry under `DataKey::Config`.
58. Added the `initialized` event and the read functions `get_config() -> FactoryConfig`, `is_token_allowed(token)` and `project_address(owner, salt)`.
59. Governance: mainnet governance must be a multisig account whose signers are rotated at the account level (no `set_governance`); testnet may use one key. The timelock spec's checklist is listed under Governance > Timelock.

## Sources

- [Stellar docs: smart wallets](https://developers.stellar.org/docs/build/guides/contract-accounts/smart-wallets)
- [Stellar docs: OpenZeppelin Relayer](https://developers.stellar.org/docs/tools/openzeppelin-relayer)
- [OpenZeppelin Stellar Channels guide](https://docs.openzeppelin.com/relayer/guides/stellar-channels-guide)
- [Stellar docs: state archival](https://developers.stellar.org/docs/learn/fundamentals/contract-development/storage/state-archival)
- [Stellar docs: choosing storage](https://developers.stellar.org/docs/build/guides/storage/choosing-the-right-storage)
- [MoneyGram Ramps overview](https://developer.moneygram.com/moneygram-developer/docs/moneygram-ramps)
- [MoneyGram: funding Stellar wallets](https://www.moneygram.com/intl/stellarwallets)
