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
if [ "$1" = api ] && [ "$5" = GET ]; then echo "$6" >> "$ZEE_FIXTURE/reads"; fi
case "$*" in
 *status*) exit 0;;
 *"POST repos/example/river/issues/7/comments"*) cat > "$ZEE_FIXTURE/reply"; echo '{}';;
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
focus_settings() {
    main=$win
    win=$(timeout 5 xdotool search --sync --onlyvisible --name '^Settings$' | tail -1)
    xdotool windowfocus "$win"
}
done_settings() {
    click_zee 808 532
    win=$main
    xdotool windowfocus "$win"
}
sleep .7
echo "interactive" > "$base/phase"
test ! -e "$base/homes"
test ! -e "$base/checked-claude"
test ! -e "$base/checked-agy"
click_zee 390 665
xdotool key ctrl+Return
xdotool type '   '
xdotool key Return
click_zee 1110 720
xdotool key ctrl+Return
test ! -e "$base/homes"
test ! -e "$base/received"
click_zee 390 665
xdotool key ctrl+a BackSpace
xdotool type --delay 8 'Walk me through this draft'
xdotool key --repeat 5 shift+Left
test ! -e "$base/homes"
touch "$base/fail-check"
click_zee 977 720 # Check Codex without sending
xdotool type 'project'
sleep 1
test ! -e "$base/fail-check"
test ! -e "$base/received"
click_zee 977 720 # Retry the failed check, not the message
click_zee 550 408 # Signed out: open Settings
focus_settings
click_zee 818 120 # Connect in Settings
home=$(head -1 "$base/homes")
test -f "$home/fixture-login"
# Root can write through mode 0500. All ordinary users exercise fallback.
if [[ ! -w "$CODEX_HOME" ]]; then
    [[ "$home" == "$ZEE_DATA"/codex-* ]]
    test "$(stat -c %a "$home")" = 700
    test ! -e "$CODEX_HOME/fixture-login"
fi
done_settings # To chat
touch "$base/slow-check"
xdotool key ctrl+Return
sleep .35
xdotool type '.'
sleep 1
test ! -e "$base/slow-check"
test ! -e "$base/received"
click_zee 630 380 # Decline adding a starter to the edited draft
dialog=$(timeout 5 xdotool search --sync --onlyvisible --name 'Zee .*Review' | tail -1)
xdotool windowfocus "$dialog" key Escape
sleep .35
xdotool windowfocus "$win"
test ! -e "$base/received"
echo "Verified failed check, retry, selection replacement, changed draft and starter cancellation"
agent() {
    if [[ "${2:-}" == keyboard ]]; then
        xdotool key ctrl+shift+a
    else
        click_zee 355 720
    fi
    picker=$(timeout 5 xdotool search --sync --onlyvisible --name '^Choose agent$' | tail -1)
    xdotool windowfocus "$picker" type --delay 10 "$1"
    xdotool key Return
    sleep .35
    xdotool windowfocus "$win"
}
agent claude
agent codex
test ! -e "$base/checked-claude"
click_zee 550 720
picker=$(timeout 5 xdotool search --sync --onlyvisible --name '^Choose model$' | tail -1)
xdotool windowfocus "$picker" key Down Return
dialog=$(timeout 5 xdotool search --sync --onlyvisible --name 'Zee .*Review' | tail -1)
xdotool windowfocus "$dialog" type --delay 10 'fixture-model'
xdotool key Return
sleep .35
xdotool windowfocus "$win"
# Select a model from the active Codex profile without launching another CLI.
echo '{"models":[{"slug":"fixture-cached","visibility":"list"}]}' > "$home/models_cache.json"
click_zee 550 720
picker=$(timeout 5 xdotool search --sync --onlyvisible --name '^Choose model$' | tail -1)
xdotool windowfocus "$picker" type --delay 15 'cached'
xdotool key Return
sleep .35
xdotool windowfocus "$win"
# Reopening the model picker selects the configured model, not the default.
click_zee 550 720
picker=$(timeout 5 xdotool search --sync --onlyvisible --name '^Choose model$' | tail -1)
xdotool windowfocus "$picker" key Return
sleep .35
xdotool windowfocus "$win"
# Reopen the active chat from empty Code with the sidebar auto-hidden.
# The original draft must still reach the fixture after both picker jumps.
xdotool windowsize "$win" 888 620
sleep .4
xdotool windowsize "$win" 1240 800
sleep .4
xdotool key ctrl+2
for _ in {1..50}; do
    if compgen -G "$ZEE_DATA/repo-*/active.json" >/dev/null; then break; fi
    sleep .1
