#!/usr/bin/env bash
# Build the benchmark binaries for both sides of the harness:
#   Linux   -> target/release/
#   Windows -> target/x86_64-pc-windows-gnu/release/  (needs the mingw linker)
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"

cargo build --release -p menel-bench
cargo build --release -p menel-bench --target x86_64-pc-windows-gnu

echo
echo "Produced binaries:"
for f in \
  target/release/menel-bench target/release/menel-sample target/release/menel-latency \
  target/x86_64-pc-windows-gnu/release/menel-bench.exe \
  target/x86_64-pc-windows-gnu/release/menel-sample.exe \
  target/x86_64-pc-windows-gnu/release/menel-latency.exe; do
  if [ -f "$f" ]; then
    ls -l "$f"
  else
    echo "missing (optional or not built by this crate): $f"
  fi
done
