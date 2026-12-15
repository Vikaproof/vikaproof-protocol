#!/usr/bin/env bash
# Fails if anything that looks like a Stellar secret key or seed phrase is present.
#   scripts/check-secrets.sh --staged   staged changes (the pre-commit hook)
#   scripts/check-secrets.sh            every tracked file (CI)
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

# A Stellar secret seed is "S" followed by 55 base32 characters. Also catch obvious
# secret or mnemonic assignments in config and scripts.
PATTERN='(^|[^A-Z0-9])S[A-Z2-7]{55}([^A-Z0-9]|$)|(secret_key|seed_phrase|mnemonic|private_key)[[:space:]]*[=:][[:space:]]*["'"'"']?[A-Za-z0-9]'

if [ "${1:-}" = "--staged" ]; then
  hits=$(git diff --cached --diff-filter=ACMR -U0 -- . ':(exclude)scripts/check-secrets.sh' |
    grep -E '^\+' | grep -v '^+++' | grep -En "$PATTERN" || true)
else
  hits=$(git grep -nE "$PATTERN" -- . ':(exclude)scripts/check-secrets.sh' ':(exclude)target' || true)
fi

if [ -n "$hits" ]; then
  echo "error: something that looks like a secret key is about to be committed:" >&2
  echo "$hits" | cut -c1-120 >&2
  echo "Remove it. Keys belong in the Stellar CLI's config directory, never in the repo." >&2
  exit 1
fi
