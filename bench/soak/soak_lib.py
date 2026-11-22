#!/usr/bin/env python3
"""JSON/VT helpers for bench/soak/run.sh. Parsing is deliberately tolerant of field naming."""
import csv
import json
import re
import sys
from collections import defaultdict
from pathlib import Path

ANSI = re.compile(
    r"\x1b\[[0-?]*[ -/]*[@-~]"  # CSI
    r"|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)"  # OSC
    r"|\x1b[()][A-Za-z0-9]|\x1b[=>78]"  # charset / keypad / save-restore
)
SEQ_LINE = re.compile(r"^(\d{10}) ")


def items(doc):
    if isinstance(doc, list):
        return doc
    if isinstance(doc, dict):
        for v in doc.values():
            if isinstance(v, list):
                return v
    return []


def pick(d, *names, default=None):
    low = {k.lower(): v for k, v in d.items()}
    for n in names:
        if n in low:
            return low[n]
    return default


def find_num(d, needle):
    """First numeric value whose key contains `needle`, searched recursively."""
    if isinstance(d, dict):
        for k, v in d.items():
            if needle in k.lower() and isinstance(v, (int, float)) and not isinstance(v, bool):
                return v
        for v in d.values():
            r = find_num(v, needle)
            if r is not None:
                return r
    elif isinstance(d, list):
        for v in d:
            r = find_num(v, needle)
            if r is not None:
                return r
    return None


def norm(s):
    return str(s).replace("_", "").replace("-", "").lower()


def session_state(st):
    """-> (state, exit_code) from 'Running' / {'Exited': 0} / {'Exited': null} / 'Exited'."""
    if isinstance(st, dict):
        for k, v in st.items():
            if norm(k) == "exited":
                if isinstance(v, list):
                    v = v[0] if v else None
                return "exited", ("" if v is None else str(v))
        return norm(next(iter(st), "unknown")), ""
    n = norm(st)
    return n, ""


def cmd_ls():
    """TSV: id, state, exit_code, cpu_percent, rss_bytes (menel-cli `ls --json`)."""
    for s in items(json.load(sys.stdin)):
        code = pick(s, "exit_code")
        cpu, rss = pick(s, "cpu_percent"), pick(s, "rss_bytes")
        print("|".join(str(x) for x in (
            pick(s, "id"), norm(pick(s, "state", default="unknown")),
            "" if code is None else code, "" if cpu is None else cpu, "" if rss is None else rss)))


def cmd_attn():
    for a in items(json.load(sys.stdin)):
        if "waitingforinput" not in norm(pick(a, "kind", default="")):
            continue
        if any(pick(a, k) for k in ("resolved", "acked", "acknowledged")):
            continue
        print(f"{pick(a, 'id')}\t{pick(a, 'session')}\t{pick(a, 'age_ms', default=0)}")


def cmd_agents():
    for a in items(json.load(sys.stdin)):
        print(f"{pick(a, 'session')}\t{pick(a, 'kind')}\t{norm(pick(a, 'state', default='?'))}")


def cmd_dumpstats(path):
    """Parses the `dump session=... gaps=N ...` stats line (last one in the file)."""
    text = Path(path).read_text(errors="replace")
    ms = re.findall(r"dump session=\S+ .*", text)
    if not ms:
        print("nostats")
        return 1
    line = ms[-1]
    f = lambda k: (re.search(k + r"=(\S+)", line) or [None, ""])[1]
    ls = f("last_seq")
    print(f"gaps={f('gaps')} last_seq={ls if ls.isdigit() else ''} chunks={f('chunks')} snapshot={f('snapshot')} exited={f('exited')}")
    return 0


