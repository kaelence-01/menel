#!/usr/bin/env bash
# Before/after of the UI: renders the gallery of BASE (a git ref, default develop) and of the
# working tree, then compares them (scripts/gallery-compare.sh).
# Writes target/gallery-base/, target/gallery/ and target/gallery-diff/index.html.
# Usage: scripts/gallery-diff.sh [BASE]
set -euo pipefail

cd "$(dirname "$0")/.."
root=$PWD
base=${1:-develop}
git rev-parse --verify --quiet "$base^{commit}" >/dev/null || { echo "gallery-diff: unknown ref $base" >&2; exit 2; }

render() { # SOURCE_DIR TARGET_DIR OUT_DIR
  mkdir -p "$3"
  rm -f "$3"/*.png
  (cd "$1" && CARGO_TARGET_DIR="$2" cargo run -q -p menel --release -- --gallery "$3" >/dev/null)
}

src=$root/target/gallery-base-src
git worktree remove --force "$src" 2>/dev/null || true
git worktree prune
[ ! -e "$src" ] || { echo "gallery-diff: $src exists and is not a worktree; remove it" >&2; exit 2; }
git worktree add --quiet --detach "$src" "$base"
trap 'git -C "$root" worktree remove --force "$src" 2>/dev/null || true' EXIT

echo "==> gallery of $base"
# Its own target folder: with a shared one, cargo matches the two trees' builds by crate name and
# can run the other tree's binary. The first run builds from scratch; later ones are incremental.
render "$src" "$root/target/gallery-base-build" "$root/target/gallery-base"
echo "==> gallery of the working tree"
render "$root" "$root/target" "$root/target/gallery"
bash scripts/gallery-compare.sh target/gallery-base target/gallery target/gallery-diff
