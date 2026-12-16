# List recipes
default:
    @just --list

# Build every contract to Wasm (target/wasm32v1-none/release)
build:
    stellar contract build

# Run unit and integration tests (builds Wasm first; the Factory tests deploy the escrow Wasm)
test: build
    cargo test --workspace

# Measure the costliest calls against mainnet limits (builds Wasm first)
cost: build
    cargo test -p integration-tests -- --ignored --nocapture --test-threads=1

# Regenerate the SDK event fixtures in sdk/fixtures/ from the end-to-end scenarios
fixtures: build
    VIKAPROOF_WRITE_FIXTURES=1 cargo test -p integration-tests fixtures

# Long run of the randomised escrow invariant tests (not run in CI)
fuzz cases="5000":
    PROPTEST_CASES={{cases}} cargo test -p project-escrow invariants -- --nocapture

# Check formatting and run clippy with warnings as errors
lint:
    cargo fmt --all -- --check
    cargo clippy --workspace --all-targets -- -D warnings

# Format all code
fmt:
    cargo fmt --all

# Enable the pre-commit secret scan
hooks:
    git config core.hooksPath .githooks

# Deploy to testnet and write deployments/testnet.json (--force replaces an existing deployment)
deploy-testnet *args:
    scripts/testnet/deploy.sh {{args}}

# Run scenario 1 (happy path, two inspectors) on testnet, recording every fee
smoke-testnet:
    scripts/testnet/smoke.sh

# Measure the worst-case fees on testnet (create_project and submit_attestation at 64 milestones)
fees-testnet *args:
    scripts/testnet/worst-case.sh {{args}}

# Write docs/fees.md from deployments/testnet-fees.json
fees-report:
    scripts/testnet/fees-report.sh

# Extend the TTLs of the deployed contracts' instance, code and project entries
keeper-testnet:
    scripts/testnet/keeper.sh
