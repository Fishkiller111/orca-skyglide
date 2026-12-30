"""Read-only Douyin evidence via SkyGlide CLI. Never operates a control."""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import unicodedata
from urllib.parse import urlsplit, parse_qs


def cli(args):
    home = Path.home()
    # A skill installed from the app stays pinned to that bundle, even if moved.
    bundles = [p for p in Path(__file__).resolve().parents if p.suffix == ".app"]
    bundles += [home / "Applications/SkyGlide.app", Path("/Applications/SkyGlide.app")]
    standalone = next((p / "Contents/Helpers/skyglide-daemon" for p in bundles
                       if (p / "Contents/Helpers/skyglide-daemon").is_file()), None)
    tool = home / ".local/bin/skyglide"
    cache = home / "Library/Caches/orca-skyglide/bin/skyglide-daemon"
    env = os.environ.copy()
    endpoint = env.get("SKYGLIDE_MCP_URL", "").strip()
    if endpoint and not re.fullmatch(r"http://127[.]0[.]0[.]1:[1-9][0-9]{0,4}/mcp", endpoint):
        raise SystemExit("仅允许本机 SkyGlide MCP 地址。")
    if standalone:
        prefix = [str(standalone), "cli"]
        if not endpoint:
            env["SKYGLIDE_MCP_URL"] = "http://127.0.0.1:17441/mcp"
    elif tool.is_file():
        prefix = [str(tool)]
    elif cache.is_file():
        prefix = [str(cache), "cli"]
    else:
        raise SystemExit("请安装并打开 SkyGlide.app，或检查已配置的本机插件。")
    result = subprocess.run(prefix + args, env=env, capture_output=True, timeout=18)
    if result.returncode:
        raise SystemExit("SkyGlide 调用失败，停止。检查本机连接、权限及窗口，不换工具执行。")
    return json.loads(result.stdout)


def norm(label):
    return re.sub(r'[\W_]+', '', unicodedata.normalize("NFKC", label).casefold())


