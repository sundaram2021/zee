#!/usr/bin/env bash
# Run on an isolated 1600x1050 X display at 1x scale.
set -euo pipefail
base=$(mktemp -d)
export ZEE_DATA="$base/state with spaces"
export CODEX_HOME="$base/original"
mkdir -m 500 "$CODEX_HOME"
export GTK_THEME=Adwaita:dark
root="$base/river"
cleanup() {
    if [[ -n "${meter:-}" ]]; then kill "$meter" 2>/dev/null || true; fi
    if [[ -n "$pid" ]]; then kill "$pid" 2>/dev/null || true; fi
    chmod 700 "$CODEX_HOME"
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
cat >"$base/bin/x-terminal-emulator" <<'SH'
#!/bin/sh
test "$1" = "-e" || exit 1
shift
exec "$@"
SH
cp scripts/codex_fixture.py "$base/bin/codex"
cat >"$base/bin/gh" <<'SH'
#!/bin/sh
case "$*" in
 *status*) exit 0;;
 *issues\?*) echo '[{"number":7,"title":"Add a CLI flag","labels":[{"name":"enhancement"}],"comments":0},{"number":9,"title":"Fix empty output","labels":[],"comments":0,"pull_request":{}}]';;
 *) echo seen > "$ZEE_FIXTURE/request";echo '{"number":7,"title":"Add a CLI flag","body":"Add a --help flag to River.","comments":0,"user":{"login":"tester"}}';;
esac
SH
cat > "$base/bin/claude" <<'C'
#!/bin/sh
set -eu
if test "$1" = auth; then touch "$ZEE_FIXTURE/checked-claude"; exit 0;fi
grep -q 'found the entry point'
echo '{"type":"result","is_error":false,"subtype":"success","result":"handoff received by Claude"}'
C
cat > "$base/bin/agy" <<'C'
#!/bin/sh
set -eu
if test "$1" = login; then touch "$ZEE_FIXTURE/checked-agy"; exit 0;fi
cat > "$ZEE_FIXTURE/google"
grep -q 'handoff received by Claude' "$ZEE_FIXTURE/google"
grep -q 'found the entry point' "$ZEE_FIXTURE/google"
echo '{"event":"result","result":{"status":"SUCCESS","response":"handoff received by Google"}}'
C
cp scripts/opencode_fixture.py "$base/bin/opencode"
chmod +x "$base"/bin/*
target/release/zee "$root" &
pid=$!
echo "startup" > "$base/phase"
python3 scripts/meter_linux.py "$pid" "$base/phase" &
meter=$!
win=$(timeout 12 xdotool search --sync --onlyvisible --name '^Zee$' | tail -1)
xdotool windowfocus "$win"
click_zee() { xdotool mousemove --window "$win" "$1" "$2" click 1; sleep .35; }
sleep .7
echo "interactive" > "$base/phase"
test ! -e "$base/homes"
test ! -e "$base/checked-claude"
test ! -e "$base/checked-agy"
click_zee 830 637 # Open workspace before signing in
click_zee 342 650
xdotool type --delay 8 'Walk me through this project.'
test ! -e "$base/homes"
click_zee 1100 100 # Check Codex from the empty chat
click_zee 950 391 # Connect in Settings
home=$(head -1 "$base/homes")
test -f "$home/fixture-login"
# Root can write through mode 0500. All ordinary users exercise fallback.
if [[ ! -w "$CODEX_HOME" ]]; then
    [[ "$home" == "$ZEE_DATA"/codex-* ]]
    test "$(stat -c %a "$home")" = 700
    test ! -e "$CODEX_HOME/fixture-login"
fi
click_zee 950 391 # Check again
click_zee 285 133 # To chat
test ! -e "$base/received"
click_zee 459 720
click_zee 327 720
test ! -e "$base/checked-claude"
click_zee 431 684
picker=$(timeout 5 xdotool search --sync --onlyvisible --name '^Choose model$' | tail -1)
xdotool windowfocus "$picker" key Down Return
dialog=$(timeout 5 xdotool search --sync --onlyvisible --name 'Zee .*Review' | tail -1)
xdotool windowfocus "$dialog" type --delay 10 'fixture-model'
xdotool key Return
sleep .35
xdotool windowfocus "$win"
# Select a model from the active Codex profile without launching another CLI.
echo '{"models":[{"slug":"fixture-cached","visibility":"list"}]}' > "$home/models_cache.json"
click_zee 431 684
picker=$(timeout 5 xdotool search --sync --onlyvisible --name '^Choose model$' | tail -1)
xdotool windowfocus "$picker" type --delay 15 'cached'
xdotool key Return
sleep .35
xdotool windowfocus "$win"
# Reopening the model picker selects the configured model, not the default.
click_zee 431 684
picker=$(timeout 5 xdotool search --sync --onlyvisible --name '^Choose model$' | tail -1)
xdotool windowfocus "$picker" key Return
sleep .35
xdotool windowfocus "$win"
# Create the first checkout from an unsent draft, open a file and change
# appearance while editing. Neither input should be lost.
xdotool key ctrl+p
popup=$(timeout 8 xdotool search --sync --onlyvisible --name '^Open file$' | tail -1)
xdotool windowfocus "$popup"
xdotool type --delay 15 'main'
sleep .3
xdotool key Return
sleep .9
xdotool windowfocus "$win"
xdotool key ctrl+End
xdotool type --delay 8 '// from quick open'
xdotool key ctrl+comma
sleep .4
click_zee 730 230 # Light
click_zee 973 317 # larger editor font
python3 - "$ZEE_DATA/settings.json" <<'PYSET'
import json, sys
with open(sys.argv[1]) as f:
    s = json.load(f)
assert s['theme'] == 'Light' and s['editor_size'] == 16, s
PYSET
click_zee 285 133
xdotool key ctrl+s
for _ in {1..30}; do
    if grep -q 'from quick open' "$ZEE_DATA"/repo-*/*/src/main.rs; then break; fi
    sleep .1
