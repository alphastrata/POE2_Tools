# Justfile for POE2_Tools

# Default target
default:
    just --list

# Build commands
build:
    cargo build

build-release:
    cargo build --release

build-vis:
    cargo build --bin vis

build-vis-release:
    cargo build --release --bin vis

# Run commands
run:
    cargo run -p poe_vis --bin vis

run-release:
    cargo run -p poe_vis --release --bin vis

# Check and lint
check:
    cargo check

clippy:
    cargo clippy --all-targets --all-features -- -W clippy::pedantic -W clippy::nursery -D warnings

fix:
    cargo fix --allow-dirty

# Formatting
fmt:
    cargo fmt

fmt-check:
    cargo fmt --check

# Test commands
test:
    cargo test

test-all:
    cargo test --all-targets --all-features

# Clean
clean:
    cargo clean

# Update dependencies
update:
    cargo update

# Run with specific features
run-cuda:
    cargo run -p poe_vis --bin vis --features cuda

# Documentation
doc:
    cargo doc --no-deps --open

doc-check:
    cargo doc --no-deps

# Benchmark
bench:
    cargo bench

# Watch for changes (requires cargo-watch)
watch:
    cargo watch -x run --bin vis

watch-build:
    cargo watch -x build

# Debug build with logging
run-debug:
    RUST_LOG=debug cargo run -p poe_vis --bin vis

run-trace:
    RUST_LOG=trace cargo run -p poe_vis --bin vis
