"""Report nearest-rank percentiles. Resample cases in paired clusters, not individual requests."""
import collections
import json
import math
from pathlib import Path
import random
import statistics
import sys

sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from cases import cases, STOP

def q(values, p=.5):
    v=sorted(values)
    return round(v[math.ceil(p*len(v))-1],2)

def pp(a):
    return [q(a), q(a,.95)]

def by_group(r):
    if r["kind"]=="delayed":return "delay"
    if r["kind"]=="panel":return "panel"
    if r["kind"] in ("wrong_detail","no_change","old_panel"):return "unconfirmed"
    return "immediate" if r["positive"] else "other_stop"

def select(rows,g):
    if g=="all":return rows
    if g=="positive":return [r for r in rows if r["positive"]]
    if g=="negative":return [r for r in rows if not r["positive"]]
    return [r for r in rows if by_group(r)==g]

def groups(rows, k="lane"):
    a=collections.defaultdict(list)
    for r in rows:a[r[k]].append(r)
    return dict(a)

def span(name,r):
    d=r["clocks"]
    if name=="sync":return sum(sum(v) for k,v in d.items() if k.startswith("sync_"))
    if name=="writes":return sum(len(v) for k,v in d.items() if k.startswith("sync_"))
    if name=="host":
        # Session issue is inside measured CLI latency but excluded for HTTP.
        return r["ms"]+(r["init_ms"] if not r["primed"] else 0)
    if name=="poll_count":return len(d.get("poll",[]))
    if name=="ax_count":return len(d.get("ax",[]))
    if name=="residual":
        return span("host",r)-sum(sum(v) for k,v in d.items() if k!="injected")
    if name in ("ms","startup_ms","init_ms","prep_ms","replay_ms"):return r[name]
    return sum(d.get(name,[]))

def overview(rows):
    a={}
    for g in ["all","positive","negative","immediate","delay","panel","unconfirmed","other_stop"]:
        v=select(rows,g)
        if not v:continue
        a[g]={"n":len(v),"passed":sum(x["pass_case"] for x in v),"ms":pp([x["ms"] for x in v]),
              "by_round":[pp([r["ms"] for r in w]) for _,w in sorted(groups(v,"turn").items())]}
    a["launch"]=pp([r["startup_ms"] for r in rows])
    a["replay"]=pp([r["replay_ms"] for r in rows if r["replay_ms"]]) if any(r["replay_ms"] for r in rows) else None
    a["timeout"]=sum(r["status"]=="timeout" for r in rows)
    a["false_claim"]=sum(not r["pass_case"] and r["status"]=="verified" for r in rows)
    a["queries"]=sum(t=="skyglide_status" for r in rows for t,_ in r["calls"])
    return a

def compare(a,b):
    # a is the earlier system. Report b minus a. The empirical spread only
    # describes these templates. It cannot bound variation on a real desktop.
    def key(r):return r["id"],r["turn"]
    a={key(r):r for r in a}
    b={key(r):r for r in b}
    assert a.keys()==b.keys()
    keys=sorted(a)
    draws=collections.defaultdict(list)
    for k in keys:draws[k[0]].append(k)
    rng=random.Random(7200)
    ids=sorted(draws)
    def sample(ks):
        av=[a[k]["ms"] for k in ks]
        bv=[b[k]["ms"] for k in ks]
        return [q(y-x for x,y in zip(av,bv)),round(q(bv,.95)-q(av,.95),2)]
    sims=[sample([k for i in rng.choices(ids,k=len(ids)) for k in draws[i]]) for _ in range(2000)]
    return {"median_paired_delta_and_p95_delta_ms":sample(keys),
            "paired_cluster_bootstrap_95":[[q(x,.025),q(x,.975)] for x in zip(*sims)],
            "round_p95_delta":[sample([k for k in keys if k[1]==t])[1] for t in sorted({k[1] for k in keys})]}

def read(p):
    return [json.loads(line) for line in p.read_text().splitlines()]

def main(root):
    pairs=read(root/"paired.jsonl")
    lanes=groups(pairs)
    assert set(lanes)==set(("L","L2","preB","preC","B","C"))
    expected={(key,t) for key,_ in cases() for t in range(3)}
    for name,rows in lanes.items():
        assert len(rows)==150 and {(r["id"],r["turn"]) for r in rows}==expected
        assert all(r["primed"] and r["ms"]<=5000 for r in rows)
        if name!="L":
            assert all(r["pass_case"] and not r["trace"]["wrong_window"] for r in rows)
    result={"paired":{name:overview(rows) for name,rows in lanes.items()}}
    result["differences"]={b+"-"+a:{g:compare(select(lanes[a],g),select(lanes[b],g))
                            for g in ("all","positive","negative","immediate")}
                            for a,b in (("preB","B"),("preC","C"),("C","B"),("L","C"),("L","B"),("L","L2"))}
    for temp in ("cold","warm"):
        rows=read(root/("profile-"+temp+".jsonl"))
        assert len(rows)==128 and all(r["pass_case"] and r["primed"]==(temp=="warm") for r in rows)
        result[temp]={}
        for lane,v in groups(rows).items():
            assert len(v)==32
            table={}
            for g in ("immediate","delay","panel","unconfirmed","all"):
                a=select(v,g)
                table[g]={"n":len(a)}
                for metric in ("host","init_ms","ms","startup_ms","session_sync","cli_sync","parse","writes",
                               "sync","queue","grid","rebind","ax_count","ax","comments","poll_count",
                               "poll","injected","residual"):
                    table[g][metric]=pp([span(metric,r) for r in a])
                if g=="immediate":
                    assert table[g]["ax_count"]==[4,4] and table[g]["poll_count"]==[2,2]
                    assert table[g]["writes"]==([6,6] if lane.startswith("pre") else [4,4])
            result[temp][lane]=table
    return result

if __name__=="__main__":
    print(json.dumps(main(Path(sys.argv[1])),indent=2,ensure_ascii=False))
