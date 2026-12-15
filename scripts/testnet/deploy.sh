#!/usr/bin/env bash
# Deploys the Vikaproof Protocol to testnet and writes deployments/testnet.json.
# Usage: just deploy-testnet [--force]. See deployments/README.md.
#
# Order: upload the Wasm, deploy the Attestation Registry, Site Registry and Factory, then
# initialise each one with the others' addresses (each init needs the other addresses, so
# all three are deployed first; no init calls another contract, so init order is free).
#
# Between deploy and init, anyone could call `init` with their own governance address
# (it's an argument, so they'd sign as themselves). So: every deploy uses fresh random
# salts (new addresses), a failed init is fatal (AlreadyInitialized means someone got
# there first), and nothing is written to deployments/testnet.json until every config
# has been read back and names our keys and the right cross-references.
source "$(dirname "$0")/lib.sh"

FORCE=0
[ "${1:-}" = "--force" ] && FORCE=1

# Testnet settings (mainnet: payee_delay 172800, ready_timeout 1209600).
PAYEE_DELAY=120
READY_TIMEOUT=300
ASSIGNMENT_TTL=3600
VUSD_CODE=VUSD
USDC_ISSUER=GBBD47IF6LWK7P7MDEVSCWR7DPUWV3NY3DTQEVFL4NAT4AQH3ZLLFLA5 # Circle, see deployments/README.md

# ---------------------------------------------------------------- preflight
cd "$ROOT"
if [ -f "$DEPLOYMENT" ] && [ $FORCE -eq 0 ]; then
  die "$DEPLOYMENT exists; rerun with --force to replace it with a new deployment"
fi
[ -z "$(git status --porcelain)" ] || die "the working tree isn't clean; commit first so the recorded commit is what was deployed"
stellar --version | grep -q '^stellar 30\.' || die "Stellar CLI 30 required"
command -v jq >/dev/null || die "jq required"
[ "$(rpc getHealth | jq -r '.result.status')" = healthy ] || die "testnet RPC unhealthy"
git config core.hooksPath .githooks

COMMIT=$(git rev-parse HEAD)
rm -f "$FEES"

for role in deployer governance operator issuer owner payee contractor site-inspector m0-inspector-1 m0-inspector-2; do
  ensure_identity "$role"
done
GOV=$(addr governance)
OPERATOR=$(addr operator)
ISSUER=$(addr issuer)
DEPLOYER=$(addr deployer)

# ---------------------------------------------------------------- build and upload
log "building the release Wasm"
stellar contract build >/dev/null
# macOS ships bash 3.2 (no associative arrays), so each contract has its own variables.
wasm_hash() { shasum -a 256 "$WASM_DIR/$1.wasm" | cut -d' ' -f1; }
H_REGISTRY=$(wasm_hash attestation_registry)
H_SITES=$(wasm_hash site_registry)
H_FACTORY=$(wasm_hash project_factory)
H_ESCROW=$(wasm_hash project_escrow)
upload() {
  if stellar ledger entry fetch contract-code --wasm-hash "$2" "${NET[@]}" >/dev/null 2>&1; then
    log "$1 code already uploaded ($2)"
  else
    send "upload $1" deployer soroban contract upload --wasm "$WASM_DIR/$1.wasm"
  fi
}
upload attestation_registry "$H_REGISTRY"
upload site_registry "$H_SITES"
upload project_factory "$H_FACTORY"
upload project_escrow "$H_ESCROW"

# ---------------------------------------------------------------- deploy with fresh salts
# Prints the new contract's address.
deploy() {
  local salt id
  salt=$(random_hex32)
  id=$(stellar contract id wasm --salt "$salt" --source-account vikaproof-deployer "${NET[@]}")
  send "deploy $1" deployer soroban contract deploy --wasm-hash "$2" --salt "$salt"
  echo "$id"
}
REGISTRY=$(deploy attestation_registry "$H_REGISTRY")
SITES=$(deploy site_registry "$H_SITES")
FACTORY=$(deploy project_factory "$H_FACTORY")
log "registry $REGISTRY, sites $SITES, factory $FACTORY"

# ---------------------------------------------------------------- initialise
# Fails the run if the contract was initialised by someone else first.
init() {
  local label=$1 id=$2
  shift 2
  local e
  e=$(simulate_error governance "$id" init "$@")
  if [ "$e" = "Error(Contract, #1)" ]; then
    die "$label was initialised by someone else between deploy and init (AlreadyInitialized). Nothing was recorded. Rerun with: just deploy-testnet --force (fresh salts give new addresses)."
  fi
  [ -z "$e" ] || die "$label init would fail: $e"
  call "init $label" governance "$id" init "$@"
}
init attestation_registry "$REGISTRY" --governance "$GOV" --operator "$OPERATOR" \
  --factory "$FACTORY" --site_registry "$SITES" --assignment_ttl "$ASSIGNMENT_TTL"
init site_registry "$SITES" --governance "$GOV" --operator "$OPERATOR" --registry "$REGISTRY"
init project_factory "$FACTORY" --governance "$GOV" --registry "$REGISTRY" --site_registry "$SITES" \
  --escrow_wasm_hash "$H_ESCROW" --payee_delay "$PAYEE_DELAY" --ready_timeout "$READY_TIMEOUT"

# ---------------------------------------------------------------- tokens
log "issuing $VUSD_CODE with the revocable flag"
send "issuer: set revocable" issuer classic tx new set-options --set-revocable
VUSD=$(stellar contract id asset --asset "$VUSD_CODE:$ISSUER" "${NET[@]}")
if ! stellar ledger entry fetch contract-data --contract "$VUSD" --instance "${NET[@]}" >/dev/null 2>&1; then
  send "deploy $VUSD_CODE token" deployer soroban contract asset deploy --asset "$VUSD_CODE:$ISSUER"
