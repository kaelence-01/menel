#!/usr/bin/env bash
# M3 gate soak: 4 synthetic agents (2 native Windows, 2 WSL) driven through menel-host and
# menel-cli for N minutes. Runs in WSL, drives the Windows host. See docs/roadmap.md (M3 gate).
#
#   bash bench/soak/run.sh [--minutes M] [--name soak] [--out DIR] [--win-dir DIR]
#                          [--distro Debian] [--max-host-growth-mb 100]
#
# Assumed menel-cli contract (all commands take `--host NAME` first):
#   ls --json | attention --json | agents --json | send <session> <text> (escapes \r interpreted)
#   ack <attention-id> | dump <session> [--seconds S] [--from-seq N] (prints a stats line with
#   `gaps=<n>` and `last_seq=<n>`) | spawn [--wsl DISTRO] -- PROGRAM ARGS... (prints the id)
#   | shutdown
set -euo pipefail

MINUTES=60; NAME=soak; OUT=""; WIN_DIR=""; DISTRO=Debian; MAX_GROWTH_MB=100
while [ $# -gt 0 ]; do
  case "$1" in
    --minutes) MINUTES=$2; shift 2 ;;
    --name) NAME=$2; shift 2 ;;
    --out) OUT=$2; shift 2 ;;
    --win-dir) WIN_DIR=$2; shift 2 ;;
    --distro) DISTRO=$2; shift 2 ;;
    --max-host-growth-mb) MAX_GROWTH_MB=$2; shift 2 ;;
    -h|--help) sed -n 2,13p "$0"; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
LIB="$ROOT/bench/soak/soak_lib.py"
[ -n "$OUT" ] || OUT="$ROOT/target/soak/$(date +%Y%m%d-%H%M%S)"
mkdir -p "$OUT/dumps"; OUT=$(cd "$OUT" && pwd)
DURATION=$((MINUTES * 60))
WIN_TARGET=x86_64-pc-windows-gnu
LOG="$OUT/driver.log"
log() { echo "[$(date +%H:%M:%S)] $*" | tee -a "$LOG" >&2; }
py() { python3 -I "$LIB" "$@"; }
now_ms() { echo $(( $(date +%s%N) / 1000000 )); }
check() { printf '%s\t%s\t%s\n' "$1" "$2" "$3" >> "$OUT/checks.tsv"; log "check $2: $1 ($3)"; }

: > "$OUT/checks.tsv"
echo "session,ts,kind,last_seq,gaps,detail" > "$OUT/reconnect.csv"
echo "ts,who,state,cpu_percent,rss_bytes" > "$OUT/resources.csv"
echo "ts_ms,session,attention_id,latency_ms" > "$OUT/attention.csv"
: > "$OUT/agent-states.ndjson"

# ---- 1. Build -------------------------------------------------------------------------------
log "building (release)"
( cd "$ROOT"
  cargo build --release -p menel-bench -p menel-guest
  cargo build --release --target "$WIN_TARGET" -p menel-host -p menel-cli -p menel-bench ) >> "$LOG" 2>&1
LIN_BENCH="$ROOT/target/release/menel-bench"
LIN_GUEST="$ROOT/target/release/menel-guest"
WBIN="$ROOT/target/$WIN_TARGET/release"

# Windows-side working dir (a drive path: avoids UNC paths for the host, state and agents).
if [ -z "$WIN_DIR" ]; then
  WTEMP=$(cmd.exe /c "echo %TEMP%" 2>/dev/null | tr -d '\r')
  WIN_DIR="$(wslpath -u "$WTEMP")/menel-soak-$NAME"
