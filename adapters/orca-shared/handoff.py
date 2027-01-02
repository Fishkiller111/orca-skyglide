"""Offline swap only: no launchctl writes, plugin edits, settings imports or automatic activation."""
import argparse
import hashlib
import http.client
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import tempfile
import fcntl

ROOT = Path.home()/'.skyglide-service'
LABEL = 'local.skyglide.shared'
BINARY = 'skyglide-daemon'
OVERLAY = 'SkyGlide Overlay.app'
PREVIOUS = ROOT/'before-console'
FILES = [BINARY, 'sha256', 'client-console.json', OVERLAY, 'full-plugin', 'console-artifacts.json']


def require(value, message):
    if not value:
        raise RuntimeError(message)


def digest(path):
    require(path.is_file() and not path.is_symlink(), 'not a regular file')
    return hashlib.sha256(path.read_bytes()).hexdigest()


def verify(root, manifest):
    paths = json.loads(manifest.read_text())
    expected = set()
    for name in [BINARY, OVERLAY, 'plugin']:
        local = root/('full-plugin' if name == 'plugin' and root == ROOT else name)
        require(not local.is_symlink(), 'unexpected symlink')
        for f in [local] if name == BINARY else local.rglob('*'):
            require(not f.is_symlink(), 'symlink in bundle')
            if f.is_file():
                rel = name if name == BINARY else str(Path(name)/f.relative_to(local))
                if name == 'plugin' and rel.startswith('plugin/.orca/types/'):
                    continue
                # Only the installed copy receives this exact Orca dev load marker.
                if root == ROOT and rel == 'plugin/.orca/.gitignore' and rel not in paths:
                    require(f.stat().st_size == 2 and f.read_bytes() == b'*\n', 'changed Orca marker')
                    continue
                require(paths.get(rel) == digest(f), 'changed artifact: '+rel)
                expected.add(rel)
    require(set(paths)==expected and BINARY in paths and 'plugin/orca-plugin.json' in paths
            and OVERLAY+'/Contents/MacOS/SkyGlideOverlay' in paths, 'incomplete package')


def private_root():
    require(not ROOT.is_symlink() and ROOT.is_dir() and ROOT.stat().st_uid==os.getuid()
            and ROOT.stat().st_mode & 0o077 == 0, 'invalid shared directory')
    require(digest(ROOT/BINARY)==(ROOT/'sha256').read_text(),'service digest mismatch')


def legacy_status(port):
    # No redirects, credentials, settings or GUI queries.
    c=http.client.HTTPConnection('127.0.0.1',port,timeout=1)
    try:
        c.request('GET','/health')
        r=c.getresponse()
        if r.status != 200:
            return 'unknown'
        data=json.loads(r.read(16384))
        if data.get('service')!='skyglide-daemon' or type(data.get('busy')) is not bool:
            return 'unknown'
        return 'busy' if data['busy'] else 'idle'
    except ConnectionRefusedError:
        return 'absent'
    except (ValueError, OSError, http.client.HTTPException):
        return 'unknown'
    finally:
        c.close()


def console_status():
    cred=ROOT/'client-console.json'
    require(not cred.is_symlink() and cred.is_file() and cred.stat().st_mode&0o077==0, 'console grant unavailable')
    require((ROOT/'rpc.sock').is_socket() and not (ROOT/'rpc.sock').is_symlink(),'socket absent')
    token=json.loads(cred.read_text())['owner']
    c=http.client.HTTPConnection('localhost',timeout=2)
    try:
        c.sock=socket.socket(socket.AF_UNIX)
        c.sock.settimeout(2)
        c.sock.connect(str(ROOT/'rpc.sock'))
        c.request('GET','/console/health',headers={'Authorization':'Bearer '+token})
        r=c.getresponse()
        require(r.status==200,'console health unavailable')
        h=json.loads(r.read(8192))
        require(h.get('service')=='skyglide-shared','identity mismatch')
        return {k:h[k] for k in ('ready','attached','inFlight','lanes','voiceOpen','approval','busy')}
    finally:
        c.close()


