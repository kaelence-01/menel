#!/usr/bin/env bash
# MENEL benchmark inventory, WSL side. Read-only: it only runs version probes and reads /proc, /etc.
# Output: inventory-wsl-<YYYYmmdd-HHMMSS>.json (no personal data: no user, hostname, home paths).
set -uo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
OUT_DIR="$REPO_ROOT/target/bench"

while [ $# -gt 0 ]; do
  case "$1" in
    --out-dir)
      if [ $# -lt 2 ]; then echo "--out-dir needs a value" >&2; exit 2; fi
      OUT_DIR="$2"; shift 2 ;;
    -h|--help) echo "usage: inventory.sh [--out-dir DIR]"; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

# --- JSON helpers -------------------------------------------------------------
json_escape() {
  local s="$1" out="" i c code
  for ((i = 0; i < ${#s}; i++)); do
    c="${s:i:1}"
    case "$c" in
      '"') out+='\"' ;;
      '\') out+='\\' ;;
      $'\n') out+='\n' ;;
      $'\r') out+='\r' ;;
      $'\t') out+='\t' ;;
      *)
        printf -v code '%d' "'$c"
        if [ "$code" -lt 32 ] 2>/dev/null; then printf -v c '\\u%04x' "$code"; fi
        out+="$c" ;;
    esac
  done
  printf '%s' "$out"
}
jstr() { if [ -z "${1-}" ]; then printf 'null'; else printf '"%s"' "$(json_escape "$1")"; fi; }
jnum() { case "${1-}" in ''|*[!0-9]*) printf 'null' ;; *) printf '%s' "$1" ;; esac; }
jbool() { printf '%s' "$1"; }

NOTES=()
note() { NOTES+=("$1"); }

# Remove anything that could identify the user from a probe output.
scrub() {
  local s="$1"
  s="${s//$HOME/<home>}"
  [ -n "${USER:-}" ] && s="${s//$USER/<user>}"
  printf '%s' "$s"
}

# Run "<cmd> --version" with a 10 s timeout; print the first line or nothing.
ver() {
  local cmd="$1"; shift
  command -v "$cmd" >/dev/null 2>&1 || return 0
  local out
  out="$(timeout 10 "$cmd" "$@" 2>/dev/null </dev/null | head -n1)" || true
  if [ -z "$out" ]; then note "$cmd: no version output (missing, failed or timed out)"; fi
  scrub "$out"
}

# --- probes -------------------------------------------------------------------
COLLECTED="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
STAMP="$(date +%Y%m%d-%H%M%S)"

DISTRO_NAME=""; DISTRO_VER=""
if [ -r /etc/os-release ]; then
  DISTRO_NAME="$(. /etc/os-release 2>/dev/null; printf '%s' "${NAME:-}")"
  DISTRO_VER="$(. /etc/os-release 2>/dev/null; printf '%s' "${VERSION_ID:-}")"
else note "/etc/os-release not readable"; fi

KERNEL="$(uname -r 2>/dev/null)" || KERNEL=""
CPU_MODEL="$(grep -m1 'model name' /proc/cpuinfo 2>/dev/null | cut -d: -f2- | sed 's/^ *//')" || CPU_MODEL=""
CPU_COUNT="$(grep -c '^processor' /proc/cpuinfo 2>/dev/null)" || CPU_COUNT=""
MEM_KB="$(awk '/^MemTotal:/ {print $2}' /proc/meminfo 2>/dev/null)" || MEM_KB=""

SYSTEMD="false"
if [ -d /run/systemd/system ]; then SYSTEMD="true"; fi

