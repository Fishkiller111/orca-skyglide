#!/usr/bin/env python3
"""Install one private Aqua LaunchAgent. Never reclaim another process or TCP port."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import plistlib
import shutil
import subprocess as sp
import sys
import time

HOME = Path.home()
ROOT = HOME / ".skyglide-service"
EXE = ROOT / "skyglide-daemon"
LABEL = "local.skyglide.shared"
PLIST = HOME / "Library/LaunchAgents" / (LABEL + ".plist")
DOMAIN = "gui/" + str(os.getuid())
JOB = DOMAIN + "/" + LABEL
MANAGER = ROOT / "shared-service.py"
CLIENTS = {"cli": "interactive", "orca": "background", "codex": "background",
           "doubao": "tasks", "agent": "tasks"}


def require(ok, reason):
    if not ok:
        raise SystemExit(reason)


def launch(*args, check=True):
    return sp.run(["/bin/launchctl", *args], check=check, stdout=sp.DEVNULL,
                  stderr=sp.PIPE, timeout=15).returncode


def owned():
    require(ROOT.is_dir() and not ROOT.is_symlink() and ROOT.stat().st_uid == os.getuid()
            and ROOT.stat().st_mode & 0o077 == 0, "unsafe or missing private directory")
    require(EXE.is_file() and not EXE.is_symlink() and
            hashlib.sha256(EXE.read_bytes()).hexdigest() == (ROOT / "sha256").read_text(),
            "unexpected managed executable")


def identity():
    owned()
    require(not PLIST.is_symlink() and PLIST.read_bytes() == (ROOT / "launch.plist").read_bytes(),
            "LaunchAgent definition changed; leaving it untouched")
    # Compare the actual loaded program as well as our file before any bootout.
    p = sp.run(["/bin/launchctl", "print", JOB], capture_output=True, text=True)
    if p.returncode:
        return False
    lines = set(x.strip() for x in p.stdout.splitlines())
    require("program = " + str(EXE) in lines and "path = " + str(PLIST) in lines,
            "another job uses the label; leaving it untouched")
    return True


def wait_socket():
    for _ in range(80):
        if (ROOT / "rpc.sock").is_socket():
            return
        time.sleep(.1)
    raise SystemExit("LaunchAgent did not create its private socket")


def status():
    owned()
    data = json.loads(sp.check_output([EXE, "cli", "--shared", "cli", "status"], timeout=5))
    require(data["service"] == "skyglide-shared" and data["mock"] is False, "wrong service")
    print(json.dumps(data, ensure_ascii=False), flush=True)
    return data


def active(on):
    flag = ROOT / "active"
    if on:
        s = status()
        require(not s["legacyListener"] and s["accessibilityTrusted"],
                "standby retained: legacy service present or Accessibility unavailable")
        with flag.open("x") as f:
            f.write("1")
        try:
            require(status()["acceptingActions"], "not ready")
        except BaseException:
            flag.unlink()
            raise
    elif flag.exists():
        flag.unlink()


def register():
    require(launch("print", JOB, check=False) != 0, "LaunchAgent already loaded")
    PLIST.parent.mkdir(parents=True, exist_ok=True)
    with PLIST.open("xb") as f:
        f.write((ROOT / "launch.plist").read_bytes())
    try:
        launch("bootstrap", DOMAIN, str(PLIST))
        wait_socket()
        require(identity(), "job missing")
        s = status()
        if not s["legacyListener"] and s["accessibilityTrusted"] and not (ROOT / "active").exists():
            active(True)
        else:
            print("standby: legacy listener or Accessibility unavailable")
    except BaseException:
        uninstall()
        raise


def uninstall():
    if identity():
        active(False)
        launch("bootout", JOB)
        for _ in range(80):
            if not (ROOT / "rpc.sock").exists():
                break
            time.sleep(.1)
        require(not identity(), "job still loaded")
    require(not (ROOT / "rpc.sock").exists(), "socket remains; inspect ownership before removal")
    PLIST.unlink()
    print("unloaded; offline credentials and deduplication journal retained at", ROOT)


def make_plugin():
    # An alternate package for a user-approved replacement. Never edit a loaded plugin.
    src = Path(__file__).resolve().parents[1] / "plugin"
    out = ROOT / "orca-plugin"
    out.mkdir()
    manifest = json.loads((src / "orca-plugin.json").read_text())
    for k in ("cover", "screenshots"):
        manifest.pop(k, None)
    manifest.update(main="worker.ts", capabilities=[], description="SkyGlide private LaunchAgent MCP client")
    manifest["contributes"] = dict(
        mcpServers=[dict(name="skyglide", command=str(EXE), args=["--shared-mcp", "orca"])],
        commands=[dict(id="skyglide.status", title="SkyGlide: Shared Service Status")])
    (out / "orca-plugin.json").write_text(json.dumps(manifest, indent=2))
    shutil.copyfile(src / "icon.png", out / "icon.png")
    shutil.copyfile(src / "src/shared-worker.ts", out / "worker.ts")


def install(binary):
    require(sys.platform == "darwin" and os.getuid() != 0, "use the logged-in macOS account")
    require(not os.path.lexists(PLIST) and launch("print", JOB, check=False) != 0, "label in use")
    require(len(os.fsencode(ROOT / "rpc.sock")) < 104, "socket path too long")
    require(binary.is_file() and not binary.is_symlink(), "missing candidate")
    ROOT.mkdir(mode=0o700)
    shutil.copyfile(binary, EXE)
    EXE.chmod(0o700)
    (ROOT / "sha256").write_text(hashlib.sha256(binary.read_bytes()).hexdigest())
    owned()
    shutil.copyfile(__file__, MANAGER)
    for client, scope in CLIENTS.items():
        sp.run([EXE, "--shared-grant", client, scope], check=True)
    make_plugin()
    data = dict(Label=LABEL, Program=str(EXE), ProgramArguments=[str(EXE), "--shared-service"],
                LimitLoadToSessionType="Aqua", RunAtLoad=True, KeepAlive=True, ThrottleInterval=8,
                Umask=0o077, WorkingDirectory=str(ROOT), ProcessType="Background",
                EnvironmentVariables={"HOME": str(HOME), "PATH": "/usr/bin:/bin:/usr/sbin:/sbin"})
    (ROOT / "launch.plist").write_bytes(plistlib.dumps(data))
    register()


def main():
    os.umask(0o077)
    p = argparse.ArgumentParser()
    p.add_argument("command", choices=("install", "status", "activate", "standby", "uninstall", "restore"))
    p.add_argument("--bin", type=Path, default=Path("daemon/target/release/skyglide-daemon"))
    args = p.parse_args()
    if args.command == "install":
        install(args.bin)
    else:
        owned()
        if args.command == "restore":
            require(not os.path.lexists(PLIST), "definition already present")
            register()
        elif args.command == "uninstall":
            uninstall()
        else:
            require(identity(), "job unavailable")
            if args.command in ("activate", "standby"):
                active(args.command == "activate")
            else:
                status()


if __name__ == "__main__":
    main()
