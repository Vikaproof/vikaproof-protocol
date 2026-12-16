# Fees on testnet

Measured on Stellar testnet against the deployment in `deployments/testnet.json` (commit
`79f24c1faa90`), with the scripts in `scripts/testnet/`. Raw numbers, with every
transaction hash, are in `deployments/testnet-fees.json`. Regenerate this page with
`just fees-report`.

- **Rate:** 1 XLM = $0.118413 (CoinGecko, 2026-12-15 22:56 UTC).
- **Columns:** the simulated resource fee is what simulation asked for, the inclusion fee
  is the bid on top (testnet's minimum, 100 stroops, was always enough), and the charged
  fee is what the account actually paid after the refund of unused resource fee.
- **Network settings** can change with protocol upgrades, and mainnet's may differ from
  testnet's; rerun the scripts before relying on these numbers for mainnet.

## Summary

| What | Charged |
| --- | ---: |
| Smoke test (scenario 1, 18 transactions) | 99.44 XLM ($11.78) |
| of which the first `create_project`, which extended the escrow code to 120 days | 96.43 XLM |
| Smoke test without that one-off extension | 3.01 XLM ($0.3566) |
| `create_project`, 64 milestones | 27.67 XLM |
| `submit_attestation`, 64 milestones, no TTL due | 0.4970 XLM |
| `submit_attestation`, 64 milestones, every project entry due for extension (estimate) | 22.53 XLM ($2.67) |
| Same, and the escrow and registry code also due (estimate) | 145.88 XLM ($17.27) |
| SDK estimate for that last case (`env.cost_estimate().fee()`, `just cost`; ~1,149 XLM before the real Factory was in the measurement) | 1,262.76 XLM |
| Keeper, per month, shared contracts only | 66.70 XLM ($7.90) |

Almost everything in an ordinary call is cheap (well under 0.01 XLM to about 0.5 XLM).
The large numbers are all **rent**: extending how long an entry stays live. Rent is
charged per byte and per ledger, so it's dominated by the contracts' **code** entries
(12 to 28 KB each), which every call to a contract extends to 120 days when they have
under 30 days left. That's why each `init` and the first `create_project` cost 46 to
96 XLM: each was the first call to extend its contract's code from the network minimum
(7 days) to 120 days. A keeper that extends the code before it falls under 30 days pays
the same rent but keeps it off users' transactions.

## Smoke test

| Transaction | Simulated resource fee | Inclusion fee | Charged | Charged (USD) |
| --- | ---: | ---: | ---: | ---: |
| owner: VUSD trustline | 0 stroops | 100 stroops | **100 stroops** | <$0.0001 |
| payee: VUSD trustline | 0 stroops | 100 stroops | **100 stroops** | <$0.0001 |
| issuer: mint 10,000 VUSD to owner | 0.0009 XLM | 100 stroops | **0.0005 XLM** | <$0.0001 |
| operator: register site-inspector | 0.2490 XLM | 100 stroops | **0.2162 XLM** | $0.0256 |
| operator: register m0-inspector-1 | 0.2490 XLM | 100 stroops | **0.2162 XLM** | $0.0256 |
| operator: register m0-inspector-2 | 0.2490 XLM | 100 stroops | **0.2162 XLM** | $0.0256 |
| owner: register_site | 0.4561 XLM | 100 stroops | **0.3963 XLM** | $0.0469 |
| operator: assign site inspector | 0.2019 XLM | 100 stroops | **0.1752 XLM** | $0.0207 |
| site inspector: submit_attestation | 0.5927 XLM | 100 stroops | **0.5151 XLM** | $0.0610 |
| operator: record_grade | 0.0009 XLM | 100 stroops | **0.0005 XLM** | <$0.0001 |
| owner: create_project | 110.90 XLM | 100 stroops | **96.43 XLM** | $11.42 |
| owner: fund | 0.0430 XLM | 100 stroops | **0.0371 XLM** | $0.0044 |
| contractor: mark_ready | 0.0009 XLM | 100 stroops | **0.0004 XLM** | <$0.0001 |
| operator: assign m0-inspector-1 | 0.2020 XLM | 100 stroops | **0.1753 XLM** | $0.0208 |
| m0-inspector-1: submit_attestation | 0.5690 XLM | 100 stroops | **0.4946 XLM** | $0.0586 |
| operator: assign m0-inspector-2 | 0.2020 XLM | 100 stroops | **0.1753 XLM** | $0.0208 |
| m0-inspector-2: submit_attestation | 0.4509 XLM | 100 stroops | **0.3918 XLM** | $0.0464 |
| anyone (payee): release | 0.0014 XLM | 100 stroops | **0.0009 XLM** | $0.0001 |

## Worst cases

| Transaction | Simulated resource fee | Inclusion fee | Charged | Charged (USD) |
| --- | ---: | ---: | ---: | ---: |
| worst case: create_project (64 milestones) | 31.82 XLM | 100 stroops | **27.67 XLM** | $3.28 |
| worst case: fund milestone 63 | 0.0430 XLM | 100 stroops | **0.0371 XLM** | $0.0044 |
| worst case: mark_ready 63 | 0.0009 XLM | 100 stroops | **0.0004 XLM** | <$0.0001 |
| worst case: assign (64 milestones) | 0.2039 XLM | 100 stroops | **0.1771 XLM** | $0.0210 |
| worst case: submit_attestation (64 milestones, no TTL due) | 0.5716 XLM | 100 stroops | **0.4970 XLM** | $0.0588 |
| extend: one milestone entry | 0.2609 XLM | 100 stroops | **0.2265 XLM** | $0.0268 |
| extend: escrow instance | 0.2343 XLM | 100 stroops | **0.2033 XLM** | $0.0241 |
| extend: escrow code | 58.42 XLM | 100 stroops | **50.80 XLM** | $6.02 |

`create_project` at 64 milestones writes 64 milestone entries and the escrow instance and
pays their rent for 120 days. The escrow code was already extended by the smoke test's
project, so it isn't included here.

**`submit_attestation` with every entry due.** Testnet ledgers can't be fast-forwarded,
and new entries start at 120 days, so no entry of a fresh project is due for extension
for 90 days. Instead, one milestone entry, the escrow instance and the escrow code were
extended as far as the network allows (+~60 days, `ledgers_added` in the JSON), and the
rent was scaled linearly to the contracts' worst case, an extension of 90 days (from 30
to 120 days):

