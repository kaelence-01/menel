#!/usr/bin/env bash
# Builds MENEL-Setup.exe with NSIS (ADR-0011) from a folder holding menel.exe, menel-host.exe,
# menel-cli.exe and menel-guest. Usage: build-setup.sh STAGE_DIR VERSION OUT_FILE
set -euo pipefail

if [ "$#" -ne 3 ]; then
  echo "usage: $0 STAGE_DIR VERSION OUT_FILE" >&2
  exit 2
fi

stage=$1
version=$2
out=$3

for f in menel.exe menel-host.exe menel-cli.exe menel-guest; do
  if [ ! -f "$stage/$f" ]; then
    echo "missing $f in $stage" >&2
    exit 1
  fi
done

if ! [[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "invalid version '$version': expected MAJOR.MINOR.PATCH" >&2
  exit 1
fi

if ! command -v makensis >/dev/null 2>&1; then
  echo "missing makensis: sudo apt install nsis" >&2
  exit 1
fi

stage_abs=$(realpath "$stage")
out_abs=$(realpath -m "$out")
mkdir -p "$(dirname "$out_abs")"

cd "$(dirname "$0")/.."
# makensis resolves relative paths from the script's folder, so every path it gets is absolute.
icon_abs=$(realpath crates/menel/assets/menel.ico)
makensis -V2 -INPUTCHARSET UTF8 \
  -DVERSION="$version" -DSTAGE="$stage_abs" -DOUTFILE="$out_abs" -DICON="$icon_abs" \
  packaging/windows/menel.nsi

ls -l "$out_abs"
