#!/usr/bin/env bash
# Scenario 1 on testnet with real G... accounts: register a site, attest, grade, create a
# project, fund, mark ready, two inspectors pass, wait out the window, release. Checks
# the balances at the end and records every fee. Usage: just smoke-testnet.
source "$(dirname "$0")/lib.sh"
[ -f "$DEPLOYMENT" ] || die "no $DEPLOYMENT; run just deploy-testnet first"

UNIT=10000000          # VUSD has 7 decimals
AMOUNT=$((4000 * UNIT))
MINT=$((10000 * UNIT))
WINDOW=120             # challenge window, seconds

REGISTRY=$(field .contracts.attestation_registry)
SITES=$(field .contracts.site_registry)
FACTORY=$(field .contracts.project_factory)
VUSD=$(field '.allowed_tokens[] | select(.code == "VUSD") | .contract')
ISSUER=$(field .keys.vusd_issuer)
OWNER=$(addr owner)
PAYEE=$(addr payee)
CONTRACTOR=$(addr contractor)
INSPECTORS="site-inspector m0-inspector-1 m0-inspector-2"
START=$(date +%s)

balance() { view operator "$VUSD" balance --id "$1" | tr -d '"'; }
h() { random_hex32; }

# ---------------------------------------------------------------- accounts and token
for who in owner payee; do
  if ! entry_exists trustline --account "$(addr $who)" --asset "VUSD:$ISSUER"; then
    send "$who: VUSD trustline" "$who" tx new change-trust --line "VUSD:$ISSUER" >/dev/null
  fi
done
call "issuer: mint 10,000 VUSD to owner" issuer "$VUSD" mint --to "$OWNER" --amount "$MINT" >/dev/null
OWNER_BEFORE=$(balance "$OWNER")
PAYEE_BEFORE=$(balance "$PAYEE")

declare_jobs() { view operator "$REGISTRY" get_inspector --addr "$(addr "$1")" | jq '.jobs_done'; }
for i in $INSPECTORS; do
  if ! view operator "$REGISTRY" get_inspector --addr "$(addr "$i")" >/dev/null; then
    call "operator: register $i" operator "$REGISTRY" register_inspector \
      --addr "$(addr "$i")" --tier Professional --license_hash "$(h)" >/dev/null
  fi
done
JOBS_BEFORE=""
for i in $INSPECTORS; do JOBS_BEFORE="$JOBS_BEFORE $(declare_jobs "$i")"; done

# ---------------------------------------------------------------- site check
SITE_ID=$(call "owner: register_site" owner "$SITES" register_site \
  --owner "$OWNER" --boundary_hash "$(h)" --title_docs_hash "$(h)" | tr -d '"')
INDEX=$(view operator "$SITES" get_site --site_id "$SITE_ID" | jq '.index')
log "site $SITE_ID at index $INDEX"
call "operator: assign site inspector" operator "$REGISTRY" assign \
  --target "$SITES" --milestone_id "$INDEX" --inspector "$(addr site-inspector)" --is_recheck false >/dev/null
SITE_PASS=$(call "site inspector: submit_attestation" site-inspector "$REGISTRY" submit_attestation \
  --inspector "$(addr site-inspector)" --target "$SITES" --milestone_id "$INDEX" --verdict Pass \
  --evidence_hash "$(h)" --geo_proof_hash "$(h)" --challenge_hash "$(h)" | tr -d '"')
call "operator: record_grade" operator "$SITES" record_grade \
  --site_id "$SITE_ID" --grade Approved --attestation_ids "[$SITE_PASS]" >/dev/null

# ---------------------------------------------------------------- project
MILESTONES=$(jq -nc --arg amount "$AMOUNT" --arg payee "$PAYEE" --arg contractor "$CONTRACTOR" \
  --arg ref "$(h)" --argjson window "$WINDOW" \
  '[{kind: "Delivery", amount: $amount, payee: $payee, payout_ref: $ref, ready_signer: $contractor, required_passes: 2, challenge_window: $window}]')
ESCROW=$(call "owner: create_project" owner "$FACTORY" create_project \
  --owner "$OWNER" --token "$VUSD" --site_id "$SITE_ID" --milestones "$MILESTONES" --salt "$(h)" | tr -d '"')
log "escrow $ESCROW"
tmp=$(mktemp)
jq --arg e "$ESCROW" --arg s "$SITE_ID" --argjson l "$(latest_ledger)" \
  '.projects += [{escrow: $e, site_id: $s, milestones: 1, created_ledger: $l, by: "smoke"}]' "$PROJECTS" >"$tmp" && mv "$tmp" "$PROJECTS"

call "owner: fund" owner "$ESCROW" fund --ids '[0]' >/dev/null
[ "$(balance "$ESCROW")" = "$AMOUNT" ] || die "escrow should hold $AMOUNT after funding"
call "contractor: mark_ready" contractor "$ESCROW" mark_ready --id 0 >/dev/null

for n in 1 2; do
  i="m0-inspector-$n"
  call "operator: assign $i" operator "$REGISTRY" assign \
    --target "$ESCROW" --milestone_id 0 --inspector "$(addr "$i")" --is_recheck false >/dev/null
  call "$i: submit_attestation" "$i" "$REGISTRY" submit_attestation \
    --inspector "$(addr "$i")" --target "$ESCROW" --milestone_id 0 --verdict Pass \
    --evidence_hash "$(h)" --geo_proof_hash "$(h)" --challenge_hash "$(h)" >/dev/null
done
M=$(view operator "$ESCROW" get_milestone --id 0)
[ "$(echo "$M" | jq -r .state)" = InReview ] || die "milestone should be InReview: $M"

# ---------------------------------------------------------------- window and release
END=$(($(echo "$M" | jq -r .review_started_at) + WINDOW))
E=$(simulate_error payee "$ESCROW" release --id 0)
[ "$E" = "Error(Contract, #7)" ] || die "release before the window ends should fail with WindowOpen, got '$E'"
log "release before the window ends fails with WindowOpen, as it should"
wait_until "$END"
call "anyone (payee): release" payee "$ESCROW" release --id 0 >/dev/null

# ---------------------------------------------------------------- checks
OWNER_AFTER=$(balance "$OWNER")
PAYEE_AFTER=$(balance "$PAYEE")
[ $((OWNER_BEFORE - OWNER_AFTER)) = "$AMOUNT" ] || die "owner should have paid $AMOUNT"
[ $((PAYEE_AFTER - PAYEE_BEFORE)) = "$AMOUNT" ] || die "payee should have received $AMOUNT"
[ "$(balance "$ESCROW")" = 0 ] || die "escrow should be empty"
[ "$(view operator "$ESCROW" get_milestone --id 0 | jq -r .state)" = Released ] || die "milestone should be Released"
set -- $JOBS_BEFORE
for i in $INSPECTORS; do
  [ "$(declare_jobs "$i")" = $(($1 + 1)) ] || die "$i jobs_done should have gone up by one"
  shift
done

log "smoke test passed in $(($(date +%s) - START)) s: owner -4,000 VUSD, payee +4,000 VUSD, escrow 0, each inspector +1 job"
