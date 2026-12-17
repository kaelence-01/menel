#!/usr/bin/env bash
# ADR-006: OS-specific code is allowed only in a fixed set of crates.
# Fails (exit 1) listing file:line for every violation elsewhere.
set -euo pipefail

cd "$(dirname "$0")/.."

ALLOWED=(menel-pty menel-proc menel-ipc menel-bench menel-guest menel-window)
# Matches cfg(...), cfg!(...) and cfg_attr(...) mentioning an OS predicate anywhere inside,
# including nested forms such as cfg(any(windows, unix)) or cfg(not(target_os = "linux")),
# plus target-specific dependency tables in Cargo.toml.
PATTERN='cfg(_attr)?!?\(.*\b(windows|unix|target_os|target_family|target_vendor)\b|target\.'"'"'cfg\('

violations=0
while IFS= read -r -d '' file; do
  skip=0
  for crate in "${ALLOWED[@]}"; do
    case "$file" in ./crates/"$crate"/*) skip=1 ;; esac
  done
  [ "$skip" -eq 1 ] && continue
  if hits=$(grep -nE "$PATTERN" "$file"); then
    while IFS= read -r line; do
      echo "${file#./}:$line"
    done <<<"$hits"
    violations=1
  fi
# vendor/ holds patched third-party crates, which keep their own platform code.
done < <(find . \( -path ./target -o -path ./vendor \) -prune -o -type f \( -name '*.rs' -o -name Cargo.toml \) -print0)

if [ "$violations" -ne 0 ]; then
  echo "portability check FAILED: OS-specific code outside allowed crates (${ALLOWED[*]})" >&2
  exit 1
fi
echo "portability check OK"
