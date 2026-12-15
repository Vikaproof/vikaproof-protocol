#!/usr/bin/env bash
# Shared helpers for the testnet scripts. Source this file; don't run it.
#
# Keys are Stellar CLI identities named `vikaproof-<role>`. Only public keys are ever
# printed (`stellar keys address`); secrets stay in the CLI's config directory.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
NET=(--network testnet)
RPC_URL="https://soroban-testnet.stellar.org"
DEPLOYMENT="$ROOT/deployments/testnet.json"
FEES="$ROOT/deployments/testnet-fees.json"
PROJECTS="$ROOT/deployments/testnet-projects.json"
WASM_DIR="$ROOT/target/wasm32v1-none/release"

log() { printf '\033[1m==>\033[0m %s\n' "$*" >&2; }
die() { printf '\033[31merror:\033[0m %s\n' "$*" >&2; exit 1; }

# Public key of identity `vikaproof-<role>`.
addr() { stellar keys address "vikaproof-$1"; }

# Creates and funds `vikaproof-<role>` with Friendbot if it doesn't exist yet.
ensure_identity() {
  local name="vikaproof-$1"
  if ! stellar keys address "$name" >/dev/null 2>&1; then
    log "creating and funding $name"
    for attempt in 1 2 3; do
      stellar keys generate "$name" "${NET[@]}" --fund >/dev/null 2>&1 && return 0
      sleep $((attempt * 5))
    done
    die "could not create $name (Friendbot down or rate-limited?)"
  fi
}

# Value of a deployment field, e.g. `field .contracts.factory`.
field() { jq -r "$1" "$DEPLOYMENT"; }

rpc() {
  curl -s "$RPC_URL" -X POST -H 'Content-Type: application/json' \
    -d "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"$1\"}"
}
latest_ledger() { rpc getLatestLedger | jq -r '.result.sequence'; }
ledger_time() { rpc getLatestLedger | jq -r '.result.closeTime'; }

# Waits until the latest ledger's close time is at least $1 (unix seconds).
wait_until() {
  local target=$1
  while true; do
    local now
    now=$(ledger_time)
    [ "$now" -ge "$target" ] && return 0
    log "waiting $((target - now)) s for ledger time $target"
    sleep $(((target - now) > 10 ? 10 : (target - now) + 1))
  done
}

# Runs a read-only contract call (simulation only) and prints its return value.
#   view <source role> <contract> <fn> [args...]
view() {
  local source=$1 id=$2
  shift 2
  stellar contract invoke "${NET[@]}" --source "vikaproof-$source" --id "$id" --send=no -- "$@" 2>/dev/null
}

# Simulates a contract call and prints its error if it fails, or nothing if it succeeds.
#   expect_error <source role> <contract> <fn> [args...]
simulate_error() {
  local source=$1 id=$2
  shift 2
  stellar contract invoke "${NET[@]}" --source "vikaproof-$source" --id "$id" --send=no -- "$@" 2>&1 >/dev/null | grep -o 'Error(Contract, #[0-9]*)' | head -1 || true
}

# Sends a transaction built by `stellar <cmd...> --build-only` (Soroban) or by
# `stellar tx new ...` (classic), signed by `vikaproof-<source>`, and records its fees in
# $FEES under <label>. Fails loudly if simulation or submission fails.
#   send <label> <source role> soroban|classic <stellar args...>
send() {
  local label=$1 source=$2 kind=$3
  shift 3
  local key="vikaproof-$source" xdr err
  # Options go before a `--` separator (which starts the contract function's arguments).
  local before=() after=() seen=0
  for a in "$@"; do
    if [ $seen -eq 0 ] && [ "$a" = "--" ]; then seen=1; continue; fi
    if [ $seen -eq 0 ]; then before+=("$a"); else after+=("$a"); fi
  done
  local cmd=("${before[@]}" --source "$key" "${NET[@]}" --build-only)
  [ $seen -eq 1 ] && cmd+=(-- "${after[@]}")
  err=$(mktemp)
  if ! xdr=$(stellar "${cmd[@]}" 2>"$err"); then
    cat "$err" >&2
    rm -f "$err"
    die "$label: building the transaction failed"
  fi
  if [ "$kind" = soroban ]; then
    if ! xdr=$(echo "$xdr" | stellar tx simulate "${NET[@]}" --source-account "$key" 2>"$err"); then
      cat "$err" >&2
      rm -f "$err"
      die "$label: simulation failed"
    fi
  fi
  rm -f "$err"
  local signed hash
  signed=$(echo "$xdr" | stellar tx sign --sign-with-key "$key" "${NET[@]}" 2>/dev/null)
  hash=$(echo "$signed" | stellar tx hash "${NET[@]}")
  local out
  out=$(echo "$signed" | stellar tx send "${NET[@]}" 2>&1 || true)
  if ! echo "$out" | grep -q '"status": *"SUCCESS"\|"status":"SUCCESS"'; then
    # The send may have failed in transit after the network accepted it: check before
    # reporting failure, and never resend a transaction that might have landed.
    sleep 6
    if ! stellar tx fetch fee --hash "$hash" "${NET[@]}" --output json >/dev/null 2>&1; then
      echo "$out" >&2
      die "$label: submission failed ($hash)"
    fi
  fi
  local fee ledger
  fee=$(stellar tx fetch fee --hash "$hash" "${NET[@]}" --output json)
  ledger=$(stellar tx fetch --hash "$hash" "${NET[@]}" --output json | jq '.ledger')
  record_fee "$label" "$hash" "$ledger" "$fee"
  log "$label: ok (charged $(echo "$fee" | jq '.charged.fee') stroops, $hash)"
}

record_fee() {
  local label=$1 hash=$2 ledger=$3 fee=$4
  [ -f "$FEES" ] || echo '{"transactions": []}' >"$FEES"
  local tmp
  tmp=$(mktemp)
  jq --arg label "$label" --arg hash "$hash" --argjson ledger "$ledger" --argjson fee "$fee" \
    '.transactions += [{label: $label, hash: $hash, ledger: $ledger} + $fee]' "$FEES" >"$tmp"
  mv "$tmp" "$FEES"
}

# Contract call through `send`.
#   call <label> <source role> <contract> <fn> [args...]
call() {
  local label=$1 source=$2 id=$3
  shift 3
  send "$label" "$source" soroban contract invoke --id "$id" -- "$@"
}

# True if `stellar ledger entry fetch <args>` finds the entry (the command succeeds with
# an empty list when it doesn't).
#   entry_exists contract-code --wasm-hash <hash>
entry_exists() {
  local n
  n=$(stellar ledger entry fetch "$@" "${NET[@]}" --output json 2>/dev/null | jq '.entries | length' 2>/dev/null || echo 0)
  [ "${n:-0}" -gt 0 ]
}

# 32 random bytes as hex.
random_hex32() { openssl rand -hex 32; }
