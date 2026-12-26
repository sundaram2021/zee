"""Embedded entry point for Zee's per-user Linux installer."""
import argparse
from contextlib import ExitStack
import ctypes
import fcntl
from hashlib import sha256
import json
import os
from pathlib import Path
import platform
import shutil
import stat
import subprocess
import sys
from tempfile import mkdtemp
from zipfile import ZipFile, BadZipFile
import zlib


MARKER = b"zee-v1\n"
APP_ID = "xyz.skspace.zee"


def desktop_entry(binary):
    # Escape first for Exec's quoted argument, then for Desktop Entry strings.
    path = "".join("\\" + c if c in '\\"$`' else c for c in str(binary))
    path = path.replace("\\", "\\\\")
    return f"""[Desktop Entry]
Type=Application
Name=Zee
Comment=Native worktree IDE
Exec="{path}" %f
Icon={APP_ID}
Terminal=false
Categories=Development;IDE;
""".encode()


def binary_receipt(data):
    return (sha256(data).hexdigest() + "\n").encode("ascii")


def desktop_receipt(desktop, icon, files):
    hashes = {str(path): sha256(files[path]).hexdigest() for path in (desktop, icon)}
    return (json.dumps(hashes, sort_keys=True) + "\n").encode("ascii")


def installed_files(paths):
    result = {}
    for path in paths:
        try:
            info = path.lstat()
        except FileNotFoundError:
            continue
        if (not stat.S_ISREG(info.st_mode) or info.st_uid != os.geteuid()
                or info.st_mode & 0o022 or info.st_nlink != 1):
            raise ValueError(f"Refusing unsafe destination: {path}")
        result[path] = path.read_bytes()
    return result


def check_lock(marker, fd):
    # Even a dangling link may belong to interrupted update recovery.
    try:
        marker.with_name(".zee-managed.pending").lstat()
    except FileNotFoundError:
        pass
    else:
        raise ValueError("Update recovery pending. Open Zee to finish recovery before retrying.")
    if fd is None:
        if not os.path.lexists(marker):
            return
    elif os.path.samestat(os.fstat(fd), marker.lstat()):
        return
    raise ValueError("Zee installation marker changed. Please retry.")


def verify_file(path, expected, data, links):
    info = path.lstat()
    if (not os.path.samestat(info, expected) or info.st_mode != expected.st_mode
            or info.st_uid != expected.st_uid or info.st_nlink != links
            or path.read_bytes() != data):
        raise ValueError(f"File changed during setup: {path}")


def move_exclusive(source, destination):
    # Linux renameat2(AT_FDCWD, ..., AT_FDCWD, ..., RENAME_NOREPLACE).
    rename = ctypes.CDLL(None, use_errno=True).renameat2
    if rename(-100, os.fsencode(source), -100, os.fsencode(destination), 1):
        code = ctypes.get_errno()
        raise OSError(code, os.strerror(code), destination)


def displace(path, private, expected, data):
    # An external writer may replace the file between verification and rename.
    # Check what actually moved before allowing cleanup of the private copy.
    verify_file(path, expected, data, 2)
    move_exclusive(path, private)
    try:
        verify_file(private, expected, data, 2)
    except BaseException:
        move_exclusive(private, path)
        raise


