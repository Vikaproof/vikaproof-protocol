# Security policy

The Vikaproof Protocol is designed to hold escrowed funds. We take every report seriously.

## Status

The contracts are a **specification and scaffold: not deployed and not audited**. No deployment of this code should hold real funds yet.

## Reporting a vulnerability

**Report vulnerabilities privately through GitHub private vulnerability reporting:**

1. Go to the [Security tab](https://github.com/vikaproof/vikaproof-protocol/security) of this repository.
2. Click **Report a vulnerability** ([direct link](https://github.com/vikaproof/vikaproof-protocol/security/advisories/new)).
3. Describe the issue, its impact, and steps or a test that reproduce it.

If you can't use GitHub private vulnerability reporting, email [ojukwulevichinedu@gmail.com](mailto:ojukwulevichinedu@gmail.com) instead.

**Never open a public issue, discussion or pull request for a vulnerability**, and do not disclose it elsewhere until a fix is released and we have agreed on disclosure.

We aim to acknowledge reports within 3 working days and to keep you updated until the issue is resolved. We will credit you in the advisory unless you prefer otherwise.

## Scope

- Contracts under `contracts/`
- The specification in `docs/spec.md`, where a design flaw could lead to loss or locking of funds
- Deployment scripts under `scripts/`

A bug bounty with defined scope and rewards will open after the audit (see spec "Security and audit readiness").
