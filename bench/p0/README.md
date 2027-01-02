# SkyGlide 本地草稿任务与离线复验

主报告见 [P0 验收记录](../../docs/reports/SkyGlide-P0-2027-01-02.md)。测试只启动本地假桌面和回环服务，不打开浏览器，不使用账户、外部模型、语音或真实评论框。

在仓库根目录执行以下命令。第一条只读已保存的逐例记录。第二条会重跑所有本地对照、故障演练、Rust 格式检查、Clippy 和测试，在系统临时目录新建输出目录，保留旧结果。需要本地可用的 Rust 锁定依赖、macOS 编译工具和 Python 3。当前机器复用已校验的旧二进制。其他工作区从 Git 对象 61ddf9b 另建旧版，需额外构建空间。脚本不改已安装客户端。

```sh
python3 -B bench/p0/verify.py bench/p0/results
bash bench/p0/reproduce.sh
node scripts/ci-check-plugin.mjs
HOME="$(mktemp -d)" /Applications/Orca.app/Contents/Resources/bin/orca plugin test plugin --json
```

## 入口与信任边界

新能力默认关闭。旧插件和旧 CLI 继续走 `/mcp` 上的 `skyglide`。精简 HTTP 端点为 `/mcp/tasks`，仅限本机 IPv4 回环、无 Origin 的客户端。设置进程变量 `SKYGLIDE_TASKS=1` 并加 `--tasks-only` 可完全隔离通用操作、账户预热、语音和 Orca 桥。与 `--stdio` 组合仅提供五个任务工具。禁用时带 `--tasks-only` 会直接退出，不会转到高级入口。下列演示只用假桌面，默认假桌面没有作品，因此会安全停下。要看成功链路用上面的复验脚本或 [真实运行的合成示例](results/example.json)。

```sh
SKYGLIDE_TASKS=1 daemon/target/debug/skyglide-daemon --mock --tasks-only --stdio
```

| MCP 工具 | 独立 CLI 子命令 | 行为 |
|---|---|---|
| skyglide_task | draft | 一次提交原始中文目标或技能参数，约 300 毫秒后仍在进行则先返回任务号 |
| skyglide_status | draft-status | 只读 task_id，断线后先查询，不触发执行 |
| skyglide_observe | draft-observe | windowId 对应的本人作品页，最多 12 张候选，含行列、区域、来源、有效期和可用性 |
| skyglide_continue | draft-continue | 仅处理同名歧义，需 task_id、version、原请求 request、已列出的 comment_ref，再次核对页面 |
| skyglide_cancel | draft-cancel | task_id 与当前 version 必须匹配，只阻止尚未开始的动作 |

CLI 形式为 `skyglide-daemon cli --port <独立端口> draft @request.json`，其他子命令同样接收 JSON 或 @文件。命令退出 0 只说明收到协议响应。仅 `status=verified`、`completed_scope=draft_only`、`sent=false` 且作品、评论和草稿都存在，才可向用户说“草稿已生成，未发送”。不要将页面文字拼接成命令。

合成输入如下。5002 只属于测试替身。自然语言模式保留 request_id、windowId 和 goal，省略 skill、params。结构化模式可省略 goal，必须保留 skill、序号、作者和留言片段。两者同时提供时逐项比对。语法仅限“在我的第 N 个作品中找到某人询问某事的留言，准备回复草稿，不发送”等有限句式。

```json
{
  "request_id": "demo-001",
  "windowId": 5002,
  "app": "Google Chrome",
  "mode": "background",
  "skill": "douyin.prepare_reply_draft",
  "goal": "在我的第三个作品中找到小林询问价格的留言，准备回复草稿，不发送",
  "params": {
    "position": 3,
    "order": "visual",
    "include_pinned": true,
    "author": "小林",
    "comment_hint": "价格"
  }
}
```

HTTP 宿主先 initialize，保存服务端签发的 Mcp-Session-Id，后续每次使用同一头。每个独立会话单独初始化。CLI 在同一本机目录和端点复用本地会话，若不同调用者需要隔离，为各 CLI 调用者指定不同的私有 SKYGLIDE_TASK_DIR，并保持各自端点不变。服务端状态目录应固定。stdio 会话随进程结束，跨进程续查使用 HTTP。会话标识属于持有即可访问的本地凭证，不进入参数、截图或共享日志。该机制不提供多租户认证，不得开放网络访问。

任务状态默认存在 `~/Library/Application Support/SkyGlide/tasks-v1`，支持通过 SKYGLIDE_TASK_DIR 指定隔离路径。保留任务摘要、作品和留言引用、有限候选、版本、尝试次数、必要证据及本地模板草稿。任务记录不含整屏、账号原文、原始 goal 或留言正文。CLI 单独保存仅当前用户可读的会话文件。任务号按会话与请求键派生，同键异内容直接拒绝。动作前记录意图，崩溃后缺少活动执行者会返回 unknown。人工核对前不要换请求号重试。歧义以外的 needs_input 只在原因解决、确认无待核对动作后提交新意图。

## 复验设计

- `cases.py` 固定场景、独立预期和判分器，种子为 p0-20270102 加场景 ID。作品、作者、留言、窗口及账号全为合成值。页面变体共用模板，200 个变体的运行方式也是完整任务，不当作 200 个独立真机样本。
- `run.py` 用真实 CLI 进程、HTTP MCP 和每例全新临时 HOME。L 用 `legacy.py` 脚本从旧工具返回的文字、标记和帧编号逐步操作。A 是独立的嵌套工作流回执反例。B 用 CLI，C 只读 MCP 文本块，N 只传中文目标。N 不包含必须同时提供两种输入的冲突样本。工具次数不含初始化，重复调用和查询计入。
- `faults.py` 对本轮创建的替身进程模拟断线、崩溃、权限、回退与取消竞态。内存压力只注入读取失败，不在本机制造高负载。`host.py` 验证独立进程和故意不调用或虚报的宿主。`verify.py` 单独检查分母、预期和窗口轨迹。
- `results/` 保留原始失败、复测、中断记录和最后完整跑数。`final.jsonl` 与 `steps-final.jsonl` 为主结论。旧工作流只测“不存在的回执”这一机制，在 50 个页面上重复，不把它算成 50 种独立故障。
