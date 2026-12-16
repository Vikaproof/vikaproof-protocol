#!/usr/bin/env bash
# Minimal TTL keeper for the testnet deployment. Usage: just keeper-testnet.
#
# Extends to 120 days (the contracts' own BUMP_AMOUNT) any of these entries whose TTL has
# dropped under 60 days: each shared contract's instance and code, the escrow code, and
# each project's instance and milestone entries (projects listed in
# deployments/testnet-projects.json). Sites, inspectors, assignments and attestations
# need key discovery from events and are left to the production keeper.
#
# Transactions are paid by identity `vikaproof-$KEEPER_ROLE` (default `keeper`, a
# dedicated testnet-only key; the weekly GitHub Action imports it from the
# TESTNET_KEEPER_SECRET secret). The run fails if that account holds less than
# KEEPER_MIN_XLM (default 200), before and after extending, so it gets topped up in time.
source "$(dirname "$0")/lib.sh"
[ -f "$DEPLOYMENT" ] || die "no $DEPLOYMENT; run just deploy-testnet first"

KEEPER_ROLE=${KEEPER_ROLE:-keeper}
KEEPER_MIN_XLM=${KEEPER_MIN_XLM:-200}
stellar keys address "vikaproof-$KEEPER_ROLE" >/dev/null 2>&1 ||
  die "no identity vikaproof-$KEEPER_ROLE (locally: stellar keys generate vikaproof-$KEEPER_ROLE --network testnet --fund)"
KEEPER=$(addr "$KEEPER_ROLE")
EXPECTED=$(field '.keys.keeper // empty')
if [ "$KEEPER_ROLE" = keeper ] && [ -n "$EXPECTED" ] && [ "$KEEPER" != "$EXPECTED" ]; then
  die "vikaproof-keeper is $KEEPER but deployments/testnet.json names $EXPECTED"
fi
xlm_balance() {
  stellar ledger entry fetch account --account "$KEEPER" "${NET[@]}" --output json |
    jq -r '.entries[0].val.account.balance | tonumber / 10000000 | floor'
}
check_balance() {
  local xlm
  xlm=$(xlm_balance)
  log "keeper $KEEPER holds $xlm XLM"
  if [ "$xlm" -lt "$KEEPER_MIN_XLM" ]; then
    die "keeper balance $xlm XLM is below $KEEPER_MIN_XLM XLM: top up $KEEPER (Friendbot: curl 'https://friendbot.stellar.org/?addr=$KEEPER')"
  fi
}
check_balance

TARGET=$((120 * 17280))   # BUMP_AMOUNT
BELOW=$((60 * 17280))     # extend anything under this
NOW=$(latest_ledger)
extended=0
skipped=0

ttl_of() { stellar ledger entry fetch "$@" "${NET[@]}" --output json | jq ".entries[0].liveUntilLedgerSeq - $NOW"; }

# keep <label> <fetch args...> -- <extend args...>
keep() {
  local label=$1
  shift
  local fetch=() ext=() seen=0
  for a in "$@"; do
    if [ $seen -eq 0 ] && [ "$a" = "--" ]; then seen=1; continue; fi
    if [ $seen -eq 0 ]; then fetch+=("$a"); else ext+=("$a"); fi
  done
  local ttl
  ttl=$(ttl_of "${fetch[@]}")
  if [ "$ttl" -lt "$BELOW" ]; then
    send "keeper: $label" "$KEEPER_ROLE" contract extend "${ext[@]}" --durability persistent --ledgers-to-extend "$TARGET" >/dev/null
    extended=$((extended + 1))
  else
    log "keeper: $label has $((ttl / 17280)) days left, skipped"
    skipped=$((skipped + 1))
  fi
}

for c in attestation_registry site_registry project_factory; do
  id=$(field ".contracts.$c")
  keep "$c instance" contract-data --contract "$id" --instance -- --id "$id"
  keep "$c code" contract-code --wasm-hash "$(field ".wasm_hashes.$c")" -- --wasm-hash "$(field ".wasm_hashes.$c")"
done
keep "escrow code" contract-code --wasm-hash "$(field .wasm_hashes.project_escrow)" -- --wasm-hash "$(field .wasm_hashes.project_escrow)"

for row in $(jq -c '.projects[]' "$PROJECTS"); do
  escrow=$(echo "$row" | jq -r .escrow)
  count=$(echo "$row" | jq -r .milestones)
  keep "project $escrow instance" contract-data --contract "$escrow" --instance -- --id "$escrow"
  i=0
  while [ $i -lt "$count" ]; do
    key=$(echo "{\"vec\":[{\"symbol\":\"Milestone\"},{\"u32\":$i}]}" | stellar xdr encode --type ScVal)
    keep "project $escrow milestone $i" contract-data --contract "$escrow" --key-xdr "$key" --durability persistent -- --id "$escrow" --key-xdr "$key"
    i=$((i + 1))
  done
done
log "keeper: $extended extended, $skipped had enough time left"
check_balance
if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
  {
    echo "### Testnet keeper"
    echo
    echo "- Entries extended: $extended"
    echo "- Entries with enough time left: $skipped"
    echo "- Keeper \`$KEEPER\` balance: $(xlm_balance) XLM (minimum $KEEPER_MIN_XLM)"
  } >>"$GITHUB_STEP_SUMMARY"
fi
