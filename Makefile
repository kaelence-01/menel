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
	fmt fmt-check lint test check-targets portability icon gallery gallery-diff devlog ci dev-install \
	dev-install-check dev-build run setup release-prep promote release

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

##@ Release (docs/guide/releasing.md)

release-prep: ## Branch chore/release-vX.Y.Z with the version set and the devlog closed: make release-prep bump=patch|minor|major | ver=vX.Y.Z [notes=file.md]
	@bash scripts/release-prep.sh "$(bump)" "$(ver)" "$(notes)"

promote: ## Bring develop into main (run by the author): PR with a merge commit, CI waited for, main and develop up to date
	@PROMOTE_YES=$(yes) bash scripts/promote.sh

release: ## Tag main with the workspace version and wait for GitHub Actions to publish it (run by the author)
	@RELEASE_YES=$(yes) bash scripts/release.sh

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

icon: ## Regenerate crates/menel/assets/menel.ico (Windows exe and setup icon) from app_icon()
	@mkdir -p crates/menel/assets
	cargo run -q -p menel-render --example app_icon_ico -- crates/menel/assets/menel.ico

ci: fmt-check lint test portability check-targets ## Everything CI runs, plus cross-target checks

gallery: ## Render the UI scenes at 1x and 1.5x into target/gallery/ (menel --gallery)
	@mkdir -p target/gallery
	@rm -f target/gallery/*.png
	cargo run -q -p menel --release -- --gallery target/gallery >/dev/null
	@echo "target/gallery/ ($$(ls target/gallery | wc -l) PNGs)"

gallery-diff: ## Before/after of the UI against base=<ref> (default develop): target/gallery-diff/index.html
	bash scripts/gallery-diff.sh $(or $(base),$(BASE))

##@ Daily use (Windows + WSL, run from WSL)

WIN_TARGET := x86_64-pc-windows-gnu
GUEST_DIR  := $(HOME)/.local/share/menel/bin
WIN_BINS   := menel menel-host menel-cli
WIN_CACHE  := target/.localappdata
WIN_STAGE  := target/win-install
WIN_STRIP  := x86_64-w64-mingw32-strip

# Shell snippet: sets `lad` to the Windows %LOCALAPPDATA% and `dir` to its menel\bin as a WSL
# path. Asking cmd.exe takes seconds on a loaded machine, so the answer is cached under target/.
define win_bin_dir
lad=$$(cat $(WIN_CACHE) 2>/dev/null); \
[ -n "$$lad" ] && [ -d "$$(wslpath "$$lad" 2>/dev/null)" ] || { \
	lad=$$(cmd.exe /d /c 'echo %LOCALAPPDATA%' 2>/dev/null | tr -d '\r'); \
	[ -n "$$lad" ] || { echo "cannot find %LOCALAPPDATA% (is this WSL with Windows interop?)"; exit 1; }; \
	mkdir -p target && printf '%s' "$$lad" >$(WIN_CACHE); \
}; \
dir="$$(wslpath "$$lad")/menel/bin"
endef

dev-install-check: ## Check the tools dev-install needs (MinGW-w64, Windows Rust target)
	@missing=0; \
	for t in x86_64-w64-mingw32-gcc x86_64-w64-mingw32-dlltool $(WIN_STRIP); do \
		command -v $$t >/dev/null 2>&1 || { echo "missing $$t: sudo apt install mingw-w64"; missing=1; }; \
	done; \
	rustup target list --installed 2>/dev/null | grep -qx '$(WIN_TARGET)' || { \
		echo "missing Rust target $(WIN_TARGET): rustup target add $(WIN_TARGET)"; missing=1; }; \
	[ $$missing = 0 ] || { echo "see docs/guide/alpha.md (Requirements)"; exit 1; }

# Copying through /mnt/c is the slow part of the loop (an antivirus scans every .exe), so the
# binaries are stripped into $(WIN_STAGE) first (a third off the size) and only the ones whose
# bytes changed are copied. "Changed" is decided from a checksum of the *build output* against
# the one recorded when it was installed: comparing the installed files themselves would read
# every byte back over /mnt/c, which is as slow as writing them, and `strip` is not
# deterministic (two runs over the same input differ), so its output cannot be compared either.
# Stripping here instead of in a cargo profile keeps one build tree,
# shared with the bench scripts; a panic in an installed binary has no function names, so debug
# it with the unstripped one under target/$(WIN_TARGET)/release/.
dev-build: dev-install-check ## Build the binaries and strip the Windows ones, without installing
	cargo build --release -p menel-guest
	cargo build --release -p menel -p menel-host -p menel-cli --target $(WIN_TARGET)
	@set -e; mkdir -p $(WIN_STAGE); \
	for b in $(WIN_BINS); do \
		cp target/$(WIN_TARGET)/release/$$b.exe $(WIN_STAGE)/$$b.exe; \
		$(WIN_STRIP) $(WIN_STAGE)/$$b.exe; \
	done

# The same setup the release publishes (ADR-0011), from this tree's binaries. Building it is
# safe; running it installs MENEL into your Windows profile, like any user would.
setup: dev-build ## Build the Windows setup into target/MENEL-Setup.exe (needs: sudo apt install nsis)
	@set -e; \
	install -m 755 target/release/menel-guest $(WIN_STAGE)/menel-guest; strip $(WIN_STAGE)/menel-guest; \
	v=$$(grep -m1 '^version = ' Cargo.toml | cut -d'"' -f2); \
	bash scripts/build-setup.sh $(WIN_STAGE) "$$v" target/MENEL-Setup.exe

dev-install: dev-build ## Build and install menel.exe, menel-host.exe, menel-cli.exe and the WSL guest
	install -D -m 755 target/release/menel-guest $(GUEST_DIR)/menel-guest
	@set -e; \
	$(win_bin_dir); mkdir -p "$$dir"; \
	copied=""; kept=0; \
	for b in $(WIN_BINS); do \
		sum=$$(sha256sum target/$(WIN_TARGET)/release/$$b.exe | cut -d' ' -f1); \
		if [ "$$sum" = "$$(cat $(WIN_STAGE)/$$b.installed 2>/dev/null)" ] && [ -s "$$dir/$$b.exe" ]; then \
			kept=$$((kept + 1)); continue; \
		fi; \
		[ -n "$$copied" ] || echo "copying to Windows through /mnt/c, where an antivirus scans every .exe: minutes, not seconds"; \
		echo "  $$b.exe ($$(( $$(stat -c %s $(WIN_STAGE)/$$b.exe) / 1048576 )) MB) ..."; \
		t0=$$(date +%s); \
		cp $(WIN_STAGE)/$$b.exe "$$dir/$$b.exe" 2>/dev/null || { \
			echo "cannot replace $$dir/$$b.exe: it is running."; \
			echo "stop it with \"$$dir/menel-cli.exe\" shutdown, or use \`make run\`, which does that for you"; \
			exit 1; }; \
		echo "  $$b.exe done in $$(( $$(date +%s) - t0 ))s"; \
		printf '%s' "$$sum" >$(WIN_STAGE)/$$b.installed; \
		copied="$$copied $$b.exe"; \
	done; \
	cmp -s target/release/menel-guest "$$dir/menel-guest" || cp target/release/menel-guest "$$dir/menel-guest"; \
	echo "installed: guest -> $(GUEST_DIR)/menel-guest and $$lad\\menel\\bin (the copy the host installs into other distros)"; \
	echo "           Windows -> $$lad\\menel\\bin: copied$${copied:- nothing}, $$kept unchanged"; \
	echo "start: make run   restore a workspace: \"$$dir/menel-cli.exe\" up <dir>"

run: ## Install and open the app; trace=1 also records agent traces (docs/guide/calibration.md)
	@$(MAKE) --no-print-directory dev-build
	@set -e; \
	$(win_bin_dir); \
	if [ -x "$$dir/menel-cli.exe" ] && "$$dir/menel-cli.exe" shutdown >/dev/null 2>&1; then \
		echo "stopped the running host; its sessions ended"; \
	fi
	@$(MAKE) --no-print-directory dev-install
	@set -e; \
	$(win_bin_dir); \
	if [ -n "$(trace)" ]; then \
		mkdir -p "$$(wslpath "$$lad")/menel/traces"; \
		export MENEL_AGENT_TRACE="$$lad\\menel\\traces" MENEL_AGENT_TRACE_TEXT=1; \
		export WSLENV="$${WSLENV:+$$WSLENV:}MENEL_AGENT_TRACE:MENEL_AGENT_TRACE_TEXT"; \
		echo "traces (with text tails) -> $$lad\\menel\\traces"; \
		echo "label a session: \"$$dir/menel-cli.exe\" agents mark waiting --session <id>"; \
	fi; \
	cd "$$dir" && setsid "$$dir/menel.exe" >/dev/null 2>&1 & \
	echo "menel is starting"

##@ Change log

# A release branch (make release-prep) is documented by its release card, not by an entry: closing
# the log marks every unreleased entry, so an entry written there could never pass verify.sh.
devlog: ## Check the current branch's devlog entry against develop
	@case "$(BRANCH)" in main|$(BASE)|"") echo "devlog: on '$(BRANCH)', nothing to check"; exit 0;; esac; \
	case "$(BRANCH)" in chore/release-v*) \
		card=docs/devlog/releases/$(patsubst chore/release-%,%,$(BRANCH)).md; \
		git diff --name-only --diff-filter=A $(BASE)...HEAD -- "$$card" | grep -q . || { \
			echo "release branch $(BRANCH): $$card must be added (make release-prep writes it)"; exit 1; }; \
		echo "✓ release branch $(BRANCH): $$card"; exit 0;; \
	esac; \
	bash $(DEVLOG_VERIFY) --base $(BASE)

help: ## Show this help
	@awk 'BEGIN { FS = ":.*## " } \
	/^##@/ { printf "\n\033[1m%s\033[0m\n", substr($$0, 5) } \
	/^[a-z-]+:.*## / { printf "  \033[36m%-14s\033[0m %s\n", $$1, $$2 }' $(MAKEFILE_LIST)
	@echo
	@echo "Options: name= type=feature|fix|docs|chore  force=1  web=1  yes=1  nowait=1  bump=patch|minor|major  ver=vX.Y.Z  notes="
