# deployments

One file per network with everything needed to talk to the deployed contracts.

| File | What |
| --- | --- |
| `testnet.json` | The testnet deployment (written by `just deploy-testnet`) |
| `testnet-projects.json` | Projects created by the smoke and worst-case scripts, for the keeper |
| `testnet-fees.json` | Every transaction the scripts sent, with its hash and fees (see `docs/fees.md`) |

## Reading `testnet.json`

| Field | Meaning |
| --- | --- |
| `network`, `network_passphrase`, `rpc_url` | The network and the RPC the scripts used |
| `commit` | The commit the Wasm was built from (the deploy script refuses to run on a dirty tree) |
| `ledger`, `deployed_at` | When the deployment was recorded |
| `contracts` | Addresses of the Attestation Registry, Site Registry and Project Factory |
| `wasm_hashes` | SHA-256 of each release Wasm, including the escrow code the Factory deploys |
| `keys` | Public keys of governance, the operator, the deployer and the VUSD issuer |
| `settings` | `payee_delay`, `ready_timeout` (Factory) and `assignment_ttl` (registry), in seconds |
| `allowed_tokens` | The tokens on the Factory's allowlist: our test asset VUSD (revocable, so the issuer can block a payee) and Circle's testnet USDC |

Escrows have no fixed address here; each project's escrow is created by the Factory, and
`project_address(owner, salt)` gives its address in advance.

Circle's testnet USDC issuer is `GBBD47IF6LWK7P7MDEVSCWR7DPUWV3NY3DTQEVFL4NAT4AQH3ZLLFLA5`,
from [Circle's USDC contract addresses](https://developers.circle.com/stablecoins/usdc-contract-addresses)
and its [Stellar trustline quickstart](https://developers.circle.com/stablecoins/quickstart-setup-usdc-trustline-stellar).
Test USDC comes from [Circle's faucet](https://faucet.circle.com/) (20 USDC per address
every 2 hours; the account needs a USDC trustline first).

## Keys

The scripts use Stellar CLI identities named `vikaproof-<role>` (deployer, governance,
operator, issuer, owner, payee, contractor and three inspectors), created and funded with
Friendbot on first use. Testnet governance is a single key, which the spec allows on
testnet only. The scripts print public keys only (`stellar keys address`); secrets stay in
the CLI's config directory and must never be committed. A pre-commit hook
(`just hooks`, enabled by the deploy script) and a CI step run `scripts/check-secrets.sh`,
which fails on anything that looks like a secret key. **Never reuse these keys on
mainnet.**

## Deploying

```bash
just deploy-testnet          # refuses to replace an existing testnet.json
just deploy-testnet --force  # new deployment with new addresses
```

The script builds the release Wasm, uploads any code not already on the network, deploys
the Attestation Registry, Site Registry and Factory with **fresh random salts**, then
initialises each with the others' addresses (each `init` needs the other two addresses, so
all three are deployed first; no `init` calls another contract). It issues VUSD with the
revocable flag, deploys its token contract, allowlists VUSD and USDC, reads every config
back, and only then writes `testnet.json`.

**Between deploy and init, the contracts are open.** `init` takes the governance address
as an argument and requires *that* address's signature, so anyone who calls `init` first
can name themselves governance. The script is safe anyway because:

1. A failed `init` is fatal. If ours returns `AlreadyInitialized`, someone got there
   first; the script stops and says to rerun with `--force`.
2. Nothing is written to `testnet.json` until every contract's config has been read back
   and names our governance and operator keys and the right cross-references.
3. Every run uses fresh random salts, so a rerun gets new addresses and the hijacked
   contracts are simply never used.

Before mainnet the shared contracts move to constructors, so deployment and initialisation
become one step (spec, Governance > Timelock checklist).

Testnet settings: `payee_delay` 120 s, `ready_timeout` 300 s, `assignment_ttl` 3,600 s
(mainnet: 172,800 s, 1,209,600 s and 604,800 s).

## Smoke test and fees

```bash
just smoke-testnet        # scenario 1 with real G... accounts, about 5.5 minutes
just fees-testnet         # create_project and submit_attestation at 64 milestones, rent of extensions
just fees-report          # rewrite docs/fees.md from testnet-fees.json
just keeper-testnet       # extend instance, code and project entries under 60 days to 120 days
```

The smoke test registers a site, has it checked and graded, creates a project with one
4,000 VUSD milestone needing two passes and a 120-second window, funds it, marks it ready,
has two inspectors pass it, checks that release fails before the window ends, waits,
releases, and checks that the owner paid 4,000 VUSD, the payee received it, the escrow is
empty and each inspector's `jobs_done` went up by one.

## After a testnet reset

Resets wipe every account and contract. Run `just deploy-testnet --force` (Friendbot
re-funds the identities), then `just smoke-testnet` and `just fees-testnet`, and commit
the new files.
