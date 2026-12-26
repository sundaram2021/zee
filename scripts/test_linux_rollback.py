"""Exercise installer rollback while another writer changes a destination."""
import os
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import install_linux
from install_linux import apply


class RollbackTests(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.paths = [self.root / name for name in ("icon", "launcher", "receipt")]
        self.files = dict.fromkeys(self.paths, b"new")
        self.installed = dict.fromkeys(self.paths, b"old")
        self.marker = self.root / "marker"

    def exercise(self, remove=False):
        for path, data in self.installed.items():
            path.write_bytes(data)
        apply(self.files, self.root / "unused", remove, self.installed, self.marker, None)

    def test_late_failure(self):
        first, second, last = self.paths
        for operation in ("install", "upgrade", "remove"):
            with self.subTest(operation=operation):
                if operation == "install":
                    self.installed = {}
                else:
                    self.installed = dict.fromkeys(self.paths, b"old")
                check = install_linux.check_lock
                calls = 0

                def interrupt(marker, fd):
                    nonlocal calls
                    check(marker, fd)
                    calls += 1
                    if calls == 4:
                        foreign = self.root / "foreign"
                        foreign.write_bytes(b"personal")
                        foreign.replace(second)
                        raise OSError("injected failure")

                with patch("install_linux.check_lock", interrupt):
                    with self.assertRaisesRegex(ValueError, "Rollback stopped"):
                        self.exercise(operation == "remove")
                self.assertEqual(second.read_bytes(), b"personal")
                backups = list(self.root.glob(".zee-setup-*/old"))
                if operation == "install":
                    self.assertFalse(first.exists() or last.exists() or backups)
                else:
                    self.assertEqual(first.read_bytes(), b"old")
                    self.assertEqual(last.read_bytes(), b"old")
                    self.assertEqual([p.read_bytes() for p in backups], [b"old"])
                for path in backups + self.paths:
                    path.unlink(missing_ok=True)

    def test_replacement_before_commit(self):
        first, second, last = self.paths
        link = os.link

        def intervene(source, target, **kwargs):
            result = link(source, target, **kwargs)
            if target == first and source.name == "new":
                foreign = self.root / "foreign"
                foreign.write_bytes(b"personal")
                foreign.replace(second)
            return result

        with patch.object(os, "link", intervene):
            with self.assertRaisesRegex(ValueError, "File changed"):
                self.exercise()
        self.assertEqual(first.read_bytes(), b"old")
        self.assertEqual(second.read_bytes(), b"personal")
        self.assertEqual(last.read_bytes(), b"old")

    def test_swap_after_last_verification(self):
        first, second, _ = self.paths
        verify = install_linux.verify_file
        for operation in ("upgrade", "remove", "rollback-install", "rollback-upgrade"):
            with self.subTest(operation=operation):
                rollback = operation.startswith("rollback")
                self.installed = ({} if operation == "rollback-install"
                                  else dict.fromkeys(self.paths, b"old"))

                def intervene(path, expected, data, links):
                    verify(path, expected, data, links)
                    if rollback and path.name == "new" and first.exists() and first.read_bytes() == b"new":
                        raise OSError("later failure")
                    if path == first and links == 2 and data == (b"new" if rollback else b"old"):
                        other = self.root / "other"
                        other.write_bytes(b"personal")
                        other.replace(first)

                with patch.object(install_linux, "verify_file", intervene):
                    with self.assertRaises(ValueError):
                        self.exercise(operation == "remove")
                self.assertEqual(first.read_bytes(), b"personal")
                backups = list(self.root.glob(".zee-setup-*/old"))
                if self.installed:
                    self.assertEqual([p.read_bytes() for p in backups], [b"old"])
                    self.assertEqual(second.read_bytes(), b"old")
                for path in backups + self.paths:
                    path.unlink(missing_ok=True)

    def test_noclobber_after_displacement(self):
        first, second, _ = self.paths
        link = os.link

        def intervene(source, target, **kwargs):
            if target == first and source.name == "new":
                target.write_bytes(b"personal")
            return link(source, target, **kwargs)

        with patch.object(os, "link", intervene):
            with self.assertRaisesRegex(ValueError, "Rollback stopped"):
                self.exercise()
        self.assertEqual(first.read_bytes(), b"personal")
        self.assertEqual(second.read_bytes(), b"old")
        self.assertEqual([p.read_bytes() for p in self.root.glob(".zee-setup-*/old")], [b"old"])


if __name__ == "__main__":
    unittest.main()
