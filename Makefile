# MENEL shortcuts. `make` (or `make help`) lists everything. Options are passed as variables:
# make start name=conpty-spike type=feature, make ship yes=1.

SHELL := /bin/bash
.DEFAULT_GOAL := help

REMOTE ?= origin
BASE   ?= develop
type   ?= feature
BRANCH := $(shell git branch --show-current 2>/dev/null)
TARGETS := x86_64-pc-windows-gnu x86_64-unknown-linux-gnu x86_64-apple-darwin
DEVLOG_VERIFY := .claude/skills/devlog/scripts/verify.sh

.PHONY: help sync start check push pr merge finish push-pr push-pr-merge merge-finish ship prune \
	fmt fmt-check lint test check-targets portability devlog ci dev-install dev-install-check

##@ Git (develop is the integration branch; main only receives develop)

sync: ## Fetch origin and fast-forward develop, whatever branch you are on
	@git fetch $(REMOTE)
	@if [ "$(BRANCH)" = "$(BASE)" ]; then git pull --ff-only $(REMOTE) $(BASE); \
	else git fetch $(REMOTE) $(BASE):$(BASE) && echo "$(BASE) is up to date (still on $(BRANCH))"; fi

start: ## New branch from an up-to-date develop: make start name=<topic> [type=feature|fix|docs|chore]
	@[[ "$(name)" =~ ^[a-z0-9]+(-[a-z0-9]+)*$$ ]] || { echo "name=<topic> in lowercase with hyphens (e.g. name=conpty-spike)"; exit 1; }
	@[[ "$(type)" =~ ^(feature|fix|docs|chore)$$ ]] || { echo "type must be feature, fix, docs or chore"; exit 1; }
	@[ -z "$$(git status --porcelain)" ] || { echo "uncommitted changes: commit or discard them first"; exit 1; }
	@$(MAKE) --no-print-directory sync
	git switch -c $(type)/$(name) $(BASE)
	@git branch --unset-upstream 2>/dev/null || true

check: ci devlog ## Everything that must pass before pushing: make ci + devlog entry against develop

push: ## Push the current branch and set its upstream; force=1 rewrites with --force-with-lease
	@case "$(BRANCH)" in main|$(BASE)|"") echo "'$(BRANCH)' is never pushed directly: work on feature/<topic>"; exit 1;; esac
	@[ -z "$$(git status --porcelain)" ] || { echo "uncommitted changes would not be pushed: commit or discard them first"; git status --short; exit 1; }
	git push -u $(REMOTE) $(BRANCH) $(if $(force),--force-with-lease,)

pr: ## Open the PR of the current branch into develop (gh), or show the one already open
	@case "$(BRANCH)" in main|$(BASE)|"") echo "no PR from '$(BRANCH)'"; exit 1;; esac
	@if command -v gh >/dev/null && gh auth status >/dev/null 2>&1; then \
	open=$$(gh pr list --head $(BRANCH) --state open --json url --jq '.[0].url // empty'); \
	if [ -n "$$open" ]; then echo "✓ PR already open: $$open"; \
	else gh pr create --base $(BASE) --head $(BRANCH) --fill $(if $(web),--web,); fi; \
	else url=$$(git remote get-url $(REMOTE) | sed -E 's#^git@([^:]+):#https://\1/#; s#\.git$$##'); \
	echo "$$url/compare/$(BASE)...$(BRANCH)?expand=1"; fi

merge: ## Wait for CI, then merge the current branch's PR into develop with a merge commit; asks first (yes=1 skips)
	@MERGE_YES=$(yes) MERGE_NO_WAIT=$(nowait) bash scripts/merge.sh

finish: ## After the merge: back to develop, fast-forward it and delete merged branches
	git switch $(BASE)
	@$(MAKE) --no-print-directory sync prune

push-pr: ## push + pr
	@$(MAKE) --no-print-directory push
	@$(MAKE) --no-print-directory pr

push-pr-merge: ## push + pr + merge
	@$(MAKE) --no-print-directory push-pr
	@$(MAKE) --no-print-directory merge

merge-finish: ## merge + finish
	@$(MAKE) --no-print-directory merge
	@$(MAKE) --no-print-directory finish

ship: ## All of it: check + push + pr + merge (after CI) + finish; stops at the first failing step
	@$(MAKE) --no-print-directory check
	@$(MAKE) --no-print-directory push-pr-merge
	@$(MAKE) --no-print-directory finish

