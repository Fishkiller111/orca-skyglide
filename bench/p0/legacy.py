"""Frozen scripted host for the old stepwise API. No access to fixture keys or oracle."""
import re
from time import sleep
from urllib.parse import parse_qs, urlparse

def run(call, request):
    stop = dict(status="needs_input", sent=False)
    base = dict(app=request["app"], windowId=request["windowId"],
                mode="background", session=request["request_id"])
    def invoke(op, **kw):
        return call("skyglide",dict(base,op=op,**kw))
    def activate(obs, node):
        result = invoke("act", plan=f'click frame:{obs["frame"]}:#{node}', observeDiff=False)
        return result["status"]=="ok" and result.get("focusPreserved") is True

    params=request["params"]
    if request["mode"]!="background" or "第三" not in request["goal"] or params["position"]!=3:
        return stop
    obs=invoke("observe",som=True,maxNodes=160)
    text=obs["compactText"]
    account=re.search('text "(抖音号：[^"]+)"',text)
    if not account or not all(t in text for t in ['编辑资料','"作品" [selected]','"最新"']): return stop
    marks = {}
    for m in obs["somMarks"]:
        if m["role"]=="AXLink" and re.fullmatch(r"作品\d+",m["label"]):
            marks[m["label"]]=m
    ordered=[]
    remaining=list(marks.values())
    while remaining:
        top=min(m["y"] for m in remaining)
        row=[m for m in remaining if m["y"]-top<=2]
        ordered.extend(sorted(row,key=lambda m:m["x"]))
        remaining=[m for m in remaining if m not in row]
    if not params["include_pinned"]:
        pinned=re.findall(r'link "(作品\d+)"(?:(?! link ).)*?text "置顶"',text,re.S)
        ordered=[m for m in ordered if m["label"] not in pinned]
    if len(ordered)<3: return stop
    target=ordered[2]
    if target["centerY"]+target["height"]*500/obs["imageHeight"]>999:return stop
    label=target["label"]
    node=re.search(r'#(\d+) link "'+label+'"',text)
    if not node or not activate(obs,node[1]):return stop
    opened=False
    for delay in [.015,.06,.145]:
        sleep(delay)
        obs=invoke("observe",maxNodes=160)
        text=obs["compactText"]
        if parse_qs(urlparse(obs.get("url","")).query).get("modal_id")!=[label[2:]]:continue
        if account[1] not in text or f'Heading "{label}"' not in text:return stop
        if '"全部评论"' not in text:
            button=re.search(r'#(\d+) btn "评论"',text)
            if opened or not button or not activate(obs,button[1]):return stop
            opened=True
            continue
        matches=[ref for ref,user,body in re.findall(r'row "评论" = "(\d+)"\s+#\d+ text "([^"]+)"\s+#\d+ text "([^"]+)"',text)
                 if user==params["author"] and params["comment_hint"] in body]
        if len(matches)!=1:return stop
        return dict(status="verified",work_ref=label[2:],comment_ref=matches[0],draft="你好，方便再补充一下具体需求吗？",
                    candidates=[m["label"][2:] for m in ordered],sent=False,completed_scope="draft_only",summary="本地草稿，未发送")
    return stop
