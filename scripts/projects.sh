#!/usr/bin/env bash
# Isolated display at 1600x1050. Run together with smoke.sh.
set -euo pipefail
base=$(mktemp -d)
export ZEE_DATA="$base/zee data"
export GTK_THEME=Adwaita:dark
pid=""
stop() {
    if [[ -n "$pid" ]]; then kill "$pid" 2>/dev/null || true; wait "$pid" || true; pid=""; fi
}
trap 'stop; rm -rf "$base"' EXIT
mkdir "$base/tools"
export PATH="$base/tools:$PATH"
export HOME="$base"
git config --global user.name Fixture
git config --global user.email fixture@example.invalid
printf '#!/bin/sh\nexit 1\n' >"$base/tools/gh"
chmod +x "$base/tools/gh"
start() {
    target/release/zee "$@" &
    pid=$!
    win=$(timeout 12 xdotool search --sync --onlyvisible --name '^Zee$'|tail -1)
    xdotool windowfocus "$win"
    sleep .7
}
click() { xdotool mousemove --window "$win" "$1" "$2" click 1; sleep .35; }
accept() {
    dlg=$(xwininfo -root -tree | awk '/Zee .*Review/ && /[0-9]+x[0-9]+[+]/ {print $1;exit}')
    test -n "$dlg"
    xdotool windowfocus "$dlg" key Tab Return
    sleep .55
    xdotool windowfocus "$win"
}
start --new "Quiet project" "$base"
root="$base/Quiet project"
test -d "$root"
test ! -e "$root/.git"
click 190 98 # New file
dlg=$(xwininfo -root -tree | awk '/Zee .*Review/ && /[0-9]+x[0-9]+[+]/ {print $1;exit}')
xdotool windowfocus "$dlg"
xdotool type --delay 10 'hello.txt'
xdotool key Return
sleep .4
xdotool windowfocus "$win"
click 698 241
xdotool type --delay 10 'local work stays here'
# Return through a rebuilt Code panel with an unsaved selection.
xdotool key ctrl+f
sleep .2
xdotool type --delay 10 'stays'
xdotool key --delay 180 Return Escape ctrl+4 ctrl+2
sleep .25
xdotool type --delay 10 'remains'
xdotool key ctrl+s
sleep .35
grep -qx "local work remains here" "$root/hello.txt"
test ! -e "$root/.git"
stop
echo 'excluded fixture' > "$root/.env"
start "$root"
xdotool key ctrl+n
sleep .35
accept
review=$(timeout 8 xdotool search --sync --onlyvisible --name '^First local commit$'|tail -1)
xdotool windowfocus "$review"
xdotool key Tab Return
sleep .9
xdotool windowfocus "$win"
test "$(git -C "$root" ls-files)" = hello.txt
tree=$(realpath "$ZEE_DATA"/repo-*/*/hello.txt)
grep -q 'local work' "$tree"
test ! -e "$(dirname "$tree")/.env"
echo "Verified local editing, first commit review and isolated worktree"
main=$win
focus_settings() {
    win=$(timeout 5 xdotool search --sync --onlyvisible --name '^Settings$' | tail -1)
    xdotool windowfocus "$win"
}
# Opt in on an otherwise idle Linux desktop. Compare against a warmed-up
# process to distinguish bounded font caches from leaks on every repaint.
if [[ "${ZEE_STRESS_SETTINGS:-0}" = 1 ]]; then
    for ((i=1; i<=150; i++)); do
        xdotool key --delay 7 ctrl+comma
        sleep .055
        focus_settings
        xdotool mousemove --window "$win" 90 170 click --delay 4 1
        sleep .045
        xdotool mousemove --window "$win" 90 128 click --delay 4 1
        sleep .085
        xdotool key --delay 7 Escape
        sleep .065
        xdotool windowfocus "$main"
        if ((i % 15 == 0)); then
            rss=$(awk '/VmRSS:/{print $2}' "/proc/$pid/status")
            fds=$(ls "/proc/$pid/fd" | wc -l)
            echo "Settings cycle $i, $rss KiB RSS, $fds file descriptors"
            if ((i == 15)); then initial=$rss; handles=$fds; fi
        fi
    done
    sleep .5
    test "$rss" -lt "$((initial + 512))"
    test "$fds" -le "$((handles + 1))"
    test "$(ls "/proc/$pid/task" | wc -l)" = 1
    if pgrep -P "$pid" >/dev/null; then echo "Child process remained"; exit 1; fi
fi
xdotool key ctrl+comma
sleep .35
focus_settings
click 90 128 # editor
xdotool key Escape
sleep .25
xdotool windowfocus "$main" key ctrl+comma # restore Editor
sleep .35
focus_settings
click 810 258 # line numbers
click 90 170 # agents
click 646 120 # Codex options
click 760 152 # effort
popup=$(timeout 6 xdotool search --sync --onlyvisible --name '^Reasoning effort$'|tail -1)
xdotool windowfocus "$popup"
xdotool type --delay 5 high
sleep .2
xdotool key Return
sleep .35
xdotool windowfocus "$win"
click 760 200 # access
popup=$(timeout 6 xdotool search --sync --onlyvisible --name '^Agent access$'|tail -1)
xdotool windowfocus "$popup" key Up Return
sleep .35
xdotool windowfocus "$win"
click 760 248 # extended
click 760 296 # duration
python3 - "$ZEE_DATA/settings.json" <<'PY'
import sys,json
s=json.load(open(sys.argv[1]))
assert not s["line_numbers"],s
p=s["agents"][0]
assert p["effort"]=="high" and p["extended"] and p["duration"]=="FourHours",s
assert s["access"]=="Restricted" and all("plan" not in a for a in s["agents"])
PY
click 90 212 # worktrees
echo 'preserve' > "$(dirname "$tree")/untracked"
click 806 147
accept
# A rejected cleanup stays inline. No second blocking alert.
! xdotool search --onlyvisible --name "Zee .*Review" >/dev/null
test -f "$(dirname "$tree")/untracked"
rm "$(dirname "$tree")/untracked"
click 806 147
accept
sleep .6
test ! -e "$tree"
test "$(git -C "$root" worktree list|wc -l)" -eq 1
test -f "$root/hello.txt"
test -f "$root/.env"
grep -q '"done":true' "$ZEE_DATA"/repo-*/*.chat
echo "Verified settings, blocked unsafe cleanup and removed the clean checkout"
stop
# Use the same entry point and Git clone, substituting only a local source.
# Simulate a slow transfer first so cancellation can be tested deterministically.
export ZEE_REAL_GIT="$(command -v git)"
export ZEE_SOURCE="$root"
cat > "$base/tools/git" <<'FIXTURE'
#!/bin/sh
set -eu
case "$*" in
 *"clone --filter=blob:none --no-recurse-submodules -- https://github.com/example/cancel.git checkout")
    mkdir checkout
    echo 'partial transfer' >checkout/incomplete
    sleep 60
    exit 1 ;;
 *"clone --filter=blob:none --no-recurse-submodules -- https://github.com/example/river.git checkout")
    "$ZEE_REAL_GIT" clone -q --no-local "$ZEE_SOURCE" checkout
    exec "$ZEE_REAL_GIT" -C checkout remote set-url origin https://github.com/example/river.git ;;
 *) exec "$ZEE_REAL_GIT" "$@";;
esac
FIXTURE
chmod +x "$base/tools/git"
start --clone example/cancel "$base"
test -f "$base"/.zee-download-*/checkout/incomplete
click 580 477
sleep .35
test ! -d "$base/cancel"
test -z "$(find "$base" -name '.zee-download-*' -print -quit)"
stop
start --clone example/river "$base"
test -f "$base/river/hello.txt"
grep -q 'river' "$ZEE_DATA/last.json"
xdotool key ctrl+n
sleep 1
test "$(git -C "$base/river" worktree list|wc -l)" -eq 2
echo "Verified cancellation, clean staging, automatic opening and chat creation on the clone"
