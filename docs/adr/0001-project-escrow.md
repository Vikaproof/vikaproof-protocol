# ADR 0001: Project Escrow implementation

- **Status:** Accepted
- **Date:** 2026-12-12
- **Deciders:** @Levi-Ojukwu
- **Spec sections:** "Project Escrow", "Governance", "Invariants and test plan", "Implementation order" step 2

## Context

The Project Escrow is the only contract in the protocol that holds tokens, so it carries the protocol's core guarantees. We need an escrow in which:

- **Release is gated by verified inspections:** a milestone can be released only after `required_passes` Pass attestations from assigned, **distinct** inspectors (I-4), delivered by the Attestation Registry, **plus** a challenge window that has closed (I-5) — or early approval by the owner.
- **Funds go only to the payee or the owner:** tokens leave the escrow only to the milestone's current payee or back to the owner (I-1). No platform or governance path can withdraw or redirect funds (I-6).
- **Payees are locked once funded:** a funded milestone's payee changes only after a delay, with the owner's signature on both steps (I-7).
- **Refunds always work** from Funded and Ready, including while paused (I-10).
- **The escrow is immutable** once deployed in v0.

The spec's implementation order makes a time-boxed spike (step 2) to check whether Trustless Work can meet these requirements before we build our own.

## Options

### Option A: Integrate Trustless Work

Use Trustless Work's escrow contracts for custody and release, with the Attestation Registry acting as (or driving) the approver role.

- Pros:
  - Existing, maintained escrow infrastructure on Stellar, with its own tooling and ecosystem.
  - Less custom code holding funds.
- Cons / to verify in the spike:
  - Can release be gated on N distinct inspector passes plus a challenge window, rather than a single approver signature?
  - Can the payee be locked after funding, with only a delayed, owner-signed change?
  - Can we guarantee no role other than payee/owner can receive funds, and refunds work while paused?
  - Does it fit immutability and our audit scope (do we audit their code as well)?

### Option B: Build our own Project Escrow

Implement the Project Escrow exactly as specified in `docs/spec.md`.

- Pros:
  - Enforces every invariant directly, with a minimal, purpose-built state machine.
  - Full control over immutability, events and storage/TTL layout.
- Cons:
  - More custom code holding funds; the full audit burden is ours.
  - Duplicates infrastructure that may already exist.

## Decision

**Build our own Project Escrow (Option B)**, as specified in `docs/spec.md`.

Reasons:

1. **Trustless Work's dispute resolver can redirect funds to any address.** That breaks invariant I-1 (tokens leave an escrow only to the milestone's payee or the owner) and undermines our non-custodial position.
2. **Its documentation does not confirm that a contract address can hold the Approver role**, so the Attestation Registry may not be able to act as the approver.
3. **We need N distinct inspector passes plus a challenge window** (I-4, I-5). A single approver signature does not model this.

## Consequences

- We own the escrow code and its full audit scope.
- We keep the escrow's rules minimal and the contract immutable once deployed (spec "Governance > Upgrades"), so the code that holds money is small, auditable and cannot be changed by anyone, including us.
- Spec "Implementation order" step 2 (the Trustless Work spike) is closed; steps 4 and 5 proceed as written.
