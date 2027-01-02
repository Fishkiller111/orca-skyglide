"""Offline only. Run the local CLI against its own ephemeral MockPlatformDriver."""
import hashlib
import json
from pathlib import Path
import socket
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[3]
DEBUG = ROOT / "daemon/target/debug"
QUERY = "MCP|连接器|添加插件|自定义插件|我的插件|插件管理|管理插件|开发者|本地服务|工具管理|添加服务|新建插件|导入插件|安装插件|添加连接|登录|设置|插件市场|技能市场|添加工具|新建连接|插件广场|插件|技能|工具|连接|自定义|管理|导入|新建|添加|第三方|创建|安装|开发|配置|本地"
AFTER = "管理|插件|搜索插件|添加|登录|MCP|连接器|已安装|已开启|已启用|已添加|已连接|已授权|自定义"


def fixture():
    def node(**fields):
        return dict(focused=False, selected=False, secure=False, actions=[], children=[]) | fields

    def button(i, title):
        return node(role="AXButton", path=f"0.0.{i}", label=title, enabled=True,
                    actions=["AXPress"], bounds=dict(x=180, y=160, width=50, height=30))

    # The mock uses the configured default (1200), not macOS's 120 web cap.
    nodes = [button(i, f"占位{i}") for i in range(1180)]
    target = button(len(nodes), "管理")
    target["children"] = [node(role="AXStaticText", path=target["path"] + ".0",
                               enabled=True, label="管理", bounds=target["bounds"])]
    nodes.append(target)
    web = node(role="AXWebArea", path="0.0", enabled=True, children=nodes)
    return json.dumps(dict(kind="demo", home=node(role="AXWindow", path="0",
                                                   enabled=True, children=[web])))


def probe(binary, expected):
    with tempfile.TemporaryDirectory(prefix="p0-find-") as home:
        env = dict(HOME=home, SKYGLIDE_TASK_DIR=home + "/journal", NO_PROXY="*")
        process = subprocess.Popen([binary], env=env, text=True, stdin=subprocess.PIPE,
                                   stdout=subprocess.PIPE)
        try:
            print(fixture(), file=process.stdin, flush=True)
            port = int(process.stdout.readline())
            assert 1024 < port <= 65535 and port not in (17420, 17441)
            url = f"http://127.0.0.1:{port}/mcp"

            def cli(*args):
                cmd = [DEBUG / "skyglide-daemon", "cli", "--url", url, *args,
                       "--session", "isolated-find", "--window-id", "5002"]
                return json.loads(subprocess.check_output(cmd, env=env, timeout=6))

            view = cli("observe", "Google Chrome", "--query", QUERY, "--max-nodes", "80")
            assert not view["truncated"] and 'btn "管理"' in view["compactText"]
            result = cli("act", "Google Chrome", 'find "管理"', "--mode", "background",
                         "--observe-query", AFTER, "--observe-max-nodes", "120", "--no-diff")
            detail = result["steps"][0]["detail"]
            assert result["status"] == expected, detail
            assert result["window"]["windowId"] == 5002 and result["focusPreserved"]
            if expected == "ok":
                assert "revalidated AX button" in detail and "#" not in detail
                assert 'btn "管理"' in result["afterObservation"]["compactText"]
            else:
                assert "found 0 match" in detail
        finally:
            try:
                out, _ = process.communicate(timeout=4)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
                raise
            assert process.returncode == 0
        trace = json.loads(out)
        assert not trace["actions"] and not trace["wrong_window"]
        with socket.socket() as sock:
            sock.settimeout(1)
            assert sock.connect_ex(("127.0.0.1", port)) != 0
    assert not Path(home).exists()
    print(hashlib.sha256(binary.read_bytes()).hexdigest()[:12], "port", port,
          "closed; observed 管理;", detail, "inputs=0; temp home removed")


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("run without -O")
    old = ROOT / ".git/m4-7200c781f55d/pre-fixture"
    if old.is_file() and hashlib.sha256(old.read_bytes()).hexdigest() == (
            "58964fe564d4329d10c36427eaffa235e22c7959480b9781ca5c440ac428199a"):
        print("Historical local fixture (before frame patch)")
        probe(old, "error")
    else:
        print("Historical fixture unavailable, baseline skipped")
    print("Current local fixture")
    probe(DEBUG / "examples/p0_fixture", "ok")
