#!/usr/bin/env bash
# Run on an isolated 1600x1050 X display at 1x scale.
set -euo pipefail
base=$(mktemp -d)
export ZEE_DATA="$base/state"
root="$base/river"
cleanup() {
    if [[ -n "$pid" ]]; then kill "$pid" 2>/dev/null || true; fi
    rm -rf "$base"
}
pid=""
trap cleanup EXIT
mkdir -p "$root/src" "$base/bin"
git init -q -b main "$root"
git -C "$root" config user.name "Zee Test"
git -C "$root" config user.email "zee@example.invalid"
git -C "$root" remote add origin https://github.com/example/river.git
printf 'fn main() {\n    println!("Hello, river!");\n}\n' > "$root/src/main.rs"
echo '# River' > "$root/README.md"
git -C "$root" add .
git -C "$root" commit -qm init
export PATH="$base/bin:$PATH"
export ZEE_FIXTURE="$base"
cat >"$base/bin/codex" <<'SH'
#!/bin/sh
if [ "$1" = login ]; then exit 0; fi
cat > "$ZEE_FIXTURE/received"
echo '{"type":"item.completed","item":{"type":"agent_message","text":"I found the entry point in src/main.rs. The program currently prints a greeting."}}'
echo '{"type":"turn.completed"}'
SH
cat >"$base/bin/gh" <<'SH'
#!/bin/sh
case "$*" in
 *status*) exit 0;;
 *issues\?*) echo '[{"number":7,"title":"Add a CLI flag","labels":[{"name":"enhancement"}],"comments":0},{"number":9,"title":"Fix empty output","labels":[],"comments":0,"pull_request":{}}]';;
 *) echo seen > "$ZEE_FIXTURE/request";echo '{"number":7,"title":"Add a CLI flag","body":"Add a --help flag to River.","comments":0,"user":{"login":"tester"}}';;
esac
SH
printf '#!/bin/sh\nexit 1\n' > "$base/bin/claude"
cp "$base/bin/claude" "$base/bin/agy"
chmod +x "$base"/bin/*
target/release/zee "$root" &
pid=$!
win=$(timeout 12 xdotool search --sync --onlyvisible --name '^Zee$' | tail -1)
xdotool windowfocus "$win"
click_zee() { xdotool mousemove --window "$win" "$1" "$2" click 1; sleep .35; }
sleep .7
click_zee 830 615
click_zee 70 133
click_zee 342 650
xdotool type --delay 8 'Walk me through this project.'
click_zee 1160 725
sleep .8
grep -q 'Walk me through' "$base/received"
grep -q 'I found the entry point' "$ZEE_DATA"/repo-*/*.jsonl
click_zee 387 32
click_zee 279 139
click_zee 297 155
xdotool key ctrl+End
xdotool type --delay 8 '// modified'
xdotool key ctrl+s
sleep .4
grep -q modified "$ZEE_DATA"/repo-*/*/src/main.rs
git -C "$root" diff --exit-code
click_zee 480 35
click_zee 570 31
sleep .5
click_zee 282 179
sleep .45
test -s "$base/request"
click_zee 273 29
xdotool windowsize "$win" 960 620
sleep .5
xdotool windowsize "$win" 1240 800
sleep .5
# Switch between editor and chat repeatedly. The loaded file and widget
# buffers should be reused and the process should stabilize after warmup.
for i in $(seq 1 40); do
    xdotool mousemove --window "$win" 386 32 click --delay 5 1 mousemove --window "$win" 279 32 click --delay 5 1
    sleep .06
    if (( i == 10 )); then before=$(awk '/VmRSS:/{print $2}' "/proc/$pid/status"); fi
done
after=$(awk '/VmRSS:/{print $2}' "/proc/$pid/status")
echo "Resident memory after 10 and 40 round trips in KiB: $before $after"
test "$after" -lt "$((before + 2048))"
python3 - "$pid" <<'PY'
import sys, time, os
from pathlib import Path
p = Path('/proc') / sys.argv[1]
def ticks():
    return sum(map(int, (p / 'stat').read_text().split()[13:15]))
start = ticks()
time.sleep(8)
cpu = 100 * (ticks() - start) / (8 * os.sysconf('SC_CLK_TCK'))
print("Idle CPU over 8 s (Zee alone): %.3f%%" % cpu)
print("\n".join(line for line in (p / 'status').read_text().splitlines() if line.startswith(('VmRSS','VmHWM','Threads'))))
assert cpu < 5, "unexpected idle CPU"
PY
kill -0 "$pid"
