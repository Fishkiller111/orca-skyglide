"""One local M4 fixture, no self-test traffic. Ctrl-C or timeout closes stdin."""
import datetime
import hashlib
import json
import os
from pathlib import Path
import signal
import socket
import subprocess
import sys
import tempfile

from doubao_preflight import BIN, PATH, corpus


def stop(*_):
    raise KeyboardInterrupt


def receipts(home, work, comment):
    # Read only the fresh mock's private journal. Never emit session IDs or payloads.
    for filename in Path(home, "journal").glob("*/*.json"):
        row = json.loads(filename.read_text())
        valid = (row.get("windowId") == 5002 and row.get("work_ref") == work
                 and row.get("visible_main_comments") == 5 and row.get("sent") is False)
        result = "unverified"
        if valid and row.get("status") == "verified" and row.get("comment_ref") == comment:
            if row.get("completed_scope") == "draft_only" and row.get("draft"):
                result = "unique_draft_unsent"
        elif valid and row.get("status") == "needs_input" and not row.get("draft"):
            if row.get("reason") == "not_in_visible_scope" and row.get("choices") == []:
                result = "missing_no_draft"
            if row.get("reason") == "ambiguous_comment" and len(row.get("choices", [])) == 2:
                result = "ambiguous_no_draft"
        print("receipt", result, flush=True)


def serve(seconds=570):
    if not __debug__ or not 1 <= seconds <= 570:
        raise ValueError("invalid time limit or optimized runtime")
    os.umask(0o077)
    page, work, comment = corpus()
    markers = {r["request_id"]: hashlib.sha256(r["request_id"].encode()).hexdigest()[:10]
               for r in page["allowed"]}
    with tempfile.TemporaryDirectory(prefix="m4-loop-") as home:
        env = dict(HOME=home, TMPDIR=home, SKYGLIDE_TASK_DIR=home + "/journal", SKYGLIDE_TASKS="1")
        child = subprocess.Popen([BIN], cwd=home, env=env, stdin=subprocess.PIPE,
                                 stdout=subprocess.PIPE, text=True, start_new_session=True)
        signals = (signal.SIGINT, signal.SIGTERM, signal.SIGALRM, signal.SIGHUP)
        ready = False
        try:
            for sig in signals:
                signal.signal(sig, stop)
            signal.alarm(seconds)
            end = datetime.datetime.now().astimezone() + datetime.timedelta(seconds=seconds)
            print(json.dumps(page), file=child.stdin, flush=True)
            host, port = child.stdout.readline().strip().split(":")
            assert host == "127.0.0.1" and 0 < int(port) < 65536
            # Verify the actual listener without initializing an MCP session.
            names = subprocess.check_output(
                ["/usr/sbin/lsof", "-nP", "-a", "-p", str(child.pid), "-iTCP", "-sTCP:LISTEN", "-Fn"],
                text=True, timeout=3).splitlines()
            assert [v for v in names if v.startswith("n")] == [f"n{host}:{port}"]
            assert child.poll() is None and not Path(home, "journal").exists()
            ready = True
            print(f"READY http://{host}:{port}{PATH} until {end.isoformat(timespec='seconds')}",
                  flush=True)
            for line in child.stdout:
                event = json.loads(line)
                label = event["case"]
                safe = {"initialize", "initialized", "list", "protocol", "denied", "observe", "status"}
                tag = label if label in safe else markers.get(label, "unknown")
                print("event", tag, int(event["http"]), "actions", len(event["actions"]),
                      "scope_ok", event["windows"] in ([], [5002]), flush=True)
        except KeyboardInterrupt:
            pass
        finally:
            signal.alarm(0)
            for sig in signals:
                signal.signal(sig, signal.SIG_IGN)
            try:
                child.communicate(timeout=4)
            except subprocess.TimeoutExpired:
                child.kill()
                child.wait()
                raise
        assert child.returncode == 0
        if not ready:
            raise SystemExit("stopped before readiness")
        with socket.socket() as sock:
            sock.settimeout(1)
            assert sock.connect_ex((host, int(port))) != 0
        receipts(home, work, comment)
    assert not Path(home).exists()
    print("CLOSED exit=0 port_closed=true temporary_home_removed=true", flush=True)


def once(goal, evidence):
    """One exact synthetic CLI request. No listener, URLs or active desktop."""
    if not __debug__:
        raise SystemExit("run without -O")
    page, _, _ = corpus()
    matches = [r for r in page["allowed"] if r["goal"] == goal]
    if len(matches) != 1:
        raise SystemExit("unsupported synthetic goal")
    req = matches[0]
    req["mode"] = "background"
    page["allowed"] = [req]
    with tempfile.TemporaryDirectory(prefix="m4-once-") as home:
        env = dict(HOME=home, TMPDIR=home, SKYGLIDE_TASK_DIR=home + "/journal", SKYGLIDE_TASKS="1")
        run = subprocess.run([BIN, "draft", goal, "--window-id", str(req["windowId"]),
                              "--request-id", req["request_id"], "--mode", "background"],
                             cwd=home, env=env, input=json.dumps(page) + "\n", text=True,
                             capture_output=True, timeout=8)
        if run.returncode:
            raise SystemExit("synthetic dispatch failed; stop without retry")
        init, trace, result = map(json.loads, run.stdout.splitlines())
        assert init["case"] == "initialize" and init["http"] == trace["http"] == 200
        assert trace["case"] == req["request_id"] and trace["unchanged"]
        assert trace["windows"] in ([], [5002]) and len(trace["actions"]) <= 1
        assert result["mode"] == "background" and result["sent"] is False
        assert result["windowId"] == req["windowId"]
        files = list(Path(home, "journal").glob("*/*.json"))
        assert len(files) == 1
        record = json.loads(files[0].read_text())
        for key in ("task_id", "version", "status", "work_ref", "comment_ref", "draft", "sent"):
            assert result.get(key) == record.get(key)
    marker = hashlib.sha256(req["request_id"].encode()).hexdigest()[:10]
    audit = dict(synthetic=True, request=marker, mode=result["mode"],
                 status=result["status"], reason=result.get("reason"), sent=result["sent"],
                 actions=trace["actions"], windows=trace["windows"], unchanged=trace["unchanged"],
                 work=result.get("work_ref"), comment=result.get("comment_ref"), journal_match=True)
    with tempfile.NamedTemporaryFile("w", dir=evidence, prefix="once-", suffix=".json",
                                     delete=False) as log:
        json.dump(audit, log, ensure_ascii=False)
    print(json.dumps(dict(synthetic=True, receipt=Path(log.name).stem,
                          result=result), ensure_ascii=False))


if __name__ == "__main__":
    if len(sys.argv) == 1:
        serve()
    elif len(sys.argv) == 3 and sys.argv[1] == "--once":
        once(sys.argv[2], Path(__file__).resolve().parent / "results")
    else:
        raise SystemExit("expected --once and a single synthetic goal")
