#!/usr/bin/env bash
# Writes docs/fees.md from deployments/testnet-fees.json, at the current XLM/USD rate from
# CoinGecko (recorded in the file with its time). Usage: just fees-report.
source "$(dirname "$0")/lib.sh"
RATE_JSON=$(curl -s "https://api.coingecko.com/api/v3/simple/price?ids=stellar&vs_currencies=usd&include_last_updated_at=true")
python3 - "$FEES" "$ROOT/docs/fees.md" "$RATE_JSON" "$WASM_DIR" <<'PY'
import json, os, sys, datetime

fees_path, out_path, rate_json, wasm_dir = sys.argv[1:5]
txs = json.load(open(fees_path))["transactions"]
rate = json.loads(rate_json)["stellar"]
usd = rate["usd"]
rate_at = datetime.datetime.fromtimestamp(rate["last_updated_at"], datetime.timezone.utc).strftime("%Y-%m-%d %H:%M UTC")
STROOP = 10_000_000
DAY = 17_280
by = {t["label"]: t for t in txs}

def xlm(s): return s / STROOP
def fx(s):
    if s < 1000:
        return f"{s:,.0f} stroops"
    return f"{xlm(s):,.4f} XLM" if xlm(s) < 1 else f"{xlm(s):,.2f} XLM"
def fu(s):
    v = xlm(s) * usd
    return "<$0.0001" if v < 0.0001 else (f"${v:,.4f}" if v < 1 else f"${v:,.2f}")

def table(rows):
    out = ["| Transaction | Simulated resource fee | Inclusion fee | Charged | Charged (USD) |",
           "| --- | ---: | ---: | ---: | ---: |"]
    for t in rows:
        p, c = t["proposed"], t["charged"]
        out.append(f"| {t['label']} | {fx(p['resource_fee'])} | {c['inclusion_fee']} stroops | "
                   f"**{fx(c['fee'])}** | {fu(c['fee'])} |")
    return "\n".join(out)

def group(pred): return [t for t in txs if pred(t["label"])]
deploy = group(lambda l: l.startswith(("upload", "deploy", "init", "issuer: set", "allow", "owner: USDC")))
worst = group(lambda l: l.startswith(("worst case", "extend")))
smoke = [t for t in txs if t not in deploy and t not in worst and not t["label"].startswith("keeper")]
smoke_total = sum(t["charged"]["fee"] for t in smoke)
first_create = by["owner: create_project"]["charged"]["fee"]

# Worst-case submit_attestation: measured cost without any TTL due, plus the rent of
# extending each entry it would extend by 90 days (30 -> 120 days), scaled linearly from
# the measured +~60-day extensions.
def rent90(label):
    t = by[label]
    return t["charged"]["refundable_resource_fee"] * (90 * DAY) / t["ledgers_added"]
milestone90 = rent90("extend: one milestone entry")
instance90 = rent90("extend: escrow instance")
escrow_code90 = rent90("extend: escrow code")
size = lambda c: os.path.getsize(f"{wasm_dir}/{c}.wasm")
per_byte90 = escrow_code90 / size("project_escrow")
registry_code90 = per_byte90 * size("attestation_registry")
submit = by["worst case: submit_attestation (64 milestones, no TTL due)"]["charged"]["fee"]
project_part = submit + 64 * milestone90 + instance90
# The local estimate's 72 extensions: 64 milestones, escrow instance and code, registry
# instance and code, and five registry entries (assignment, attestation, list, inspector,
# next ID is instance); small entries priced like an instance.
all72 = project_part + escrow_code90 + registry_code90 + instance90 + 5 * instance90
local_total, local_rent = 12_627_612_334, 12_625_374_288
# Resources of the testnet submit (from its envelope) next to `just cost`'s local figures.
import subprocess
env_json = json.loads(subprocess.run(
    ["stellar", "tx", "fetch", "--hash", by["worst case: submit_attestation (64 milestones, no TTL due)"]["hash"],
     "--network", "testnet", "--output", "json"], capture_output=True, text=True, check=True).stdout)
res = env_json["envelope"]["tx"]["tx"]["ext"]["v1"]["resources"] if "envelope" in env_json else env_json["tx"]["tx"]["ext"]["v1"]["resources"]
tn_instr, tn_write = res["instructions"], res["write_bytes"]
tn_fp = len(res["footprint"]["read_only"]) + len(res["footprint"]["read_write"])

# Keeper: a monthly 30-day top-up of every entry it keeps.
m = lambda r90: r90 / 3
codes = ["attestation_registry", "site_registry", "project_factory", "project_escrow"]
code_month = sum(m(per_byte90 * size(c)) for c in codes)
instances_month = 3 * m(instance90)
project_month = lambda n: m(instance90) + n * m(milestone90)

