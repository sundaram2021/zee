"""Package the local release binary on a native runner."""
import hashlib
import os
from pathlib import Path
import platform
import plistlib
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import zipfile


def glibc_minimum(binary):
    info = subprocess.run(["readelf", "--wide", "--version-info", binary],
                          env={**os.environ, "LC_ALL": "C"}, text=True,
                          capture_output=True, check=True)
    if info.stderr:
        raise ValueError(info.stderr)
    # Only version needs constrain the loader, not definitions or weak references.
    needs = info.stdout.partition("Version needs section ")[2].split("\n\n", 1)[0]
    counts = re.findall(r"Cnt: (\d+)", needs)
    header = re.search(r"contains (\d+) entr(?:y|ies):", needs)
    if not header or len(counts) != int(header[1]) or sum(map(int, counts)) != needs.count("Name: "):
        raise ValueError("Incomplete ELF version needs")
    versions = []
    for line in needs.splitlines():
        if "GLIBC_" not in line:
            continue
        entry = re.search(r"Name: GLIBC_(\d+(?:\.\d+)+)\s+Flags: (none|WEAK)\s+Version: \d+", line)
        if not entry:
            raise ValueError(f"Unrecognized glibc requirement: {line}")
        if entry[2] == "none":
            versions.append(entry[1])
    if not versions:
        raise ValueError(f"No required glibc versions found in {binary}")
    return max(versions, key=lambda version: tuple(map(int, version.split("."))))


out = Path("dist")
out.mkdir(exist_ok=True)
machine = platform.machine().lower()
cpu = {"amd64": "x86_64", "arm64": "aarch64"}.get(machine, machine)
name = f"zee-{platform.system().lower()}-{cpu}"
binary = Path("target/release/zee")
version = next(line.split('"')[1] for line in Path("Cargo.toml").read_text().splitlines() if line.startswith("version ="))
with tempfile.TemporaryDirectory() as root:
    root = Path(root)
    if sys.platform == "win32":
        payload = binary.with_suffix(".exe")
        if "--installer" in sys.argv:
            compiler = Path(os.environ["ProgramFiles(x86)"]) / "Inno Setup 6/ISCC.exe"
            subprocess.run([str(compiler) if compiler.is_file() else "iscc",
                            f"/DSourceExe={payload.resolve()}", f"/DAppVersion={version}",
                            f"/O{out.resolve()}", "packaging/windows/zee.iss"], check=True)
            if not (out / f"Zee-{version}-windows-x64-setup.exe").is_file():
                raise ValueError("Inno Setup did not produce the expected installer")
        with zipfile.ZipFile(out / f"{name}.zip", "w", zipfile.ZIP_DEFLATED) as z:
            z.write(payload, "Zee.exe")
            z.write("LICENSE")
            z.write("README.md")
    elif sys.platform == "darwin":
        app = root / "Zee.app"
        contents = app / "Contents"
        (contents / "MacOS").mkdir(parents=True)
        (contents / "Resources").mkdir()
        shutil.copy2(binary, contents / "MacOS/Zee")
        shutil.copy2("assets/icon.icns", contents / "Resources/Zee.icns")
        shutil.copy2("LICENSE", contents / "Resources/LICENSE")
        (contents / "Info.plist").write_bytes(plistlib.dumps(dict(
            CFBundleExecutable="Zee", CFBundleIconFile="Zee.icns", CFBundleIdentifier="xyz.skspace.zee",
            CFBundleName="Zee", CFBundlePackageType="APPL", CFBundleShortVersionString=version,
            CFBundleVersion=version, NSHighResolutionCapable=True)))
        subprocess.run(["codesign", "--force", "--sign", "-", str(app)], check=True)
        payload = out / f"{name}.zip"
        subprocess.run(["ditto", "-c", "-k", "--keepParent", str(app), str(payload)], check=True)
    elif sys.platform.startswith("linux"):
        payload = binary
        glibc = glibc_minimum(binary)
        with tarfile.open(out / f"{name}.tar.gz", "w:gz") as archive:
            archive.add(binary, arcname="zee")
            for path in ["LICENSE", "README.md", "zee.svg"]:
                archive.add(path)
        arch = {"x86_64": "amd64", "aarch64": "arm64"}[cpu]
        package = root / "pkg"
        for src, dest in [(binary,"usr/bin/zee"),("LICENSE","usr/share/doc/zee/copyright"),
                          ("zee.svg","usr/share/icons/hicolor/scalable/apps/zee.svg")]:
            target = package / dest
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(src, target)
        (package / "usr/share/applications").mkdir()
        (package / "usr/share/applications/zee.desktop").write_text(
            "[Desktop Entry]\nType=Application\nName=Zee\nExec=zee %f\nIcon=zee\nTerminal=false\nCategories=Development;IDE;\n")
        (package / "DEBIAN").mkdir()
        (package / "DEBIAN/control").write_text(
            f"Package: zee\nVersion: {version}\nArchitecture: {arch}\nMaintainer: Zee contributors <sundaram2021@users.noreply.github.com>\n"
            f"Depends: git, libx11-6, libxext6, libxinerama1, libxrender1, libxcursor1, libxfixes3, libxft2, libfontconfig1, libfreetype6, libstdc++6, libc6 (>= {glibc})\n"
            "Recommends: gh, curl, xdg-utils, x-terminal-emulator\nDescription: Native worktree IDE for Codex, Claude Code, Antigravity and OpenCode\n")
        subprocess.run(["dpkg-deb","--root-owner-group","--build",str(package),str(out / f"zee_{version}_{arch}.deb")],check=True)
    else:
        raise SystemExit(f"Unsupported target {sys.platform}")
    shutil.copyfile(payload, out / f"{name}-update")
files = sorted(p for p in out.iterdir() if p.is_file() and p.suffix != ".sha256")
(out / f"{name}.sha256").write_text("".join(f"{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.name}\n" for p in files))
