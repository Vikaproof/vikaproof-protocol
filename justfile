# List recipes
default:
    @just --list

# Build every contract to Wasm (target/wasm32v1-none/release)
build:
    stellar contract build

# Run unit and integration tests
test:
    cargo test --workspace

# Check formatting and run clippy with warnings as errors
lint:
    cargo fmt --all -- --check
    cargo clippy --workspace --all-targets -- -D warnings

# Format all code
fmt:
    cargo fmt --all
