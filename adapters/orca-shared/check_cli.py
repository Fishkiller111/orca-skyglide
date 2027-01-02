"""Real CLI, disposable home, synthetic UDS service. No real GUI or installed config."""
import json
import os
from pathlib import Path
import re
import shutil
import subprocess as sp
import sys
import tempfile
import time
from unittest.mock import patch

import cli_route as route
import handoff as h

repo = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(repo / "bench/p0"))
from cases import make

debug = repo / "daemon/target/debug"


def reject(fn):
    try:
        fn()
    except (OSError, RuntimeError, sp.CalledProcessError):
        return
    raise AssertionError("unsafe exchange succeeded")


def exercise(home, kind):
    env = {"HOME": str(home), "PATH": "/usr/bin:/bin", "SKYGLIDE_MCP_URL": "http://invalid.invalid"}
    h.ROOT = root = home / ".skyglide-service"
    route.HOME = home
    route.CACHE = cache = home / "Library/Caches/orca-skyglide/bin/skyglide-daemon"
    route.CLI = cli = home / ".local/bin/skyglide"
    route.BACKUP = backup = root / "cli-original"
    root.mkdir(mode=0o700)
    cli.parent.mkdir(parents=True)
    cache.parent.mkdir(parents=True)
    cache.write_text("#!/bin/sh\nexit 88\n")
    cache.chmod(0o700)
    cli.symlink_to(cache)
    inode = cli.lstat().st_ino
    exe = root / h.BINARY
    shutil.copy2(debug / h.BINARY, exe)
    (root / "sha256").write_text(h.digest(exe))
    for name, scope in (("cli","interactive"),("console","console"),("doubao","tasks")):
        sp.run([exe, "--shared-grant", name, scope], env=env, check=True)
    request, desktop, work, comment = make("route-"+kind, kind)
    if kind in ("press", "drive-press", "no_focus"):
        desktop["home"]["children"][0]["children"][1].update(
            label="M4Check42", bounds=dict(x=180,y=154,width=125,height=42))
    p = sp.Popen([debug / "examples/p0_fixture", "--shared-fixture"], env=env,
                 text=True, stdin=sp.PIPE, stdout=sp.PIPE)
    def call(*args, fail=False):
        cp = sp.run([cli,*args], env=env, text=True, capture_output=True, timeout=10)
        assert cp.returncode != 88 and bool(cp.returncode) == fail, (args[0], cp.returncode, cp.stderr[:120])
        return cp.stderr if fail else json.loads(cp.stdout)
    try:
        p.stdin.write(json.dumps(desktop)+"\n")
        p.stdin.flush()
        deadline = time.monotonic()+5
        while not (root/"rpc.sock").is_socket():
            assert time.monotonic()<deadline and p.poll() is None
            time.sleep(.02)
        def install():
            route.change(True, mock=True)
        if kind == "press":
            with patch.object(h, "console_status", return_value={"busy":True}):
                reject(install)
            with patch.object(route, "probe", side_effect=["first","different"]):
                reject(install)
            assert cli.lstat().st_ino == inode and not os.path.lexists(backup)
            cli.rename(home/"saved")
            cli.write_text("foreign")
            reject(install)
            assert cli.read_text()=="foreign"
            cli.unlink()
            (home/"saved").rename(cli)
        install()
        assert backup.lstat().st_ino == inode
        reject(install)
        st = call("status")
        assert st["client"]=="cli" and st["mock"] and st["mode"]=="background"
        restricted=call("--shared","doubao","status")
        assert restricted["scope"]=="tasks" and restricted["instance"]==st["instance"]
        if kind == "grid":
            out=call("--shared","doubao","draft",request["goal"],"--window-id","5002","--request-id",request["request_id"])
            assert out["status"]=="verified" and out["sent"] is False and out["completed_scope"]=="draft_only"
            assert (out["work_ref"],out["comment_ref"])==(work,comment)
            lookup=call("--shared","doubao","draft-status","--request-id",request["request_id"])
            assert lookup["task_id"]==out["task_id"]
            print("restricted draft: pinned third, unique comment, sent=false")
        else:
            app="Google Chrome"
            target=["--pid","1002","--window-id","5002","--session","lane with space"]
            for invalid in (["--shared","console","status"],["--shared","doubao","observe",app,*target],
                            ["status","--url","http://localhost/mcp"],["status","--port=17420"],
                            ["observe",app,*target,"--window-id=9002"],["observe",app,*target,"--lane","x"],
                            ["observe",app,*target[:-2]],["act",app,"click 10 20",*target,"--request-id","reject"]):
                call(*invalid,fail=True)
            ob=call("observe",app,*target,"--mode","background")
            assert ob["window"]["windowId"]==5002
            idx=re.search(r'#(\d+) btn "M4Check42"',ob["compactText"])[1]
            plan=f'click frame:{ob["frame"]}:#{idx}'
            action=["act",app,plan,"--request-id","only-once"]
            for wrong in (target[:-1]+["other"],target[:3]+["9002"]+target[4:],["--pid","1001",*target[2:]],
                          target+["--mode=drive","--mode","background"]):
                call(*action,*wrong,fail=True)
            args=[*action,*target]
            if kind=="drive-press":
                args+=["--mode","drive"]
            result=call("--compact",*args,fail=kind=="no_focus")
            if kind=="no_focus":
                assert "focus_unconfirmed" in result,result
            else:
                assert result["status"]=="ok" and result["mode"]==("drive" if kind=="drive-press" else "background")
                call(*args,fail=True)
            print(kind, "missing binding, wrong lane/window/pid, conflicting modes and role/endpoint overrides refused")
        socket=root/"rpc.sock"
        socket.rename(root/"hidden")
        try:
            call("status",fail=True)
        finally:
            (root/"hidden").rename(socket)
        original=cli.read_bytes()
        cli.write_bytes(b"changed")
        reject(lambda:route.change(False,mock=True))
        cli.write_bytes(original)
        route.change(False,mock=True)
        assert cli.lstat().st_ino==inode and os.readlink(cli)==str(cache) and not backup.exists()
    finally:
        p.terminate()
        trace=json.loads(p.communicate(timeout=6)[0])
        assert p.returncode==0 and not (root/"rpc.sock").exists()
    assert not trace["wrong_window"] and trace["clipboard_unchanged"]
    if kind=="no_focus":
        assert not trace["actions"]
    if kind=="press":
        assert trace["kinds"]==["press"] and trace["foreground"]!=1002,trace
    if kind=="drive-press":
        assert trace["kinds"]==["focus","move","click_single"] and trace["foreground"]==1002,trace
    print("trace",kind,trace["kinds"])


if __name__ == "__main__":
    for kind in ("press", "drive-press", "no_focus", "grid"):
        with tempfile.TemporaryDirectory(dir="/tmp",prefix="sg-route-") as folder:
            exercise(Path(folder).resolve(),kind)
