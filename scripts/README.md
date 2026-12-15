# scripts

| Path | What |
| --- | --- |
| `testnet/deploy.sh` | `just deploy-testnet`: build, upload, deploy, initialise, allowlist tokens, check, record |
| `testnet/smoke.sh` | `just smoke-testnet`: scenario 1 on testnet with real accounts |
| `testnet/worst-case.sh` | `just fees-testnet`: worst-case fees at 64 milestones and the rent of extensions |
| `testnet/fees-report.sh` | `just fees-report`: writes `docs/fees.md` |
| `testnet/keeper.sh` | `just keeper-testnet`: minimal TTL keeper |
| `testnet/lib.sh` | Shared helpers (sending, fee recording, reading the deployment) |
| `check-secrets.sh` | Fails on anything that looks like a secret key (pre-commit hook and CI) |

See `deployments/README.md`. The full testnet flow with passkey smart accounts, the
relayer and a mock payout partner (spec "Invariants and test plan", Testnet layer) comes
later.
