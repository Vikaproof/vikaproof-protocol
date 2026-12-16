#!/usr/bin/env bash
# Worst-case fees on testnet. Usage: just fees-testnet (after just smoke-testnet).
#
# 1. create_project with 64 milestones, each with its own payee and ready signer.
# 2. submit_attestation on that project's last milestone (the conflict check reads all
#    64 milestones).
# 3. The rent part of the worst case: a submit_attestation whose 64 milestone entries,
#    escrow instance and code are all due for extension (TTL under 30 days, extended to
#    120). Testnet ledgers can't be fast-forwarded and new entries start at 120 days, so
#    this extends one milestone entry, the escrow instance and the escrow code as far as
#    the network allows (+~60 days), and docs/fees.md scales the rent to 90 days.
#
# `--extend-only` reruns step 3 on the last worst-case project.
source "$(dirname "$0")/lib.sh"
[ -f "$DEPLOYMENT" ] || die "no $DEPLOYMENT; run just deploy-testnet first"
EXTEND_ONLY=0
[ "${1:-}" = "--extend-only" ] && EXTEND_ONLY=1

REGISTRY=$(field .contracts.attestation_registry)
FACTORY=$(field .contracts.project_factory)
VUSD=$(field '.allowed_tokens[] | select(.code == "VUSD") | .contract')
H_ESCROW=$(field .wasm_hashes.project_escrow)
SITE_ID=$(jq -r '.projects[-1].site_id // empty' "$PROJECTS")
[ -n "$SITE_ID" ] || die "no approved site in $PROJECTS; run just smoke-testnet first"
OWNER=$(addr owner)
CONTRACTOR=$(addr contractor)

if [ $EXTEND_ONLY -eq 0 ]; then
# 128 random G... addresses (payees and ready signers); they don't need to exist.
ADDRESSES=$(python3 - <<'PY'
import base64, os
def crc16(data):
    crc = 0
    for b in data:
        crc ^= b << 8
        for _ in range(8):
            crc = ((crc << 1) ^ 0x1021) if crc & 0x8000 else crc << 1
            crc &= 0xFFFF
    return crc
for _ in range(128):
    body = bytes([6 << 3]) + os.urandom(32)
    print(base64.b32encode(body + crc16(body).to_bytes(2, "little")).decode())
PY
)
MILESTONES=$(echo "$ADDRESSES" | jq -R . | jq -sc --arg contractor "$CONTRACTOR" '
  [range(0; 64) as $i | {
    kind: "PhysicalWork", amount: "1000",
    payee: .[2 * $i],
    payout_ref: ([range(0; 32)] | map("ab") | join("")),
    ready_signer: (if $i == 63 then $contractor else .[2 * $i + 1] end),
    required_passes: 1, challenge_window: 120
  }]')

ESCROW=$(call "worst case: create_project (64 milestones)" owner "$FACTORY" create_project \
  --owner "$OWNER" --token "$VUSD" --site_id "$SITE_ID" --milestones "$MILESTONES" --salt "$(random_hex32)" | tr -d '"')
log "escrow $ESCROW"
tmp=$(mktemp)
jq --arg e "$ESCROW" --arg s "$SITE_ID" --argjson l "$(latest_ledger)" \
  '.projects += [{escrow: $e, site_id: $s, milestones: 64, created_ledger: $l, by: "worst-case"}]' "$PROJECTS" >"$tmp" && mv "$tmp" "$PROJECTS"

call "worst case: fund milestone 63" owner "$ESCROW" fund --ids '[63]' >/dev/null
call "worst case: mark_ready 63" contractor "$ESCROW" mark_ready --id 63 >/dev/null
call "worst case: assign (64 milestones)" operator "$REGISTRY" assign \
  --target "$ESCROW" --milestone_id 63 --inspector "$(addr m0-inspector-1)" --is_recheck false >/dev/null
call "worst case: submit_attestation (64 milestones, no TTL due)" m0-inspector-1 "$REGISTRY" submit_attestation \
  --inspector "$(addr m0-inspector-1)" --target "$ESCROW" --milestone_id 63 --verdict Pass \
  --evidence_hash "$(random_hex32)" --geo_proof_hash "$(random_hex32)" --challenge_hash "$(random_hex32)" >/dev/null

else
  ESCROW=$(jq -r '[.projects[] | select(.by == "worst-case")][-1].escrow' "$PROJECTS")
fi

# ---------------------------------------------------------------- rent of the extensions
# An entry can be extended to at most max_entry_ttl - 1 ledgers from now.
MAX_TTL=$(($(stellar network settings "${NET[@]}" --output json | jq '.. | objects | select(has("max_entry_ttl")) | .max_entry_ttl' | head -1) - 1))
live_until() { stellar ledger entry fetch "$@" "${NET[@]}" --output json | jq '.entries[0].liveUntilLedgerSeq'; }
# Records how many ledgers an extension added, next to its fee.
note_added() {
  local tmp
  tmp=$(mktemp)
  jq --arg label "$1" --argjson added "$2" \
    '(.transactions[] | select(.label == $label)) += {ledgers_added: $added}' "$FEES" >"$tmp" && mv "$tmp" "$FEES"
}

KEY63=$(echo '{"vec":[{"symbol":"Milestone"},{"u32":63}]}' | stellar xdr encode --type ScVal)
B=$(live_until contract-data --contract "$ESCROW" --key-xdr "$KEY63" --durability persistent)
send "extend: one milestone entry" deployer contract extend --id "$ESCROW" --key-xdr "$KEY63" \
  --durability persistent --ledgers-to-extend "$MAX_TTL" >/dev/null
A=$(live_until contract-data --contract "$ESCROW" --key-xdr "$KEY63" --durability persistent)
note_added "extend: one milestone entry" $((A - B))

B=$(live_until contract-data --contract "$ESCROW" --instance)
send "extend: escrow instance" deployer contract extend --id "$ESCROW" \
  --durability persistent --ledgers-to-extend "$MAX_TTL" >/dev/null
A=$(live_until contract-data --contract "$ESCROW" --instance)
note_added "extend: escrow instance" $((A - B))

B=$(live_until contract-code --wasm-hash "$H_ESCROW")
send "extend: escrow code" deployer contract extend --wasm-hash "$H_ESCROW" \
  --durability persistent --ledgers-to-extend "$MAX_TTL" >/dev/null
A=$(live_until contract-code --wasm-hash "$H_ESCROW")
note_added "extend: escrow code" $((A - B))

log "worst-case measurements recorded in $FEES"