fi
USDC=$(stellar contract id asset --asset "USDC:$USDC_ISSUER" "${NET[@]}")
if ! stellar ledger entry fetch contract-data --contract "$USDC" --instance "${NET[@]}" >/dev/null 2>&1; then
  send "deploy USDC token" deployer soroban contract asset deploy --asset "USDC:$USDC_ISSUER"
fi
call "allow $VUSD_CODE" governance "$FACTORY" set_token_allowed --token "$VUSD" --allowed true
call "allow USDC" governance "$FACTORY" set_token_allowed --token "$USDC" --allowed true
OWNER=$(addr owner)
if ! stellar ledger entry fetch trustline --account "$OWNER" --asset "USDC:$USDC_ISSUER" "${NET[@]}" >/dev/null 2>&1; then
  send "owner: USDC trustline" owner classic tx new change-trust --line "USDC:$USDC_ISSUER"
fi

# ---------------------------------------------------------------- read back and check
log "reading every config back"
check() { [ "$2" = "$3" ] || die "$1: expected $3, got $2"; }
rc=$(view operator "$REGISTRY" get_config)
check "registry governance" "$(echo "$rc" | jq -r .governance)" "$GOV"
check "registry operator" "$(echo "$rc" | jq -r .operator)" "$OPERATOR"
check "registry factory" "$(echo "$rc" | jq -r .factory)" "$FACTORY"
check "registry site_registry" "$(echo "$rc" | jq -r .site_registry)" "$SITES"
check "registry assignment_ttl" "$(echo "$rc" | jq -r .assignment_ttl)" "$ASSIGNMENT_TTL"
fc=$(view operator "$FACTORY" get_config)
check "factory governance" "$(echo "$fc" | jq -r .governance)" "$GOV"
check "factory registry" "$(echo "$fc" | jq -r .registry)" "$REGISTRY"
check "factory site_registry" "$(echo "$fc" | jq -r .site_registry)" "$SITES"
check "factory escrow_wasm_hash" "$(echo "$fc" | jq -r .escrow_wasm_hash)" "$H_ESCROW"
check "factory payee_delay" "$(echo "$fc" | jq -r .payee_delay)" "$PAYEE_DELAY"
check "factory ready_timeout" "$(echo "$fc" | jq -r .ready_timeout)" "$READY_TIMEOUT"
check "factory paused" "$(echo "$fc" | jq -r .paused)" false
# The Site Registry has no get_config: read its instance storage.
si=$(stellar ledger entry fetch contract-data --contract "$SITES" --instance "${NET[@]}" --output json)
site_value() {
  echo "$si" | jq -r --arg k "$1" '.. | objects | select(has("key") and has("val")) | select(.key.vec? // [] | .[0].symbol? == $k) | .val.address' | head -1
}
check "sites governance" "$(site_value Governance)" "$GOV"
check "sites operator" "$(site_value Operator)" "$OPERATOR"
check "sites registry" "$(site_value Registry)" "$REGISTRY"
for t in "$VUSD" "$USDC"; do
  check "token $t allowed" "$(view operator "$FACTORY" is_token_allowed --token "$t")" true
done
for id in "$REGISTRY" "$SITES" "$FACTORY"; do
  check "version of $id" "$(view operator "$id" version)" 1
done

# ---------------------------------------------------------------- record
LEDGER=$(latest_ledger)
tmp=$(mktemp)
jq -n \
  --arg commit "$COMMIT" --argjson ledger "$LEDGER" --arg date "$(date -u +%Y-%m-%dT%H:%M:%SZ)" \
  --arg registry "$REGISTRY" --arg sites "$SITES" --arg factory "$FACTORY" \
  --arg h_registry "$H_REGISTRY" --arg h_sites "$H_SITES" \
  --arg h_factory "$H_FACTORY" --arg h_escrow "$H_ESCROW" \
  --arg gov "$GOV" --arg operator "$OPERATOR" --arg issuer "$ISSUER" --arg deployer "$DEPLOYER" \
  --arg vusd "$VUSD" --arg vusd_code "$VUSD_CODE" --arg usdc "$USDC" --arg usdc_issuer "$USDC_ISSUER" \
  --argjson payee_delay "$PAYEE_DELAY" --argjson ready_timeout "$READY_TIMEOUT" \
  --argjson assignment_ttl "$ASSIGNMENT_TTL" \
  '{
    network: "testnet",
    network_passphrase: "Test SDF Network ; September 2015",
    rpc_url: "https://soroban-testnet.stellar.org",
    commit: $commit,
    ledger: $ledger,
    deployed_at: $date,
    contracts: {attestation_registry: $registry, site_registry: $sites, project_factory: $factory},
    wasm_hashes: {attestation_registry: $h_registry, site_registry: $h_sites, project_factory: $h_factory, project_escrow: $h_escrow},
    keys: {governance: $gov, operator: $operator, deployer: $deployer, vusd_issuer: $issuer},
    settings: {payee_delay: $payee_delay, ready_timeout: $ready_timeout, assignment_ttl: $assignment_ttl},
    allowed_tokens: [
      {code: $vusd_code, issuer: $issuer, contract: $vusd, decimals: 7, note: "test asset we issue; revocable"},
      {code: "USDC", issuer: $usdc_issuer, contract: $usdc, decimals: 7, note: "Circle testnet USDC"}
    ]
  }' >"$tmp"
mv "$tmp" "$DEPLOYMENT"
echo '{"projects": []}' >"$PROJECTS"
log "wrote $DEPLOYMENT"
log "vikaproof-owner address (for Circle's faucet, USDC trustline already open): $OWNER"
