#!/usr/bin/env bash
# Prepare a release: a chore/release-vX.Y.Z branch from an up-to-date develop with the workspace
# version set and the devlog closed for that version. It commits nothing: review the result,
# commit it and `make ship` it like any other branch, then `make promote` and `make release`.
#
#   make release-prep bump=patch|minor|major [notes=file.md]
#   make release-prep ver=vX.Y.Z [notes=file.md]
#
# The release branch is documented by its release card (docs/devlog/releases/vX.Y.Z.md), not by
# an entry: closing the log marks every unreleased entry, so an entry written on this branch
# could never pass the devlog check. `make devlog` knows this.
set -euo pipefail

bump=${1:-}
ver=${2:-}
notes=${3:-}
remote=origin
base=develop
devlog_dir=docs/devlog
close_release=.claude/skills/devlog/scripts/close-release.sh

fail() { echo "✗ $*" >&2; exit 1; }
ok() { echo "✓ $*"; }

[ -z "$(git status --porcelain)" ] || fail "uncommitted changes: commit or discard them first"
[ -z "$notes" ] || [ -f "$notes" ] || fail "notes file not found: $notes"
git fetch --quiet --tags "$remote" "$base"

last=$(git tag --list 'v[0-9]*.[0-9]*.[0-9]*' --sort=-v:refname | head -1)
last=${last:-v0.0.0}
IFS=. read -r major minor patch <<<"${last#v}"
if [ -z "$ver" ]; then
	case "$bump" in
	patch) ver="v$major.$minor.$((patch + 1))" ;;
	minor) ver="v$major.$((minor + 1)).0" ;;
	major) ver="v$((major + 1)).0.0" ;;
	*) fail "give bump=patch|minor|major or ver=vX.Y.Z" ;;
	esac
fi
[[ "$ver" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "invalid version: $ver (vMAJOR.MINOR.PATCH)"
[ "$ver" != "$last" ] && [ "$(printf '%s\n%s\n' "$last" "$ver" | sort -V | tail -1)" = "$ver" ] ||
	fail "$ver is not newer than the last release ($last)"

# The card's `type` is what the version number says, whichever way it was given.
IFS=. read -r nmajor nminor _ <<<"${ver#v}"
if [ "$nmajor" != "$major" ]; then kind=major
elif [ "$nminor" != "$minor" ]; then kind=minor
else kind=patch; fi

branch="chore/release-$ver"
! git rev-parse -q --verify "refs/tags/$ver" >/dev/null || fail "tag $ver already exists"
! git ls-remote --exit-code --tags "$remote" "refs/tags/$ver" >/dev/null 2>&1 || fail "tag $ver already exists on $remote"
! git rev-parse -q --verify "refs/heads/$branch" >/dev/null || fail "branch $branch already exists"
[ ! -e "$devlog_dir/releases/$ver.md" ] || fail "$devlog_dir/releases/$ver.md already exists: $ver is already closed"

pending=$(grep -lx 'version: unreleased' "$devlog_dir"/entries/*.md 2>/dev/null | wc -l)
[ "$pending" -gt 0 ] || fail "no unreleased devlog entries: nothing to release"
ok "version $last → $ver ($kind), $pending devlog entries"

# Commits already on main (earlier promotions pulled into develop) are not local work.
git fetch --quiet "$remote" main
[ -z "$(git rev-list "$base" --not "$remote/$base" "$remote/main")" ] ||
	fail "$base has commits that are not on $remote/$base: changes reach $base through a PR"
if ! git merge-base --is-ancestor "$remote/$base" "$base"; then
	if [ "$(git branch --show-current)" = "$base" ]; then
		git merge --ff-only --quiet "$remote/$base"
	else
		git fetch --quiet "$remote" "$base:$base"
	fi
fi
git switch --quiet -c "$branch" "$base"
git branch --unset-upstream 2>/dev/null || true
ok "branch $branch from $base"

# Only the [workspace.package] version: crates inherit it, and release.yml reads the first
# `version = ` line of the root Cargo.toml.
sed -i -E "0,/^version = \"[^\"]*\"/s//version = \"${ver#v}\"/" Cargo.toml
grep -qx "version = \"${ver#v}\"" Cargo.toml || fail "could not set the version in Cargo.toml"
# --workspace rewrites only the workspace crates' versions in Cargo.lock; no dependency moves.
cargo update --workspace --offline --quiet
ok "Cargo.toml and Cargo.lock at ${ver#v}"

args=("${ver#v}" --type "$kind")
[ "$last" = v0.0.0 ] || args+=(--previous "$last")
[ -z "$notes" ] || args+=(--notes "$notes")
card=$(bash "$close_release" "${args[@]}" | tail -1)
ok "devlog closed: $card"

echo
git status --short
echo
echo "Next:"
echo "  1. review $card (it becomes the GitHub release notes)"
echo "  2. git add -A && git commit -m \"chore: release $ver\" && make ship"
echo "  3. make promote   (develop → main)"
echo "  4. make release   (tags $ver on main; GitHub Actions builds and publishes it)"
