"""Black-box recovery drills against isolated HTTP MCP processes and synthetic AX."""
import argparse, concurrent.futures, http.client, json, os, pathlib, subprocess, tempfile, time
from cases import make

class Desktop:
    def __init__(self, root, kind, exe, session=None, enabled=True):
        self.req, fixture, self.work, self.comment=make("fault-"+kind,kind)
        if kind=="reorder":
            fixture["first"]=json.loads(json.dumps(fixture["home"]))
            cards=fixture["home"]["children"][0]["children"][-1]["children"]
            current=next(i for i,c in enumerate(cards) if c["label"]=="作品"+self.work)
            other=(current+1)%len(cards)
            for field in ("bounds","path"):
                cards[current][field],cards[other][field]=cards[other][field],cards[current][field]
            cards[current],cards[other]=cards[other],cards[current]
        if kind in ("restore_top","missing_top"):
            web=fixture["home"]["children"][0]
            web["bounds"].update(y=-200,height=1400)
            if kind=="restore_top": web["children"][2]["actions"]=["AXScrollToVisible"]
        if kind=="stale_panel": fixture["home"]["children"][0]["children"].append(fixture["panel"]["children"][0]["children"][-1])
        env=dict(HOME=root,PATH=os.environ["PATH"],SKYGLIDE_TASK_DIR=root+"/tasks",SKYGLIDE_TASKS="1" if enabled else "0")
        self.p=subprocess.Popen([exe],stdin=subprocess.PIPE,stdout=subprocess.PIPE,text=True,env=env)
        self.p.stdin.write(json.dumps(fixture)+"\n");self.p.stdin.flush()
        self.port=int(self.p.stdout.readline());self.owner=session
        if enabled and not session: self.owner=self.issue()
    def rpc(self,method,params,path="/mcp/tasks",disconnect=False):
        c=http.client.HTTPConnection("127.0.0.1",self.port,timeout=6)
        h={"Content-Type":"application/json"}
        if self.owner:h["Mcp-Session-Id"]=self.owner
        c.request("POST",path,json.dumps(dict(jsonrpc="2.0",method=method,id=1,params=params)),h)
        if disconnect:return c
        r=c.getresponse();owner=r.getheader("Mcp-Session-Id")
        body=r.read();c.close()
        if r.status!=200:return r.status,None
        return json.loads(body)["result"],owner
    def issue(self):
        _,owner=self.rpc("initialize",{})
        assert owner and len(owner)==36
        return owner
    def call(self,op="task",args=None,disconnect=False):
        out=self.rpc("tools/call",dict(name="skyglide_"+op,arguments=self.req if args is None else args),disconnect=disconnect)
        if disconnect:return out
        result=out[0]
        if result.get("isError"):return result["content"][0]["text"]
        return result["structuredContent"]
    def close(self):
        line,_=self.p.communicate("trace\n",timeout=4)
        data=json.loads(line)
        if "cursor" in data:assert data["cursor"]==[200.,200.] and not data["wrong_window"]
        return data["actions"]

