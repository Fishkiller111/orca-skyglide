"""Exchange only our legacy macOS CLI link. Does not change launchd or any daemon."""
import argparse
import ctypes
import fcntl
import json
import os
from pathlib import Path
import stat
import subprocess

import handoff as h

HOME = Path.home()
CLI = HOME / ".local/bin/skyglide"
CACHE = HOME / "Library/Caches/orca-skyglide/bin/skyglide-daemon"
BACKUP = h.ROOT / "cli-original"
TEMPLATE = Path(__file__).with_name("skyglide.py.in")


def owned(path, kind):
    s = path.lstat()
    h.require(s.st_uid == os.getuid() and kind(s.st_mode), "unexpected file or owner: " + str(path))
    if not stat.S_ISLNK(s.st_mode):
        h.require(not s.st_mode & 0o022, "unsafe permissions: " + str(path))
    return s.st_dev, s.st_ino


def original(path):
    key = owned(path, stat.S_ISLNK)
    h.require(os.readlink(path) == str(CACHE), "not the plugin cache link")
    owned(CACHE, stat.S_ISREG)
    h.require(CACHE.resolve() == CACHE and os.access(CACHE, os.X_OK), "bad cache target")
    return key


def wrapper():
    return TEMPLATE.read_text().replace("@HOME@", repr(str(HOME))).encode()


def installed(path):
    key = owned(path, stat.S_ISREG)
    h.require(path.read_bytes() == wrapper() and os.access(path, os.X_OK), "modified CLI; not replacing")
    return key


def exchange():
    # Darwin RENAME_SWAP preserves the old inode in the same atomic operation.
    rename = ctypes.CDLL(None, use_errno=True).renamex_np
    rename.argtypes = [ctypes.c_char_p, ctypes.c_char_p, ctypes.c_uint]
    rename.restype = ctypes.c_int
    if rename(os.fsencode(CLI), os.fsencode(BACKUP), 2):
        raise OSError(ctypes.get_errno(), "cannot exchange CLI and backup")


def probe(cmd, mock):
    result = json.loads(subprocess.check_output(
        [*cmd, "status"], timeout=6, env={"HOME": str(HOME), "PATH": "/usr/bin:/bin"}))
    h.require(result["service"] == "skyglide-shared" and result["transport"] == "unix"
              and result["client"] == "cli" and result["scope"] == "interactive"
              and result["mode"] == "background" and result["mock"] is mock
              and result["acceptingActions"] is True and result["legacyListener"] is False,
              "wrong service or not ready")
    return result["instance"]


def change(install, *, mock=False):
    h.private_root()
    for folder in (HOME / ".local", CLI.parent):
        owned(folder, stat.S_ISDIR)
    with (h.ROOT / "cli-route.lock").open("a+") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        if install:
            old = original(CLI)
            h.require(not os.path.lexists(BACKUP), "previous exchange exists")
            iid = probe([h.ROOT / h.BINARY, "cli", "--shared", "cli"], mock)
        else:
            old = installed(CLI)
            original(BACKUP)
        if (h.ROOT / "rpc.sock").exists():
            h.require(h.console_status()["busy"] is False, "service busy")
        else:
            h.require(not install and not h.launch_state(), "cannot confirm idle")
        if not mock:
            h.require(all(h.legacy_status(p) == "absent" for p in (17420,17441)), "legacy listener present")
        if install:
            with BACKUP.open("xb") as f:
                f.write(wrapper())
                f.flush()
                os.fchmod(f.fileno(), 0o700)
                os.fsync(f.fileno())
        new = (installed if install else original)(BACKUP)
        try:
            h.require((original if install else installed)(CLI) == old, "CLI changed")
            exchange()
            try:
                h.require((original if install else installed)(BACKUP) == old, "previous identity changed")
                h.require((installed if install else original)(CLI) == new, "new identity changed")
                if install:
                    h.require(probe([CLI], mock) == iid, "instance changed")
            except BaseException:
                if (CLI.lstat().st_dev, CLI.lstat().st_ino) == new:
                    exchange()
                raise
        finally:
            if BACKUP.is_file() and not BACKUP.is_symlink() and BACKUP.read_bytes() == wrapper():
                BACKUP.unlink()
        print("shared CLI verified " + iid[:8] if install else "legacy CLI link restored")


if __name__ == "__main__":
    os.umask(0o077)
    parser = argparse.ArgumentParser()
    parser.add_argument("action", choices=["install", "uninstall"])
    change(parser.parse_args().action == "install")