d = json.load(open(os.path.join(os.path.dirname(fees_path), "testnet.json")))
md = f"""# Fees on testnet

Measured on Stellar testnet against the deployment in `deployments/testnet.json` (commit
`{d['commit'][:12]}`), with the scripts in `scripts/testnet/`. Raw numbers, with every
transaction hash, are in `deployments/testnet-fees.json`. Regenerate this page with
`just fees-report`.

- **Rate:** 1 XLM = ${usd} (CoinGecko, {rate_at}).
- **Columns:** the simulated resource fee is what simulation asked for, the inclusion fee
  is the bid on top (testnet's minimum, 100 stroops, was always enough), and the charged
  fee is what the account actually paid after the refund of unused resource fee.
- **Network settings** can change with protocol upgrades, and mainnet's may differ from
  testnet's; rerun the scripts before relying on these numbers for mainnet.

## Summary

| What | Charged |
| --- | ---: |
| Smoke test (scenario 1, {len(smoke)} transactions) | {fx(smoke_total)} ({fu(smoke_total)}) |
| of which the first `create_project`, which extended the escrow code to 120 days | {fx(first_create)} |
| Smoke test without that one-off extension | {fx(smoke_total - first_create)} ({fu(smoke_total - first_create)}) |
| `create_project`, 64 milestones | {fx(by['worst case: create_project (64 milestones)']['charged']['fee'])} |
| `submit_attestation`, 64 milestones, no TTL due | {fx(submit)} |
| `submit_attestation`, 64 milestones, every project entry due for extension (estimate) | {fx(project_part)} ({fu(project_part)}) |
| Same, and the escrow and registry code also due (estimate) | {fx(all72)} ({fu(all72)}) |
| SDK estimate for that last case (`env.cost_estimate().fee()`, `just cost`; ~1,149 XLM before the real Factory was in the measurement) | {fx(local_total)} |
| Keeper, per month, shared contracts only | {fx(code_month + instances_month)} ({fu(code_month + instances_month)}) |

Almost everything in an ordinary call is cheap (well under 0.01 XLM to about 0.5 XLM).
The large numbers are all **rent**: extending how long an entry stays live. Rent is
charged per byte and per ledger, so it's dominated by the contracts' **code** entries
(12 to 28 KB each), which every call to a contract extends to 120 days when they have
under 30 days left. That's why each `init` and the first `create_project` cost 46 to
96 XLM: each was the first call to extend its contract's code from the network minimum
(7 days) to 120 days. A keeper that extends the code before it falls under 30 days pays
the same rent but keeps it off users' transactions.

## Smoke test

{table(smoke)}

## Worst cases

{table(worst)}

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
| One milestone entry | {fx(milestone90)} |
| Escrow instance | {fx(instance90)} |
| Escrow code ({size('project_escrow'):,} bytes) | {fx(escrow_code90)} |
| Registry code ({size('attestation_registry'):,} bytes, scaled by size) | {fx(registry_code90)} |

- With the 64 milestones and the escrow instance due: {fx(submit)} + 64 × {fx(milestone90)}
  + {fx(instance90)} = **{fx(project_part)}** ({fu(project_part)}).
- If the escrow and registry code and the registry's own entries are also due (the case
  `just cost` measures locally, 72 extensions): about **{fx(all72)}** ({fu(all72)}).

## Why the SDK estimate is about {local_total / all72:.0f}× higher

`just cost` reports {fx(local_total)} for the same worst case, {fx(local_rent)} of it
rent. The resources are in the same range as on testnet (testnet's simulation of the
submission, without TTLs due: {tn_instr:,} instructions, {tn_fp} footprint entries, {tn_write:,}
write bytes; locally, with every TTL due: 13,496,957 instructions, 81 entries, 2,572 write
bytes), so the difference is the price. `env.cost_estimate().fee()` prices those resources with the test
environment's built-in fee configuration, not the live network's, and its rent rate is far
higher than testnet's. Testnet's live settings price the same 72 extensions at about
{fx(all72 - submit)}, so the local fee is a loose upper bound: useful for spotting a change,
not for budgeting. The resource checks in `just cost` (each under 50% of a limit) are
unaffected.

## Keeper (`just keeper-testnet`)

The keeper extends entries to 120 days once they have under 60 days left, so in steady
state each kept entry needs about 30 days of extra rent a month:

| Entries | Per month |
| --- | ---: |
| Code of the four contracts ({sum(size(c) for c in codes):,} bytes) | {fx(code_month)} ({fu(code_month)}) |
| Instances of the three shared contracts | {fx(instances_month)} |
| Each project: instance plus one milestone | {fx(project_month(1))} |
| Each project with 64 milestones | {fx(project_month(64))} |

Each check is a read (free); an extension is one transaction. A full run over the current
deployment checks 74 entries and takes about a minute.
"""
open(out_path, "w").write(md)
print(f"wrote {out_path}")
PY