def cmd_verify(path):
    raw = Path(path).read_text(errors="replace")
    raw = re.sub(r"\x1b\[\d*;\d*H", "\n", raw)  # cursor-addressed rows -> separate lines
    text = ANSI.sub("", raw).replace("\r", "")
    seqs = [int(m.group(1)) for line in text.split("\n") if (m := SEQ_LINE.match(line))]
    # Loss = a jump forward past the highest seq seen. Going backwards is a replay (ConPTY repaints
    # the visible screen when a TUI toggles the alternate screen), not loss.
    gaps = replays = 0
    top = None
    for x in seqs:
        if top is None or x == top + 1:
            top = x
        elif x > top + 1:
            gaps += 1
            top = x
        else:
            replays += 1
    m = re.search(r"agent-sim done lines=(\d+) prompts=(\d+) last_seq=(\d+)", text)
    out = {"seqs": len(seqs), "first": seqs[0] if seqs else "", "last": seqs[-1] if seqs else "",
           "gaps": gaps, "replays": replays, "summary": int(bool(m))}
    if m:
        out.update(sum_lines=m.group(1), sum_prompts=m.group(2), sum_last=m.group(3))
    print(" ".join(f"{k}={v}" for k, v in out.items()))


def cmd_report(outdir):
    d = Path(outdir)
    rows = [l.rstrip("\n").split("\t", 2) for l in (d / "checks.tsv").read_text().splitlines()]
    failed = sum(1 for r in rows if r[1] == "FAIL")
    lines = ["# M3 soak report", "", f"Result: **{'FAIL' if failed else 'PASS'}** ({failed} failed of {len(rows)} checks)",
             "", "| Check | Status | Detail |", "|---|---|---|"]
    lines += [f"| {r[0]} | {r[1]} | {r[2] if len(r) > 2 else ''} |" for r in rows]
    meta = d / "meta.txt"
    if meta.exists():
        lines += ["", "## Run", "", "```", meta.read_text().rstrip(), "```"]
    res = d / "resources.csv"
    if res.exists():
        by = defaultdict(list)
        for r in csv.DictReader(res.open()):
            by[r["who"]].append(r)
        lines += ["", "## Resources (first -> last sample)", "", "| Who | Samples | RSS first | RSS last | RSS max | CPU% last |", "|---|---|---|---|---|---|"]
        mb = lambda v: f"{float(v) / 1048576:.1f} MB" if v not in ("", None) else "n/a"
        for who, rs in by.items():
            rss = [float(r["rss_bytes"]) for r in rs if r["rss_bytes"]]
            lines.append(f"| {who} | {len(rs)} | {mb(rss[0]) if rss else 'n/a'} | {mb(rss[-1]) if rss else 'n/a'} | {mb(max(rss)) if rss else 'n/a'} | {rs[-1]['cpu_percent'] or 'n/a'} |")
    lat = d / "attention.csv"
    if lat.exists():
        by = defaultdict(list)
        for r in csv.DictReader(lat.open()):
            by[r["session"]].append(float(r["latency_ms"]))
        lines += ["", "## Attention responses", "", "| Session | Handled | Latency avg ms | Latency max ms |", "|---|---|---|---|"]
        for s, v in by.items():
            lines.append(f"| {s} | {len(v)} | {sum(v) / len(v):.0f} | {max(v):.0f} |")
    st = d / "agent-states.ndjson"
    if st.exists():
        seen = defaultdict(set)
        for l in st.read_text().splitlines():
            r = json.loads(l)
            seen[r["session"]].add(r["state"])
        lines += ["", "## Agent states seen", ""] + [f"- {s}: {', '.join(sorted(v))}" for s, v in seen.items()]
    lines += ["", "Raw data: resources.csv, attention.csv, agent-states.ndjson, reconnect.csv, dumps/, host.log, driver.log."]
    (d / "soak-report.md").write_text("\n".join(lines) + "\n")
    return 1 if failed else 0


if __name__ == "__main__":
    c, a = sys.argv[1], sys.argv[2:]
    sys.exit({"ls": cmd_ls, "attn": cmd_attn, "agents": cmd_agents, "dumpstats": cmd_dumpstats,
              "verify": cmd_verify, "report": cmd_report}[c](*a) or 0)
