.PHONY: dev build test audit deny sbom lint format coverage release clean security help

# Development
dev:
	cargo build
	npm run tauri dev

# Build
build:
	cargo build --release
	npm run tauri build

# Test
test:
	cargo test --all
	npm run check

# Security Audit
audit:
	cargo audit

# Deny Check
deny:
	cargo deny check

# Generate SBOM
# Repo generator (CycloneDX from Cargo.lock + package-lock.json): the same
# command as the `sbom` script in package.json and the release workflow.
sbom:
	python3 scripts/generate-sbom.py sbom.cdx.json

# Lint
# Mirrors CI (.github/workflows/ci.yml): clippy is report-only there because
# the workspace carries a known clippy baseline, so this deliberately does
# NOT pass `-D warnings` yet. Tighten both together to `-D warnings` once
# the baseline is at zero (see the Clippy step in ci.yml).
lint:
	cargo clippy --workspace --all-targets
	npm run check

# Format
# Rust only for now: package.json defines no `format` script and the repo
# has no frontend formatter configured (no prettier/biome/eslint dependency
# or config, and no formatter binary in node_modules/.bin), so there is no
# frontend formatter to invoke. Add one here if a frontend formatter is
# ever adopted.
format:
	cargo fmt --all

# Coverage (informational, DEF-11 — see docs/COVERAGE.md)
# Requires cargo-llvm-cov and the llvm-tools-preview rustup component:
#   rustup component add llvm-tools-preview
#   cargo install cargo-llvm-cov   # or: cargo binstall cargo-llvm-cov
# On Linux this also needs the same system deps as `cargo test --workspace`
# (see the `test` job in .github/workflows/ci.yml). Mirrors the CI
# `coverage` job: workspace summary to the terminal plus lcov.info.
# No thresholds yet — this reports, it does not gate.
coverage:
	cargo llvm-cov --workspace --summary-only --lcov --output-path lcov.info

# Clean
clean:
	cargo clean
	rm -rf sbom/ sbom.cdx.json

# Full security check
security: audit deny
	@echo "Security checks passed!"

# Release build
release:
	./scripts/release.sh $(VERSION) $(PLATFORM)

# Help
help:
	@echo "Available commands:"
	@echo "  dev       - Run development build"
	@echo "  build     - Build release"
	@echo "  test      - Run all tests"
	@echo "  audit     - Run cargo-audit"
	@echo "  deny      - Run cargo-deny"
	@echo "  sbom      - Generate SBOM"
	@echo "  lint      - Run linters"
	@echo "  format    - Format code"
	@echo "  coverage  - Report Rust workspace coverage (informational)"
	@echo "  clean     - Clean build artifacts"
	@echo "  security  - Run all security checks"
	@echo "  release   - Build release with hardening"
