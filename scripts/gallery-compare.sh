#!/usr/bin/env bash
# Compares two gallery folders (`menel --gallery`) and writes OUT/index.html: changed scenes side
# by side with a difference view, then added, removed and unchanged ones.
# The gallery is deterministic, so a byte comparison is enough to tell a changed scene.
# Usage: scripts/gallery-compare.sh BEFORE AFTER OUT
set -euo pipefail

[ $# -eq 3 ] || { echo "usage: $0 BEFORE AFTER OUT" >&2; exit 2; }
before=$1 after=$2 out=$3
for d in "$before" "$after"; do
  [ -d "$d" ] || { echo "gallery-compare: no folder $d" >&2; exit 2; }
done

mkdir -p "$out/before" "$out/after"
# Only what an earlier run wrote: OUT may be a folder the caller also uses for other files.
rm -f "$out/index.html" "$out"/before/*.png "$out"/after/*.png

changed=() added=() removed=() same=()
while IFS= read -r name; do
  if [ ! -f "$before/$name" ]; then
    added+=("$name")
    cp "$after/$name" "$out/after/"
  elif [ ! -f "$after/$name" ]; then
    removed+=("$name")
    cp "$before/$name" "$out/before/"
  elif cmp -s "$before/$name" "$after/$name"; then
    same+=("$name")
  else
    changed+=("$name")
    cp "$before/$name" "$out/before/"
    cp "$after/$name" "$out/after/"
  fi
done < <({ ls -1 "$before"; ls -1 "$after"; } | grep '\.png$' | sort -u)

# Bash 3 (macOS) treats "${a[@]}" of an empty array as unbound under `set -u`.
count() { echo "$#"; }
n_changed=$(count ${changed[@]+"${changed[@]}"})
n_added=$(count ${added[@]+"${added[@]}"})
n_removed=$(count ${removed[@]+"${removed[@]}"})
n_same=$(count ${same[@]+"${same[@]}"})

esc() { local s=${1//&/&amp;}; s=${s//</&lt;}; echo "${s//>/&gt;}"; }

{
  cat <<EOF
<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><title>Gallery compare</title>
<style>
body{background:#0b0d12;color:#d8dbe2;font:14px/1.5 system-ui,sans-serif;margin:24px}
h1{font-size:18px;margin:0 0 4px}h2{font-size:15px;margin:32px 0 8px}
.meta{color:#8a90a0}.scene{margin:0 0 28px}.scene h3{font:13px ui-monospace,monospace;margin:0 0 6px}
.row{display:grid;grid-template-columns:repeat(3,1fr);gap:12px}
.row.one{grid-template-columns:1fr 2fr}
figure{margin:0}figcaption{color:#8a90a0;font-size:12px;margin-bottom:4px}
img{width:100%;display:block;border:1px solid #2a2f3a}
.diff{position:relative}.diff img+img{position:absolute;inset:0;mix-blend-mode:difference}
ul{font:13px ui-monospace,monospace;columns:3}
</style></head><body>
<h1>Gallery compare</h1>
<p class="meta">Before: $(esc "$before")<br>After: $(esc "$after")<br>
$n_changed changed · $n_added added · $n_removed removed · $n_same unchanged.
In <em>Difference</em>, unchanged pixels are black.</p>
EOF
  if [ "$n_changed" -gt 0 ]; then
    echo "<h2>Changed</h2>"
    for n in "${changed[@]}"; do
      e=$(esc "$n")
      cat <<EOF
<div class="scene"><h3>$e</h3><div class="row">
<figure><figcaption>Before</figcaption><a href="before/$e"><img src="before/$e" loading="lazy"></a></figure>
<figure><figcaption>After</figcaption><a href="after/$e"><img src="after/$e" loading="lazy"></a></figure>
<figure><figcaption>Difference</figcaption><div class="diff"><img src="before/$e" loading="lazy"><img src="after/$e" loading="lazy"></div></figure>
</div></div>
EOF
    done
  fi
  if [ "$n_added" -gt 0 ]; then
    echo "<h2>Added</h2>"
    for n in "${added[@]}"; do
      e=$(esc "$n")
      echo "<div class=\"scene\"><h3>$e</h3><div class=\"row one\"><figure><a href=\"after/$e\"><img src=\"after/$e\" loading=\"lazy\"></a></figure></div></div>"
    done
  fi
  if [ "$n_removed" -gt 0 ]; then
    echo "<h2>Removed</h2>"
    for n in "${removed[@]}"; do
      e=$(esc "$n")
      echo "<div class=\"scene\"><h3>$e</h3><div class=\"row one\"><figure><a href=\"before/$e\"><img src=\"before/$e\" loading=\"lazy\"></a></figure></div></div>"
    done
  fi
  if [ "$n_same" -gt 0 ]; then
    echo "<h2>Unchanged</h2><ul>"
    for n in "${same[@]}"; do echo "<li>$(esc "$n")</li>"; done
    echo "</ul>"
  fi
  echo "</body></html>"
} > "$out/index.html"

echo "gallery: $n_changed changed, $n_added added, $n_removed removed, $n_same unchanged"
for n in ${changed[@]+"${changed[@]}"}; do echo "  changed  $n"; done
for n in ${added[@]+"${added[@]}"}; do echo "  added    $n"; done
for n in ${removed[@]+"${removed[@]}"}; do echo "  removed  $n"; done
echo "$out/index.html"
