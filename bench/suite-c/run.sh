#!/usr/bin/env bash
# Suite C (scenario B5): filesystem cost, WSL2 ext4 vs. Windows drive mounted under /mnt.
#
# Usage: run.sh [--reps 5] [--files 5000] [--linux-dir DIR] [--win-dir DIR] [--out FILE]
#               [--regen] [--clean]
#
# See bench/suite-c/README.md. Nothing here involves a terminal or MENEL itself.
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "$SCRIPT_DIR/../.." && pwd)"
GEN="$SCRIPT_DIR/gen-repo.sh"
MARKER=".menel-suite-c"
TOKEN="MENEL_SUITE_C_TOKEN"

reps=5
files=5000
linux_dir="$HOME/projects/menel-suite-c"
win_dir=""
out=""
regen=0
clean=0

die() {
  echo "run.sh: $*" >&2
  exit 1
}

while [ $# -gt 0 ]; do
  case "$1" in
    --reps) [ $# -ge 2 ] || die "--reps needs a value"; reps="$2"; shift 2 ;;
    --files) [ $# -ge 2 ] || die "--files needs a value"; files="$2"; shift 2 ;;
    --linux-dir) [ $# -ge 2 ] || die "--linux-dir needs a value"; linux_dir="$2"; shift 2 ;;
    --win-dir) [ $# -ge 2 ] || die "--win-dir needs a value"; win_dir="$2"; shift 2 ;;
    --out) [ $# -ge 2 ] || die "--out needs a value"; out="$2"; shift 2 ;;
    --regen) regen=1; shift ;;
    --clean) clean=1; shift ;;
    -h | --help)
      sed -n '2,8p' "${BASH_SOURCE[0]}"
      exit 0
      ;;
    *) die "unknown option: $1" ;;
  esac
done

case "$reps" in '' | *[!0-9]*) die "--reps must be a positive integer" ;; esac
case "$files" in '' | *[!0-9]*) die "--files must be a positive integer" ;; esac
[ "$reps" -ge 1 ] || die "--reps must be >= 1"
[ "$files" -ge 1 ] || die "--files must be >= 1"

# Default Windows location: the user profile, resolved through cmd.exe.
if [ -z "$win_dir" ]; then
  command -v cmd.exe >/dev/null 2>&1 || die "cmd.exe not found; pass --win-dir explicitly"
  command -v wslpath >/dev/null 2>&1 || die "wslpath not found; pass --win-dir explicitly"
  profile="$(cmd.exe /c 'echo %USERPROFILE%' 2>/dev/null | tr -d '\r')" || true
  [ -n "$profile" ] || die "could not resolve %USERPROFILE%; pass --win-dir explicitly"
  win_dir="$(wslpath "$profile")/menel-suite-c"
fi

case "$win_dir" in
  /mnt/?*) ;;
  *) die "--win-dir must be under /mnt/ (got '$win_dir'); otherwise the comparison is meaningless" ;;
