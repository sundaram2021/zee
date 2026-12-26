"""Build a self-contained user installer before package.py computes checksums."""
from pathlib import Path
import platform
import zipfile


def package(binary, out):
    cpu = platform.machine()
    machine = {"x86_64": 62, "aarch64": 183}[cpu]
    header = binary.read_bytes()[:20]
    if header[:6] != b"\x7fELF\x02\x01" or int.from_bytes(header[18:], "little") != machine:
        raise ValueError(f"Expected a Linux {cpu} executable")
    out.mkdir(parents=True, exist_ok=True)
    installer = out / f"zee-linux-{cpu}-install.run"
    with installer.open("wb") as stream:
        stream.write(b"#!/usr/bin/env python3\n")
        with zipfile.ZipFile(stream, "w", zipfile.ZIP_DEFLATED) as archive:
            archive.write(Path(__file__).with_name("install_linux.py"), "__main__.py")
            archive.write(binary, "zee")
            archive.write("assets/128x128.png", "zee.png")
            archive.write("LICENSE")
            archive.writestr("cpu", cpu)
    installer.chmod(0o755)
    return installer


if __name__ == "__main__":
    print(package(Path("target/release/zee"), Path("dist")))
