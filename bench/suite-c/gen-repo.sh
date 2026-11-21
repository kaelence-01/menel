#!/usr/bin/env bash
# Generate the deterministic synthetic repository used by Suite C (scenario B5).
#
# Usage: gen-repo.sh <dir> [--files N]
#
# The directory is created from scratch. A pre-existing directory is only replaced when it
# carries the marker file `.menel-suite-c`; anything else is refused and left untouched.
# The same N always produces a byte-identical tree (no timestamps, no randomness).
set -euo pipefail

MARKER=".menel-suite-c"
TOKEN="MENEL_SUITE_C_TOKEN"
MODULES=40
FILES_PER_LEAF=100

usage() {
  echo "Usage: $0 <dir> [--files N]" >&2
  exit 2
}

dir=""
files=5000
while [ $# -gt 0 ]; do
  case "$1" in
    --files)
      [ $# -ge 2 ] || usage
      files="$2"
      shift 2
      ;;
    -h | --help) usage ;;
    -*) echo "gen-repo: unknown option: $1" >&2; usage ;;
    *)
      [ -z "$dir" ] || usage
      dir="$1"
      shift
      ;;
  esac
done
[ -n "$dir" ] || usage
case "$files" in
  '' | *[!0-9]*) echo "gen-repo: --files must be a positive integer" >&2; exit 2 ;;
esac
[ "$files" -ge 1 ] || { echo "gen-repo: --files must be >= 1" >&2; exit 2; }

if [ -e "$dir" ]; then
  if [ ! -d "$dir" ] || [ ! -f "$dir/$MARKER" ]; then
    echo "gen-repo: refusing to touch '$dir': it exists and has no $MARKER marker" >&2
    exit 1
  fi
  rm -rf -- "$dir"
fi

mkdir -p -- "$dir"
printf 'menel suite-c synthetic repository\n' >"$dir/$MARKER"
git -C "$dir" init -q
git -C "$dir" config user.name "suite-c"
git -C "$dir" config user.email "suite-c@example.invalid"
git -C "$dir" config commit.gpgsign false

# Text files: ~100 per leaf directory, src/dAA/dBB/fileNNNNN.txt
i=0
while [ "$i" -lt "$files" ]; do
  leaf=$((i / FILES_PER_LEAF))
  d1=$(printf '%02d' $((leaf / 10)))
  d2=$(printf '%02d' $((leaf % 10)))
  sub="$dir/src/d$d1/d$d2"
  [ -d "$sub" ] || mkdir -p -- "$sub"
  {
    printf 'file index %d\n' "$i"
    for j in 1 2 3 4 5 6; do
      printf 'line %d: value=%d checksum=%d payload=lorem-ipsum-%d-%d-dolor-sit-amet\n' \
        "$j" $((i * j + 7)) $(((i * 31 + j * 17) % 9973)) "$i" "$j"
    done
    if [ $((i % 97)) -eq 0 ]; then
      printf '%s\n' "$TOKEN"
    fi
  } >"$sub/$(printf 'file%05d.txt' "$i")"
  i=$((i + 1))
done

# Tiny dependency-free crate: ~40 generated modules so `cargo build` does real work.
crate="$dir/crate"
mkdir -p -- "$crate/src"
cat >"$crate/Cargo.toml" <<'TOML'
[package]
name = "suite_c_crate"
version = "0.0.0"
edition = "2021"
publish = false

[dependencies]
TOML

{
  m=0
  while [ "$m" -lt "$MODULES" ]; do
    printf 'pub mod m%02d;\n' "$m"
    m=$((m + 1))
  done
  printf '\npub fn total(x: u64) -> u64 {\n    let mut acc = 0u64;\n'
  m=0
  while [ "$m" -lt "$MODULES" ]; do
    printf '    acc = acc.wrapping_add(m%02d::f0(x));\n' "$m"
    m=$((m + 1))
  done
  printf '    acc\n}\n'
} >"$crate/src/lib.rs"

m=0
while [ "$m" -lt "$MODULES" ]; do
  {
    printf '//! Generated module %d.\n\n' "$m"
    k=0
    while [ "$k" -lt 12 ]; do
      printf 'pub fn f%d(x: u64) -> u64 {\n' "$k"
      printf '    let mut v = x.wrapping_mul(%d).wrapping_add(%d);\n' $((m * 13 + k * 7 + 3)) $((m * 101 + k))
      printf '    for i in 0..%d_u64 {\n' $((20 + k))
      printf '        v = v.rotate_left(%d) ^ i.wrapping_mul(%d);\n' $(((m + k) % 31 + 1)) $((m * 17 + k * 5 + 1))
      printf '        v = v.wrapping_add(v >> %d);\n' $(((k % 7) + 1))
      printf '    }\n    v\n}\n\n'
      k=$((k + 1))
    done
    printf '#[cfg(test)]\nmod tests {\n    #[test]\n    fn runs() {\n        assert_eq!(super::f0(1), super::f0(1));\n    }\n}\n'
  } >"$crate/src/$(printf 'm%02d.rs' "$m")"
  m=$((m + 1))
done

printf 'crate/target/\ncrate/Cargo.lock\n' >"$dir/.gitignore"

git -C "$dir" add -A
git -C "$dir" commit -q -m init
echo "gen-repo: generated $files files + $MODULES-module crate in $dir"
