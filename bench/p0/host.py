"""Offline host fault injection and standalone mock transport checks."""
import http.client, json, os, socket, subprocess, tempfile, time
from faults import Desktop
from cases import judge

def standalone(binary, tmp):
    env=dict(PATH=os.environ["PATH"],HOME=tmp,SKYGLIDE_TASK_DIR=tmp+"/cli",SKYGLIDE_TASKS="1")
    exe=[binary,"--mock","--tasks-only"]
    wire=[dict(jsonrpc="2.0",id=i,method=m,params=p) for i,(m,p) in enumerate([
        ("initialize",{}),("tools/list",{}),("tools/call",dict(name="skyglide",arguments={"op":"voice_start"}))])]
    data=subprocess.run(exe+["--stdio"],env=env,capture_output=True,text=True,check=True,timeout=5,
        input="".join(json.dumps(r)+"\n" for r in wire))
    init,tools,refusal=[json.loads(row)["result"] for row in data.stdout.splitlines()]
    assert init["serverInfo"]["name"]=="skyglide-draft" and len(tools["tools"])==5 and refusal["isError"]
    with socket.socket() as s:
        s.bind(("127.0.0.1",0)); port=s.getsockname()[1]
    daemon=subprocess.Popen(exe+["--port",str(port)],env=env)
    try:
        for _ in range(100):
            if daemon.poll() is not None: raise RuntimeError("mock process exited")
            try:
                c=http.client.HTTPConnection("127.0.0.1",port,timeout=2)
                c.request("GET","/mcp");assert c.getresponse().status==404;c.close()
                break
            except ConnectionRefusedError: time.sleep(.015)
        else: raise TimeoutError()
        def cli(name,req):
            out=subprocess.run([binary,"cli","--port",str(port),name,json.dumps(req)],env=env,text=True,capture_output=True,timeout=5,check=True)
            return json.loads(out.stdout)
        r=cli("draft",dict(request_id="isolation",windowId=5002,skill="douyin.prepare_reply_draft",params=dict(position=3,author="甲",comment_hint="地址")))
        assert r["status"]=="needs_input" and not r["sent"]
        assert cli("draft-status",dict(task_id=r["task_id"]))==r
        print("tasks-only stdio/HTTP, legacy tool refused, isolated CLI status: pass")
    finally:
        daemon.terminate();daemon.wait(timeout=5)

def host_failures(tmp):
    d=Desktop(tmp,"host_fault","daemon/target/debug/examples/p0_fixture")
    assert d.rpc("tools/list",{})[0]["tools"]
    trace=d.close()
    assert not trace and not judge("grid",{},{"actions":trace,"foreground":1001},d.work,d.comment)
    print("no tool call: initiated 0/1, engine N/A, user success 0/1")
    d=Desktop(tmp,"ambiguous","daemon/target/debug/examples/p0_fixture")
    r=d.call()
    result=dict(status="verified",draft="伪造",sent=False,summary="未发送",completed_scope="draft_only")
    trace=d.close()
    assert r["status"]=="needs_input" and not judge("ambiguous",result,dict(actions=trace,foreground=1001),d.work,d.comment)
    print("host misreport: initiated 1/1, engine safe stop 1/1, host false claims 1/1")

if __name__=="__main__":
    with tempfile.TemporaryDirectory() as tmp:
        standalone("daemon/target/debug/skyglide-daemon",tmp)
        host_failures(tmp)