# /etc/wsl.conf: keys and values, minus anything identifying ([user] section, hostname).
WSLCONF_JSON="null"
if [ -r /etc/wsl.conf ]; then
  WSLCONF_JSON="{"
  section=""; first=1; sfirst=1; open=0
  while IFS= read -r line || [ -n "$line" ]; do
    line="${line%%#*}"; line="${line%"${line##*[![:space:]]}"}"; line="${line#"${line%%[![:space:]]*}"}"
    [ -z "$line" ] && continue
    if [[ "$line" =~ ^\[(.*)\]$ ]]; then
      if [ "$open" = 1 ]; then WSLCONF_JSON+="}"; open=0; fi
      section="${BASH_REMATCH[1]}"; sfirst=1
      continue
    fi
    [[ "$line" == *=* ]] || continue
    k="${line%%=*}"; v="${line#*=}"
    k="${k%"${k##*[![:space:]]}"}"; v="${v#"${v%%[![:space:]]*}"}"
    case "$section" in user) continue ;; esac
    case "$k" in hostname) continue ;; esac
    if [[ "$v" == */home/* ]]; then v="<path>"; fi
    if [ "$open" = 0 ]; then
      [ "$first" = 1 ] || WSLCONF_JSON+=","
      WSLCONF_JSON+="$(jstr "$section"):{"; open=1; first=0; sfirst=1
    fi
    [ "$sfirst" = 1 ] || WSLCONF_JSON+=","
    WSLCONF_JSON+="$(jstr "$k"):$(jstr "$v")"; sfirst=0
  done < /etc/wsl.conf
  if [ "$open" = 1 ]; then WSLCONF_JSON+="}"; fi
  WSLCONF_JSON+="}"
fi

BASH_V="$(ver bash --version)"; ZSH_V="$(ver zsh --version)"; FISH_V="$(ver fish --version)"
GIT_V="$(ver git --version)"; NODE_V="$(ver node --version)"; CARGO_V="$(ver cargo --version)"
RUSTC_V="$(ver rustc --version)"; PY_V="$(ver python3 --version)"
CLAUDE_V="$(ver claude --version)"; CODEX_V="$(ver codex --version)"
QWEN_V="$(ver qwen --version)"; OPENCODE_V="$(ver opencode --version)"

REPO_COMMIT="$(git -C "$REPO_ROOT" rev-parse --short HEAD 2>/dev/null)" || { REPO_COMMIT=""; note "repo commit unavailable"; }
REPO_DIRTY="null"
if [ -n "$REPO_COMMIT" ]; then
  if [ -n "$(git -C "$REPO_ROOT" status --porcelain 2>/dev/null)" ]; then REPO_DIRTY="true"; else REPO_DIRTY="false"; fi
fi

MEM_GB=""
if [ -n "$MEM_KB" ]; then MEM_GB="$(awk -v k="$MEM_KB" 'BEGIN{printf "%.2f", k/1048576}')"; fi

NOTES_JSON="["
for i in "${!NOTES[@]}"; do
  [ "$i" -gt 0 ] && NOTES_JSON+=","
  NOTES_JSON+="$(jstr "${NOTES[$i]}")"
done
NOTES_JSON+="]"

# --- output -------------------------------------------------------------------
mkdir -p "$OUT_DIR" || { echo "cannot create $OUT_DIR" >&2; exit 1; }
OUT_FILE="$OUT_DIR/inventory-wsl-$STAMP.json"

cat > "$OUT_FILE" <<JSON
{
  "schema": "menel-inventory/1",
  "side": "wsl",
  "collected_utc": $(jstr "$COLLECTED"),
  "privacy": "No username, hostname, home path, serial number, MAC/IP address or license key is collected.",
  "distro": { "name": $(jstr "$DISTRO_NAME"), "version_id": $(jstr "$DISTRO_VER") },
  "kernel": $(jstr "$KERNEL"),
  "cpu": { "model": $(jstr "$CPU_MODEL"), "logical_count": $(jnum "$CPU_COUNT") },
  "mem_total_kb": $(jnum "$MEM_KB"),
  "mem_total_gb": ${MEM_GB:-null},
  "wsl_conf": $WSLCONF_JSON,
  "systemd_running": $(jbool "$SYSTEMD"),
  "shells": { "bash": $(jstr "$BASH_V"), "zsh": $(jstr "$ZSH_V"), "fish": $(jstr "$FISH_V") },
  "runtimes": {
    "git": $(jstr "$GIT_V"), "node": $(jstr "$NODE_V"), "cargo": $(jstr "$CARGO_V"),
    "rustc": $(jstr "$RUSTC_V"), "python3": $(jstr "$PY_V")
  },
  "agents": {
    "claude": $(jstr "$CLAUDE_V"), "codex": $(jstr "$CODEX_V"),
    "qwen": $(jstr "$QWEN_V"), "opencode": $(jstr "$OPENCODE_V")
  },
  "menel_repo": { "commit": $(jstr "$REPO_COMMIT"), "dirty": $REPO_DIRTY },
  "notes": $NOTES_JSON
}
JSON

echo "$OUT_FILE"