done
active=$(tr -d '"' < "$ZEE_DATA"/repo-*/active.json)
sleep .4
xdotool key ctrl+j
popup=$(timeout 5 xdotool search --sync --onlyvisible --name '^Find chat$' | tail -1)
xdotool windowfocus "$popup" type --delay 12 "${active:24}"
xdotool key Return
sleep .35
xdotool windowfocus "$win"
click_zee 26 22 # Reopen sidebar
# Open a file and change appearance while editing. Neither input should be lost.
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
focus_settings
click_zee 90 85 # General
click_zee 525 180 # Light
click_zee 90 128 # Editor
click_zee 840 96 # larger editor font
python3 - "$ZEE_DATA/settings.json" <<'PYSET'
import json, sys
with open(sys.argv[1]) as f:
    s = json.load(f)
assert s['theme'] == 'Light' and s['editor_size'] == 15, s
PYSET
done_settings
xdotool key ctrl+s
for _ in {1..30}; do
    if grep -q 'from quick open' "$ZEE_DATA"/repo-*/*/src/main.rs; then break; fi
    sleep .1
done
grep -q 'from quick open' "$ZEE_DATA"/repo-*/*/src/main.rs
# Reselect the current chat from freshly saved Code, before Chat has a cached panel.
sleep .3
xdotool key ctrl+j
popup=$(timeout 5 xdotool search --sync --onlyvisible --name '^Find chat$' | tail -1)
xdotool windowfocus "$popup" type --delay 12 'codex active'
xdotool key Return
sleep .35
xdotool windowfocus "$win"
xdotool key ctrl+2
sleep .3
xdotool key ctrl+k
popup=$(timeout 8 xdotool search --sync --onlyvisible --name '^Zee commands$' | tail -1)
xdotool windowfocus "$popup"
xdotool type --delay 15 'go to chat'
sleep .3
xdotool key Return
sleep .45
xdotool windowfocus "$win"
click_zee 1120 725
sleep .8
grep -Fq 'Walk me through this project.' "$base/received"
grep -qx 'fixture-cached' "$base/selected-model"
test "$(sort -u "$base/homes")" = "$home"
test "$(wc -l < "$base/homes")" -eq 5
test ! -e "$base/checked-claude"
test ! -e "$base/checked-agy"
echo "Verified lazy startup, one Codex profile for sign-in and chat, commands, settings, edits and drafts"
grep -q 'I found the entry point' "$ZEE_DATA"/repo-*/*.jsonl
accept_dialog() {
    dialog_id=$(xwininfo -root -tree | awk '!found && /Zee .*Review/ && /[0-9]+x[0-9]+[+]/ { print $1; found=1 }')
    test -n "$dialog_id"
    if (( $# == 0 )); then set -- Tab Return; fi
    xdotool windowfocus "$dialog_id" key "$@"
    sleep .5
    xdotool windowfocus "$win"
}
access() {
    click_zee 815 720
    picker=$(timeout 5 xdotool search --sync --onlyvisible --name '^Agent access$' | tail -1)
    xdotool windowfocus "$picker" key "$@" Return
    sleep .35
    xdotool windowfocus "$win"
}
handoff() {
    click_zee 390 665
    xdotool key ctrl+End
    xdotool type --delay 8 'Please continue'
    agent "$1"
    # Selecting a draft agent never approves a handoff.
    if xdotool search --onlyvisible --name 'Zee .*Review'; then exit 1; fi
    xdotool key ctrl+Return
    sleep .35
    accept_dialog
    sleep .8
    grep -q "$2" "$ZEE_DATA"/repo-*/*.jsonl
}
# A child limits frame must not leave its parent as FLTK's current group.
# Xvfb has no window manager: check the native transient owner and placement.
check_owner() {
    local id=$1
    xprop -id "$id" WM_TRANSIENT_FOR | grep -Fq "$(printf '0x%x' "$win")"
    read -r px py pw ph < <(xdotool getwindowgeometry --shell "$win" | awk -F= '/^(X|Y|WIDTH|HEIGHT)=/{printf "%s ",$2}END{print ""}')
    read -r dx dy dw dh < <(xdotool getwindowgeometry --shell "$id" | awk -F= '/^(X|Y|WIDTH|HEIGHT)=/{printf "%s ",$2}END{print ""}')
    if [[ "$2" == picker ]]; then
        (( dw == 400 && dx <= px + 355 && dx + dw > px + 355 && dy + dh < py + 720 && dy + dh > py + 670 ))
    else
        (( dx == px + (pw - dw) / 2 && dy == py + (ph - dh) / 2 ))
    fi
}
click_zee 390 665
xdotool type 'Keep this draft'
for dismiss in escape outside; do
    click_zee 950 782
    if [[ "$dismiss" == escape ]]; then xdotool key Escape; else click_zee 390 665; fi
    click_zee 355 720
    picker=$(timeout 5 xdotool search --sync --onlyvisible --name '^Choose agent$' | tail -1)
    check_owner "$picker" picker
    xdotool windowfocus "$picker" type --delay 15 Claude
    xdotool key Return
    sleep .35
    if xdotool search --onlyvisible --name '^Choose agent$|Zee .*Review'; then exit 1; fi
    xdotool windowfocus "$win" key ctrl+Return
    review=$(timeout 5 xdotool search --sync --onlyvisible --name 'Zee .*Review' | tail -1)
    check_owner "$review" review
    accept_dialog Escape
    test ! -e "$base/checked-claude"
    grep -q '"provider":"Codex"' "$ZEE_DATA"/repo-*/*.chat
    agent codex
done
click_zee 390 665
xdotool key ctrl+a BackSpace
echo "Verified limits dismissal, picker typing and Send-only handoff review"
handoff claude 'handoff received by Claude'
handoff antigravity 'handoff received by Google'
test "$(grep -c 'Please continue' "$ZEE_DATA"/repo-*/*.jsonl)" -eq 2
test "$(git -C "$root" worktree list | wc -l)" -eq 2
test ! -f "$base/checked-opencode"
handoff opencode 'OpenCode received'
test ! -e "$base/native.pid"
grep -q 'handoff received by Google' "$base/native-prompt"
grep -q 'handoff received by Claude' "$base/native-prompt"
grep -q 'found the entry point' "$base/native-prompt"
# Exercise one-time permissions through the native confirmation dialog.
access Down Down
click_zee 390 665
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
access Up
# Toggle live activity while the agent is working. The worktree, pending
# draft and shared context must survive, with private events excluded.
click_zee 390 665
xdotool type --delay 6 'live activity'
xdotool key ctrl+Return
for _ in {1..80}; do
    if grep -q 'live activity' "$base/native-prompt"; then break; fi
    sleep .1