def apply(files, binary, remove, installed, marker, fd):
    # Publish the marker last on clean install. Keep its inode stable on upgrade.
    retained = set()

    def cleanup(directory):
        if directory not in retained:
            shutil.rmtree(directory)

    with ExitStack() as stack:
        # Open descriptors pin inodes so an unlinked file cannot be recycled.
        def pin(path):
            handle = os.open(path, os.O_PATH | os.O_NOFOLLOW)
            stack.callback(os.close, handle)
            return os.fstat(handle)

        originals = {p: pin(p) for p in installed}
        staged = {}
        changes = []
        for path, data in files.items():
            if path == marker and installed and not remove:
                continue
            for directory in reversed(path.parents):
                if not directory.exists():
                    directory.mkdir(mode=0o755)
            check_directory(path.parent)
            tmp = Path(mkdtemp(prefix=".zee-setup-", dir=path.parent))
            stack.callback(cleanup, tmp)
            old, new = tmp / "old", tmp / "new"
            if not remove:
                new.write_bytes(data)
                new.chmod(0o755 if path == binary else 0o644)
                staged[path] = pin(new)
                if path == binary:
                    check = subprocess.run(["ldd", new], capture_output=True, text=True,
                                           env={**os.environ, "LC_ALL": "C"})
                    if check.returncode or "not found" in check.stdout + check.stderr:
                        raise ValueError(f"Check Zee's Linux dependencies:\n{check.stdout}{check.stderr}")
            changes.append((path, old, new))

        # Staging and dependency checks can take time. Do not commit stale decisions.
        for directory in {path.parent for path in files}:
            check_directory(directory)
        if installed_files(files) != installed:
            raise ValueError("Installation changed during setup. Please retry.")
        check_lock(marker, fd)
        done = []
        try:
            for path, old, new in changes:
                check_lock(marker, fd)
                check_directory(path.parent)
                if not remove:
                    verify_file(new, staged[path], files[path], 1)
                if path in installed:
                    verify_file(path, originals[path], installed[path], 1)
                    os.link(path, old, follow_symlinks=False)
                    try:
                        displace(path, old.with_name("original"), originals[path], installed[path])
                    except BaseException as error:
                        if old.lstat().st_nlink == 1 or os.path.lexists(old.with_name("original")):
                            retained.add(old.parent)
                            raise ValueError(f"{path} changed; inspect backups in {old.parent}") from error
                        raise
                    done.append((path, old, False))
                if not remove:
                    os.link(new, path)
                    if path in installed:
                        done.pop()
                    done.append((path, old, True))
        except BaseException as error:
            conflicts = []
            for path, old, published in reversed(done):
                try:
                    check_directory(path.parent)
                    if path in installed:
                        verify_file(old, originals[path], installed[path], 2)
                    if published:
                        displace(path, old.with_name("rollback"), staged[path], files[path])
                    if path in installed:
                        os.link(old, path)
                except (OSError, ValueError):
                    retained.add(old.parent)
                    conflicts.append(f"{path} (inspect backups in {old.parent})")
            if conflicts:
                raise ValueError("Rollback stopped for changed files: " +
                                 ", ".join(conflicts)) from error
            raise


def check_directory(directory):
    if ".." in directory.parts:
        raise ValueError(f"Use a path without '..': {directory}")
    for path in (*reversed(directory.parents), directory):
        try:
            info = path.lstat()
        except FileNotFoundError:
            return
        # A root-owned sticky ancestor like /tmp cannot replace user-owned children.
        sticky = path != directory and info.st_uid == 0 and info.st_mode & stat.S_ISVTX
        if (not stat.S_ISDIR(info.st_mode) or info.st_uid not in (0, os.geteuid())
                or (path == directory and info.st_uid != os.geteuid())
                or (info.st_mode & 0o022 and not sticky)):
            raise ValueError(f"Unsafe directory: {path}. Use a real directory without "
                             "group or other write permissions.")