prune: ## Delete local branches already merged into develop (never main, develop, the current one or fresh ones)
	@tip=$$(git rev-parse $(BASE)); \
	for b in $$(git branch --merged $(BASE) --format='%(refname:short)'); do \
		case "$$b" in main|$(BASE)|$(BRANCH)) continue;; esac; \
		[ "$$(git rev-parse "$$b")" = "$$tip" ] && continue; \
		git branch -d "$$b"; \
	done

##@ Rust

fmt: ## Format the workspace
	cargo fmt --all

fmt-check: ## Check formatting
	cargo fmt --all -- --check

lint: ## clippy with -D warnings
	cargo clippy --workspace --all-targets -- -D warnings

test: ## Run all tests
	cargo test --workspace

check-targets: ## cargo check + clippy for the Windows, Linux and macOS targets
	@set -e; for t in $(TARGETS); do \
		echo "==> $$t"; \
		cargo check --workspace --all-targets --target $$t; \
		cargo clippy --workspace --all-targets --target $$t -- -D warnings; \
	done

portability: ## Verify OS-specific code stays in the allowed crates (ADR-0006)
	bash scripts/check-portability.sh

ci: fmt-check lint test portability check-targets ## Everything CI runs, plus cross-target checks

##@ Daily use (Windows + WSL, run from WSL)

WIN_TARGET := x86_64-pc-windows-gnu
GUEST_DIR  := $(HOME)/.local/share/menel/bin

dev-install-check: ## Check the tools dev-install needs (MinGW-w64, Windows Rust target)
	@missing=0; \
	for t in x86_64-w64-mingw32-gcc x86_64-w64-mingw32-dlltool; do \
		command -v $$t >/dev/null 2>&1 || { echo "missing $$t: sudo apt install mingw-w64"; missing=1; }; \
	done; \
	rustup target list --installed 2>/dev/null | grep -qx '$(WIN_TARGET)' || { \
		echo "missing Rust target $(WIN_TARGET): rustup target add $(WIN_TARGET)"; missing=1; }; \
	[ $$missing = 0 ] || { echo "see docs/guide/alpha.md (Requirements)"; exit 1; }

dev-install: dev-install-check ## Build release binaries; install menel.exe, menel-host.exe, menel-cli.exe and the WSL guest
	cargo build --release -p menel-guest
	cargo build --release -p menel -p menel-host -p menel-cli --target $(WIN_TARGET)
	install -D -m 755 target/release/menel-guest $(GUEST_DIR)/menel-guest
	@set -e; \
	lad=$$(cmd.exe /d /c 'echo %LOCALAPPDATA%' 2>/dev/null | tr -d '\r'); \
	[ -n "$$lad" ] || { echo "cannot find %LOCALAPPDATA% (is this WSL with Windows interop?)"; exit 1; }; \
	dir="$$(wslpath "$$lad")/menel/bin"; mkdir -p "$$dir"; \
	for b in menel menel-host menel-cli; do \
		cp target/$(WIN_TARGET)/release/$$b.exe "$$dir/$$b.exe" 2>/dev/null || { \
			echo "cannot replace $$dir/$$b.exe: it is running. Stop it first: \"$$dir/menel-cli.exe\" shutdown"; exit 1; }; \
	done; \
	echo "installed: guest -> $(GUEST_DIR)/menel-guest"; \
	echo "           Windows -> $$lad\\menel\\bin (menel.exe, menel-host.exe, menel-cli.exe)"; \
	echo "start: \"$$dir/menel.exe\"   restore a workspace: \"$$dir/menel-cli.exe\" up <dir>"

##@ Change log

devlog: ## Check the current branch's devlog entry against develop
	@case "$(BRANCH)" in main|$(BASE)|"") echo "devlog: on '$(BRANCH)', nothing to check"; exit 0;; esac; \
	bash $(DEVLOG_VERIFY) --base $(BASE)

help: ## Show this help
	@awk 'BEGIN { FS = ":.*## " } \
	/^##@/ { printf "\n\033[1m%s\033[0m\n", substr($$0, 5) } \
	/^[a-z-]+:.*## / { printf "  \033[36m%-14s\033[0m %s\n", $$1, $$2 }' $(MAKEFILE_LIST)
	@echo
	@echo "Options: name= type=feature|fix|docs|chore  force=1  web=1  yes=1  nowait=1"
