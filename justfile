default: test

set shell := ["pwsh", "-NoProfile", "-Command"]

py := "brain/.venv/Scripts/python.exe"

# Start the scripted fake brain (Phase 0 transport double)
dev:
	& {{py}} -m skyfall.fake.brain

# Start the real brain (planner + configured provider)
brain:
	& {{py}} -m skyfall.planner

# Run every test suite
test:
	& {{py}} -m pytest brain/tests/ -v
	cargo test --manifest-path client/Cargo.toml --workspace

# Fast compile check for the Rust workspace
check:
	cargo check --manifest-path client/Cargo.toml --workspace --all-targets

# Lint everything
lint:
	& {{py}} -m ruff check brain/src brain/tests
	cargo clippy --manifest-path client/Cargo.toml --workspace -- -D warnings

# Auto-format everything
format:
	& {{py}} -m ruff format brain/src brain/tests
	cargo fmt --manifest-path client/Cargo.toml

# Type-check the brain protocol layer
typecheck:
	& {{py}} -m mypy brain/src/skyfall/protocol.py brain/src/skyfall/server.py

# Build release artifacts (Phase 8)
build:
	cargo build --manifest-path client/Cargo.toml --workspace --release

package:
	pwsh installer/package.ps1

# Build the standalone setup EXE with NSIS (no Tauri CLI needed)
setup:
	pwsh installer/build-setup.ps1