done
grep -q 'live activity' "$base/native-prompt"
click_zee 509 570
click_zee 390 665
xdotool type --delay 6 'keep my draft '
click_zee 509 570
for _ in {1..80}; do
    if [[ ! -e "$base/native.pid" ]]; then break; fi
    sleep .1
done
test ! -e "$base/native.pid"
test "$(grep -c 'OpenCode received' "$ZEE_DATA"/repo-*/*.jsonl)" = 3
handoff codex 'I found the entry point'
grep -q 'keep my draft' "$base/received"
if grep -Eq 'private|unrelated|session[.]reasoning' "$base/received"; then exit 1; fi
echo "Verified live activity, next draft and private event filtering"
grep -q 'OpenCode received' "$base/received"
test "$(git -C "$root" worktree list|wc -l)" = 2
echo "Verified four agent handoffs, draft continuity, permission approval and Eco shutdown"
# Reproduce trying to switch or submit during a live turn. No blocking
# alert should appear, and Stop must keep the new draft intact.
touch "$base/stall-next"
click_zee 390 665
xdotool type --delay 5 'deliberately interrupted'
xdotool key ctrl+Return
for _ in {1..80}; do
    if [[ -f "$base/streaming" ]]; then break; fi
    sleep .1
done
test -f "$base/streaming"
click_zee 390 665
xdotool type --delay 5 'second pending draft'
xdotool key ctrl+Return
agent claude keyboard
xdotool key ctrl+Return
click_zee 1120 725 # Send is disabled, not Stop.
test "$(grep -c 'second pending draft' "$ZEE_DATA"/repo-*/*.jsonl)" = 0
grep -q '"provider":"Codex"' "$ZEE_DATA"/repo-*/*.chat
click_zee 1092 545 # Stop on the live Codex reply
for _ in {1..80}; do
    if grep -q 'Turn interrupted' "$ZEE_DATA"/repo-*/*.jsonl; then break; fi
    sleep .1
