"""Cold or primed local, synthetic paired trials. No client replacement or live GUI."""
from collections import defaultdict
from pathlib import Path
from time import perf_counter, sleep
import argparse
import http.client
import json
import os
import random
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import legacy
from cases import cases, judge, make, STOP

ROOT = Path(__file__).resolve().parents[3]
OLD = ROOT / ".git/p0-796df8f38abb/p0_fixture"
FIXTURE = ROOT / "daemon/target/debug/examples/p0_fixture"
CLI = ROOT / "daemon/target/debug/skyglide-daemon"
LIMIT = 5.0

def ms(start):
    return round((perf_counter() - start)*1000, 3)

def sample(key, kind, lane, primed, probe, turn, before=None):
    req,fixture,work,comment = make(key, kind)
    old = lane == "L"
    is_cli = lane.endswith("B")
    direct = lane in ("L", "L2")
    executable = OLD if old else FIXTURE
    binary = CLI
    if lane.startswith("pre"):
        assert before is not None
        executable, binary = before/"pre-fixture", before/"pre-cli"
        if probe:
            probe = before/"probe-before"
    if probe and not direct:
        executable, binary = probe/"fixture", probe/"cli"
    with tempfile.TemporaryDirectory() as tmp:
        env = dict(PATH=os.environ["PATH"], HOME=tmp, SKYGLIDE_TASK_DIR=tmp+"/tasks",
                   SKYGLIDE_TASKS="1", NO_PROXY="*")
        start = perf_counter()
        p = subprocess.Popen([executable], stdin=subprocess.PIPE,stdout=subprocess.PIPE,
                             stderr=subprocess.PIPE,text=True,env=env)
        p.stdin.write(json.dumps(fixture)+"\n")
        p.stdin.flush()
        port = int(p.stdout.readline())
        startup_ms = ms(start)
        session = None
        calls = []
        clocks = defaultdict(list)
        cli_log = ""
        def remaining():
            left = deadline-perf_counter()
            if left <= 0: raise TimeoutError()
            return left
        def rpc(method, params):
            nonlocal session
            c = http.client.HTTPConnection("127.0.0.1",port,timeout=remaining())
            headers = {"Content-Type":"application/json"}
            if session: headers["Mcp-Session-Id"] = session
            body = json.dumps(dict(jsonrpc="2.0",method=method,params=params,id=1))
            c.request("POST", "/mcp" if direct else "/mcp/tasks",body,headers)
            response = c.getresponse()
            session = response.getheader("Mcp-Session-Id")
            data = json.load(response)["result"]
            c.close()
            return data
        def call(tool,args):
            nonlocal cli_log
            started = perf_counter()
            op = args.get("op",tool)
            if is_cli:
                cmd = "draft" if tool=="skyglide_task" else "draft-status"
                cp = subprocess.run([binary,"cli","--port",str(port),cmd,json.dumps(args,ensure_ascii=False)],
                                    env=env,text=True,capture_output=True,timeout=remaining(),check=True)
                cli_log += cp.stderr
                result = json.loads(cp.stdout)
            else:
                payload = rpc("tools/call",dict(name=tool,arguments=args))
                assert not payload.get("isError"), payload
                result = payload["structuredContent"] if direct else json.loads(payload["content"][0]["text"])
            calls.append([op,ms(started)])
            return result
        def observe_delay(seconds):
            t = perf_counter()
            sleep(min(seconds, remaining()))
            clocks["poll"].append(ms(t))
        deadline = perf_counter()+LIMIT
        init_ms = 0.0
        if not is_cli:
            start = perf_counter()
            rpc("initialize",{})
            init_ms = ms(start)
        prep_ms = 0.0
        if primed:
            # Trigger no navigation. The next task always gets a new request ID.
            start = perf_counter()
            if direct:
                call("skyglide",dict(op="observe",windowId=5002,app="Google Chrome",som=True,
                                    maxNodes=160,session="other"))
            else:
                dummy = dict(req,request_id="warmup",mode="background",
                             goal="在我的第三个作品中找到小林询问价格的留言，准备回复草稿，不发送",
                             params=dict(req["params"],position=1))
                warm = call("skyglide_task",dummy)
                assert warm.get("reason")=="goal_conflict" and not warm["attempts"]
            prep_ms = ms(start)
            calls.clear()
            cli_log = ""
        start = perf_counter()
        deadline = start+LIMIT
        try:
            if direct:
                original_sleep = legacy.sleep
                try:
                    legacy.sleep = observe_delay
                    r = legacy.run(call,req)
                finally:
                    legacy.sleep = original_sleep
            else:
                r = call("skyglide_task",req)
                while r.get("status") in ("accepted","running","verifying"):
                    sleep(min(.01,remaining()))
                    r = call("skyglide_status",{"task_id":r["task_id"]})
            remaining()
        except (TimeoutError,subprocess.TimeoutExpired):
            r = {"status":"timeout"}
        elapsed = ms(start)
        # Record deliberate duplicate/reconnect calls separately from completion.
        replay_ms = 0.0
        if not direct and kind in ("duplicate","reconnect") and r.get("task_id"):
            deadline = perf_counter()+LIMIT
            t = perf_counter()
            assert call("skyglide_task",req) == r
            replay_ms = ms(t)
        out,err = p.communicate("trace\n",timeout=4)
        assert not p.returncode
        trace = json.loads(out)
        if probe and not direct:
            # Warm-up always ends with a failed parameter check and two journal writes.
            lines = [s for s in err.splitlines() if s.startswith("M4 ")]
            if primed:
                end = [i for i,s in enumerate(lines) if s.startswith("M4 sync_bind ")]
                assert len(end)>=3,lines
                lines=lines[end[2]:]
            for line in lines + cli_log.splitlines():
                if line.startswith("M4 "):
                    _,name,n = line.split()
                    clocks[name].append(int(n)/1000)
        ok = judge(kind,r,trace,work,comment)
        if not direct:
            ok &= trace.get("cursor")==[200,200] and r.get("sent") is False
            ok &= all(w==5002 for w in trace["navigation_windows"])
            if kind not in STOP:
                ok &= r.get("focusPreserved") is True and r["scope"]=="visible_main_comments_only"
                ok &= len(trace["actions"])==len(trace["navigation_windows"])
        return dict(id=key,kind=kind,positive=kind not in STOP,lane=lane,primed=primed,turn=turn,
                    startup_ms=startup_ms,init_ms=init_ms,prep_ms=prep_ms,ms=elapsed,
                    replay_ms=replay_ms,calls=calls,clocks=clocks,status=r.get("status"),
                    reason=r.get("reason"),pass_case=ok,trace=trace)

