#!/bin/bash
# Run on a disposable Mac account after package_macos.py, passing the DMG path.
set -euo pipefail
app="$HOME/Applications/Zee.app"
marker="$HOME/Applications/.zee-managed"
fingerprint="$marker.sha256"
for path in "$app" "$marker" "$fingerprint"; do
    if [[ -e "$path" || -L "$path" ]]; then
        echo "Use a clean test account: $path exists" >&2
        exit 1
    fi
done
tmp=$(mktemp -d)
volume="$tmp/Install Zee"
hdiutil attach -readonly -nobrowse -mountpoint "$volume" "${1:?Pass the Zee DMG}"
trap 'hdiutil detach "$volume"; rm -rf "$tmp"' EXIT
installer="$volume/Install Zee.app"
install="$installer/Contents/MacOS/Install"
payload="$installer/Contents/Helpers/Zee.app"
codesign --verify --deep --strict "$installer"
# Build a separately signed installer fixture, never edit a managed install to simulate age.
old="$tmp/Previous.app"
ditto "$installer" "$old"
prior="$old/Contents/Helpers/Zee.app"
for key in CFBundleVersion CFBundleShortVersionString; do
    plutil -replace "$key" -string 0.0.1 "$prior/Contents/Info.plist"
done
codesign --force --sign - "$prior"
codesign --force --sign - "$old"
codesign --verify --deep --strict "$old"
"$old/Contents/MacOS/Install" --install
cmp "$prior/Contents/Info.plist" "$app/Contents/Info.plist"

check_receipt() {
    python3 - "$app" "$fingerprint" <<'PYTHON'
import hashlib
from pathlib import Path
import sys

root, receipt = map(Path, sys.argv[1:])
digest = hashlib.sha256()
for path in sorted(root.rglob("*"), key=lambda p: p.relative_to(root).as_posix().encode()):
    name = path.relative_to(root).as_posix().encode()
    assert not path.is_symlink()
    digest.update((b"D" if path.is_dir() else b"F") + name + b"\0")
    if path.is_file():
        digest.update(hashlib.sha256(path.read_bytes()).digest())
assert receipt.read_bytes() == digest.hexdigest().encode() + b"\n"
PYTHON
}
check_receipt
printf 'zee-v1\n' | cmp - "$marker"
cmp "$prior/Contents/MacOS/Zee" "$app/Contents/MacOS/Zee"
codesign --verify --strict "$app"
echo "Clean per-user install passed"

data="$tmp/Zee data"
mkdir "$data"
echo retained > "$data/sentinel"
launch() {
    open -n "$app" --env "ZEE_DATA=$data"
    for i in {1..50}; do
        [[ -f "$data/instance.lock" ]] && break
        sleep 0.2
    done
    test -f "$data/instance.lock"
    sleep 2
    pid=$(pgrep -fx "$app/Contents/MacOS/Zee")
    echo "Launch Services started Zee (pid $pid)"
}
reject() {
    local before
    before=$(shasum -a 256 "$app/Contents/MacOS/Zee")
    if "$1" --install; then
        echo "Unexpectedly accepted unsafe install" >&2
        exit 1
    fi
    test "$before" = "$(shasum -a 256 "$app/Contents/MacOS/Zee")"
}
launch
reject "$install"
kill "$pid"
rm "$data/instance.lock"
mv "$marker" "$tmp/receipt"
reject "$install"
ln -s "$tmp/receipt" "$marker"
reject "$install"
unlink "$marker"
mv "$tmp/receipt" "$marker"
ditto "$installer" "$tmp/Broken.app"
echo damaged >> "$tmp/Broken.app/Contents/Helpers/Zee.app/Contents/Resources/LICENSE"
reject "$tmp/Broken.app/Contents/MacOS/Install"
codesign --verify --strict "$app"
echo "Running, portable, symlink receipt and corrupt-payload refusals preserved Zee"

mv "$fingerprint" "$tmp/digest"
reject "$install"
ln -s "$tmp/digest" "$fingerprint"
reject "$install"
unlink "$fingerprint"
mv "$tmp/digest" "$fingerprint"
echo retained > "$app/Contents/.personal"
reject "$install"
grep -qx retained "$app/Contents/.personal"
rm "$app/Contents/.personal"
mkdir "$app/Contents/Resources/Empty"
reject "$install"
rmdir "$app/Contents/Resources/Empty"
ln -s "$data" "$app/Contents/Resources/Link"
reject "$install"
unlink "$app/Contents/Resources/Link"
mv "$app" "$tmp/Original.app"
ditto "$payload" "$app"
codesign --verify --deep --strict "$app"
reject "$install"
mv "$app" "$tmp/Unmanaged.app"
mv "$tmp/Original.app" "$app"
check_receipt
echo "Missing/linked digest, extra content and same-ID replacement rejected"
# Only this test binary injects changes between bundle swap and receipt commit.
race="$tmp/Race.app"
ditto "$installer" "$race"
bin="$race/Contents/MacOS/Install"
xcrun swiftc -D INSTALLER_RACE_TEST "$(dirname "$0")/Install.swift" -o "$bin"
codesign --force --sign - "$race"
cp "$fingerprint" "$tmp/expected"
reject "$bin"
grep -qx foreign "$fingerprint"
cp "$tmp/expected" "$fingerprint"
check_receipt
if "$bin" --install --replace-live 2>"$tmp/error"; then
    echo "Unexpectedly accepted a foreign bundle during receipt failure" >&2
    exit 1
fi
grep -qx foreign "$app/personal"
recovery=$(sed -n 's/^Cannot undo installation. Recovery folder: //p' "$tmp/error")
[[ "$recovery" == "$HOME/Applications/.zee-"* ]]
diff -qr "$prior" "$recovery/Zee.app"
mv "$app" "$tmp/Foreign.app"
mv "$recovery/Zee.app" "$app"
mv "$recovery" "$tmp/Recovery"
check_receipt
echo "Receipt change rolled back; external replacement and previous app both preserved"
"$install" --install
check_receipt
cmp "$payload/Contents/Info.plist" "$app/Contents/Info.plist"
codesign --verify --strict "$app"
echo "Upgraded from fixture 0.0.1 to $(plutil -extract CFBundleVersion raw "$app/Contents/Info.plist")"
launch
kill "$pid"
mv "$app" "$tmp/Removed.app"
mv "$marker" "$tmp/Removed.receipt"
mv "$fingerprint" "$tmp/Removed.digest"
test ! -e "$fingerprint"
test ! -e "$app"
test ! -e "$marker"
grep -qx retained "$data/sentinel"
echo "Uninstall passed; test data retained"
