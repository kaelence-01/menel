#!/usr/bin/env bash
# Merge the current branch's PR into develop, always with a merge commit. Run by the author
# (needs an authenticated gh).
#
#   make merge [yes=1] [nowait=1]
#
# Waits for the PR's CI checks first and refuses to merge if any fails.
# MERGE_YES=1 skips the confirmation; MERGE_NO_WAIT=1 skips waiting for CI.
set -euo pipefail

remote=origin
base=develop

fail() { echo "✗ $*" >&2; exit 1; }
ok() { echo "✓ $*"; }

command -v gh >/dev/null && gh auth status >/dev/null 2>&1 || fail "gh must be authenticated: gh auth login"
branch=$(git branch --show-current)
case "$branch" in main|"$base"|"") fail "no PR to merge from '$branch': work on feature/<topic>";; esac

git fetch --quiet "$remote" "$branch" 2>/dev/null || fail "'$branch' is not on $remote: run make push"
[ "$(git rev-list --count "$remote/$branch..$branch")" -eq 0 ] || fail "'$branch' has unpushed commits: run make push"

pr=$(gh pr list --head "$branch" --state open --json number --jq '.[0].number // empty')
[ -n "$pr" ] || fail "no open PR for '$branch': run make pr"
target=$(gh pr view "$pr" --json baseRefName --jq .baseRefName)
[ "$target" = "$base" ] || fail "PR #$pr targets '$target', not $base"
title=$(gh pr view "$pr" --json title --jq .title)

if [ "${MERGE_NO_WAIT:-}" != 1 ]; then
	# Checks take a few seconds to be registered after the PR is created.
	echo "Waiting for CI on PR #$pr…"
	for _ in $(seq 1 24); do
		if out=$(gh pr checks "$pr" 2>&1); then break; fi
		grep -qi "no checks reported" <<<"$out" || break
		sleep 5
	done
	if grep -qi "no checks reported" <<<"${out:-}"; then
		fail "no CI checks appeared on PR #$pr after 2 minutes: check GitHub Actions, or use nowait=1"
	fi
	gh pr checks "$pr" --watch --fail-fast --interval 15 || fail "CI failed on PR #$pr: not merged"
	ok "CI passed on PR #$pr"
fi

if [ "${MERGE_YES:-}" != 1 ]; then
	read -r -p "Merge PR #$pr «$title» into $base with a merge commit? [y/N]: " answer
	[[ "$answer" =~ ^[yYsS] ]] || fail "not merged: PR #$pr stays open"
fi

# No --delete-branch: gh would leave you on the default branch; make finish goes back to
# develop and deletes the merged branch.
gh pr merge "$pr" --merge
ok "PR #$pr merged into $base with a merge commit"