done
grep -q 'Turn interrupted' "$ZEE_DATA"/repo-*/*.jsonl
sleep .35
xdotool key ctrl+Return
sleep .35
accept_dialog Escape
grep -q '"provider":"Codex"' "$ZEE_DATA"/repo-*/*.chat
agent codex
xdotool key ctrl+Return
for _ in {1..80}; do
    if grep -q 'second pending draft' "$base/received"; then break; fi
    sleep .1
done
sleep .4
test "$(tail -1 "$base/received")" = 'second pending draft'
grep -qx 'fixture-cached' "$base/selected-model"
if grep -q 'incomplete fragment' "$base/received"; then exit 1; fi
echo "Verified busy input, interruption, draft recovery and context after Stop"
echo streaming > "$base/phase"
touch "$base/burst-next"
click_zee 390 665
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
echo retry > "$base/phase"
touch "$base/quota-next"
xdotool key ctrl+Return
sleep .8
grep -q 'Typed during streaming' "$base/received"
test ! -e "$base/quota-next"
click_zee 1080 545 # Retry the interrupted turn, not a pending draft.
accept_dialog Escape
test "$(grep -c 'Typed during streaming' "$ZEE_DATA"/repo-*/*.jsonl)" -eq 1
click_zee 1080 545
accept_dialog
sleep .8
test "$(grep -c 'Typed during streaming' "$ZEE_DATA"/repo-*/*.jsonl)" -eq 2
echo "Verified model selection, burst typing, quota failure and retry"
access Up
click_zee 390 665
xdotool type 'Inspect only'
xdotool key ctrl+Return
sleep .8
grep -q '^Restricted:' "$base/received"
access Down Down
click_zee 390 665
xdotool type 'Ask before commands'
xdotool key ctrl+Return
sleep .35
accept_dialog
accept_dialog Return # Safe initial focus must deny, never grant.
test -e "$base/declined"
grep -q '^Full Access:' "$base/received"
access Up
echo "Verified Restricted and Full Access, cancelled send, allowed and declined actions"
click_zee 563 22 # Code
click_zee 26 130 # parent
click_zee 70 162 # src/
click_zee 70 162 # main.rs
xdotool key ctrl+End
xdotool type --delay 8 '// modified'
click_zee 222 22 # Hide the sidebar without dropping the edit
click_zee 26 22 # Restore it
! grep -q modified "$ZEE_DATA"/repo-*/*/src/main.rs
xdotool key ctrl+s
sleep .4
grep -q modified "$ZEE_DATA"/repo-*/*/src/main.rs
git -C "$root" diff --exit-code
click_zee 653 22 # Changes
click_zee 555 728
xdotool key ctrl+a
xdotool type 'Review the saved edit'
xdotool key ctrl+n # New chat must not silently discard a commit draft
sleep .35
accept_dialog Escape
test "$(git -C "$root" worktree list | wc -l)" -eq 2
click_zee 320 690 # Review just the included paths
click_zee 80 130 # First path in the shared rail
click_zee 1158 98 # Open in Code
xdotool key ctrl+3
sleep .4
click_zee 1158 740
accept_dialog Escape
test "$(git -C "$ZEE_DATA"/repo-*/*/src rev-list --count HEAD)" -eq 1
click_zee 1158 740
dialog_id=$(xdotool search --onlyvisible --name 'Zee .*Review' | tail -1)
xdotool windowfocus "$dialog_id" key ctrl+End
xdotool type ' after review'
worktree=$(dirname "$(echo "$ZEE_DATA"/repo-*/*/src)")
echo new > "$worktree/new.txt"
accept_dialog Return
test "$(git -C "$worktree" rev-list --count HEAD)" -eq 1
git -C "$worktree" diff --cached --exit-code
click_zee 1212 62 # Refresh, keeping the confirmation edit
click_zee 1158 740
echo ' // later edit' >> "$worktree/src/main.rs"
accept_dialog Return
test "$(git -C "$worktree" rev-list --count HEAD)" -eq 1
git -C "$worktree" diff --cached --exit-code
click_zee 1212 62
click_zee 1158 740
accept_dialog Return
sleep .8
test "$(git -C "$ZEE_DATA"/repo-*/*/src rev-list --count HEAD)" -eq 2
test "$(git -C "$worktree" log -1 --format=%s)" = 'Review the saved edit after review'
git -C "$worktree" show HEAD:src/main.rs | grep -q 'later edit'
git -C "$worktree" show HEAD:new.txt | grep -qx new
click_zee 743 22 # GitHub
sleep .5
click_zee 78 160
sleep .45
test -s "$base/request"
# A quick return reuses both the list and selected issue. Refresh bypasses it.
reads=$(wc -l < "$base/reads")
click_zee 563 22
click_zee 743 22
test "$(wc -l < "$base/reads")" -eq "$reads"
click_zee 1179 62
# The detail request starts only after the list response arrives.
for _ in {1..50}; do
    if test "$(wc -l < "$base/reads")" -ge "$((reads + 2))"; then break; fi
    sleep .1
