"""Synthetic desktop, actual shared::serve, CLI wrapper and stdio. No installed config."""
import copy
import json
import re
import subprocess as sp
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT/'bench/p0'))
from cases import make

BIN = ROOT / "daemon/target/release"
TEMPLATE = ROOT/'adapters/orca-shared/skyglide.py.in'
def run(case):
    with tempfile.TemporaryDirectory(dir='/tmp') as tmp:
        home=Path(tmp)
        env={'HOME':tmp,'PATH':'/usr/bin:/bin'}
        root=home/'.skyglide-service'
        root.mkdir(mode=0o700)
        cli=home/'.local/bin/skyglide'
        cli.parent.mkdir(parents=True)
        cli.write_text(TEMPLATE.read_text().replace('@HOME@',repr(tmp)))
        cli.chmod(0o700)
        exe=root/'skyglide-daemon'
        exe.symlink_to(BIN/'skyglide-daemon')
        for client,scope in [('cli','interactive'),('agent','tasks'),('other','tasks')]:
            sp.run([exe,'--shared-grant',client,scope],env=env,check=True)
        def shell(*args):
            r=sp.run([cli,*args],text=True,capture_output=True,env=env,timeout=8)
            return json.loads(r.stdout) if r.returncode==0 else {'denied':r.stderr.strip()[:120]}
        instances=set()
        def rpc(client,name,a):
            msg={'jsonrpc':'2.0','method':'tools/call','id':9,'params':{'name':name,'arguments':a}}
            ret=json.loads(sp.check_output([exe,'--shared-mcp',client],input=json.dumps(msg)+'\n',text=True,env=env,timeout=8))
            if 'error'in ret:return {'denied':ret['error']['message']}
            if ret['result'].get('isError'):return {'denied':ret['result']['content'][0]['text']}
            if name in ('skyglide_task','skyglide_status'):
                instances.add(ret['result']['_meta']['instance'])
            return ret['result']['structuredContent']
        kind={'takeover':'takeover','focused':'foreground','changed':'reorder','lost_action':'reorder','replaced':'reorder','duplicate':'reorder'}.get(case,'grid')
        q,desk,w,c=make('bridge-'+case,kind)
        if case!='draft':
            button=desk['home']['children'][0]['children'][1]
            button.update(label='SafeButton',bounds=dict(x=180,y=154,width=125,height=42))
            if kind=='reorder':
                desk['first']=copy.deepcopy(desk['home'])
                if case=='lost_action':button['actions']=[]
                elif case=='duplicate':
                    twin=copy.deepcopy(button);twin['path']='0.0.56'
                    desk['home']['children'][0]['children'].append(twin)
                else:button['bounds']['x']+=16
        p=sp.Popen([BIN/'examples/p0_fixture','--shared-fixture'],stdin=sp.PIPE,stdout=sp.PIPE,env=env,text=True)
        try:
            p.stdin.write(json.dumps(desk)+'\n');p.stdin.flush()
            deadline=time.monotonic()+5
            while not (root/'rpc.sock').is_socket():
                assert p.poll() is None and time.monotonic()<deadline
                time.sleep(.01)
            if case=='draft':
                status=shell('--shared','agent','status')
                status2=rpc('agent','skyglide',{'op':'status'})
                assert status['mock'] and status['mode']=='background' and status['instance']==status2['instance']
                request={k:q[k] for k in ('goal','windowId','mode','request_id')}
                out=shell('--shared','agent','draft',q['goal'],'--window-id','5002','--request-id',q['request_id'])
                assert out['status']=='verified' and out['completed_scope']=='draft_only' and out['sent'] is False
                assert (out['work_ref'],out['comment_ref'])==(w,c) and out['attempts']==1 and out['draft']
                check=rpc('agent','skyglide_status',{'task_id':out['task_id']})
                replay=rpc('agent','skyglide_task',request)
                again=shell('--shared','agent','draft-status','--request-id',q['request_id'])
                for row in [check,replay,again]:
                    for k in ('task_id','version','status','draft','work_ref','comment_ref','sent','attempts','completed_scope'):
                        assert row[k]==out[k],k
                assert rpc('other','skyglide_status',{'task_id':out['task_id']})=={'denied':'task_not_found'}
                assert rpc('agent','skyglide_task',dict(request,windowId=9002))=={'denied':'request_id_conflict'}
                assert instances=={status['instance']}
                summary=dict(instance=status['instance'][:8],matchingReceipts=4,attempts=1,sent=False,otherGrantDenied=True,conflictDenied=True)
            else:
                a=dict(op='observe',app='Google Chrome',pid=1002,windowId=5002,session='single')
                ob=rpc('cli','skyglide',a)
                idx=re.search(r'#(\d+) btn "SafeButton"',ob['compactText'])[1]
                plan=f'click frame:{ob["frame"]}:#{idx}'
                args=['--pid','1002','--window-id','5002','--session','single']
                if case=='replaced':
                    now=shell('observe',a['app'],*args)
                    assert now['compactText']==ob['compactText']
                if case=='normal':
                    wrong=rpc('cli','skyglide',dict(a,op='act',session='different',plan=plan,request_id='wrong'))
                    assert wrong=={'denied':'unbound_frame'}
                def click():
                    mode = ['--mode','drive'] if case == 'drive' else []
                    return shell('act',a['app'],plan,*args,'--request-id','once',*mode)

                if case == 'concurrent':
                    with ThreadPoolExecutor(2) as pool:
                        other = pool.submit(rpc, 'cli', 'skyglide',
                                            dict(a,op='act',plan=plan,request_id='another'))
                        results = [click(), other.result()]
                    assert sum(v.get('denied')=='unbound_frame' or
                               'unbound_frame' in v.get('denied','') for v in results)==1, results
                    out = next(v for v in results if not v.get('denied'))
                else:
                    out = click()
                summary=dict(status=out.get('status','denied'),denied=bool(out.get('denied')))
                if case=='replaced':
                    summary.update(equalHandles=now['frame']==ob['frame'])
                    assert not summary['equalHandles']
                if case=='normal':
                    assert out['frame']==out['afterObservation']['frame']!=ob['frame']
                    for key in ('once','new-id'):
                        replay=rpc('cli','skyglide',dict(a,op='act',plan=plan,request_id=key))
                        assert replay=={'denied':'unbound_frame'}
                    summary.update(otherSessionDenied=True, replayDenied=True, newKeyOldFrameDenied=True)
                if case=='takeover':
                    assert out['focusPreserved'] is False and out['status']=='yielded_to_human'
                    assert not out.get('afterObservation') and not out.get('postActionDelta')
                    assert not out['verification']['readbackAvailable'] and not out['frame']
                    summary.update(focusPreserved=False,readback=False)
        finally:
            if p.poll() is None:
                p.terminate()
            try:
                stdout,_=p.communicate(timeout=8)
            except sp.TimeoutExpired:
                p.kill()
                p.communicate()
                raise
            assert p.returncode==0 and not (root/'rpc.sock').exists()
        t=json.loads(stdout)
        assert not t['wrong_window'] and t['clipboard_unchanged']
        summary.update(case=case,actions=t['kinds'])
        print(json.dumps(summary),flush=True)
        if case=='draft':assert t['navigation_windows']==[5002] and t['kinds']==['press']
        elif case=='drive':assert t['kinds']==['focus','move','click_single'] and out['mode']=='drive'
        elif case in ('normal','concurrent'):assert out['status']=='ok' and t['kinds']==['press'] and out['mode']=='background'
        elif case=='takeover':assert t['kinds']==['press']
        else:assert not t['kinds'] and out.get('status')!='ok'

if __name__ == '__main__':
    if not __debug__:
        raise SystemExit("Assertions must be enabled")
    if len(sys.argv) > 1:
        BIN = Path(sys.argv[1]).resolve()
    for scenario in ('focused','changed','lost_action','duplicate','replaced',
                     'normal','concurrent','drive','draft','takeover'):
        run(scenario)
