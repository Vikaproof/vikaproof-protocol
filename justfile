# List recipes
default:
    @just --list

# Build every contract to Wasm (target/wasm32v1-none/release)
build:
    stellar contract build

# Run unit and integration tests
test:
    cargo test --workspace

# Measure the conflict-of-interest check at the milestone limit against mainnet limits (builds Wasm first)
cost: build
    cargo test -p integration-tests -- --ignored --nocapture --test-threads=1

# Check formatting and run clippy with warnings as errors
lint:
    cargo fmt --all -- --check
    cargo clippy --workspace --all-targets -- -D warnings

# Format all code
fmt:
    cargo fmt --all
