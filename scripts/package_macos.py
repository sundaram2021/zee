"""Run after package.py on macOS. Keep the portable ZIP as the update payload."""
import hashlib
from pathlib import Path
import platform
import plistlib
import shutil
import subprocess
import tempfile


def run(*args):
    subprocess.run(args, check=True)


def package():
    arch = platform.machine()
    name = "zee-darwin-" + {"arm64": "aarch64", "x86_64": "x86_64"}[arch]
    archive = Path("dist", name + ".zip")
    sums = archive.with_suffix(".sha256")
    dmg = archive.with_suffix(".dmg")
    entries = sums.read_text().splitlines()
    if f"{hashlib.sha256(archive.read_bytes()).hexdigest()}  {archive.name}" not in entries:
        raise ValueError("Run scripts/package.py first: ZIP checksum mismatch")

    with tempfile.TemporaryDirectory(dir="dist") as temp:
        root = Path(temp)
        volume = root / "volume"
        installer = volume / "Install Zee.app"
        contents = installer / "Contents"
        for directory in ["MacOS", "Resources", "Helpers"]:
            (contents / directory).mkdir(parents=True, exist_ok=True)
        run("ditto", "-x", "-k", archive, contents / "Helpers")
        app = contents / "Helpers/Zee.app"
        run("codesign", "--verify", "--strict", app)
        run("lipo", app / "Contents/MacOS/Zee", "-verify_arch", arch)
        info = plistlib.loads((app / "Contents/Info.plist").read_bytes())
        if info["CFBundleIdentifier"] != "xyz.skspace.zee":
            raise ValueError("Unexpected app identifier")
        info.update(CFBundleIdentifier="xyz.skspace.zee.installer",
                    CFBundleExecutable="Install", CFBundleName="Install Zee")
        (contents / "Info.plist").write_bytes(plistlib.dumps(info))
        shutil.copyfile(app / "Contents/Resources/Zee.icns", contents / "Resources/Zee.icns")
        run("xcrun", "swiftc", "-O", "-target", f"{arch}-apple-macosx11.0",
            Path(__file__).with_name("Install.swift"), "-o", contents / "MacOS/Install")
        run("codesign", "--force", "--sign", "-", installer)
        run("codesign", "--verify", "--deep", "--strict", installer)
        run("hdiutil", "create", "-volname", "Install Zee", "-srcfolder", volume,
            "-format", "UDZO", root / dmg.name)
        (root / dmg.name).replace(dmg)

    entries = [line for line in entries if not line.endswith("  " + dmg.name)]
    entries.append(f"{hashlib.sha256(dmg.read_bytes()).hexdigest()}  {dmg.name}")
    sums.write_text("\n".join(sorted(entries)) + "\n")


if __name__ == "__main__":
    package()