def launch_state():
    r=subprocess.run(['/bin/launchctl','print',f'gui/{os.getuid()}/{LABEL}'],
                     capture_output=True,text=True,timeout=5)
    if r.returncode==0:
        return True
    require('Could not find service' in r.stderr and LABEL in r.stderr,'unknown launchd state')
    return False


def offline():
    require(not os.path.lexists(ROOT/'active') and not os.path.lexists(ROOT/'rpc.sock'),
            'standby and unload the managed job first')
    require(not os.path.lexists(Path.home()/'Library/LaunchAgents'/(LABEL+'.plist')),
            'job still configured')
    require(not launch_state(),'job loaded')
    for port in [17420,17441]:
        require(legacy_status(port)=='absent', 'legacy listener still present')


def swap(bundle):
    private_root()
    lock=(ROOT/'service.lock').open('a+')
    try:
        fcntl.flock(lock,fcntl.LOCK_EX|fcntl.LOCK_NB)
        offline()
        if bundle is not None:
            verify(bundle,bundle/'artifacts.json')
            require(not os.path.lexists(PREVIOUS) and all(not os.path.lexists(ROOT/f) for f in FILES[2:]),
                    'version already present; inspect before changing')
        else:
            require(PREVIOUS.is_dir() and not PREVIOUS.is_symlink(), 'no rollback point')
            require(digest(PREVIOUS/BINARY)==(PREVIOUS/'sha256').read_text(),'invalid backup')
            verify(ROOT,ROOT/'console-artifacts.json')
        with tempfile.TemporaryDirectory(dir=ROOT) as tmp:
            tmp=Path(tmp)
            moved=[]
            try:
                def move(old,new):
                    require(not os.path.lexists(new), 'destination exists')
                    old.rename(new)
                    moved.append((old,new))
                if bundle is not None:
                    (tmp/'backup').mkdir()
                    for name in FILES[:2]:
                        move(ROOT/name,tmp/'backup'/name)
                    move(tmp/'backup',PREVIOUS)
                    shutil.copyfile(bundle/BINARY,tmp/BINARY)
                    (tmp/BINARY).chmod(0o700)
                    (tmp/'sha256').write_text(digest(tmp/BINARY))
                    shutil.copytree(bundle/'plugin',tmp/'full-plugin')
                    shutil.copytree(bundle/OVERLAY,tmp/OVERLAY)
                    shutil.copyfile(bundle/'artifacts.json',tmp/'console-artifacts.json')
                    for name in FILES:
                        if name!='client-console.json':
                            move(tmp/name,ROOT/name)
                    verify(ROOT,ROOT/'console-artifacts.json')
                    subprocess.run([ROOT/BINARY,'--shared-grant','console','console'],
                                   check=True,env={'HOME':str(ROOT.parent),'PATH':'/usr/bin:/bin'})
                else:
                    for name in FILES:
                        move(ROOT/name,tmp/name)
                    for name in FILES[:2]:
                        move(PREVIOUS/name,ROOT/name)
                    private_root()
                    PREVIOUS.rmdir()
            except BaseException:
                if bundle is not None and moved and (ROOT/'client-console.json').is_file():
                    (ROOT/'client-console.json').unlink()
                for old,new in reversed(moved):
                    new.rename(old)
                raise
    finally:
        lock.close()


if __name__=='__main__':
    os.umask(0o077)
    p=argparse.ArgumentParser()
    p.add_argument('action',choices=('check','drained','stage','rollback'))
    p.add_argument('--bundle',type=Path)
    opts=p.parse_args()
    if opts.action=='check':
        private_root()
        print('legacy', {port:legacy_status(port) for port in (17420,17441)})
        if (ROOT/'client-console.json').is_file():
            print('console',console_status())
    elif opts.action=='drained':
        private_root()
        require(not os.path.lexists(ROOT/'active'),'request standby first')
        h=console_status()
        require(h['busy'] is False and h['attached'] is False and h['ready'] is False,'work or client remains')
        print('drained')
    elif opts.action=='stage':
        require(opts.bundle and opts.bundle.is_dir(),'supply candidate --bundle')
        swap(opts.bundle.resolve())
    else:
        swap(None)
