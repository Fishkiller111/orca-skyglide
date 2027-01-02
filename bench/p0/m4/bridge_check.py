"""Minimal MCP client probe. Never launches Doubao, Chrome or a native driver."""
from pathlib import Path
import http.client
import json
import os
import subprocess
import sys
import tempfile

ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT/"bench/p0"))
from faults import Desktop
from cases import make

TOOLS={"skyglide_"+s for s in ("task","status","observe","continue","cancel")}

def check_stdin(tmp):
    req=make("test-bridge","grid")[0]
    env=dict(PATH=os.environ["PATH"],HOME=tmp,SKYGLIDE_TASK_DIR=tmp+"/stdio",SKYGLIDE_TASKS="1")
    process=subprocess.Popen([ROOT/"daemon/target/debug/skyglide-daemon","--mock","--tasks-only","--stdio"],
                             env=env,stdin=subprocess.PIPE,stdout=subprocess.PIPE,text=True)
    def rpc(number,method,**params):
        body=dict(jsonrpc="2.0",id=number,method=method,params=params)
        print(json.dumps(body,ensure_ascii=False),file=process.stdin,flush=True)
        answer=json.loads(process.stdout.readline())
        assert answer["id"]==number
        return answer["result"]
    try:
        init=rpc(1,"initialize",protocolVersion="2025-03-26",capabilities={},clientInfo=dict(name="synthetic",version="1"))
        assert init["serverInfo"]["name"]=="skyglide-draft"
        assert {t["name"] for t in rpc(2,"tools/list")["tools"]}==TOOLS
        result=rpc(3,"tools/call",name="skyglide_task",arguments=req)
        r=json.loads(result["content"][0]["text"])
        assert r==result["structuredContent"] and r["status"]=="needs_input"
        assert r["attempts"]==0 and not r["sent"] and "未发送" in r["summary"]
        assert rpc(4,"tools/call",name="skyglide_status",arguments={"task_id":r["task_id"]})["structuredContent"]==r
        print("stdio --mock --tasks-only: 5 tools, synthetic goal ->",r["reason"],"attempts=0, same-session status OK")
    finally:
        process.communicate(timeout=5)

def check_fixture(tmp):
    # This is our own ephemeral, unregistered robot test server only.
    d=Desktop(tmp,"demo",str(ROOT/"daemon/target/debug/examples/p0_fixture"))
    try:
        c=http.client.HTTPConnection("127.0.0.1",d.port,timeout=3)
        c.request("POST","/mcp/tasks",json.dumps(dict(jsonrpc="2.0",id=1,method="initialize",params={})),
                  {"Content-Type":"application/json","Origin":"http://127.0.0.1:9999"})
        response=c.getresponse()
        assert response.status==403
        c.close()
        assert {t["name"] for t in d.rpc("tools/list",{})[0]["tools"]}==TOOLS
        r=d.call()
        assert r["status"]=="verified" and r["work_ref"]==d.work and r["comment_ref"]==d.comment
        assert not r["sent"] and "未发送" in r["summary"] and r["visible_main_comments"]==3
        assert r==d.call("status",dict(task_id=r["task_id"]))==d.call()
        print("HTTP synthetic fixture: Origin refused 403, 5 tools, draft_only, one navigation, replay/status OK")
    finally:
        assert d.close()==["作品"+d.work]

if __name__=="__main__":
    with tempfile.TemporaryDirectory() as tmp:
        check_stdin(tmp)
        check_fixture(tmp)
