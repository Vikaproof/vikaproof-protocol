# Event fixtures

Every event emitted by every contract, in order, during three end-to-end scenarios run
on the real contracts (the Project Factory deploying the release escrow Wasm, the
Attestation Registry, the Site Registry and a Stellar Asset Contract token). The SDK's
event decoders and the indexer are tested against these files.

| File | Scenario |
| --- | --- |
| `happy_path.json` | Scenario 1: site check, project creation, funding, a milestone needing two passes, the challenge window, release |
| `challenge.json` | Scenario 3: two milestones challenged by the owner; one re-check passes and is released, the other fails, goes back to Ready, passes a new inspection and is released |
| `unpayable_payee.json` | Scenario 6: the token issuer blocks the payee, release fails, a payee change signed by the owner and the payee, then release succeeds |

The scenarios are in `contracts/integration-tests/src/e2e/scenarios.rs`.

## Format

```json
{
  "scenario": "happy_path",
  "addresses": { "owner": "C...", "escrow": "C...", "token": "C...", "...": "..." },
  "events": [
    { "step": "fund", "contract": "escrow", "topics": [ ... ], "data": { ... } }
  ]
}
```

- `addresses` names every account and contract in the scenario. Test accounts are
  contract addresses (`C...`) because the Soroban test environment generates them that
  way; real owners use passkey smart wallets, which are also contract addresses.
- Each event has the `step` that emitted it (the top-level call, such as `fund` or
  `submit_attestation`), the emitting `contract` by its name in `addresses`, and its
  `topics` and `data` as `ScVal`s in the standard Stellar XDR JSON form (the form the
  Stellar CLI prints). Protocol events have topics `[contract_tag, event_name]` and a
  map as data (see spec "Shared conventions"); token events follow SEP-41.
- Failed calls emit nothing, so they have no entries.
- Setup events from before the scenario (the contracts' `init` calls and the token
  allowlist) aren't included.

## Regenerating

The fixture tests (`cargo test -p integration-tests fixtures`, part of `just test`) fail
if a scenario's events differ from its file. When a change to the events is intended,
regenerate the files and review the diff:

```bash
just fixtures
```
