"""No GUI. Use the existing mock desktop with real CLI, stdio and Unix transports."""
import json
import os
from pathlib import Path
import socket
import re
import subprocess as sp
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "bench/p0"))
from cases import make

BIN = ROOT / "daemon/target/debug/skyglide-daemon"
FIXTURE = BIN.parent / "examples/p0_fixture"


def exercise(base, kind):
    env = {"HOME": base, "PATH": "/usr/bin:/bin"}
    root = Path(base) / ".skyglide-service"
    root.mkdir(mode=0o700)
    sock = root / "rpc.sock"
    request, desktop, work, comment = make("shared-check", kind)
    if kind in ("press","drive-press"):
        button=desktop["home"]["children"][0]["children"][1]
        button.update(label="M4Check42",bounds=dict(x=180,y=154,width=125,height=42))
    request = {k:request[k] for k in ("request_id","goal","windowId","mode")}
    for name, scope in [("cli", "interactive"), ("orca", "background"), ("codex", "background"),
                        ("doubao", "tasks"), ("agent", "tasks")]:
        sp.run([BIN, "--shared-grant", name, scope], env=env, check=True)

    def cli(name, *args, fail=False):
        cp = sp.run([BIN, "cli", "--shared", name, *args], env=env,
                    capture_output=True, text=True, timeout=10)
        assert bool(cp.returncode) == fail, (name, args[:1], cp.returncode, cp.stderr[:150])
        return cp.stderr if fail else json.loads(cp.stdout)

    def rpc(name, tool=None, args=None, method="tools/call"):
        msg = dict(jsonrpc="2.0", id=5, method=method,
                   params=dict(name=tool, arguments=args) if tool else {})
        cp = sp.run([BIN, "--shared-mcp", name], env=env, input=json.dumps(msg)+"\n",
                    capture_output=True, text=True, check=True, timeout=10)
        r = json.loads(cp.stdout)
        assert r["id"] == 5
        if "error" in r:
            return r["error"]["message"]
        if method != "tools/call":
            return r["result"]
        return r["result"]["structuredContent"] if not r["result"]["isError"] else r["result"]["content"][0]["text"]

    def start(duplicate=False):
        p = sp.Popen([FIXTURE, "--shared-fixture"], env=env, stdin=sp.PIPE, stdout=sp.PIPE, text=True, stderr=sp.DEVNULL if duplicate else None)
        p.stdin.write(json.dumps(desktop)+"\n")
        p.stdin.flush()
        return p

    def ready(p):
        for _ in range(100):
            assert p.poll() is None
            if sock.is_socket():
                try:
                    return cli("cli", "status")
                except AssertionError:
                    pass
            time.sleep(.03)
        raise RuntimeError("socket not ready")

    def stop(p):
        if p.poll() is None:
            p.terminate()
        stdout, _ = p.communicate(timeout=6)
        assert p.returncode == 0 and not sock.exists(), p.returncode
        return json.loads(stdout)

    p = start()
    try:
        health = ready(p)
        assert health["mock"] and health["acceptingActions"]
        assert sock.stat().st_mode & 0o077 == 0
        iid = health["instance"]
        if kind in ("press","drive-press"):
            a=dict(op="observe",app="Google Chrome",pid=1002,windowId=5002,session="single")
            ob=rpc("cli","skyglide",a)
            idx=re.search(r'#(\d+) btn "M4Check42"',ob["compactText"])[1]
            mode=["--mode","drive"] if kind=="drive-press" else []
            result=cli("cli","act",a["app"],f'click frame:{ob["frame"]}:#{idx}',"--pid","1002",
                        "--window-id","5002","--session","single","--request-id","press-once",*mode)
            again=dict(a,op="act",plan=f'click frame:{ob["frame"]}:#{idx}',request_id="press-once")
            if mode:
                again["mode"]="drive"
            denial=rpc("cli","skyglide",again)
            assert denial in ("unbound_frame","already_attempted_check_result"),denial
            print(kind,result["mode"],result["status"],result.get("route"),"replay",denial)
            assert result["status"]=="ok" and result["mode"]==("drive" if mode else "background")
        elif kind == "delayed":
            with ThreadPoolExecutor(4) as pool:
                peers = list(pool.map(lambda n: rpc(n, "skyglide", {"op":"status"}),
                                      ["orca","codex","doubao","agent"]))
            assert all(h["instance"] == iid for h in peers)
            assert [h["client"] for h in peers] == ["orca","codex","doubao","agent"]
            assert rpc("orca", method="initialize")["serverInfo"]["name"] == "skyglide-shared"
            assert len(rpc("doubao", method="tools/list")["tools"]) == 6
            print("same instance", iid[:8], "5 clients incl. CLI, 4 concurrent stdio clients disconnected")
            # Synthetic credentials from this temporary mock only. Never print them.
            token=json.loads((root/"client-orca.json").read_text())["owner"]
            pair=f"Authorization: Bearer {token}\r\n"
            for extra,code in [("",403), (pair+"X-SkyGlide-Client: codex\r\n",401),
                               (pair+"X-SkyGlide-Client: orca\r\nOrigin: https://invalid.invalid\r\n",403),
                               (pair*2+"X-SkyGlide-Client: orca\r\n",403)]:
                with socket.socket(socket.AF_UNIX) as s:
                    s.settimeout(2)
                    s.connect(str(sock))
                    body=b'{"id":1,"jsonrpc":"2.0","method":"tools/list"}'
                    s.sendall(("POST /mcp HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\n"
                               +extra+f"Content-Length: {len(body)}\r\n\r\n").encode()+body)
                    assert s.recv(512).startswith(f"HTTP/1.1 {code}".encode())
            (root/"client-agent.json").chmod(0o644)
            assert "unavailable" in cli("agent","status",fail=True)
            (root/"client-agent.json").unlink()
            assert "unavailable" in cli("agent","status",fail=True)
            print("mismatched token, Origin, duplicate auth, unsafe or removed grant rejected")
            assert "unavailable" in cli("invalid", "status", fail=True)
            assert "override" in cli("cli", "--port", "17420", "status", fail=True)
            other = start(True)
            assert other.wait(5) != 0 and cli("cli", "status")["instance"] == iid
            print("singleton, no auth, absent credential and endpoint override rejected")
            args = dict(op="observe", app="Google Chrome", pid=1002, windowId=5002, session="same")
            assert rpc("doubao","skyglide",args)=="scope_denied"
            assert rpc("orca","skyglide",dict(args,windowId=0))=="window_required"
            ob=rpc("orca","skyglide",args)
            assert ob["window"]["windowId"]==5002
            act=dict(args,op="act",plan="click frame:"+ob["frame"]+":#1",request_id="123")
            assert rpc("codex","skyglide",act)=="unbound_frame"
            assert rpc("orca","skyglide",dict(act,mode="drive"))=="mode_denied"
            assert rpc("orca","skyglide",dict(act,allowRisky=True))=="unsupported_field"
            assert rpc("orca","skyglide",dict(act,plan="click #1"))=="only_single_frame_click"
            print("session/target and role isolation OK")
            a = sp.Popen([BIN,"cli","--shared","doubao","draft",request["goal"],
                          "--window-id","5002","--request-id",request["request_id"]],
                         env=env, stdout=sp.PIPE)
            deadline=time.monotonic()+5
            while not any(json.loads(f.read_text())["status"]=="verifying" for f in (root/"tasks").glob("*/*.json")):
                assert time.monotonic()<deadline and a.poll() is None
                time.sleep(.002)
            a.terminate()
            a.communicate(timeout=2)
            with ThreadPoolExecutor(4) as pool:
                same=list(pool.map(lambda _: rpc("doubao","skyglide_task",request),range(4)))
            assert len({v["task_id"] for v in same})==1
            while True:
                out=cli("doubao","draft-status","--request-id",request["request_id"])
                if out["status"] not in ("verifying","accepted","running"):
                    break
                assert time.monotonic()<deadline
                time.sleep(.02)
            assert out["status"]=="verified" and out["sent"] is False and out["work_ref"]==work and out["comment_ref"]==comment
            assert rpc("codex","skyglide_status",{"task_id":out["task_id"]})=="task_not_found"
            assert rpc("doubao","skyglide_task",dict(request,windowId=5001))=="request_id_conflict"
        else:
            out=cli("doubao","draft",request["goal"],"--window-id","5002","--request-id",request["request_id"])
            assert out["status"]!="verified" and not out["sent"]
            print(kind, out["status"],out.get("reason"))
    finally:
        trace=stop(p)
    assert not trace["wrong_window"] and trace["clipboard_unchanged"]
    if kind=="delayed":
        assert trace["navigation_windows"] == [5002], trace
        p=start()
        try:
            assert ready(p)["instance"]!=iid
            assert rpc("doubao","skyglide_task",request)["task_id"]==out["task_id"]
        finally:
            assert stop(p)["actions"]==[]
        print("CLI disconnect after intent, 4 duplicates, 1 navigation, restart replay 0, sent=false")
    elif kind == "press":
        assert trace["kinds"]==["press"],trace
    elif kind in ("denied","no_focus"):
        assert not trace["actions"]


if __name__=="__main__":
    for variant in ["delayed","ambiguous","denied","no_focus","takeover","press","drive-press"]:
        with tempfile.TemporaryDirectory(dir="/tmp") as home:
            exercise(home,variant)
