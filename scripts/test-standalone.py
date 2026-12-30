"""Run against a built or mounted SkyGlide.app, with the desktop UI closed."""
import json
from pathlib import Path
import secrets
import subprocess
import sys
import tempfile
import time
import urllib.request


def smoke(app, home):
    contents = app.resolve() / "Contents"
    main = contents / "MacOS/SkyGlide"
    engine = contents / "Helpers/skyglide-daemon"
    installer = contents / "Resources/scripts/install-skill.sh"
    cli = home / ".local/bin/skyglide"
    skill = home / ".agents/skills/skyglide-doubao"
    env = {"HOME": str(home), "PATH": "/usr/bin:/bin:/usr/sbin:/sbin"}
    port = 17441
    url = f"http://127.0.0.1:{port}"
    http = urllib.request.build_opener(urllib.request.ProxyHandler({}))

    def run(*args, check=True):
        return subprocess.run(args, stdin=subprocess.DEVNULL, capture_output=True,
                              env=env, check=check, timeout=20)

    run("codesign", "--verify", "--deep", "--strict", app)
    for _ in range(2):
        # Real Swift process manager with Finder-style stdin EOF and no AppKit UI.
        assert b"engine OK" in run(main, "--check-engine").stdout
    run("bash", installer, "--doubao")
    assert not cli.exists()
    for name in ["observe.py", "recognize.swift"]:
        assert (skill / "scripts" / name).is_file()
    run("bash", installer)
    assert cli.resolve() == engine
    token = secrets.token_hex(32)
    version = run(engine, "--version").stdout.decode().split()[1]
    for _ in range(2):
        child = subprocess.Popen([engine, "--mock", "--port", str(port)], stdin=subprocess.PIPE,
                                 stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                                 env=dict(env, SKYGLIDE_STANDALONE="1", SKYGLIDE_CONTROL_TOKEN=token,
                                          SKYGLIDE_AUTO_PREWARM="0", SKYGLIDE_WATCH_PARENT="1"))
        try:
            for _ in range(100):
                assert child.poll() is None
                try:
                    with http.open(url + "/health", timeout=1) as r:
                        health = json.load(r)
                    break
                except OSError:
                    time.sleep(0.05)
            else:
                raise RuntimeError("Engine failed to bind")
            assert health["pid"] == child.pid and health["standalone"] is True
            assert run(main, "--check-engine", check=False).returncode != 0
            status = json.loads(run(cli, "status").stdout)
            assert status["config"]["port"] == port
            assert status["version"] == version and status["permissions"]["platform"] == "mock-macos"
            assert status["config"]["agentDefaultMode"] == "background"
            obs = json.loads(run(cli, "observe", "Acme Settings", "--session", "standalone-smoke",
                                 "--window-id", "5001").stdout)
            assert obs["window"]["windowId"] == 5001 and obs["session"] == "standalone-smoke"
            req = urllib.request.Request(url + "/accounts", headers={"Authorization": "Bearer " + token})
            with http.open(req, timeout=3) as r:
                assert json.load(r)["accounts"]["orcaCliAvailable"] is False
        finally:
            child.stdin.close()
            try:
                child.wait(timeout=5)
            except subprocess.TimeoutExpired:
                child.kill()
                child.wait()
                raise
        assert child.returncode == 0
        assert run(cli, "status", check=False).returncode != 0
    run("bash", installer, "--doubao", "--uninstall")
    assert not skill.is_symlink() and cli.exists()
    assert not (home / "Library/Caches/orca-skyglide").exists()
    print("OK: app diagnostics, isolated install, mock status/observe, collision, exit and reconnect")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="skyglide smoke ") as tmp:
        smoke(Path(sys.argv[1] if len(sys.argv) > 1 else "dist/SkyGlide.app"), Path(tmp))
