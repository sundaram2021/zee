#!/usr/bin/env bash
# Real read-only CLI round trips on an isolated 1600x1050 X display.
# Use a busy public inbox so the detail view works even if Zee has no issues.
set -euo pipefail
base=$(mktemp -d)
export ZEE_DATA="$base/state"
export ZEE_READ_DIR="$base"
export ZEE_GH
ZEE_GH=$(command -v gh)
cleanup() {
    if [[ -n "$meter" ]]; then kill "$meter" 2>/dev/null || true; fi
    if [[ -n "$pid" ]]; then kill "$pid" 2>/dev/null || true; fi
    rm -rf "$base"
}
pid=""
meter=""
trap cleanup EXIT
mkdir -p "$base/bin"
git init -q -b main "$base/project"
git -C "$base/project" -c user.name=Zee -c user.email=zee@example.invalid commit --allow-empty -qm init
git -C "$base/project" remote add origin https://github.com/cli/cli.git
# Restrict this run to authenticated reads. Record only operation names,
# never headers, response contents or account information.
cat > "$base/bin/gh" <<'SH'
#!/bin/sh
set -eu
if [ "$1" = auth ] && [ "$2" = status ]; then exec "$ZEE_GH" "$@"; fi
test "$1" = api && test "$5" = GET || exit 2
case "$6" in
  repos/cli/cli/issues\?*) kind=inbox;;
  repos/cli/cli/issues/*/comments\?*) kind=comments;;
  repos/cli/cli/issues/*|repos/cli/cli/pulls/*) kind=detail;;
  *) exit 3;;
esac
"$ZEE_GH" "$@"
echo "$kind" >> "$ZEE_READ_DIR/events"
SH
for cli in claude codex agy; do printf '#!/bin/sh\nexit 1\n' > "$base/bin/$cli"; done
chmod +x "$base"/bin/*
export PATH="$base/bin:$PATH"
touch "$base/events"
await_event() {
    for _ in $(seq 1 180); do
        if [[ $(grep -c "^$1$" "$base/events" || true) -ge $2 ]]; then return; fi
        sleep .25
    done
    echo "Missing GitHub $1 event" >&2
    cat "$base/events"
    exit 1
}
target/release/zee "$base/project" &
pid=$!
echo launch > "$base/phase"
python3 scripts/meter_linux.py "$pid" "$base/phase" &
meter=$!
win=$(timeout 20 xdotool search --sync --onlyvisible --name '^Zee$' | tail -1)
xdotool windowfocus "$win"
click_zee() { xdotool mousemove --window "$win" "$1" "$2" click 1; sleep .6; }
sleep 1
echo "github-open" > "$base/phase"
click_zee 830 637
await_event inbox 1
click_zee 743 22 # GitHub tab
await_event inbox 2
sleep .6
click_zee 78 160 # First inbox item in the sidebar
await_event detail 1
echo "github-watch" > "$base/phase"
started=$SECONDS
await_event detail 2
echo "Authenticated inbox and detail fetched again after $((SECONDS - started)) seconds"
sort "$base/events" | uniq -c
echo end > "$base/phase"
wait "$meter"
meter=""

# Exercise Zee's real clone and automatic project selection without a write
# token. No interaction with a cloned project or with an AI service.
kill "$pid"
wait "$pid" || true
pid=""
export ZEE_DATA="$base/clone-state"
unset GH_TOKEN GITHUB_TOKEN
mkdir "$base/clone-parent"
target/release/zee --clone sundaram2021/zee "$base/clone-parent" &
pid=$!
for _ in $(seq 1 300); do
    kill -0 "$pid"
    if [[ -s "$ZEE_DATA/last.json" ]];then break;fi
    sleep .2
done
python3 - "$base/clone-parent/zee" "$ZEE_DATA/last.json" <<'PY'
from pathlib import Path
import json,sys
root=Path(sys.argv[1]).resolve()
assert (root / 'Cargo.toml').is_file()
assert root == Path(json.loads(Path(sys.argv[2]).read_text()))
assert list(root.parent.iterdir())==[root]
PY
git -C "$base/clone-parent/zee" rev-parse --verify HEAD
test -z "$(git -C "$base/clone-parent/zee" status --porcelain)"
echo "Cloned Zee from GitHub, opened it automatically and verified a clean checkout."