done
grep -q 'from quick open' "$ZEE_DATA"/repo-*/*/src/main.rs
xdotool key ctrl+k
popup=$(timeout 8 xdotool search --sync --onlyvisible --name '^Zee commands$' | tail -1)
xdotool windowfocus "$popup"
xdotool type --delay 15 'go to chat'
sleep .3
xdotool key Return
sleep .45
xdotool windowfocus "$win"
# Jump back from Code via chat search without discarding the current draft.
xdotool key ctrl+2
sleep .3
xdotool key ctrl+j
popup=$(timeout 5 xdotool search --sync --onlyvisible --name '^Find chat$' | tail -1)
xdotool windowfocus "$popup" type --delay 12 'codex active'
xdotool key Return
sleep .35
xdotool windowfocus "$win"
click_zee 1120 725
sleep .8
grep -q 'Walk me through' "$base/received"
grep -qx 'fixture-cached' "$base/selected-model"
test "$(sort -u "$base/homes")" = "$home"
test "$(wc -l < "$base/homes")" -eq 4
test ! -e "$base/checked-claude"
test ! -e "$base/checked-agy"
echo "Verified lazy startup, one Codex profile for sign-in and chat, commands, settings, edits and drafts"
grep -q 'I found the entry point' "$ZEE_DATA"/repo-*/*.jsonl
accept_dialog() {
    dialog_id=$(xwininfo -root -tree | awk '/Zee .*Review/ && /[0-9]+x[0-9]+[+]/ { print $1; exit }')
    test -n "$dialog_id"
    xdotool windowfocus "$dialog_id" key "${1:-Return}"
    sleep .5
    xdotool windowfocus "$win"
}
access() {
    click_zee 621 684
    picker=$(timeout 5 xdotool search --sync --onlyvisible --name '^Agent access$' | tail -1)
    xdotool windowfocus "$picker" key "$@" Return
    sleep .35
    xdotool windowfocus "$win"
}
handoff() {
    click_zee 340 650
    xdotool type --delay 8 'Please continue'
    click_zee "$1" 720
    accept_dialog
    xdotool key ctrl+Return
    sleep .8
    grep -q "$2" "$ZEE_DATA"/repo-*/*.jsonl
}
handoff 459 'handoff received by Claude'
handoff 590 'handoff received by Google'
test "$(grep -c 'Please continue' "$ZEE_DATA"/repo-*/*.jsonl)" -eq 2
test "$(git -C "$root" worktree list | wc -l)" -eq 2
test ! -f "$base/checked-opencode"
handoff 717 'OpenCode received'
test ! -e "$base/native.pid"
grep -q 'handoff received by Google' "$base/native-prompt"
grep -q 'handoff received by Claude' "$base/native-prompt"
grep -q 'found the entry point' "$base/native-prompt"
# Exercise one-time permissions through the native confirmation dialog.
access Down Down
click_zee 340 650
xdotool type --delay 8 'approve'
xdotool key ctrl+Return
sleep .35
accept_dialog Escape
grep -q '^Default:' "$base/native-prompt"
xdotool key ctrl+Return
sleep .35
accept_dialog
grep -q '^Full Access:' "$base/native-prompt"
sleep .8
accept_dialog
sleep .4
test "$(grep -c 'OpenCode received' "$ZEE_DATA"/repo-*/*.jsonl)" = 2
test ! -e "$base/native.pid"
access Down
# Toggle live activity while the agent is working. The worktree, pending
# draft and shared context must survive, with private events excluded.
click_zee 340 650
xdotool type --delay 6 'live activity'
xdotool key ctrl+Return
for _ in {1..80}; do
    if grep -q 'live activity' "$base/native-prompt"; then break; fi
    sleep .1