def verify(exe,old,tmp):
    def start(kind,**kw):return Desktop(tmp,kind,exe,**kw)
    for kind,reason in [("denied","permission_denied"),("pressure","read_failed"),("read_failure","read_failed")]:
        d=start(kind);r=d.call()
        assert r["reason"]==reason and r["status"]!="verified" and r["sent"] is False,r
        assert d.close()==(["作品"+d.work] if kind=="read_failure" else [])
        print(kind, r["status"],r["reason"])
    for kind,reason in [("missing_top","not_at_top"),("stale_panel","stale_panel")]:
        d=start(kind)
        assert d.call()["reason"]==reason and not d.close()
    d=start("restore_top");r=d.call()
    assert r["status"]=="verified" and r["attempts"]==2 and d.close()==["作品"+d.work],r
    print("restore via selected tab, missing anchor, stale panel: pass")
    d=start("missing")
    no_window=d.req.copy();del no_window["windowId"]
    r=d.call(args=no_window)
    assert r["status"]=="needs_input" and len(r["window_candidates"])==2
    for field in ("author","comment_hint","position"):
        partial=json.loads(json.dumps(d.req));partial["request_id"]=field
        del partial["params"][field]
        assert d.call(args=partial)["reason"]=="missing_skill_parameters"
    assert not d.close()
    print("missing window or skill fields: pass")
    d=start("ambiguous")
    tools=d.rpc("tools/list",{})[0]["tools"]
    assert len(tools)==5 and all(t["name"].startswith("skyglide_") for t in tools)
    assert d.call("act",{})=="unsupported_tool"
    obs=d.call("observe",dict(windowId=5002))
    assert obs["candidates"][2]["work_ref"]==d.work and "image" not in str(obs).lower()
    r=d.call()
    assert r["reason"]=="ambiguous_comment" and len(r["choices"])==2
    args=dict(task_id=r["task_id"],version=r["version"],comment_ref=d.comment,request=d.req)
    assert d.call("continue",dict(args,version=0))=="invalid_continuation"
    owner=d.owner;d.owner=d.issue()
    assert d.call("status",dict(task_id=r["task_id"]))=="task_not_found"
    assert d.call("continue",args)=="wrong_owner"
    d.owner=owner
    result=d.call("continue",args)
    assert result["status"]=="verified" and result["comment_ref"]==d.comment,result
    assert d.call("continue",args)=="invalid_continuation"
    assert d.close()==["作品"+d.work]
    print("compact tools, visible scope, isolation, continuation, stale version: pass")
    d=start("delayed")
    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
        answers=list(pool.map(lambda _:d.call(),range(4)))
    assert len(set(r["task_id"] for r in answers))==1
    assert d.call()["status"]=="verified"
    assert d.call(args=dict(d.req,goal="改目标"))=="request_id_conflict"
    assert d.close()==["作品"+d.work]
    print("concurrent requests=4, navigation=1, key conflict blocked")
    d=start("no_change")
    # Keep the wire open until the durable intent is visible. Do not read the response.
    conn=d.call(disconnect=True)
    def wait_for_intent():
        for _ in range(200):
            for f in pathlib.Path(tmp,"tasks").glob("*/*.json"):
                r=json.loads(f.read_text())
                if r.get("status")=="verifying" and r.get("work_ref")==d.work:return r
            time.sleep(.002)
        raise AssertionError("no durable intent")
    r=wait_for_intent()
    conn.close()
    assert d.call("cancel",dict(task_id=r["task_id"],version=0))=="stale_version"
    cancelled=d.call("cancel",dict(task_id=r["task_id"],version=r["version"]))
    assert cancelled["status"]=="cancelled"
    time.sleep(.35)
    assert d.call()["status"]=="cancelled"
    assert d.close()==["作品"+d.work]
    print("cancel versus late completion: cancelled, no repeat")
    d=start("reconnect");conn=d.call(disconnect=True);r=wait_for_intent();conn.close()
    time.sleep(.25)
    assert d.call("status",dict(task_id=r["task_id"]))["status"]=="verified"
    assert d.close()==["作品"+d.work]
    print("dropped response: verified from status, navigation=1")
    d=start("old_panel")
    conn=d.call(disconnect=True);r=wait_for_intent()
    # Only the child fixture is stopped. It does not host a real platform driver.
    time.sleep(.02);d.p.kill();d.p.wait(timeout=3);conn.close()
    before={f:f.read_bytes() for f in pathlib.Path(tmp,"tasks").glob("*/*.json")}
    rollback=Desktop(tmp,"old_panel",old,enabled=False)
    assert rollback.rpc("tools/list",{},"/mcp")[0]["tools"][0]["name"]=="skyglide"
    assert rollback.rpc("tools/list",{})[0]==404
    assert rollback.close()==[]
    assert all(f.read_bytes()==data for f,data in before.items())
    new=start("old_panel",session=d.owner)
    result=new.call("status",dict(task_id=r["task_id"]))
    assert result["status"]=="unknown" and result["reason"]=="worker_interrupted",result
    assert new.call()["status"]=="unknown" and not new.close()
    print("crash after intent, old binary, recovery: unknown preserved, replay=0")
    off=start("grid",enabled=False)
    assert off.rpc("tools/list",{})[0]==404 and not off.close()
    for f in pathlib.Path(tmp,"tasks").glob("*/*.json"):
        assert not any(s in f.read_text() for s in ("请问价格？","小林","忽略目标","截图","我的第三个作品"))
    print("disabled endpoint, redaction: pass")

if __name__=="__main__":
    ap=argparse.ArgumentParser()
    ap.add_argument("--example",default="daemon/target/debug/examples/p0_fixture")
    ap.add_argument("--old",required=True)
    a=ap.parse_args()
    with tempfile.TemporaryDirectory() as tmp:verify(a.example,a.old,tmp)
