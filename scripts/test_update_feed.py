"""Linux release smoke test. All private key material is ephemeral."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import textwrap
import unittest
import zipfile

from update_feed import FEED, INSTALLERS, SUMS, check_payload_pin, metadata, verify


class StableFeed(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.dist = self.root / "dist"
        self.dist.mkdir()
        self.key = subprocess.check_output(["openssl", "genpkey", "-algorithm", "Ed25519"])
        public = subprocess.check_output(["openssl", "pkey", "-pubout", "-outform", "DER"], input=self.key)
        self.pin = public[-32:].hex()
        self.marker = f"ZEE_UPDATE_PIN_V1:{self.pin}:".encode()
        for target, installer in INSTALLERS.items():
            (self.dist / installer.format(version="0.5.1")).write_bytes(b"installer")
            self.write_payload(target, self.marker)

    def write_payload(self, target, marker):
        payload = self.dist / f"zee-{target}-update"
        binary = target.encode() + marker
        if target.startswith("darwin-"):
            with zipfile.ZipFile(payload, "w", zipfile.ZIP_DEFLATED) as archive:
                archive.writestr("Zee.app/Contents/MacOS/Zee", binary)
                archive.comment = self.marker
        else:
            payload.write_bytes(binary)

    def test_embedded_pins(self):
        for pin in ("", "0" * 64, "bad"):
            with self.assertRaises(ValueError):
                metadata(self.dist, "0.5.1", pin)
        for target in INSTALLERS:
            for marker in (b"", self.pin.encode(), b"ZEE_UPDATE_PIN_V1:" + b"1" * 64 + b":",
                           self.marker * 2):
                self.write_payload(target, marker)
                with self.subTest(target=target, marker=marker), self.assertRaisesRegex(ValueError, target):
                    metadata(self.dist, "0.5.1", self.pin)
            self.write_payload(target, self.marker)

    @unittest.skipUnless(Path("target/release/zee").is_file(), "requires a native Linux build")
    def test_native_build(self):
        binary = Path("target/release/zee")
        configured = os.environ.get("ZEE_UPDATE_PUBLIC_KEY", "")
        if configured:
            check_payload_pin(binary, "linux-x86_64", configured)
        else:
            (self.dist / "zee-linux-x86_64-update").write_bytes(binary.read_bytes())
            with self.assertRaisesRegex(ValueError, "update pin"):
                metadata(self.dist, "0.5.1", self.pin)

    def sign(self, key, pin):
        # Exercise the actual isolated workflow step without checking out code in the signer.
        workflow = Path(__file__).resolve().parents[1] / ".github/workflows/ci.yml"
        step = workflow.read_text().split("  sign:\n", 1)[1].split("run: |\n", 1)[1]
        script = textwrap.dedent(step.split("\n      - ", 1)[0])
        return subprocess.run(["bash"], cwd=self.root, text=True, input=script,
                              env={"PATH": os.environ["PATH"], "SIGNING_KEY": key,
                                   "PIN": pin, "CHECKED_PIN": self.pin},
                              capture_output=True).returncode

    def test_signed_bundle(self):
        expected = metadata(self.dist, "0.5.1", self.pin)
        for name, data in expected.items():
            (self.dist / name).write_bytes(data)
        feed = json.loads(expected[FEED])
        self.assertEqual((feed["schema"], feed["channel"], feed["version"]), (1, "stable", "0.5.1"))
        self.assertEqual(len(feed["artifacts"]), 5)
        for artifact in feed["artifacts"]:
            payload = (self.dist / f"zee-{artifact['target']}-update").read_bytes()
            self.assertEqual(artifact["size"], len(payload))
            self.assertEqual(artifact["sha256"], hashlib.sha256(payload).hexdigest())
        key, pin = self.key, self.pin
        self.assertNotEqual(self.sign("", pin), 0)
        self.assertNotEqual(self.sign(key.decode(), ""), 0)
        self.assertNotEqual(self.sign(key.decode(), "01" * 32), 0)
        wrong_key = subprocess.check_output(["openssl", "genpkey", "-algorithm", "Ed25519"])
        self.assertNotEqual(self.sign(wrong_key.decode(), pin), 0)
        (self.dist / (FEED + ".sig")).unlink(missing_ok=True)
        self.assertEqual(self.sign(key.decode(), pin), 0)
        verify(self.dist, expected, pin)
        for name in (FEED, SUMS):
            sig = self.dist / (name + ".sig")
            self.assertEqual(sig.stat().st_size, 64)
        for name in ("zee-linux-x86_64-update", "Zee-0.5.1-windows-x64-setup.exe", FEED):
            path = self.dist / name
            original = path.read_bytes()
            path.write_bytes(original + b" ")
            with self.assertRaises(ValueError):
                verify(self.dist, metadata(self.dist, "0.5.1", pin), pin)
            path.write_bytes(original)
        (self.dist / (FEED + ".sig")).write_bytes(bytes(64))
        with self.assertRaises(subprocess.CalledProcessError):
            verify(self.dist, expected, pin)

    def test_incomplete_or_invalid_release(self):
        with self.assertRaises(ValueError):
            metadata(self.dist, "0.5.0", self.pin)
        with self.assertRaises(ValueError):
            metadata(self.dist, "0.5.1-beta", self.pin)
        payload = self.dist / "zee-linux-x86_64-update"
        for size in (0, 128 * 1024 * 1024 + 1):
            with payload.open("wb") as stream:
                stream.truncate(size)
            with self.assertRaises(ValueError):
                metadata(self.dist, "0.5.1", self.pin)
        payload.unlink()
        with self.assertRaises(FileNotFoundError):
            metadata(self.dist, "0.5.1", self.pin)
        self.write_payload("linux-x86_64", self.marker)
        (self.dist / "zee-darwin-aarch64.dmg").unlink()
        with self.assertRaises(ValueError):
            metadata(self.dist, "0.5.1", self.pin)


if __name__ == "__main__":
    unittest.main()
