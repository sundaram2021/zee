"""Run on Linux with python3 scripts/test_package.py."""
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]


@unittest.skipUnless(sys.platform.startswith("linux"), "requires dpkg-deb")
class LinuxPackage(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        for name in ("Cargo.toml", "LICENSE", "README.md", "zee.svg"):
            shutil.copy(ROOT / name, self.root)
        binary = self.root / "target/release/zee"
        binary.parent.mkdir(parents=True)
        binary.write_bytes(b"fixture")
        reader = self.root / "readelf"
        reader.write_text('#!/bin/sh\ntest "$LC_ALL" = C && cat needs\n')
        reader.chmod(0o755)

    def package(self, needs):
        (self.root / "needs").write_text(needs)
        return subprocess.run([sys.executable, ROOT / "scripts/package.py"], cwd=self.root,
                              env={**os.environ, "PATH": f"{self.root}:{os.environ['PATH']}"},
                              capture_output=True, text=True)

    def test_required_versions_only(self):
        result = self.package("""Version definition section '.gnu.version_d':
  Name: GLIBC_3.0

Version needs section '.gnu.version_r' contains 2 entries:
  File: libm.so.6  Cnt: 1
  Name: GLIBC_2.10.1  Flags: none  Version: 3
  File: libc.so.6  Cnt: 3
  Name: GLIBC_2.9  Flags: none  Version: 4
  Name: GLIBC_2.40  Flags: WEAK  Version: 5
  Name: GLIBC_2.10  Flags: none  Version: 6
""")
        self.assertEqual(result.returncode, 0, result.stderr)
        payload, = (self.root / "dist").glob("zee-linux-*-update")
        self.assertEqual(payload.read_bytes(), b"fixture")
        checksum, = (self.root / "dist").glob("*.sha256")
        self.assertIn(f"  {payload.name}\n", checksum.read_text())
        deb, = (self.root / "dist").glob("*.deb")
        deps = subprocess.check_output(["dpkg-deb", "-f", deb, "Depends"], text=True)
        self.assertIn("libc6 (>= 2.10.1)", deps.strip().split(", "))

    def test_invalid_needs_stop_packaging(self):
        incomplete = """Version needs section '.gnu.version_r' contains 1 entry:
  File: libc.so.6  Cnt: 2
  Name: GLIBC_2.34  Flags: none  Version: 2
"""
        for needs in ("", incomplete, incomplete + "  Name: GLIBC_PRIVATE  Flags: none  Version: 3\n"):
            with self.subTest(needs=needs):
                self.assertNotEqual(self.package(needs).returncode, 0)
                self.assertFalse(list((self.root / "dist").iterdir()))

    def test_reader_failure_stops_packaging(self):
        (self.root / "readelf").write_text("#!/bin/sh\nexit 1\n")
        self.assertNotEqual(self.package("").returncode, 0)
        self.assertFalse(list((self.root / "dist").iterdir()))


if __name__ == "__main__":
    unittest.main()
