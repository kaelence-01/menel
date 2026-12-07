#!/usr/bin/env bash
# Bring develop into main: a PR with a merge commit (never squash or rebase), CI waited for, and
# then local main and develop fast-forwarded for the release. Run by the author (needs an
# authenticated gh).
#
#   make promote [yes=1]
set -euo pipefail

remote=origin

fail() { echo "✗ $*" >&2; exit 1; }
ok() { echo "✓ $*"; }

command -v gh >/dev/null && gh auth status >/dev/null 2>&1 || fail "gh must be authenticated: gh auth login"
[ -z "$(git status --porcelain)" ] || fail "uncommitted changes: commit or discard them first"
git fetch --quiet "$remote" main develop
# Commits already on main (earlier promotions pulled into develop) are not local work.
if git rev-parse -q --verify refs/heads/develop >/dev/null; then
	[ -z "$(git rev-list develop --not "$remote/develop" "$remote/main")" ] ||
		fail "develop has commits that are not on $remote/develop: changes reach develop through a PR"
fi
[ "$(git rev-list --count "$remote/main..$remote/develop")" -gt 0 ] || { ok "main already has all of develop"; exit 0; }

pending=$(git log --first-parent --no-merges --reverse --format='- %s' "$remote/main..$remote/develop")
merged=$(git log --first-parent --merges --reverse --format='- %s' "$remote/main..$remote/develop")
echo "Reaching main:"
printf '%s\n' "$merged" "$pending" | grep -v '^$' || true

pr=$(gh pr list --base main --head develop --state open --json number --jq '.[0].number // empty')
if [ -n "$pr" ]; then
	ok "PR #$pr from develop into main is already open"
else
	body=$(printf 'Promotes develop into main.\n\n%s\n' "$(printf '%s\n' "$merged" "$pending" | grep -v '^$' || true)")
	url=$(gh pr create --base main --head develop --title "Promote develop into main" --body "$body")
	pr=${url##*/}
	ok "PR #$pr created"
fi
url=$(gh pr view "$pr" --json url --jq .url)

# Checks take a few seconds to be registered after the PR is created.
echo "Waiting for CI on PR #$pr…"
for _ in $(seq 1 24); do
	if out=$(gh pr checks "$pr" 2>&1); then break; fi
	grep -qi "no checks reported" <<<"$out" || break
	sleep 5
done
grep -qi "no checks reported" <<<"${out:-}" && fail "no CI checks appeared on PR #$pr after 2 minutes: $url"
gh pr checks "$pr" --watch --fail-fast --interval 15 || fail "CI failed on PR #$pr: not merged ($url)"
ok "CI passed on PR #$pr"

if [ "${PROMOTE_YES:-}" != 1 ]; then
	read -r -p "Merge PR #$pr into main with a merge commit? [y/N]: " answer
	[[ "$answer" =~ ^[yYsS] ]] || { echo "Not merged: PR #$pr stays open at $url"; exit 0; }
fi

# No --delete-branch: the head is develop.
gh pr merge "$pr" --merge
ok "PR #$pr merged into main with a merge commit"

git fetch --quiet "$remote" main develop
for b in main develop; do
	if [ "$(git branch --show-current)" = "$b" ]; then
		git merge --ff-only --quiet "$remote/$b"
	else
		git fetch --quiet "$remote" "$b:$b" ||
			echo "⚠ local $b cannot fast-forward to $remote/$b: update it by hand"
	fi
done
git switch --quiet main
ok "main and develop are up to date; you are on main"
echo "Next: make release, then git switch develop"