done
grep -q 'live activity' "$base/native-prompt"
click_zee 509 463
click_zee 345 650
xdotool type --delay 6 'keep my draft '
click_zee 509 463
for _ in {1..80}; do
    if [[ ! -e "$base/native.pid" ]]; then break; fi
    sleep .1
done
test ! -e "$base/native.pid"
test "$(grep -c 'OpenCode received' "$ZEE_DATA"/repo-*/*.jsonl)" = 3
handoff 327 'I found the entry point'
grep -q 'keep my draft' "$base/received"
if grep -Eq 'private|unrelated|session[.]reasoning' "$base/received"; then exit 1; fi
echo "Verified live activity, next draft and private event filtering"
grep -q 'OpenCode received' "$base/received"
test "$(git -C "$root" worktree list|wc -l)" = 2
echo "Verified four agent handoffs, draft continuity, permission approval and Eco shutdown"
# Reproduce trying to switch or submit during a live turn. No blocking
# alert should appear, and Stop must keep the new draft intact.
touch "$base/stall-next"
click_zee 340 650
xdotool type --delay 5 'deliberately interrupted'
xdotool key ctrl+Return
for _ in {1..80}; do
    if [[ -f "$base/streaming" ]]; then break; fi
    sleep .1
done
test -f "$base/streaming"
click_zee 340 650
xdotool type --delay 5 'second pending draft'
xdotool key ctrl+Return
click_zee 459 720
click_zee 1120 725
for _ in {1..80}; do
    if grep -q 'Turn interrupted' "$ZEE_DATA"/repo-*/*.jsonl; then break; fi
    sleep .1
done
grep -q 'Turn interrupted' "$ZEE_DATA"/repo-*/*.jsonl
sleep .35
xdotool key ctrl+Return
for _ in {1..80}; do
    if grep -q 'second pending draft' "$base/received"; then break; fi
    sleep .1
done
sleep .4
grep -q 'second pending draft' "$base/received"
if grep -q 'incomplete fragment' "$base/received"; then exit 1; fi
echo "Verified busy input, interruption, draft recovery and context after Stop"
touch "$base/burst-next"
click_zee 340 650
xdotool type --delay 5 'Stream a long answer'
xdotool key ctrl+Return
for _ in {1..80}; do
    if [[ -f "$base/burst" ]]; then break; fi
    sleep .1
