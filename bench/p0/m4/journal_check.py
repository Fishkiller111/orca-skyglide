"""Verify the persisted data across the two coalesced writes using only mock AX."""
from pathlib import Path
import json
import sys
import tempfile

ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT/"bench/p0"))
from faults import Desktop

with tempfile.TemporaryDirectory() as tmp:
    for case in ("grid","absent","ambiguous","no_change","panel"):
        d=Desktop(tmp,case,str(ROOT/"daemon/target/debug/examples/p0_fixture"))
        try:
            if case=="absent":
                d.req.pop("goal")
                d.req["params"]["comment_hint"]="无匹配片段"
            r=d.call()
            assert r["sent"] is False
            assert r["work_ref"]==d.work and d.call("status",dict(task_id=r["task_id"]))==r
            assert d.call()==r
            saved=next(row for f in Path(tmp,"tasks").glob("*/*.json")
                       if (row:=json.loads(f.read_text()))["task_id"]==r["task_id"])
            for key in ("work_ref","status","step","sent","version","attempts","candidates"):
                assert saved[key]==r[key]
            assert saved["owner_hash"] and saved["title_hash"] and saved["work_ref"]==saved["candidates"][2]
            assert "owner_hash" not in r and "title_hash" not in r
            if case=="no_change":
                assert r["status"]=="unknown" and r["step"]=="open_work" and not r.get("draft")
            else:
                assert saved["visible_main_comments"]==r["visible_main_comments"]==(4 if case=="ambiguous" else 3)
                assert saved["scope"]==r["scope"]=="visible_main_comments_only"
                if case in ("absent","ambiguous"):
                    assert r["status"]=="needs_input" and not saved.get("draft")
                    assert len(saved["choices"])==(2 if case=="ambiguous" else 0)
                    assert r["reason"]==("ambiguous_comment" if case=="ambiguous" else "not_in_visible_scope")
                else:
                    assert r["status"]=="verified" and r["draft"]==saved["draft"]
                    assert saved["comment_ref"]==d.comment and saved["completed_scope"]=="draft_only"
            print(case,r["status"],r["step"],"version",r["version"],"persisted, status and replay agree")
        finally:
            assert d.close()==["作品"+d.work]+(["评论"] if case=="panel" else [])