| Entry | Rent, +90 days |
| --- | ---: |
| One milestone entry | 0.3395 XLM |
| Escrow instance | 0.3048 XLM |
| Escrow code (27,643 bytes) | 76.19 XLM |
| Registry code (16,446 bytes, scaled by size) | 45.33 XLM |

- With the 64 milestones and the escrow instance due: 0.4970 XLM + 64 × 0.3395 XLM
  + 0.3048 XLM = **22.53 XLM** ($2.67).
- If the escrow and registry code and the registry's own entries are also due (the case
  `just cost` measures locally, 72 extensions): about **145.88 XLM** ($17.27).

## Why the SDK estimate is about 9× higher

`just cost` reports 1,262.76 XLM for the same worst case, 1,262.54 XLM of it
rent. The resources are in the same range as on testnet (testnet's simulation of the
submission, without TTLs due: 17,423,773 instructions, 72 footprint entries, 2,532
write bytes; locally, with every TTL due: 13,496,957 instructions, 81 entries, 2,572 write
bytes), so the difference is the price. `env.cost_estimate().fee()` prices those resources with the test
environment's built-in fee configuration, not the live network's, and its rent rate is far
higher than testnet's. Testnet's live settings price the same 72 extensions at about
145.38 XLM, so the local fee is a loose upper bound: useful for spotting a change,
not for budgeting. The resource checks in `just cost` (each under 50% of a limit) are
unaffected.

## Keeper (`just keeper-testnet`)

The keeper extends entries to 120 days once they have under 60 days left, so in steady
state each kept entry needs about 30 days of extra rent a month:

| Entries | Per month |
| --- | ---: |
| Code of the four contracts (72,268 bytes) | 66.40 XLM ($7.86) |
| Instances of the three shared contracts | 0.3048 XLM |
| Each project: instance plus one milestone | 0.2148 XLM |
| Each project with 64 milestones | 7.34 XLM |

Each check is a read (free); an extension is one transaction. A full run over the current
deployment checks 74 entries and takes about a minute.
