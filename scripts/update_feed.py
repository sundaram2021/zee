"""Assemble or independently verify a stable release. Never reads a private key."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import subprocess
import tempfile
import zipfile


INSTALLERS = {
    "linux-x86_64": "zee-linux-x86_64-install.run",
    "linux-aarch64": "zee-linux-aarch64-install.run",
    "darwin-x86_64": "zee-darwin-x86_64.dmg",
    "darwin-aarch64": "zee-darwin-aarch64.dmg",
    "windows-x86_64": "Zee-{version}-windows-x64-setup.exe",
}
FEED = "zee-update.json"
SUMS = "SHA256SUMS"
MAX_SIZE = 128 * 1024 * 1024


def digest(path):
    sha = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            sha.update(chunk)
    return sha.hexdigest()


def check_payload_pin(payload, target, pin):
    # A build consistency check, not proof of provenance. Inspect the executable,
    # never a ZIP comment, filename or another resource in the application.
    if target.startswith("darwin-"):
        with zipfile.ZipFile(payload) as archive:
            executable = "Zee.app/Contents/MacOS/Zee"
            candidates = [info for info in archive.infolist()
                          if info.filename.casefold() == executable.casefold()]
            if (len(candidates) != 1 or candidates[0].orig_filename != executable
                    or stat.S_ISLNK(candidates[0].external_attr >> 16)
                    or candidates[0].file_size > MAX_SIZE):
                raise ValueError(f"Invalid Zee.app executable: {payload}")
            binary = archive.read(candidates[0])
    else:
        binary = payload.read_bytes()
    markers = re.findall(rb"ZEE_UPDATE_PIN_V1:([0-9a-fA-F]{64}):", binary)
    if markers != [pin.lower().encode("ascii")]:
        raise ValueError(f"Missing, ambiguous or mismatched update pin: {payload}")


def metadata(directory, version, pin):
    if not re.fullmatch("[0-9a-fA-F]{64}", pin) or pin == "0" * 64:
        raise ValueError("Expected a nonzero 32-byte hex ZEE_UPDATE_PUBLIC_KEY")
    if not re.fullmatch(r"(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}", version):
        raise ValueError("Expected a stable major.minor.patch version")
    if tuple(map(int, version.split("."))) <= (0, 5, 0):
        raise ValueError("Cannot sign pre-updater releases")
    artifacts = []
    for target, name in INSTALLERS.items():
        installer = directory / name.format(version=version)
        if not installer.is_file() or not installer.stat().st_size:
            raise ValueError(f"Missing or empty installer: {installer}")
        payload = directory / f"zee-{target}-update"
        if payload.is_symlink():
            raise ValueError(f"Unexpected symlink: {payload}")
        size = payload.stat().st_size
        if not 0 < size <= MAX_SIZE:
            raise ValueError(f"Invalid update size: {payload}")
        check_payload_pin(payload, target, pin)
        artifacts.append(dict(target=target, size=size, sha256=digest(payload)))

    feed = dict(schema=1, channel="stable", version=version, artifacts=artifacts)
    encoded = (json.dumps(feed, separators=(",", ":")) + "\n").encode()
    hashes = {FEED: hashlib.sha256(encoded).hexdigest()}
    for path in directory.iterdir():
        if path.is_symlink() or not path.is_file():
            raise ValueError(f"Not a regular file: {path}")
        if path.name in (FEED, SUMS, FEED + ".sig", SUMS + ".sig"):
            continue
        if not re.fullmatch(r"[Zz]ee[-_][a-zA-Z0-9._-]+", path.name):
            raise ValueError(f"Unexpected asset: {path}")
        hashes[path.name] = digest(path)
    sums = "".join(f"{hashes[name]}  {name}\n" for name in sorted(hashes))
    return {FEED: encoded, SUMS: sums.encode()}


def verify(directory, expected, pin):
    if not re.fullmatch("[0-9a-fA-F]{64}", pin):
        raise ValueError("Expected a 32-byte hex ZEE_UPDATE_PUBLIC_KEY")
    with tempfile.TemporaryDirectory() as tmp:
        public = Path(tmp) / "public.der"
        public.write_bytes(bytes.fromhex("302a300506032b6570032100" + pin))
        for name, data in expected.items():
            path = directory / name
            if path.read_bytes() != data:
                raise ValueError(f"Release contents do not match {name}")
            subprocess.run(["openssl", "pkeyutl", "-verify", "-rawin", "-pubin",
                            "-keyform", "DER", "-inkey", public, "-in", path,
                            "-sigfile", directory / (name + ".sig")], check=True,
                           stdout=subprocess.DEVNULL)
    print("Verified stable feed and release checksums")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["prepare", "verify"])
    parser.add_argument("directory", type=Path)
    args = parser.parse_args()
    cargo = Path(__file__).resolve().parents[1] / "Cargo.toml"
    version = next(line.split('"')[1] for line in cargo.read_text().splitlines()
                   if line.startswith("version ="))
    pin = os.environ.get("ZEE_UPDATE_PUBLIC_KEY", "")
    expected = metadata(args.directory, version, pin)
    if args.action == "prepare":
        for name, data in expected.items():
            with (args.directory / name).open("xb") as out:
                out.write(data)
    else:
        verify(args.directory, expected, pin)