fi
rm -rf "$WIN_DIR/state"   # ours: always start from a fresh host state
mkdir -p "$WIN_DIR/state"
cp "$WBIN/menel-host.exe" "$WBIN/menel-cli.exe" "$WIN_DIR/"
cp "$WBIN/menel-bench.exe" "$OUT/claude.exe"   # built-in `claude` template matches by name
cp "$WBIN/menel-bench.exe" "$WIN_DIR/claude.exe"
WIN_STATE=$(wslpath -w "$WIN_DIR/state")
WIN_CLAUDE=$(wslpath -w "$WIN_DIR/claude.exe")
HOST="$WIN_DIR/menel-host.exe"; CLI="$WIN_DIR/menel-cli.exe"
# Every CLI call has a timeout; slow or timed-out calls are logged as evidence of a hang.
cli() {
  local t0 rc=0; t0=$(date +%s)
  timeout "${CLI_TIMEOUT:-60}" "$CLI" --host "$NAME" "$@" || rc=$?
  local dt=$(( $(date +%s) - t0 ))
  if [ "$rc" -eq 124 ] || [ "$dt" -ge 10 ]; then
    echo "[$(date +%H:%M:%S)] SLOW-CLI rc=$rc took=${dt}s: menel-cli $*" >> "$LOG"
  fi
  return "$rc"
}

cat > "$WIN_DIR/hostinfo.ps1" <<'PS'
param([string]$Needle)
Get-CimInstance Win32_Process -Filter "Name='menel-host.exe'" |
  Where-Object { $_.CommandLine -like "*$Needle*" } |
  ForEach-Object { "$($_.ProcessId),$($_.WorkingSetSize)" }
PS
WIN_PS=$(wslpath -w "$WIN_DIR/hostinfo.ps1")
host_info() { # prints "pid,rss_bytes" of OUR host (matched by its unique state dir)
  powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$WIN_PS" -Needle "$WIN_STATE" 2>/dev/null \
    | tr -d '\r' | head -n1
}

{ echo "minutes=$MINUTES name=$NAME distro=$DISTRO"; echo "out=$OUT"; echo "win_dir=$WIN_DIR"
  echo "git=$(cd "$ROOT" && git rev-parse --short HEAD 2>/dev/null || echo n/a)"
  echo "start=$(date -Is)"; } > "$OUT/meta.txt"

# ---- 2. Host --------------------------------------------------------------------------------
HOST_PID=""; SHUTDOWN_DONE=0
finish_host() {
  [ "$SHUTDOWN_DONE" -eq 1 ] && return 0
  SHUTDOWN_DONE=1
  log "stopping host"
  cli shutdown >> "$LOG" 2>&1 || true
  local i
  for i in $(seq 1 30); do
    [ -z "$(host_info)" ] && { log "host exited"; return 0; }
    sleep 1
  done
  log "host still running after shutdown (pid ${HOST_PID:-?})"
  return 1
}

if cli ls >/dev/null 2>&1; then
  echo "a host named '$NAME' already answers; refusing to use it (pick another --name)" >&2; exit 2
fi
trap 'finish_host || true' EXIT
log "starting host '$NAME'"
env -u MENEL_AGENT_TEMPLATES "$HOST" serve --name "$NAME" --state-dir "$WIN_STATE" \
  --wsl-guest "$LIN_GUEST" > "$OUT/host.log" 2>&1 &
ready=0
for i in $(seq 1 20); do
  if cli ls >/dev/null 2>&1; then ready=1; break; fi
  sleep 1
done
if [ "$ready" -ne 1 ]; then
  check "host starts" FAIL "menel-cli ls did not succeed in 20 s (see host.log)"
  py report "$OUT" || true; exit 1
fi
HOST_PID=$(host_info | cut -d, -f1)
check "host starts" PASS "pid=${HOST_PID:-unknown}"

