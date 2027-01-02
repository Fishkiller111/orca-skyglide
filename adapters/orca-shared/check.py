"""Run against mock only. No registration, real overlay, user settings or host accounts."""
from pathlib import Path
import json, os, shutil, subprocess as sp, sys, tempfile, time
import handoff
from unittest.mock import patch

here=Path(__file__).resolve().parent
repo=here.parents[1]
sys.path.insert(0,str(repo/'bench/p0'))
from cases import make
dist=Path(sys.argv[1]).resolve()
fixture=repo/'daemon/target/debug/examples/p0_fixture'
exe=dist/'skyglide-daemon'
with tempfile.TemporaryDirectory(dir='/tmp',prefix='sg-client-') as temp:
    env=dict(HOME=temp,PATH='/usr/bin:/bin',LC_ALL='zh_CN.UTF-8',SKYGLIDE_NO_SPAWN='1')
    root=Path(temp)/'.skyglide-service'
    root.mkdir(mode=0o700)
    # Never allow discovery to reach real host binaries, even through absolute
    # fallback paths. A cold model list would exceed the host's 8 s request.
    fake = Path(temp) / 'bin'
    fake.mkdir()
    for name in ('orca','agy','claude','codex','gemini'):
        binary = fake / name
        binary.write_text('''#!/bin/sh
echo "${0##*/} $1" >> "$HOME/discovery"
if [ "$1" = models ] && [ ! -f "$HOME/explicit" ]; then /bin/sleep 8.2; fi
exit 1
''')
        binary.chmod(0o700)
    env['PATH'] = str(fake) + ':' + env['PATH']
    for name,scope in [('cli','interactive'),('orca','background'),('console','console')]:
        sp.run([exe,'--shared-grant',name,scope],check=True,env=env)
    handoff.ROOT = root
    handoff.PREVIOUS = root/"before-console"
    p=sp.Popen([fixture,'--shared-fixture'],stdin=sp.PIPE,stdout=sp.PIPE,env=env,text=True)
    try:
        p.stdin.write(json.dumps(make('console','grid')[1])+'\n')
        p.stdin.flush()
        deadline=time.monotonic()+4
        while not (root/'rpc.sock').is_socket():
            assert p.poll() is None and time.monotonic()<deadline
            time.sleep(.01)
        assert handoff.console_status()['busy'] is False
        sp.run([shutil.which('node'),here/'check.mjs',dist],check=True,env=env,timeout=18)
    finally:
        p.terminate()
        result=p.communicate(timeout=5)[0]
        assert p.returncode==0 and json.loads(result)['actions']==[]
        assert not (root/'rpc.sock').exists()


def rejects(fn):
    try:
        fn()
    except (RuntimeError,BlockingIOError,sp.CalledProcessError):
        return
    raise AssertionError("unsafe swap accepted")


with tempfile.TemporaryDirectory(dir='/tmp',prefix='sg-swap-') as temp:
    root=Path(temp)/'.skyglide-service'
    root.mkdir(mode=0o700)
    handoff.ROOT=root
    handoff.PREVIOUS=root/'before-console'
    (root/'skyglide-daemon').write_bytes(b'offline previous stub')
    (root/'sha256').write_text(handoff.digest(root/'skyglide-daemon'))
    (root/'client-orca.json').write_bytes(b'fixture untouched')
    before={f.name:f.read_bytes() for f in root.iterdir()}
    def same():
        assert all((root/name).read_bytes()==contents for name,contents in before.items())
        assert not handoff.PREVIOUS.exists()
        assert not (root/'client-console.json').exists()
    with patch.object(handoff.Path,'home',return_value=Path(temp)),patch.object(handoff,'launch_state',return_value=False):
        for name in ['unknown','busy','idle','absent']:
            with patch.object(handoff,'legacy_status',return_value=name):
                if name!='absent':
                    rejects(lambda:handoff.swap(dist))
                    same()
                    continue
                (root/'active').touch()
                rejects(lambda:handoff.swap(dist))
                (root/'active').unlink()
                with patch.object(handoff,'launch_state',return_value=True):
                    rejects(lambda:handoff.swap(dist))
                with (root/'service.lock').open('a+') as f:
                    handoff.fcntl.flock(f,handoff.fcntl.LOCK_EX)
                    rejects(lambda:handoff.swap(dist))
                with patch.object(handoff.subprocess,'run',side_effect=sp.CalledProcessError(1,'grant')):
                    rejects(lambda:handoff.swap(dist))
                same()
                handoff.swap(dist)
                handoff.verify(root,root/'console-artifacts.json')
                assert (root/'client-console.json').stat().st_mode&0o077==0
                rejects(lambda:handoff.swap(dist))
                # Orca dev load writes this alongside its generated typings.
                ignore=root/'full-plugin/.orca/.gitignore'
                ignore.parent.mkdir(exist_ok=True)
                ignore.write_bytes(b'changed\n')
                rejects(lambda:handoff.swap(None))
                ignore.write_bytes(b'*\n')
                handoff.swap(None)
                same()
                print('handoff: unknown, busy, idle listener, active, loaded, lock, duplicate, failed grant refused; offline swap and rollback byte-identical')

# Lose the original client while a bounded mock navigation is still being verified.
# The console health barrier must see the detached operation, even with no HTTP waiter.
with tempfile.TemporaryDirectory(dir='/tmp',prefix='sg-drain-') as temp:
    root=Path(temp)/'.skyglide-service'
    handoff.ROOT=root
    root.mkdir(mode=0o700)
    env={'HOME':temp,'PATH':'/usr/bin:/bin'}
    for name,scope in [('console','console'),('orca','background')]:
        sp.run([exe,'--shared-grant',name,scope],check=True,env=env)
    req,desktop,_,_=make("drain","no_change")
    p=sp.Popen([fixture,'--shared-fixture'],stdin=sp.PIPE,stdout=sp.PIPE,env=env,text=True)
    try:
        p.stdin.write(json.dumps(desktop)+'\n')
        p.stdin.flush()
        deadline=time.monotonic()+6
        while not (root/'rpc.sock').is_socket():
            assert p.poll() is None and time.monotonic()<deadline
            time.sleep(.01)
        caller=sp.Popen([exe,'cli','--shared','orca','draft',req['goal'],'--window-id','5002',
                         '--request-id','drain'],stdout=sp.PIPE,env=env)
        while not any(json.loads(f.read_text())['status']=='verifying'
                      for f in (root/'tasks').glob('*/*.json')):
            assert caller.poll() is None and time.monotonic()<deadline
            time.sleep(.003)
        caller.terminate()
        caller.communicate(timeout=2)
        h=handoff.console_status()
        assert h['busy'] and h['inFlight'] and h['lanes'],h
        while handoff.console_status()['busy']:
            assert time.monotonic()<deadline
            time.sleep(.02)
        out=json.loads(sp.check_output([exe,'cli','--shared','orca','draft-status','--request-id','drain'],env=env))
        assert out['status']=='unknown'
        print('detached job counted busy until settlement, unknown outcome, no resend')
    finally:
        p.terminate()
        trace=json.loads(p.communicate(timeout=5)[0])
        assert trace['navigation_windows']==[5002]
