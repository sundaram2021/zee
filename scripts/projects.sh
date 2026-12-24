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
    xdotool windowfocus "$dlg" key Return
    sleep .55
    xdotool windowfocus "$win"
}
start --new "Quiet project" "$base"
root="$base/Quiet project"
test -d "$root"
test ! -e "$root/.git"
click 419 96
dlg=$(xwininfo -root -tree | awk '/Zee .*Review/ && /[0-9]+x[0-9]+[+]/ {print $1;exit}')
xdotool windowfocus "$dlg"
xdotool type --delay 10 'hello.txt'
xdotool key Return
sleep .4
xdotool windowfocus "$win"
click 698 241
xdotool type --delay 10 'local work stays here'
xdotool key ctrl+s
sleep .35
grep -q "local work" "$root/hello.txt"
test ! -e "$root/.git"
stop
echo 'excluded fixture' > "$root/.env"
start "$root"
click 80 130
accept
review=$(timeout 8 xdotool search --sync --onlyvisible --name '^First local commit$'|tail -1)
xdotool windowfocus "$review"
xdotool mousemove --window "$review" 547 420 click 1
sleep .9
xdotool windowfocus "$win"
test "$(git -C "$root" ls-files)" = hello.txt
tree=$(realpath "$ZEE_DATA"/repo-*/*/hello.txt)
grep -q 'local work' "$tree"
test ! -e "$(dirname "$tree")/.env"
echo "Verified local editing, first commit review and isolated worktree"
# Opt in on an otherwise idle Linux desktop. Compare against a warmed-up
# process to distinguish bounded font caches from leaks on every repaint.
if [[ "${ZEE_STRESS_SETTINGS:-0}" = 1 ]]; then
    for ((i=1; i<=150; i++)); do
        xdotool key --delay 7 ctrl+comma
        sleep .055
        xdotool mousemove --window "$win" 825 134 click --delay 4 1
        sleep .045
        xdotool mousemove --window "$win" 925 134 click --delay 4 1
        sleep .085
        xdotool key --delay 7 Escape
        sleep .065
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
click 716 135 # editor
click 940 290 # line numbers
click 824 135 # agents
click 869 357 # effort
popup=$(timeout 6 xdotool search --sync --onlyvisible --name '^Reasoning effort$'|tail -1)
xdotool windowfocus "$popup"
xdotool type --delay 5 high
sleep .2
xdotool key Return
sleep .35
xdotool windowfocus "$win"
click 876 429 # access
popup=$(timeout 6 xdotool search --sync --onlyvisible --name '^Agent access$'|tail -1)
xdotool windowfocus "$popup" key Return
sleep .35
xdotool windowfocus "$win"
click 876 502 # extended
click 876 575 # duration
python3 - "$ZEE_DATA/settings.json" <<'PY'
import sys,json
s=json.load(open(sys.argv[1]))
assert not s["line_numbers"],s
p=s["agents"][0]
assert p["effort"]=="high" and p["extended"] and p["duration"]=="FourHours",s
assert s["access"]=="Restricted" and all("plan" not in a for a in s["agents"])
PY
click 940 135 # worktrees
echo 'preserve' > "$(dirname "$tree")/untracked"
click 938 299
accept
# A rejected cleanup stays inline. No second blocking alert.
! xdotool search --onlyvisible --name "Zee .*Review" >/dev/null
test -f "$(dirname "$tree")/untracked"
rm "$(dirname "$tree")/untracked"
click 941 299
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
click 830 637
sleep .35
test ! -d "$base/cancel"
test -z "$(find "$base" -name '.zee-download-*' -print -quit)"
stop
start --clone example/river "$base"
test -f "$base/river/hello.txt"
grep -q 'river' "$ZEE_DATA/last.json"
click 80 130
sleep .65
test "$(git -C "$base/river" worktree list|wc -l)" -eq 2
echo "Verified cancellation, clean staging, automatic opening and chat creation on the clone"
