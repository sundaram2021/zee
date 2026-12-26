#!/usr/bin/env bash
# Run under xvfb-run after package_linux.py. Optionally pass an older installer.
set -euo pipefail
python3 -B scripts/test_linux_rollback.py
base=$(mktemp -d)
pid=""
cleanup() {
    if [[ -n "$pid" ]]; then kill "$pid" 2>/dev/null || true; fi
    rm -rf "$base"
}
trap cleanup EXIT
export HOME="$base/home with spaces"
export XDG_DATA_HOME="$HOME/share" XDG_CONFIG_HOME="$HOME/config" XDG_CACHE_HOME="$HOME/cache"
unset ZEE_DATA
mkdir "$HOME"
bin="$HOME/.local/bin/zee"
entry="$XDG_DATA_HOME/applications/xyz.skspace.zee.desktop"
icon="$XDG_DATA_HOME/icons/hicolor/128x128/apps/xyz.skspace.zee.png"
marker="$HOME/.local/bin/.zee-managed"
pending="$marker.pending"
digest="$marker.sha256"
receipt="$marker.desktop.json"
state="$XDG_DATA_HOME/zee-native"
installer="dist/zee-linux-$(uname -m)-install.run"
first=${1:-$installer}

launch() {
    gio launch "$entry"
    win=$(timeout 15 xdotool search --sync --onlyvisible --name '^Zee$' | tail -1)
    local launched
    launched=$(xdotool getwindowpid "$win")
    [[ $(readlink "/proc/$launched/exe") == "$bin" ]]
    pid=$launched
    echo "Desktop launch: $(sha256sum "$bin")"
    kill "$pid"
    pid=""
    for _ in {1..50}; do xdotool getwindowname "$win" &>/dev/null || return 0; sleep .1; done
    return 1
}

(umask 000; python3 "$first" --install)
for path in "$HOME/.local" "${bin%/*}" "$bin" "$marker" "${entry%/*}" "${icon%/*}"; do
    mode=$(stat -c %a "$path")
    (( (8#$mode & 022) == 0 ))
done
echo "Permissive umask produced secure install paths"
[[ -s "$icon" && -x "$bin" ]]
printf 'zee-v1\n' | cmp - "$marker"
sha256sum "$bin" | cut -d' ' -f1 | cmp - "$digest"

refuse_changes() {
    sha256sum "$bin" "$digest" "$receipt" "$entry" "$icon" "$marker" > "$base/before"
    for action in --install --uninstall; do
        if timeout 10 python3 "$installer" "$action"; then exit 1; else [[ $? == 1 ]]; fi
        sha256sum --quiet -c "$base/before"
    done
}

check_pending() {
    if [[ -e "$marker" ]]; then
        refuse_changes
    else
        if python3 "$installer" --install; then exit 1; fi
        for target in "$marker" "$bin" "$digest" "$receipt" "$entry" "$icon"; do
            [[ ! -e "$target" && ! -L "$target" ]]
        done
    fi
}

test_pending() {
    echo recovery > "$pending"
    check_pending
    grep -qx recovery "$pending"
    unlink "$pending"
    ln -s missing "$pending"
    check_pending
    [[ $(readlink "$pending") == missing ]]
    unlink "$pending"
}

test_pending
echo "Pending recovery file and dangling link blocked upgrade and uninstall"

for path in "$bin" "$digest" "$receipt" "$entry" "$icon"; do
    mv "$path" "$base/owned"
    echo personal > "$path"
    refuse_changes
    mv "$base/owned" "$path"
done
echo "Stale marker and changed files refused on both upgrade and uninstall"

other="$HOME/other"
for path in "$entry" "$icon"; do
    dest="$other/${path#"$XDG_DATA_HOME/"}"
    mkdir -p "${dest%/*}"
    cp "$path" "$dest"
done
XDG_DATA_HOME="$other" refuse_changes
echo personal > "$dest"
XDG_DATA_HOME="$other" refuse_changes
grep -qx personal "$dest"
echo "Changed XDG destinations refused even with identical bytes"

(
    flock -xn 9
    refuse_changes
) 9< "$marker"
echo "Concurrent updater lock respected"
mkdir "$base/swap"
cat > "$base/swap/ldd" <<'EOF'
#!/bin/sh
marker="$HOME/.local/bin/.zee-managed"
cp "$marker" "$marker.new" && mv "$marker.new" "$marker"
EOF
chmod +x "$base/swap/ldd"
sha256sum "$bin" "$digest" "$receipt" "$entry" "$icon" "$marker" > "$base/before"
if PATH="$base/swap:$PATH" python3 "$installer" --install; then exit 1; fi
sha256sum --quiet -c "$base/before"
echo "Replaced lock inode detected before commit"
inode=$(stat -c %i "$marker")
launch
mkdir -p "$state"
echo saved > "$state/fixture"
cp "$bin" "$base/original"
for path in "$HOME" "$HOME/.local" "${bin%/*}" "$XDG_DATA_HOME" "${entry%/*}" "${icon%/*}"; do
    mode=$(stat -c %a "$path")
    chmod 775 "$path"
    if python3 "$installer" --install; then exit 1; fi
    [[ $(stat -c %a "$path") == 775 ]]
    chmod "$mode" "$path"
    cmp "$base/original" "$bin"
done
echo "Rejected writable directories without changing their permissions"
mkdir "$base/mock"
printf '#!/bin/sh\necho "libMissing.so => not found"\n' > "$base/mock/ldd"
chmod +x "$base/mock/ldd"
if PATH="$base/mock:$PATH" python3 "$installer" --install; then exit 1; fi
cmp "$base/original" "$bin"
echo "Missing dependency on upgrade preserved binary"
launch
python3 "$installer" --install
cmp target/release/zee "$bin"
[[ $(stat -c %i "$marker") == "$inode" ]]
sha256sum "$bin" | cut -d' ' -f1 | cmp - "$digest"
grep -qx saved "$state/fixture"
launch
python3 "$installer" --uninstall
[[ ! -e "$bin" && ! -e "$entry" && ! -e "$icon" && ! -e "$marker" && ! -e "$digest" && ! -e "$receipt" ]]
grep -qx saved "$state/fixture"
test_pending
echo "Pending recovery file and dangling link blocked clean install"
echo portable > "$bin"
if python3 "$installer" --install; then exit 1; fi
grep -qx portable "$bin"
mv "$bin" "$base/portable"
ln -s "$base/portable" "$bin"
if python3 "$installer" --install; then exit 1; fi
[[ -L "$bin" ]]
grep -qx portable "$base/portable"
unlink "$bin"
rmdir "${bin%/*}"
ln -s "$base" "${bin%/*}"
if python3 "$installer" --install; then exit 1; fi
[[ ! -e "$base/zee" ]]
echo "Upgrade, uninstall, data retention and portable collision checks passed"