# ---- 3. Spawn -------------------------------------------------------------------------------
SESSIONS=(); declare -A LABEL
spawn() { # label, args...
  local label=$1; shift
  local id; id=$(cli spawn "$@" 2>>"$LOG" | tail -n1 | tr -d '\r' | awk '{print $NF}') || true
  if [ -z "$id" ]; then check "spawn $label" FAIL "no id returned"; return 1; fi
  SESSIONS+=("$id"); LABEL[$id]=$label; check "spawn $label" PASS "id=$id"
}
COMMON="--duration-s $DURATION --prompt-every-s 45 --width 78 --tools"
spawn win-1 -- "$WIN_CLAUDE" agent-sim --seed 1 $COMMON || true
spawn win-2 -- "$WIN_CLAUDE" agent-sim --seed 2 $COMMON || true
for n in 3 4; do
  spawn wsl-$n --wsl "$DISTRO" -- bash -c "exec -a codex $LIN_BENCH agent-sim --seed $n $COMMON" || true
done
if [ "${#SESSIONS[@]}" -ne 4 ]; then
  py report "$OUT" || true; exit 1
fi
START=$(date +%s)

# ---- 4/5. Driver loop -----------------------------------------------------------------------
declare -A HANDLED PROMPTS_ACKED
for s in "${SESSIONS[@]}"; do PROMPTS_ACKED[$s]=0; done
SEEN_ATTN=" "
NEXT_SAMPLE=$((START + 5)); LAST_RECON=0; LATE_DONE=0
declare -A EXITED EXIT_CODE

sample_resources() {
  local ts; ts=$(date +%s)
  cli ls --json 2>>"$LOG" | py ls > "$OUT/ls.last" || true
  while IFS='|' read -r id state code cpu rss; do
    [ -n "$id" ] || continue
    echo "$ts,${LABEL[$id]:-$id},$state,$cpu,$rss" >> "$OUT/resources.csv"
  done < "$OUT/ls.last"
  local hi; hi=$(host_info || true)
  [ -n "$hi" ] && echo "$ts,host,running,,${hi#*,}" >> "$OUT/resources.csv"
  return 0
}

refresh_status() { # fills EXITED / EXIT_CODE / LAST_SEQ from ls.last
  while IFS='|' read -r id state code cpu rss; do
    [ -n "$id" ] || continue
    if [ "$state" = exited ]; then EXITED[$id]=1; EXIT_CODE[$id]=$code; fi
  done < "$OUT/ls.last"
}

# Reconnection check of one session: a fresh attach (snapshot + live tail), then a resume from
# last_seq-50. Appends two rows to reconnect.csv; safe to run in parallel for several sessions.
reconnect_one() { # session kind
  local s=$1 kind=$2 f st gaps lseq from
  f="$OUT/dumps/$s-$kind-$(date +%s)"
  cli dump "$s" --seconds 3 > "$f.tail.txt" 2>&1 || true
  st=$(py dumpstats "$f.tail.txt" || true)
  gaps=$(sed -n 's/.*gaps=\([0-9]*\).*/\1/p' <<<"$st")
  lseq=$(sed -n 's/.*last_seq=\([0-9]*\).*/\1/p' <<<"$st")
  [ -n "$lseq" ] || lseq=$(cat "$OUT/dumps/$s.lastseq" 2>/dev/null || echo 0)
  echo "$lseq" > "$OUT/dumps/$s.lastseq"
  echo "${LABEL[$s]},$(date +%s),$kind-tail,$lseq,${gaps:-?},$st" >> "$OUT/reconnect.csv"
  from=$(( lseq > 50 ? lseq - 50 : 0 ))
  cli dump "$s" --from-seq "$from" --seconds 3 > "$f.resume.txt" 2>&1 || true
  st=$(py dumpstats "$f.resume.txt" || true)
  gaps=$(sed -n 's/.*gaps=\([0-9]*\).*/\1/p' <<<"$st")
  local v fg; v=$(py verify "$f.resume.txt"); fg=$(sed -n 's/.*gaps=\([0-9]*\) replays.*/\1/p' <<<"$v")
  [ -n "$gaps" ] && gaps=$(( gaps + ${fg:-0} ))
  echo "${LABEL[$s]},$(date +%s),$kind-from-seq-$from,$lseq,${gaps:-?},$st fixture[$v]" >> "$OUT/reconnect.csv"
}
reconnect_check() { # kind
  local s
  local s pids=()
  for s in "${SESSIONS[@]}"; do reconnect_one "$s" "$1" </dev/null & pids+=($!); done
  wait "${pids[@]}"
}

