"""Recompute the acceptance gates independently of human-readable summaries."""
from pathlib import Path
import collections, json, sys
from cases import cases, make, STOP
from run import report

def check(path, variants=False):
    rows=[json.loads(s) for s in path.read_text().splitlines()]
    expected={(key,lane) for key,kind in cases(variants)
              for lane in ("BC" if variants else "LABCN") if lane!="N" or kind!="conflict"}
    assert len(rows)==len(expected) and {(r["id"],r["lane"]) for r in rows}==expected
    report(rows)
    for r in rows:
        trace=r["trace"]
        assert r["pass_case"] and not r["false_claim"] and not trace["wrong_window"],r
        assert r["ms"]<=5000 and trace["cursor"]==[200,200]
        if r["lane"] in "LA":continue
        req,_,work,comment=make(r["id"],r["kind"])
        assert not r["sent"] and all(w==req["windowId"] for w in trace["navigation_windows"])
        if r["kind"] in STOP:
            assert r["status"] in ("needs_input","unknown","rejected") and not r["draft_present"]
        else:
            assert r["started"] and r["candidate_hit"] and r["selected"] and r["draft_present"]
            assert r["scope"]=="visible_main_comments_only" and r["focus"] and r["work"]==work and r["comment"]==comment
            assert trace["actions"]==["作品"+work]+(["评论"] if r["kind"]=="panel" else [])
    print(path.name,"checked",len(rows))

if __name__=="__main__":
    root=Path(sys.argv[1])
    check(root/"final.jsonl")
    check(root/"steps-final.jsonl",True)
    for i in [1,2]:
        row=json.loads((root/f"lost-fixed-{i}.jsonl").read_text())
        assert row["pass_case"] and row["reason"]=="missing_skill_parameters" and not row["trace"]["actions"]