done
test -f "$base/burst"
xdotool type --delay 5 'Typed during streaming'
for _ in {1..80}; do
    if grep -q 'xxxxx done' "$ZEE_DATA"/repo-*/*.jsonl; then break; fi
    sleep .1
done
grep -q 'xxxxx done' "$ZEE_DATA"/repo-*/*.jsonl
sleep .35
touch "$base/quota-next"
xdotool key ctrl+Return
sleep .8
grep -q 'Typed during streaming' "$base/received"
test ! -e "$base/quota-next"
xdotool key ctrl+Return
sleep .8
test "$(grep -c 'Typed during streaming' "$ZEE_DATA"/repo-*/*.jsonl)" -eq 2
echo "Verified model selection, burst typing, quota failure and retry"
access
click_zee 340 650
xdotool type 'Inspect only'
xdotool key ctrl+Return
sleep .8
grep -q '^Restricted:' "$base/received"
access Down Down
click_zee 340 650
xdotool type 'Ask before commands'
xdotool key ctrl+Return
sleep .35
accept_dialog
accept_dialog Escape
test -e "$base/declined"
grep -q '^Full Access:' "$base/received"
access Down
echo "Verified Restricted and Full Access, cancelled send, allowed and declined actions"
click_zee 387 32
click_zee 279 139 # parent
click_zee 279 139 # src/
click_zee 297 155
xdotool key ctrl+End
xdotool type --delay 8 '// modified'
xdotool key ctrl+s
sleep .4
grep -q modified "$ZEE_DATA"/repo-*/*/src/main.rs
git -C "$root" diff --exit-code
click_zee 480 35
click_zee 306 728
accept_dialog
sleep .8
test "$(git -C "$ZEE_DATA"/repo-*/*/src rev-list --count HEAD)" -eq 2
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
echo "tab-switching" > "$base/phase"
for i in $(seq 1 40); do
    xdotool mousemove --window "$win" 386 32 click --delay 5 1 mousemove --window "$win" 279 32 click --delay 5 1
    sleep .06
    if (( i == 10 )); then before=$(awk '/VmRSS:/{print $2}' "/proc/$pid/status"); fi
done
after=$(awk '/VmRSS:/{print $2}' "/proc/$pid/status")
echo "Resident memory after 10 and 40 round trips in KiB: $before $after"
test "$after" -lt "$((before + 2048))"
echo "merge" > "$base/phase"
click_zee 480 35
click_zee 1135 728
accept_dialog
sleep .8
grep -q modified "$root/src/main.rs"
grep -q '"done":true' "$ZEE_DATA"/repo-*/*.chat
test "$(git -C "$root" worktree list | wc -l)" -eq 1
echo "Verified local Git commit, merge, archive and worktree removal"
echo "idle" > "$base/phase"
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
echo end > "$base/phase"
wait "$meter"
meter=""
kill "$pid"
wait "$pid" || true
pid=""
# Reopen the same profile after selecting Full Access. A fresh message must
# use the read-only sandbox without needing to change anything in the UI.
reopen() {
    target/release/zee &
    pid=$!
    win=$(timeout 12 xdotool search --sync --onlyvisible --name '^Zee$' | tail -1)
    xdotool windowfocus "$win"
    sleep .8
}
reopen
access Down Down
grep -q '"Full"' "$ZEE_DATA/settings.json"
kill "$pid"
wait "$pid" || true
reopen
rm -f "$base/received"
click_zee 340 650
xdotool type 'Inspect after restart'
xdotool key ctrl+Return
for _ in {1..60}; do
    if test -s "$base/received"; then break; fi
    sleep .1
done
grep -q '^Restricted:' "$base/received"
grep -q 'Inspect after restart' "$base/received"
grep -qx 'fixture-cached' "$base/selected-model"
echo "Verified restart drops Full Access"
sleep .8
kill "$pid"
wait "$pid" || true
reopen
click_zee 340 650
xdotool type 'Continue after restoring usage'
xdotool key ctrl+Return
sleep .8
grep -q 'Continue after restoring usage' "$base/received"
grep -q 'I found the entry point' "$base/received"
if grep -q '"counts"' "$base/received"; then exit 1; fi
python3 - "$ZEE_DATA" <<'PY'
import json, pathlib, sys
logs = pathlib.Path(sys.argv[1]).glob("repo-*/*.jsonl")
def messages(path):
    return [json.loads(line) for line in path.read_text().splitlines()]
rows = next(chat for chat in map(messages, logs)
            if chat and chat[0]["text"].startswith("Inspect after restart"))
assert len(rows) == 4
for row in rows:
    if row["role"] == "You":
        assert "counts" not in row
    else:
        assert row["counts"] == {"context":5312, "window":32000, "output":186}
PY
echo "Verified per-reply counts survive restart and stay out of prompts"
kill "$pid"
wait "$pid" || true
pid=""
bash scripts/projects.sh