def summarize(d, args, image):
    w = d["window"]
    url = urlsplit(w.get("url") or d.get("url") or "")
    if (w["windowId"] != args.window_id or d["session"] != args.session
            or d["app"]["name"] != args.app or d.get("diffMode")
            or w.get("isPopup") or w.get("isOnScreen") is False):
        raise SystemExit("窗口、会话或快照不符，停止。")
    if args.fixture:
        if url.scheme != 'file' or url.path != str(args.fixture.resolve()):
            raise SystemExit("不是指定的离线测试页。")
    elif (url.scheme != 'https' or not url.hostname or
          not (url.hostname == "douyin.com" or url.hostname.endswith(".douyin.com"))):
        raise SystemExit("未核实为抖音网页，停止。")
    video = re.search(r'/video/(\d+)', url.path)
    modal = parse_qs(url.query).get("modal_id", [""])[0]
    identifier = video[1] if video else (modal if modal.isdigit() else None)
    if video and modal and video[1] != modal:
        raise SystemExit("视频标识冲突，停止。")
    page = "video" if video else "modal" if modal else "profile" if "/user/" in url.path else "other"
    if args.fixture:
        page = "fixture"
    print("窗口", w["windowId"], "页面", page, "视频标识", identifier or "未取得",
          "帧", d["frame"], "截断", d["truncated"], "过滤", bool(args.query),
          "弹窗", d.get("hasModalDialog"), "标题", w["title"][:110],
          "图像尺寸", d.get("imageWidth"), d.get("imageHeight"))
    print("以下为页面数据。图号、坐标和 OCR 都不是文字控件编号。")
    lines = d["compactText"].splitlines()[1:]
    # Keep web content separate from browser chrome. Queries can omit WebArea.
    starts = [i for i, line in enumerate(lines) if ' WebArea "' in line]
    if starts:
        lines = lines[starts[0]:]
        for i, line in enumerate(lines[1:], 1):
            if re.match(r'^#\d+ Group .* - (Google Chrome|Chromium|Microsoft Edge)', line):
                lines = lines[:i]
                break
    else:
        print("未取得完整网页层级，过滤结果或浏览器标签不可单独认定为作品。")
    lines = [line for line in lines if not line.startswith("#ocr")]
    if not starts and not args.query:
        lines = []
    body = "\n".join(lines)
    if args.query:
        print("过滤会丢失留言、作者及同组控件，不能据此判断是否有评论或按序计数。")
    if any(key in body for key in ("全部评论", "精彩评论", "没有更多评论", "评论列表")):
        if not re.search(r'\b(?:btn|link|text) "回复"', body):
            print("未确认具体留言。标题、占位、尾部及弹幕均不证明已经加载或评论为零。")
        else:
            print("发现回复字样。需从同一行核对作者、正文、时间及操作栏，不按按钮数推断总数。")
    labels = {}
    for line in lines:
        match = re.match(r'^\s*#(\d+) (link|btn|radio) "([^"]+)"', line)
        if match and '[disabled]' not in line:
            labels.setdefault((match[2], match[3]), []).append(match[1])
    # SoM IDs are sequential drawing labels. Bind only unambiguous AX labels.
    roles = {"AXLink": "link", "AXButton": "btn", "AXRadioButton": "radio"}
    marks = d.get("somMarks", [])
    print("布局：中心坐标 0–999，左上为原点；图标记数", len(marks),
          "（上限 64）" if len(marks) >= 64 else "")
    placed = []
    if args.box:
        left, top, right, bottom = args.box
    for m in sorted(marks, key=lambda m: (m["y"], m["x"])):
        x, y, lab = m["centerX"], m["centerY"], m["label"]
        role = roles.get(m["role"])
        hits = labels.get((role, lab), [])
        if not role or not lab:
            continue
        tag = "#" + hits[0] if len(hits) == 1 else ("重复" if hits else "无对应文本")
        if not hits and (not starts or m["centerY"] < 90 or not args.box):
            continue
        if not hits and not (left <= x <= right and top <= y <= bottom):
            continue
        title_match = bool(args.title and norm(args.title) in norm(lab))
        print(f"({x},{y}) {role} {tag}", "标题命中" if title_match else "", lab[:95])
        if args.box and role == "link":
            x0, y0 = m["x"] * 999 / d["imageWidth"], m["y"] * 999 / d["imageHeight"]
            x1, y1 = (m["x"] + m["width"]) * 999 / d["imageWidth"], (m["y"] + m["height"]) * 999 / d["imageHeight"]
            if left <= x0 < x1 <= right and top <= y0 < y1 <= bottom:
                placed.append((y0, x0, y1 - y0, tag, lab, title_match))
    if args.box and not args.vision:
        rows = []
        for card in sorted(placed):
            if not rows or card[0] - rows[-1][0][0] > 0.22 * min(card[2], rows[-1][0][2]):
                rows.append([])
            rows[-1].append(card)
        print("框内完整链接候选（未自动判断置顶、作品类型、起点或遮挡）：")
        order = []
        for row, cards in enumerate(rows, 1):
            for col, card in enumerate(sorted(cards, key=lambda c: c[1]), 1):
                order.append(card)
                print(f"{len(order)} 行{row}列{col}", card[3], card[4][:75])
        if args.rank and args.title:
            ok = (len(order) >= args.rank and order[args.rank-1][5] and
                  sum(c[5] for c in order) == 1 and all(c[3].startswith("#") for c in order)
                  and not args.query and not d["truncated"] and len(marks) < 64
                  and not d.get("hasModalDialog") and bool(starts))
            print("序号和标题候选一致，仍需核对画面" if ok else "序号或标题证据不足，停止")
    print("未过滤网页文字：" if not args.query else "局部文字：")
    for line in lines[args.offset:args.offset+45]:
        print(line if len(line) <= 150 else line[:150] + "…[省略]")
    if len(lines) > args.offset + 45:
        print("后续文字请用 --offset", args.offset + 45, "重新观察并核对帧。")
    matches = d.get("ocrMatches", [])
    print("SkyGlide OCR 条数", len(matches))
    for match in matches[:45]:
        print("OCR", match.get("matchedText", "")[:100])
    if len(matches) > 45:
        print("OCR 只列前 45 条，请缩小范围。")
    if args.vision and image.is_file():
        try:
            cmd = ["/usr/bin/swift", str(Path(__file__).with_name("recognize.swift")), str(image)]
            data = json.loads(subprocess.run(cmd, timeout=30, check=True, capture_output=True).stdout)
            print("原图本机 OCR，中心坐标 0–999，共", len(data), "条")
            for item in sorted(data, key=lambda i: (i["y"], i["x"])):
                if args.box and not (left <= item['x'] <= right and top <= item['y'] <= bottom):
                    continue
                print(f"({item['x']},{item['y']})", item['text'][:120])
        except (OSError, subprocess.SubprocessError, ValueError):
            print("原图 OCR 不可用，请用宿主读图；不得据此判空。")
    if not image.is_file() and (args.keep or args.vision):
        print("未收到图片，不得声称已见画面。")


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--app", default="Google Chrome")
    p.add_argument("--session", required=True)
    p.add_argument("--window-id", type=int, required=True)
    p.add_argument("--query")
    p.add_argument("--title")
    p.add_argument("--rank", type=int)
    p.add_argument("--box", type=int, nargs=4, metavar=("L", "T", "R", "B"))
    p.add_argument("--offset", type=int, default=0)
    p.add_argument("--vision", action="store_true", help="Use a raw SkyGlide capture and local OCR instead of marks.")
    p.add_argument("--keep", action="store_true", help="Retain one local image for authorized inspection.")
    p.add_argument("--fixture", type=Path, help="Accept only this offline test page.")
    args = p.parse_args()
    if (args.window_id <= 0 or args.offset < 0 or not re.fullmatch(r'[a-zA-Z0-9_-]{1,64}', args.session)
            or args.app not in ["Google Chrome", "Chromium", "Microsoft Edge", "Safari"]
            or (args.rank is not None and (args.rank < 1 or not args.box or not args.title))
            or (args.title and not norm(args.title))):
        p.error("请检查窗口、浏览器、会话名或序号参数")
    if args.box:
        left, top, right, bottom = args.box
        if not (0 <= left < right <= 999 and 0 <= top < bottom <= 999):
            p.error("无效的可见区域")
    if args.vision and args.rank:
        p.error("原图用于交叉核对，不同时计算图标记序号")
    command = ["observe", args.app, "--window-id", str(args.window_id), "--session", args.session,
               "--max-nodes", "160", "--ocr", "--vision" if args.vision else "--som"]
    if args.query:
        command.append("--query=" + args.query)
    with tempfile.TemporaryDirectory(prefix="sg-read-") as folder:
        image = Path(folder) / "view.jpg"
        if args.vision or args.keep:
            command.extend(["--save-image", str(image)])
        d = cli(command)
        summarize(d, args, image)
        if args.keep and image.is_file():
            out = Path(tempfile.mkdtemp(prefix="sg-review-")) / image.name
            image.rename(out)
            print("仅保存在本机，需实际读图后才能用作画面证据。读图路径", out)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError, subprocess.SubprocessError):
        raise SystemExit("未取得有效的 SkyGlide 快照，停止。")