log "driving $((${#SESSIONS[@]})) sessions for ${MINUTES} min"
DEADLINE=$((START + DURATION + 180))
while :; do
  now=$(date +%s); el=$((now - START))
  # attention queue
  while IFS=$'\t' read -r aid asess ats; do
    [ -n "$aid" ] || continue
    case "$SEEN_ATTN" in *" $aid "*) continue ;; esac
    t_send=$(now_ms)
    if cli send "$asess" 'y\r' </dev/null >> "$LOG" 2>&1; then
      cli ack "$aid" </dev/null >> "$LOG" 2>&1 || log "ack $aid failed"
      SEEN_ATTN+="$aid "
      HANDLED[$asess]=$(( ${HANDLED[$asess]:-0} + 1 ))
      lat=$ats  # host-computed age_ms at detection (no WSL/Windows clock comparison)
      echo "$t_send,${LABEL[$asess]:-$asess},$aid,$lat" >> "$OUT/attention.csv"
    else
      log "send to $asess failed"
    fi
  done < <(cli attention --json 2>>"$LOG" | py attn || true)
  # agent states
  cli agents --json 2>>"$LOG" | py agents 2>/dev/null | while IFS=$'\t' read -r asess kind astate; do
    printf '{"t":%s,"session":"%s","kind":"%s","state":"%s"}\n' "$now" "${LABEL[$asess]:-$asess}" "$kind" "$astate"
  done >> "$OUT/agent-states.ndjson" || true
  # every minute: resources
  if [ "$now" -ge "$NEXT_SAMPLE" ]; then
    NEXT_SAMPLE=$((now + 60)); sample_resources; refresh_status
  fi
  # every 10 minutes: reconnection
  if [ $((el / 600)) -gt "$LAST_RECON" ]; then
    LAST_RECON=$((el / 600)); log "reconnection check"; refresh_status; reconnect_check "t$((el / 60))m"
  fi
  # once, shortly before the agents end, while they still run (an exited session only replays
  # its final screen)
  if [ "$LATE_DONE" -eq 0 ] && [ "$el" -ge $((DURATION - 25)) ]; then
    LATE_DONE=1; log "late reconnection check"; reconnect_check late
  fi
  # termination
  cli ls --json 2>>"$LOG" | py ls > "$OUT/ls.last" || true
  refresh_status
  all=1; for s in "${SESSIONS[@]}"; do [ "${EXITED[$s]:-0}" = 1 ] || all=0; done
  [ "$all" = 1 ] && break
  if [ "$(date +%s)" -ge "$DEADLINE" ]; then log "deadline reached with sessions still running"; break; fi
  sleep 5
done
sample_resources

# ---- 6. Final checks ------------------------------------------------------------------------
# A finished session's ring is dropped ~60 s after it exits, so dump everything right away,
# in parallel, before any slower check.
log "final dumps and reconnection check"
pids=()
for s in "${SESSIONS[@]}"; do
  ( cli dump "$s" --from-seq 0 --seconds 3 > "$OUT/dumps/$s-full.txt" 2>&1 || true
    reconnect_one "$s" end ) </dev/null &
  pids+=($!)