done
test "$(wc -l < "$base/reads")" -eq "$((reads + 2))"
tail -1 "$base/reads" | grep -qx 'repos/example/river/issues/7'
# A draft belongs to its thread, survives refresh and is never posted on cancel.
click_zee 714 734
xdotool type 'Fixture reply'
click_zee 78 184
click_zee 78 160
click_zee 1179 62
click_zee 1199 733
accept_dialog Escape
test ! -e "$base/reply"
click_zee 1199 733
accept_dialog
grep -q 'Fixture reply' "$base/reply"
click_zee 473 22 # Chat
xdotool windowsize "$win" 960 620
sleep .5
xdotool windowsize "$win" 1240 800
sleep .5
# Switch between editor and chat repeatedly. The loaded file and widget
# buffers should be reused and the process should stabilize after warmup.
echo "tab-switching" > "$base/phase"
for i in $(seq 1 40); do
    xdotool mousemove --window "$win" 563 22 click --delay 5 1 mousemove --window "$win" 473 22 click --delay 5 1
    sleep .06
    if (( i == 10 )); then before=$(awk '/VmRSS:/{print $2}' "/proc/$pid/status"); fi
done
after=$(awk '/VmRSS:/{print $2}' "/proc/$pid/status")
echo "Resident memory after 10 and 40 round trips in KiB: $before $after"
test "$after" -lt "$((before + 2048))"
echo "merge" > "$base/phase"
click_zee 653 22 # Changes
click_zee 1135 740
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
click_zee 390 665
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
click_zee 390 665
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
        assert row["counts"] == {"context":5312, "window":32000, "output":186, "model":"fixture-cached"}
PY
echo "Verified per-reply counts survive restart and stay out of prompts"
# Only remember the selected chat after its journal loads successfully.
state=$(dirname "$ZEE_DATA"/repo-*/active.json)
id=$(tr -d '"' < "$state/active.json")
log="$state/$id.jsonl"
cp "$log" "$base/intact"
xdotool key ctrl+n
for _ in {1..60}; do
    if ! grep -q "$id" "$state/active.json"; then break; fi
    sleep .1
done
other=$(tr -d '"' < "$state/active.json")
test "$other" != "$id"
for route in sidebar picker; do
    echo 'damaged' > "$log"
    click_zee 80 198
    grep -q "$other" "$state/active.json"
    click_zee 390 665
    xdotool type 'keep this draft'
    click_zee 80 198
    grep -q "$other" "$state/active.json"
    grep -qx damaged "$log"
    cp "$base/intact" "$log"
    if [[ $route == sidebar ]]; then
        click_zee 80 198
    else
        xdotool key ctrl+j
        popup=$(timeout 5 xdotool search --sync --onlyvisible --name '^Find chat$' | tail -1)
        xdotool windowfocus "$popup" type --delay 12 "${id:24}"
        xdotool key Return
        sleep .35
        xdotool windowfocus "$win"
    fi
    grep -q "$id" "$state/active.json"
    cmp "$base/intact" "$log"
    click_zee 80 170
    accept_dialog Escape # The draft must still require confirmation.
    click_zee 390 665
    xdotool key ctrl+a BackSpace
    click_zee 80 170
    grep -q "$other" "$state/active.json"
done
echo "Verified retrying the selected chat from the sidebar and Find chat"
kill "$pid"
wait "$pid" || true
pid=""
bash scripts/projects.sh