def install(remove, locks):
    home = Path.home()
    if not home.is_absolute() or any(c in str(home) for c in "%\r\n\t"):
        raise ValueError("Expected an absolute home directory without % or control characters")
    if os.geteuid() == 0:
        raise ValueError("Run as your desktop user, without sudo")
    data = Path(os.getenv("XDG_DATA_HOME") or home / ".local/share")
    if not data.is_absolute():
        raise ValueError("XDG_DATA_HOME must be absolute")
    binary = home / ".local/bin/zee"
    marker = binary.with_name(".zee-managed")
    desktop = data / f"applications/{APP_ID}.desktop"
    icon = data / f"icons/hicolor/128x128/apps/{APP_ID}.png"
    digest = binary.with_name(".zee-managed.sha256")
    receipt = binary.with_name(".zee-managed.desktop.json")
    files = {icon: None, desktop: desktop_entry(binary), digest: None,
             receipt: None, binary: None, marker: MARKER}
    for directory in (home, binary.parent, desktop.parent, icon.parent):
        check_directory(directory)
    try:
        fd = os.open(marker, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    except FileNotFoundError:
        fd = None
    else:
        locks.callback(os.close, fd)
        try:
            fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            raise ValueError("Zee update in progress. Please retry later.") from None
    check_lock(marker, fd)
    installed = installed_files(files)
    if installed or remove:
        if installed.keys() != files.keys() or installed[marker] != MARKER:
            raise ValueError("Incomplete or unmanaged Zee installation. Check XDG_DATA_HOME "
                             "and restore the original files before retrying.")
        if installed[digest] != binary_receipt(installed[binary]):
            raise ValueError("Zee executable changed. Restore the installed binary before retrying.")
        if installed[receipt] != desktop_receipt(desktop, icon, installed):
            raise ValueError("Zee launcher or icon changed. Restore the original files "
                             "and XDG_DATA_HOME before retrying.")
    if not remove:
        with ZipFile(sys.argv[0]) as archive:
            if archive.read("cpu").decode() != platform.machine():
                raise ValueError(f"Download the {platform.machine()} installer")
            files[binary] = archive.read("zee")
            files[icon] = archive.read("zee.png")
        files[digest] = binary_receipt(files[binary])
        files[receipt] = desktop_receipt(desktop, icon, files)
    apply(files, binary, remove, installed, marker, fd)


def dialog(tool, kind, message, managed=False, label="Install"):
    if tool == "zenity":
        command = [tool, "--title=Zee Setup", "--no-markup", "--" + kind, "--text", message]
        if kind == "question":
            command.append("--ok-label=" + ("Upgrade" if managed else label))
            if managed:
                command.append("--extra-button=Uninstall")
    else:
        mode = {"question": "--yesnocancel" if managed else "--yesno",
                "info": "--msgbox", "error": "--error"}[kind]
        command = [tool, "--title", "Zee Setup", mode, message]
        if kind == "question":
            command.extend(["--yes-label", "Upgrade" if managed else label,
                            "--no-label", "Uninstall" if managed else "Cancel"])
    result = subprocess.run(command, stdout=subprocess.PIPE, text=True)
    if managed and (result.stdout.strip() == "Uninstall" or
                    (tool == "kdialog" and result.returncode == 1)):
        return "uninstall"
    return "install" if result.returncode == 0 else "cancel"


def main():
    parser = argparse.ArgumentParser(description="Install Zee for this desktop user.")
    options = parser.add_mutually_exclusive_group()
    options.add_argument("--install", action="store_true", help="Install without dialogs")
    options.add_argument("--uninstall", action="store_true", help="Remove without dialogs; keep data")
    args = parser.parse_args()
    tool = None
    if not (args.install or args.uninstall) and (os.getenv("DISPLAY") or os.getenv("WAYLAND_DISPLAY")):
        tool = next((t for t in ("zenity", "kdialog") if shutil.which(t)), None)
        if not tool:
            sys.exit("Install Zenity or KDialog, or run with --install or --uninstall.")
    remove = args.uninstall
    try:
        if tool:
            managed = (Path.home() / ".local/bin/.zee-managed").is_file()
            action = dialog(tool, "question", "Upgrade or uninstall Zee? Your data will be kept."
                            if managed else "Install Zee for your user and add it to Applications?",
                            managed)
            if action == "cancel":
                return
            remove = action == "uninstall"
            if remove and dialog(tool, "question", "Remove Zee and keep user data?",
                                 label="Uninstall") != "install":
                return
        with ExitStack() as locks:
            lock = os.open(Path.home(), os.O_RDONLY | os.O_DIRECTORY)
            locks.callback(os.close, lock)
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            install(remove, locks)
    except (OSError, ValueError, BadZipFile, KeyError, zlib.error) as error:
        if tool:
            dialog(tool, "error", f"Setup failed: {error}")
        sys.exit(f"Zee: {error}")
    message = ("Zee uninstalled. User data kept." if remove else
               "Zee installed. Open Zee from your applications menu.")
    if tool:
        dialog(tool, "info", message)
    print(message)


if __name__ == "__main__":
    main()