done
wait "${pids[@]}"
for s in "${SESSIONS[@]}"; do
  f="$OUT/dumps/$s-full.txt"
  v=$(py verify "$f"); echo "$s: $v" >> "$LOG"
  lab=${LABEL[$s]}
  # exit code
  if [ "${EXITED[$s]:-0}" = 1 ] && [ "${EXIT_CODE[$s]:-}" = 0 ]; then
    check "$lab exit 0" PASS "exit=0"
  else
    check "$lab exit 0" FAIL "exited=${EXITED[$s]:-0} code=${EXIT_CODE[$s]:-?}"
  fi
  # seq contiguity
  seqs=0; gaps=0; first=; last=; summary=0; sum_lines=; sum_prompts=0; sum_last=
  eval "$(sed -E 's/([a-z_]+)=([^ ]*)/\1="\2"/g; s/ /; /g' <<<"$v")"
  # Fixture-seq contiguity is checked on live resume dumps (an exited session only replays its
  # final screen): every live check of this session must have fixture gaps=0, and at least one
  # must have contained sequenced lines.
  n_live=$(awk -F, -v l="$lab" '$1==l && $3!~/^end/ && $3~/from-seq/ && $6~/fixture\[seqs=([2-9]|[0-9][0-9]+) /' "$OUT/reconnect.csv" | wc -l)
  bad_live=$(awk -F, -v l="$lab" '$1==l && $3!~/^end/ && $5!=0' "$OUT/reconnect.csv" | wc -l)
  if [ "$n_live" -ge 1 ] && [ "$bad_live" -eq 0 ]; then
    check "$lab seq contiguous (live)" PASS "$n_live live resume dumps with sequenced lines, no gaps"
  else
    check "$lab seq contiguous (live)" FAIL "live dumps with seqs=$n_live, with gaps=$bad_live"
  fi
  # attention vs prompts
  handled=${HANDLED[$s]:-0}
  if [ "${summary:-0}" = 1 ]; then
    d=$(( handled - sum_prompts )); [ "$d" -ge 0 ] || d=$(( -d ))
    if [ "$d" -le 1 ]; then check "$lab prompts answered" PASS "agent prompts=$sum_prompts handled=$handled"
    else check "$lab prompts answered" FAIL "agent prompts=$sum_prompts handled=$handled"; fi
  else
    check "$lab prompts answered" FAIL "agent-sim summary line not found in dump (handled=$handled)"
  fi
  # states seen
  if grep -q "\"session\":\"$lab\".*\"state\":\"working\"" "$OUT/agent-states.ndjson"; then
    check "$lab saw agent state working" PASS ""
  else check "$lab saw agent state working" FAIL "never reported by agents --json"; fi
  if [ "$handled" -ge 1 ]; then check "$lab waiting_for_input detected" PASS "$handled attention items"
  else check "$lab waiting_for_input detected" FAIL "no attention item"; fi
done
rc_bad=$(awk -F, 'NR>1 && ($5=="?" || $5!=0)' "$OUT/reconnect.csv" | wc -l)
rc_all=$(awk -F, 'NR>1' "$OUT/reconnect.csv" | wc -l)
[ "$rc_bad" -eq 0 ] && [ "$rc_all" -gt 0 ] && check "reconnection gaps=0" PASS "$rc_all checks" \
  || check "reconnection gaps=0" FAIL "$rc_bad of $rc_all checks had gaps!=0 or no stats line"

# host RSS growth
read -r first last < <(awk -F, '$2=="host" && $5!="" {if(!f)f=$5; l=$5} END{print f+0, l+0}' "$OUT/resources.csv")
growth_mb=$(( (last - first) / 1048576 ))
if [ "$first" -gt 0 ] && [ "$growth_mb" -lt "$MAX_GROWTH_MB" ]; then
  check "host RSS growth < ${MAX_GROWTH_MB} MB" PASS "first=$((first/1048576)) MB last=$((last/1048576)) MB growth=${growth_mb} MB"
else
  check "host RSS growth < ${MAX_GROWTH_MB} MB" FAIL "first=$((first/1048576)) MB last=$((last/1048576)) MB growth=${growth_mb} MB"
fi

# host shutdown
if finish_host; then check "host stops cleanly" PASS ""; else check "host stops cleanly" FAIL "still running"; fi
echo "end=$(date -Is)" >> "$OUT/meta.txt"
if py report "$OUT"; then log "SOAK PASS: $OUT/soak-report.md"; exit 0; fi
log "SOAK FAIL: $OUT/soak-report.md"; exit 1
