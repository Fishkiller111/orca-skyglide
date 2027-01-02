"""Synthetic preflight only. No host, client configuration, model or browser."""
import copy
import hashlib
import http.client
import json
from pathlib import Path
import socket
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "bench/p0"))
from cases import make

BIN = ROOT / "daemon/target/debug/examples/m4_doubao_mock"
PATH = "/mcp/tasks"
TOOLS = {"skyglide_" + n for n in ("task", "status", "observe", "continue", "cancel")}


def corpus():
    original, page, work, comment = make("fault-demo", "demo")
    assert work == "915659" and comment == "915699"
    rows = page["panel"]["children"][0]["children"][-1]["children"]
    for i in range(2):
        extra = copy.deepcopy(next(r for r in rows if r["value"] == comment))
        extra["value"] = str(int(comment) + i + 1)
        extra["children"][1]["label"] = ("请问时间？", "时间有变化吗？")[i]
        old, new = extra["path"], extra["path"].rsplit(".", 1)[0] + "." + str(len(rows))
        for node in [extra] + extra["children"]:
            node["path"] = node["path"].replace(old, new, 1)
        rows.append(extra)
    page["allowed"] = [
        dict(request_id="db4-" + key, windowId=5002, goal=original["goal"].replace("价格", hint))
        for key, hint in (("one", "价格"), ("none", "地址"), ("two", "时间"))
    ]
    return page, work, comment


def check(address, page, work, comment):
    session = {}
    seq = 0

    def rpc(method, params=None, expected=200, path=PATH, extra=None):
        nonlocal seq
        seq += 1
        conn = http.client.HTTPConnection(*address, timeout=4)
        message = dict(jsonrpc="2.0", id=seq, method=method, params=params or {})
        if method == "notifications/initialized":
            del message["id"]
        try:
            conn.request("POST", path, json.dumps(message), {
                "Content-Type": "application/json", **session, **(extra or {})})
            response = conn.getresponse()
            body = response.read()
            assert response.status == expected, (method, response.status, expected)
            if expected != 200:
                return
            if method == "initialize":
                session["Mcp-Session-Id"] = response.getheader("Mcp-Session-Id")
                assert session["Mcp-Session-Id"]
            answer = json.loads(body)
            assert answer["id"] == seq
            result = answer["result"]
            if method != "tools/call":
                return result
            assert not result["isError"]
            assert json.loads(result["content"][0]["text"]) == result["structuredContent"]
            return result["structuredContent"]
        finally:
            conn.close()

    for path in ("/mcp", "/config", "/voice/start", "/status", "/planner/warm"):
        rpc("initialize", expected=404, path=path)
    rpc("initialize", expected=403, extra={"Origin": "http://localhost"})
    rpc("initialize", expected=403, extra={"Host": "example.invalid"})
    rpc("tools/list", expected=401)
    rpc("tools/list", expected=401, extra={"Mcp-Session-Id": "unissued"})
    hello = rpc("initialize", dict(protocolVersion="2025-03-26", capabilities={},
                                  clientInfo=dict(name="synthetic", version="1")))
    assert hello["serverInfo"]["name"] == "skyglide-draft"
    assert hello["protocolVersion"] == "2025-03-26"
    rpc("notifications/initialized", expected=202)
    tools = rpc("tools/list")["tools"]
    assert len(tools) == 5 and {t["name"] for t in tools} == TOOLS
    for name, args in [
        ("skyglide", {"op": "status"}), ("skyglide_continue", {}), ("skyglide_cancel", {}),
        ("skyglide_observe", {"windowId": 9002}),
        ("skyglide_task", dict(page["allowed"][0], windowId=9002)),
        ("skyglide_task", dict(page["allowed"][0], goal="不在合成白名单")),
        ("skyglide_task", dict(page["allowed"][0], mode="drive")),
    ]:
        rpc("tools/call", dict(name=name, arguments=args), 403)
    print("synthetic client only: 5 definitions, 16/16 boundary checks, no generic routes")
    for args, reason in zip(page["allowed"], [None, "not_in_visible_scope", "ambiguous_comment"]):
        call = dict(name="skyglide_task", arguments=args)
        r = rpc("tools/call", call)
        assert r["work_ref"] == work and r["visible_main_comments"] == 5
        assert r["sent"] is False and "未发送" in r["summary"]
        if reason:
            assert r["status"] == "needs_input" and r["reason"] == reason and not r.get("draft")
            assert len(r["choices"]) == (2 if reason == "ambiguous_comment" else 0)
        else:
            assert r["status"] == "verified" and r["comment_ref"] == comment
            assert r["draft"] and r["completed_scope"] == "draft_only"
        query = dict(name="skyglide_status", arguments={"task_id": r["task_id"]})
        assert rpc("tools/call", query) == r == rpc("tools/call", call)
        marker = hashlib.sha256(args["request_id"].encode()).hexdigest()[:10]
        print(marker, args["windowId"], args["goal"], r["status"], reason or r["comment_ref"],
              r.get("draft", ""), r["summary"], "sent=false, status/replay OK")


def main():
    if not __debug__:
        raise RuntimeError("run without -O")
    page, work, comment = corpus()
    with tempfile.TemporaryDirectory(prefix="m4-db-") as home:
        env = dict(HOME=home, SKYGLIDE_TASK_DIR=home + "/journal", SKYGLIDE_TASKS="1")
        proc = subprocess.Popen([BIN], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        try:
            print(json.dumps(page), file=proc.stdin, flush=True)
            host, port = proc.stdout.readline().strip().split(":")
            assert host == "127.0.0.1"
            address = host, int(port)
            print("loopback", host, port, "pid", proc.pid)
            check(address, page, work, comment)
        finally:
            try:
                out, _ = proc.communicate(timeout=5)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()
                raise
            assert proc.returncode == 0
        with socket.socket() as s:
            s.settimeout(1)
            assert s.connect_ex(address) != 0
        traces = [json.loads(line) for line in out.splitlines()]
        assert [(t["case"], t["http"]) for t in traces
                if t["http"] < 300 and t["case"] in ("initialize", "initialized", "list")] == [
                    ("initialize", 200), ("initialized", 202), ("list", 200)]
        assert sum(t["case"] == "denied" and t["http"] == 403 for t in traces) == 7
        print("HTTP initialize 200, initialized 202, tools/list 200, 7 denied calls traced")
        assert all(not t["actions"] and not t["windows"] for t in traces if not t["case"].startswith("db4-"))
        for args in page["allowed"]:
            pair = [t for t in traces if t["case"] == args["request_id"]]
            assert [t["actions"] for t in pair] == [[["press", "作品" + work]], []], pair
            assert [t["windows"] for t in pair] == [[5002], []], pair
        print("3/3 synthetic cases, 3 mock navigations, 0 replay actions, 0 writes, 0 wrong windows")
    assert not Path(home).exists()
    print("mock exited 0, loopback closed, isolated HOME/journal removed")


if __name__ == "__main__":
    main()
