"""Candidate CLI subprocess vs real HTTP MCP. Only synthetic mock windows."""
import json
from pathlib import Path
import subprocess
import tempfile
import time

from doubao_local import once
from doubao_preflight import ROOT, corpus
from faults import Desktop

BIN = ROOT / "daemon/target/debug/skyglide-daemon"
MOCK = BIN.parent / "examples/p0_fixture"


def lost_response():
    with tempfile.TemporaryDirectory() as home:
        d = Desktop(home, "delayed", MOCK)
        base = [BIN, "cli", "--port", str(d.port)]
        env = dict(HOME=home, SKYGLIDE_TASK_DIR=home + "/cli")
        key = "disconnect-once"
        proc = subprocess.Popen(base + ["draft", d.req["goal"], "--request-id", key,
                                       "--window-id", "5002"], env=env, stdout=subprocess.PIPE)
        try:
            # Disconnect our synthetic caller only after the navigation intent is durable.
            end = time.monotonic() + 3
            while not any(json.loads(p.read_text())["status"] == "verifying"
                          for p in Path(home, "tasks").glob("*/*.json")):
                assert time.monotonic() < end and proc.poll() is None
                time.sleep(.002)
            proc.terminate()
            assert proc.communicate(timeout=2)[0] == b""
            while True:
                r = json.loads(subprocess.check_output(
                    base + ["draft-status", "--request-id", key], env=env, timeout=3))
                if r["status"] not in ("verifying", "accepted", "running"):
                    break
                assert time.monotonic() < end
                time.sleep(.03)
            assert r["status"] == "verified" and r["comment_ref"] == d.comment
            assert r["sent"] is False and r["mode"] == "background"
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=2)
            actions = d.close()
        assert actions == ["作品" + d.work]
        print("dropped CLI response: recovered by key, one navigation, zero resubmissions")


def exercise(lane, kind):
    with tempfile.TemporaryDirectory() as home:
        d = Desktop(home, kind, MOCK)
        key, goal = d.req["request_id"], d.req["goal"]
        env = dict(HOME=home, SKYGLIDE_TASK_DIR=home + "/cli")
        def cli(*argv, fail=0):
            r = subprocess.run([BIN, "cli", "--port", str(d.port), *argv],
                               text=True, capture_output=True, env=env, timeout=10)
            assert r.returncode == fail, (kind, r.returncode, r.stderr[:180])
            return r.stderr if fail else json.loads(r.stdout)

        short = ["draft", goal, "--window-id", "5002", "--request-id", key]
        try:
            if kind in ("explicit", "default"):
                mode = "drive" if kind == "explicit" else "background"
                plan = "click 333 333" if kind == "explicit" else "wait 10"
                if lane == "cli":
                    args = ["--mode", "drive"] if kind == "explicit" else []
                    r = cli("act", "Google Chrome", plan, "--window-id", "5002",
                            "--session", "mock-test", "--no-observe", *args)
                else:
                    a = dict(op="act", app="Google Chrome", plan=plan,
                             windowId=5002, session="mock-test", observeAfter=False)
                    if kind == "explicit":
                        a["mode"] = mode
                    reply, _ = d.rpc("tools/call", dict(name="skyglide", arguments=a), path="/mcp")
                    r = reply["structuredContent"]
                assert r["mode"] == mode and r["status"] == "ok", r
            elif kind == "invalid":
                if lane == "cli":
                    for args in [short[:-2], short[:2] + short[4:], short + ["--mode", "drive"],
                                 short + ["--allow-risky"], short + ["--window-id", "9002"],
                                 short + ["--no-observe"], short + ["--mode", "background", "--mode", "drive"]]:
                        cli(*args, fail=2)
                    assert "unavailable" in cli("draft-status", "--request-id", key, fail=1)
                else:
                    for op in ("observe", "continue", "status", "cancel"):
                        assert d.call(op, dict(windowId=5002, mode="drive")) == "unsupported_scope"
                    assert d.call(args={"goal":goal, "windowId":5002}) == "invalid_request"
                    assert d.call(args=dict(d.req, mode="drive"))["status"] == "rejected"
                r = dict(status="denied")
            else:
                if lane == "cli":
                    r = cli(*short)
                    assert cli("draft-status", "--request-id", key) == r
                    assert cli(*short) == r
                else:
                    req = dict(request_id=key, windowId=5002, goal=goal)
                    r = d.call(args=req)
                    assert d.call("status", dict(task_id=r["task_id"])) == r
                    assert d.call(args=req) == r
                assert r["mode"] == "background" and r["sent"] is False
                if kind in ("grid", "reorder", "panel", "drive_default"):
                    assert r["status"] == "verified" and r["focusPreserved"]
                    assert r["comment_ref"] == d.comment and r["work_ref"] == d.work
                    assert r["position"] == 3 and r["include_pinned"] and r["draft"]
                else:
                    assert r["status"] != "verified" and not r.get("draft")
                    if kind in ("foreground", "no_focus"):
                        assert r["backgroundUnavailable"] is True
                    if kind == "ambiguous":
                        assert r["reason"] == "ambiguous_comment" and len(r["choices"]) == 2
                    if kind == "takeover":
                        assert r["focusPreserved"] is False
        finally:
            data, _ = d.p.communicate("trace\n", timeout=5)
            assert d.p.returncode == 0
        t = json.loads(data)
        assert t["clipboard_unchanged"] and not t["wrong_window"], t
        if kind == "explicit":
            assert any("click" in event for event in t["kinds"]), t
        else:
            assert t["cursor"] == [200, 200] and "focus" not in t["kinds"], t
            expected = [] if kind in ("invalid", "foreground", "no_focus", "default", "denied", "wrong_bundle", "missing_bundle") else ["作品"+d.work]
            if kind == "panel":
                expected.append("评论")
            assert t["actions"] == expected, t
            assert t["navigation_windows"] == [5002] * len(expected), t
        print(lane, kind, r.get("mode", "-"), r["status"], r.get("reason"), t["kinds"])


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("run without -O")
    lost_response()
    for kind in ("grid", "reorder", "panel", "ambiguous", "denied", "invalid", "foreground",
                 "no_focus", "takeover", "read_failure", "default", "explicit", "wrong_bundle", "missing_bundle", "drive_default"):
        for lane in ("cli", "mcp"):
            exercise(lane, kind)
    with tempfile.TemporaryDirectory() as tmp:
        for req in corpus()[0]["allowed"]:
            once(req["goal"], tmp)
        rows = [json.loads(p.read_text()) for p in Path(tmp).glob("once-*.json")]
        assert len(rows) == 3 and {r["reason"] for r in rows} == {None,"not_in_visible_scope","ambiguous_comment"}
        assert all(r["unchanged"] and r["journal_match"] and r["windows"] == [5002] for r in rows)
    print("PASS 30 transport cases and 3 isolated CLI cases, synthetic only")
