#!/usr/bin/env bash
# Publish a release: tag main with the workspace version and push the tag. The Release workflow
# (.github/workflows/release.yml) then builds the binaries and publishes the GitHub Release;
# this script waits for it and prints the release URL. Run by the author (needs push rights and
# an authenticated gh). The version and the devlog card come from `make release-prep`.
#
#   make release [yes=1]
set -euo pipefail

remote=origin

fail() { echo "✗ $*" >&2; exit 1; }
ok() { echo "✓ $*"; }

command -v gh >/dev/null && gh auth status >/dev/null 2>&1 || fail "gh must be authenticated: gh auth login"
[ "$(git branch --show-current)" = main ] || fail "releases are tagged on main: make promote (or git switch main && git pull --ff-only)"
[ -z "$(git status --porcelain)" ] || fail "uncommitted changes"
git fetch --quiet --tags "$remote" main
sha=$(git rev-parse HEAD)
[ "$sha" = "$(git rev-parse "$remote/main")" ] || fail "main differs from $remote/main: git pull --ff-only"
ok "main is clean and equal to $remote/main"

version=$(grep -m1 '^version = ' Cargo.toml | cut -d'"' -f2)
tag="v$version"
card="docs/devlog/releases/$tag.md"
[ -f "$card" ] || fail "$card is missing: prepare the version first with make release-prep bump=… (then ship and promote it)"
! git rev-parse -q --verify "refs/tags/$tag" >/dev/null || fail "tag $tag already exists locally: was it already released? (git tag -d $tag to drop a local one)"
! git ls-remote --exit-code --tags "$remote" "refs/tags/$tag" >/dev/null 2>&1 || fail "tag $tag already exists on $remote"
last=$(git tag --list 'v[0-9]*.[0-9]*.[0-9]*' --sort=-v:refname | head -1)
if [ -n "$last" ]; then
	[ "$(printf '%s\n%s\n' "$last" "$tag" | sort -V | tail -1)" = "$tag" ] || fail "$tag is not newer than the last release ($last)"
fi
ok "releasing $tag (previous: ${last:-none})"

# Entries merged after the card was written ship in this tag without being listed in it.
late=$(grep -lx 'version: unreleased' docs/devlog/entries/*.md 2>/dev/null || true)
if [ -n "$late" ]; then
	echo "⚠ these devlog entries are unreleased, so $tag would ship them without listing them in $card:"
	sed 's/^/    /' <<<"$late"
	echo "  to list them, prepare a newer version instead (make release-prep bump=patch)"
fi

# The tag must point at a commit CI has passed on; the push to main from `make promote` runs it.
echo "Checking CI on main ($(git rev-parse --short HEAD))…"
run=""
for _ in $(seq 1 12); do
	run=$(gh run list --workflow ci.yml --commit "$sha" --limit 1 --json databaseId --jq '.[0].databaseId // empty')
	[ -n "$run" ] && break
	sleep 5
done
[ -n "$run" ] || fail "no CI run found for $sha on main: check GitHub Actions"
gh run watch "$run" --exit-status --interval 15 >/dev/null || fail "CI failed on main at $sha: not tagged ($(gh run view "$run" --json url --jq .url))"
ok "CI passed on main"

if [ "${RELEASE_YES:-}" != 1 ]; then
	read -r -p "Tag $tag on main and publish it? [y/N]: " answer
	[[ "$answer" =~ ^[yYsS] ]] || { echo "Cancelled: no tag was created."; exit 0; }
fi

git tag -a "$tag" -m "MENEL $tag"
git push --quiet "$remote" "refs/tags/$tag"
ok "tag $tag pushed"

retry="gh workflow run release.yml -f tag=$tag"
echo "Waiting for the Release workflow…"
run=""
for _ in $(seq 1 24); do
	run=$(gh run list --workflow release.yml --commit "$sha" --event push --limit 1 --json databaseId --jq '.[0].databaseId // empty')
	[ -n "$run" ] && break
	sleep 5
done
[ -n "$run" ] || fail "the Release workflow did not start for $tag after 2 minutes. Check GitHub Actions, or start it by hand: $retry"
gh run watch "$run" --exit-status --interval 15 >/dev/null ||
	fail "the tag $tag is pushed but the Release workflow failed ($(gh run view "$run" --json url --jq .url)). Fix it and rerun: $retry"
ok "release $tag published: $(gh release view "$tag" --json url --jq .url)"
echo "Back to work: git switch develop"
