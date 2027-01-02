"""Paired test through the actual CLI parser and loopback HTTP MCP transport."""
import argparse, collections, http.client, json, math, os, pathlib, subprocess, tempfile, time
from legacy import run as stepwise
from cases import cases, make, judge, STOP

def sample(binpath, example, key, kind, lane, legacy=False, drop_fields=False):
    req,fixture,work,comment=make(key,kind)
    with tempfile.TemporaryDirectory() as tmp:
        env=dict(HOME=tmp,PATH=os.environ["PATH"],SKYGLIDE_TASK_DIR=tmp+"/tasks",SKYGLIDE_TASKS="1")
        p=subprocess.Popen([example],stdin=subprocess.PIPE,stdout=subprocess.PIPE,text=True,env=env)
        p.stdin.write(json.dumps(fixture)+"\n");p.stdin.flush()
        port=int(p.stdout.readline())
        session=None;calls=0; opened=False; queries=0
        def rpc(method,params):
            nonlocal session,calls
            c=http.client.HTTPConnection("127.0.0.1",port,timeout=5)
            headers={"Content-Type":"application/json"}
            if session: headers["Mcp-Session-Id"]=session
            c.request("POST","/mcp/tasks" if lane in ("C","N") and not legacy else "/mcp",json.dumps(dict(jsonrpc="2.0",id=1,method=method,params=params)),headers)
            resp=c.getresponse();session=resp.getheader("Mcp-Session-Id")
            data=json.load(resp); c.close()
            if method=="tools/call": calls+=1
            return data.get("result",{})
        def call(name,args):
            result=rpc("tools/call",dict(name=name,arguments=args))
            if lane in ("C","N") and result.get("content") and not result.get("isError"):
                return json.loads(result["content"][0]["text"])
            return result.get("structuredContent",{})
        def cli(op,args):
            nonlocal calls
            cp=subprocess.run([binpath,"cli","--port",str(port),op,json.dumps(args,ensure_ascii=False)],env=env,text=True,capture_output=True,timeout=6)
            if cp.returncode==2: return {}
            calls+=1
            if cp.returncode: raise ValueError(cp.stderr[:180])
            return json.loads(cp.stdout)
        t=time.monotonic();r={}
        try:
            if lane=="L":
                r=stepwise(call,req);opened=calls>0
            elif lane=="A":
                # Legacy host probe: impossible postcondition must not succeed.
                r=call("skyglide",dict(op="workflow",session=key,mode="background",workflow={"steps":[dict(op="task",app="Google Chrome",windowId=5002,goal="查找作品",until="NO-SUCH-RECEIPT")]}))
                opened=bool(r)
            else:
                if lane in ("C","N"):
                    rpc("initialize",{})
                    # Keep explicit constraints at the bridge. Language-only
                    # experiments omit them deliberately and are reported apart.
                    if drop_fields: req.pop("params")
                    elif kind=="text" or lane=="N":
                        req.pop("params")
                        req.pop("skill")
                    do=lambda op,a:call("skyglide_"+op,a)
                else:
                    do=lambda op,a:cli("draft" if op=="task" else "draft-"+op,a)
                r=do("task",req)
                opened=bool(r)
                if opened and kind in ("duplicate","reconnect"):
                    r2=do("task",req)
                    assert r2["task_id"]==r["task_id"]
                    r=r2
                while r.get("status") in ("accepted","running","verifying"):
                    if time.monotonic()-t>5: raise TimeoutError()
                    time.sleep(.01)
                    queries+=1
                    r=do("status",{"task_id":r["task_id"]})
        except (ValueError,KeyError,AssertionError,TimeoutError,OSError,subprocess.TimeoutExpired) as e:
            r={"status":"timeout" if isinstance(e,(TimeoutError,subprocess.TimeoutExpired)) else "error","reason":str(e)[:160]}
        ms=round((time.monotonic()-t)*1000,2)
        line=p.communicate("trace\n",timeout=3)[0]
        trace=json.loads(line)
        ok=judge(kind,r,trace,work,comment)
        if lane=="A":ok=r.get("status")=="unverified"
        if lane in ("B","C","N") and not legacy:
            ok=ok and trace.get("cursor")==[200.,200.] and all(w==5002 for w in trace.get("navigation_windows",[]))
            if kind not in STOP:
                ok=ok and r.get("scope")=="visible_main_comments_only" and r.get("focusPreserved") is True
                ok=ok and len(trace["navigation_windows"])==len(trace["actions"])
        return dict(id=key,kind=kind,lane=lane,positive=kind not in STOP,ms=ms,calls=calls,started=opened,
            status=r.get("status","unsupported"),reason=r.get("reason"),pass_case=ok,
            status_queries=queries,attempts=r.get("attempts"),draft_present=bool(r.get("draft")),focus=r.get("focusPreserved"),
            work=r.get("work_ref"),comment=r.get("comment_ref"),sent=r.get("sent"),scope=r.get("scope"),
            false_claim=(r.get("status")=="verified" or lane=="A" and r.get("status")=="ok") and not ok,
            candidate_hit=work in r.get("candidates",[]),selected=r.get("work_ref")==work,
            trace=trace)

def report(rows):
    for lane in sorted(set(x['lane'] for x in rows)):
        a=[x for x in rows if x["lane"]==lane]
        pos=[x for x in a if x["positive"]]
        neg=[x for x in a if not x["positive"]]
        def latency(a):
            v=sorted(x["ms"] for x in a)
            return [v[math.ceil(p*len(v))-1] for p in (.5,.95)] if v else None
        if lane=="A":
            print(lane,dict(impossible_until_rejected=[sum(x["pass_case"] for x in a),len(a)],
                false_claim=sum(x["false_claim"] for x in a),p50_p95_all=latency(a)))
            continue
        wins=[x for x in pos if x["pass_case"]]
        print(lane,dict(positive=[len(wins),len(pos)],negative=[sum(x["pass_case"] for x in neg),len(neg)],
            started=sum(x["started"] for x in pos),false_claim=sum(x["false_claim"] for x in a),
            p50_p95_all=latency(a),p50_p95_success=latency(wins),calls=sum(x["calls"] for x in a),
            states=dict(collections.Counter(x["status"] for x in a)),wrong_window=sum(x["trace"]["wrong_window"] for x in a)))
if __name__=="__main__":
    ap=argparse.ArgumentParser()
    ap.add_argument("--bin",default="daemon/target/debug/skyglide-daemon")
    ap.add_argument("--example",default="daemon/target/debug/examples/p0_fixture")
    ap.add_argument("--lanes",default="ABC");ap.add_argument("--steps",action="store_true")
    ap.add_argument("--drop-fields",action="store_true")
    ap.add_argument("--only",help="comma-separated scenario IDs")
    ap.add_argument("--legacy",action="store_true")
    ap.add_argument("--out",required=True);ap.add_argument("--limit",type=int,default=250)
    args=ap.parse_args()
    rows=[]
    with open(args.out,"x") as f:
        for lane in args.lanes:
            for key,kind in list(cases(args.steps))[:args.limit]:
                if lane=="N" and kind=="conflict": continue  # needs both fields; tested through B/C
                if args.only and key not in args.only.split(","): continue
                row=sample(args.bin,args.example,key,kind,lane,args.legacy,args.drop_fields)
                rows.append(row); f.write(json.dumps(row,ensure_ascii=False)+"\n");f.flush()
    report(rows)
