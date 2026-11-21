.PHONY: help fmt fmt-check lint test check-targets portability ci

TARGETS := x86_64-pc-windows-gnu x86_64-unknown-linux-gnu x86_64-apple-darwin

help: ## Show available targets
	@echo "fmt            Format the workspace"
	@echo "fmt-check      Check formatting"
	@echo "lint           clippy with -D warnings"
	@echo "test           Run all tests"
	@echo "check-targets  cargo check + clippy for Windows, Linux and macOS targets"
	@echo "portability    Verify OS-specific code is confined to allowed crates"
	@echo "ci             Everything CI runs"

fmt:
	cargo fmt --all

fmt-check:
	cargo fmt --all -- --check

lint:
	cargo clippy --workspace --all-targets -- -D warnings

test:
	cargo test --workspace

check-targets:
	@set -e; for t in $(TARGETS); do \
		echo "==> $$t"; \
		cargo check --workspace --all-targets --target $$t; \
		cargo clippy --workspace --all-targets --target $$t -- -D warnings; \
	done

portability:
	bash scripts/check-portability.sh

ci: fmt-check lint test portability check-targets