if __name__=="__main__":
    ap=argparse.ArgumentParser()
    ap.add_argument("--probe",type=Path)
    ap.add_argument("--original",type=Path)
    ap.add_argument("--before",type=Path)
    ap.add_argument("--lanes",default="L,L2,B,C")
    ap.add_argument("--rounds",type=int,default=3)
    ap.add_argument("--cold",action="store_true")
    ap.add_argument("--profile-set",action="store_true")
    ap.add_argument("--out",required=True)
    args=ap.parse_args()
    if args.original: OLD = args.original
    lanes=args.lanes.split(",")
    samples=list(cases())
    # Small fixed timing set, all 50 tasks used for main comparison.
    if args.profile_set:
        samples=[samples[i] for i in (0,2,3,5,6,10,18,19,20,22,24,26,27,35,36,43)]
    with open(args.out,"x") as stream:
        for turn in range(args.rounds):
            order=samples[:]
            random.Random(7200+turn).shuffle(order)
            for i,(key,kind) in enumerate(order):
                rot=(i+turn)%len(lanes)
                for lane in lanes[rot:]+lanes[:rot]:
                    result=sample(key,kind,lane,not args.cold,args.probe,turn,args.before)
                    print(json.dumps(result,ensure_ascii=False,separators=(",",":")),file=stream,flush=True)
                    if not result["pass_case"] and lane!="L":
                        print("FAILED",key,kind,lane,result["status"])