esac
case "$linux_dir" in
  /mnt/*) die "--linux-dir must not be under /mnt/ (got '$linux_dir')" ;;
esac

remove_if_marked() {
  local d="$1"
  if [ -e "$d" ]; then
    if [ -f "$d/$MARKER" ]; then
      rm -rf -- "$d"
      echo "removed $d"
    else
      echo "skipping '$d': no $MARKER marker" >&2
    fi
  fi
}

if [ "$clean" -eq 1 ]; then
  remove_if_marked "$linux_dir"
  remove_if_marked "$win_dir"
  exit 0
fi

# Refuse foreign directories up front (gen-repo.sh also enforces this).
for d in "$linux_dir" "$win_dir"; do
  if [ -e "$d" ] && [ ! -f "$d/$MARKER" ]; then
    die "'$d' exists and has no $MARKER marker; refusing to use it"
  fi
done

mkdir -p -- "$(dirname -- "$linux_dir")" "$(dirname -- "$win_dir")"
for d in "$linux_dir" "$win_dir"; do
  if [ "$regen" -eq 1 ] || [ ! -f "$d/$MARKER" ]; then
    bash "$GEN" "$d" --files "$files"
  fi
done

if [ -z "$out" ]; then
  out="$REPO_ROOT/target/bench/suite-c-$(date +%Y%m%d-%H%M%S).csv"
fi
mkdir -p -- "$(dirname -- "$out")"

# ---- environment metadata -------------------------------------------------------------------
{
  echo "# suite: C (scenario B5, filesystem cost)"
  echo "# date_utc: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
  echo "# kernel: $(uname -r)"
  # wsl.exe prints UTF-16LE; convert when iconv exists, otherwise just strip NUL/CR.
  if command -v iconv >/dev/null 2>&1; then
    wsl_ver="$(wsl.exe --version 2>/dev/null | iconv -f UTF-16LE -t UTF-8 2>/dev/null | tr -d '\r' | tr '\n' ';' | sed 's/;$//; s/;/; /g')" || true
  else
    wsl_ver="$(wsl.exe --version 2>/dev/null | tr -d '\000\r' | tr '\n' ';' | sed 's/;$//; s/;/; /g')" || true
  fi
  echo "# wsl: ${wsl_ver:-unavailable}"
  echo "# git: $(git --version)"
  echo "# cargo: $(cargo --version)"
  echo "# grep: $(grep --version | head -n 1)"
  echo "# files: $files"
  echo "# reps: $reps"
  echo "# linux_dir: $linux_dir"
  echo "# windows_dir: $win_dir"
  echo "location,operation,rep,seconds"
} >"$out"

# ---- timing ---------------------------------------------------------------------------------
ELAPSED=""
now_ns() { date +%s%N; }
set_elapsed() { # start_ns end_ns
  local d=$(($2 - $1))
  ELAPSED="$(printf '%d.%03d' $((d / 1000000000)) $(((d % 1000000000) / 1000000)))"
}

op_status_clean() {
  local dir="$1" s e
  s=$(now_ns)
  git -C "$dir" status --porcelain >/dev/null
  e=$(now_ns)
  set_elapsed "$s" "$e"
}

op_status_dirty() {
  local dir="$1" s e f
  # Deterministic 1%: every 100th tracked file under src/, in sorted order.
  (
    cd -- "$dir"
    git ls-files src | awk 'NR % 100 == 1' | while IFS= read -r f; do
      echo "dirty" >>"$f"
    done
  )
  s=$(now_ns)
  git -C "$dir" status --porcelain >/dev/null
  e=$(now_ns)
  set_elapsed "$s" "$e"
  git -C "$dir" checkout -q -- .
}

op_enumerate() {
  local dir="$1" s e
  s=$(now_ns)
  (cd -- "$dir" && find . -type f -not -path './.git/*' -not -path './crate/target/*' | wc -l >/dev/null)
  e=$(now_ns)
  set_elapsed "$s" "$e"
}

op_search() {
  local dir="$1" s e
  s=$(now_ns)
  (cd -- "$dir" && { grep -rl "$TOKEN" src || true; } | wc -l >/dev/null)
  e=$(now_ns)
  set_elapsed "$s" "$e"
}

op_build_clean() {
  local dir="$1" s e
  (cd -- "$dir/crate" && cargo clean -q)
  s=$(now_ns)
  (cd -- "$dir/crate" && cargo build -q --offline)
  e=$(now_ns)
  set_elapsed "$s" "$e"
}

OPS=(status-clean status-dirty enumerate search build-clean)
run_op() { # op dir
  case "$1" in
    status-clean) op_status_clean "$2" ;;
    status-dirty) op_status_dirty "$2" ;;
    enumerate) op_enumerate "$2" ;;
    search) op_search "$2" ;;
    build-clean) op_build_clean "$2" ;;
    *) die "internal: unknown op $1" ;;
  esac
}

dir_of() { if [ "$1" = linux ]; then echo "$linux_dir"; else echo "$win_dir"; fi; }

echo "Warm-up pass..." >&2
for loc in linux windows; do
  for op in "${OPS[@]}"; do
    run_op "$op" "$(dir_of "$loc")"
  done
done

for rep in $(seq 1 "$reps"); do
  echo "Rep $rep/$reps..." >&2
  for loc in linux windows; do
    for op in "${OPS[@]}"; do
      run_op "$op" "$(dir_of "$loc")"
      echo "$loc,$op,$rep,$ELAPSED" >>"$out"
    done
  done
done

# ---- summary --------------------------------------------------------------------------------
echo
echo "CSV: $out"
echo
grep -v '^#' "$out" | awk -F, '
  NR == 1 { next }
  {
    k = $2 SUBSEP $1
    n[k]++
    v[k, n[k]] = $4 + 0
    if (!($2 in seen)) { seen[$2] = 1; ops[++nops] = $2 }
  }
  function median(k,   i, j, t, c, a) {
    c = n[k]
    for (i = 1; i <= c; i++) a[i] = v[k, i]
    for (i = 2; i <= c; i++) {
      t = a[i]
      for (j = i - 1; j >= 1 && a[j] > t; j--) a[j + 1] = a[j]
      a[j + 1] = t
    }
    return (c % 2) ? a[(c + 1) / 2] : (a[c / 2] + a[c / 2 + 1]) / 2
  }
  END {
    printf "%-14s %12s %12s %10s\n", "operation", "linux (s)", "windows (s)", "win/linux"
    for (o = 1; o <= nops; o++) {
      op = ops[o]
      l = median(op SUBSEP "linux")
      w = median(op SUBSEP "windows")
      r = (l > 0) ? sprintf("%.2fx", w / l) : "n/a"
      printf "%-14s %12.3f %12.3f %10s\n", op, l, w, r
    }
  }'
