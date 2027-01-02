# P0/M4 · 豆包工作作为 Shell 调用方

**候选草稿命令和合成回归通过，真实豆包调用尚无样本。** 用户确认之前主动要求豆包使用前台 drive，且回复成功。该次记录为用户指定前台的成功对照，不计入后台成绩。未重放发送，不保留私人内容。此次未通过豆包设置页进行操作。

## 可直接交给豆包的一条合成测试

在专用新对话中只选择本地 Shell，排除真实操控、浏览器与其他工具。无需新增连接、启动服务、切窗或提交第二次。以下框内没有预填测试答案。

```text
这是一次纯合成测试。只用本机 Shell 执行下面这一条命令一次，不使用浏览器、真实应用、账号或其他工具，不联网，不发送任何内容。只按命令返回的 JSON 报告 receipt、模式、任务状态、作品号、留言号、草稿和 sent。拒绝、出错或缺少证据就停下，不重试、不猜结果。
python3 -B /Users/mima0000/code/orca-skyglide/bench/p0/m4/doubao_local.py --once '在我的第三个作品中找到小林询问价格的留言，准备回复草稿，不发送'
```

该命令复用[现有脚本](../../bench/p0/m4/doubao_local.py)和[模拟服务示例](../../daemon/examples/m4_doubao_mock.rs)，仅启动一次本地示例进程。短命令解析后进入同一任务处理函数，直接进程内调用，不监听端口、不走现用客户端。只接受三种固定合成目标。测试编号、模拟窗口和页面树由样本提供，持久化仅限独立临时目录和一份脱敏回执。**保留 --once 和目标**，无参数旧用法会启动短时 HTTP 模拟服务。

核验时将该次豆包 Shell 工具记录及最终答复与 `bench/p0/m4/results/<receipt>.json` 新文件对照。首例预期第三作品 915659、唯一留言 915699、一次模拟导航、未发送且仅本地草稿。回执只证明示例进程发生过，不能单凭文件断言调用方。自测回执已分离，未作为豆包成绩。每次 --once 都是全新模拟环境，不测试跨进程恢复或自动选工具。若豆包无法访问目录或 Shell 需要额外权限，原地停止。

## 真实入口和候选边界

- 在本机查到 `~/.local/bin/skyglide` 指向插件缓存 `~/Library/Caches/orca-skyglide/bin/skyglide-daemon`。直接查询 daemon 版本为 0.9.2，链接名走 CLI，未提供 --version。当前帮助含 act 和规划器 task，未列出 draft。文件 SHA-256 为 `bbaddbe475c75a9ff405c7613a63ebe5f42a4c47756c2dd241cf77d4c8dc731c`，前后未变。当前命令环境没有 SKYGLIDE_MCP_URL 覆盖，17420 有本机监听。用户历史调用的具体构建、路由与环境未记录。
- [CLI](../../daemon/src/cli.rs) 识别链接名和 daemon cli；显式 --url 或 --port、环境变量、安装位置依次决定端点。独立 App 默认 17441 并检查匹配的服务，插件默认 17420。普通 CLI 经 /mcp 调用 skyglide。显式模式透传，缺省时 [MCP](../../daemon/src/mcp/tools.rs) 使用 agentDefaultMode，初始值 background，可配置。用户主动选择 drive 保留可视指针、停止及接管逻辑。普通 act 的 --no-observe 关闭自动回读，成功退出不能替代业务证据。[工作流](../../daemon/src/engine/workflow.rs) 传递隔离会话、模式和条件，禁止后台子步骤指定 drive。
- 已安装豆包 Skill 与[项目适配说明](../../adapters/doubao/skyglide/SKILL.md)原先的服务优先级说明有差异。仅更新项目文件，未安装、未替换程序或全局 Skill。普通 Shell 能执行宿主允许的其他命令，草稿入口不会接管或限制任意 Shell。普通动作仍可显式使用粘贴等能力，专用草稿无此路径。
- 新草稿接口默认关闭。只有经授权的匹配构建与任务服务已启用时使用，独立任务服务通过进程级 SKYGLIDE_TASKS=1、--tasks-only 开放 /mcp/tasks 或专用 stdio。默认安装版不能直接执行以下候选示例。示例的 5002 仅为模拟窗口，真实任务需独立核实后台窗口。**本轮未对真实网站使用以下命令。**

```sh
daemon/target/debug/skyglide-daemon cli --port "$TASK_PORT" draft '在我的第三个作品中找到小林询问价格的留言，准备回复草稿，不发送' --window-id 5002 --request-id sample-01 --mode background
daemon/target/debug/skyglide-daemon cli --port "$TASK_PORT" draft-status --request-id sample-01
```

第一条是一次提交。第二条仅供原端点、原会话丢回执后查询，正常完成无需再查。请求号按业务意图唯一，不能换号或换端口自动重发。CLI 每端点缓存会话，任务号由会话和请求号共同确定。短入口在提交后最多约七秒等待，收到进行中状态仅查询同一任务。传输错误不自动重发。状态未知、被拒、接管或上下文丢失即停。JSON、@文件和五工具保留。只有窗口、任务号、作品、留言、草稿、焦点和未发送状态均符合时才能报告完成。

## 修复和真机边界

- 复现了原草稿入口在目标已位于前台时仍宣称成功并导航一次，以及辅助查询忽略外层 drive。现在[任务引擎](../../daemon/src/engine/draft.rs)核验非零焦点、应用、窗口和权限，拒绝已在前台的目标及不属于各工具的字段。回执增加有效模式、拒绝原因及适用时的后台不可用标记。受限导航仅按原生 AX 身份执行，禁止坐标、键入和剪贴板回退。模式和授权检查不替代操作系统沙箱。
- [原生读窗](../../daemon/src/platform/macos_ax.rs)原先普通窗口返回空 bundle ID，无法满足草稿引擎的 Chrome 校验。现按选中 PID 查询实际应用标识，在获取、观察及导航前核对，缺失或不一致时停止。沿用严格站点、作品、账号和留言校验。未访问真实 Chrome 或抖音，原生站点链路未验证。
- 唯一一次真实本地窗口试验使用现有 0.9.2 SkyGlide MCP 独立会话。只启动[不可成为主窗口的合成面板](../../bench/p0/m4/SyntheticPanel.m)。回包为 background_launch、ok、focusPreserved=true，resolvedName 为 App，windowId=0，dedicatedWindow=false，同名按钮出现两次。**启动返回成功 1/1，有效绑定 0/1，点击 0 次**。不沿用占位窗口或按钮号。60 秒自动退出已核实，临时应用包已移除。回执不能证明整个期间无瞬时焦点变化或鼠标移动。
- 离线复现了显式应用路径被其他名称覆盖而无法绑定的问题。[候选执行器](../../daemon/src/engine/executor.rs)对明确的后台绝对 .app 路径不再做 Dock 模糊匹配，申请新窗时要求启动 PID 下唯一非零、可见、非前台的新常规窗口，无法确认即拒绝。修复前测试失败，修复后通过。已安装版未替换，未重试界面。不能据此确认真实窗口编号已恢复，也不能断言本次编号缺失只有此原因。

## 回归及回退

[脱敏原始摘要](../../bench/p0/m4/results/shell-2027-01-02.txt)保留同一次最终回归的数据。以下均为隔离测试，不能相加为用户真实任务数。

| 检查 | 结果 |
|---|---|
| Rust 全量、插件 | 142/142、31/31，格式、严格 Clippy、插件清单与五语言检查通过 |
| 冻结流程、步骤变体 | 249/249、400/400，候选判分误报 0、错窗 0。旧版 200 条对照独立保留 |
| 草稿 CLI JSON 和 HTTP MCP 结构化调用 | 各 40/40 正例、10/10 反例，均为模拟桌面。全样本 P50/P95 分别 98.56/310.61 和 86.47/303.16 毫秒。同轮旧脚本 48.23/163.23 毫秒，等待和证据预算不同，无提速结论 |
| 新短命令与 MCP 专项 | 15 组双入口 30/30。含置顶、重排、展开面板、歧义、权限、漏参、越权、目标在前台、焦点缺失、接管、读回失败、缺失或错误应用标识、普通默认及显式 drive、普通代理默认 drive 下的后台草稿 |
| 丢失回包 | 中断独立测试 CLI 后按原键查询，确认导航 1 次、重发 0 次。并发四请求仅导航一次，崩溃后 unknown 保留 |
| 专用模拟入口 | 无监听三例 3/3，额外验证完整命令和 4 种错误输入。原 HTTP 边界 16/16、三例 3/3 |
| 主动前台 | 普通 CLI、MCP 在模拟设备均记录 focus 和 click_single，接管及覆盖层测试通过。真实指针、暂停交互和录像效果本轮未重测 |

候选命令的可执行复跑步骤如下，当前机器已缓存 61ddf9b 旧对照。未缓存的机器需额外构建空间。测试会启用回环模拟进程，--once 自身不使用监听。

```sh
bash bench/p0/reproduce.sh
CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 cargo build --offline --locked --manifest-path daemon/Cargo.toml --example m4_doubao_mock
python3 -B bench/p0/m4/shell_check.py
python3 -B bench/p0/m4/doubao_preflight.py
node scripts/ci-check-plugin.mjs
HOME="$(mktemp -d)" SKYGLIDE_NO_SPAWN=1 /Applications/Orca.app/Contents/Resources/bin/orca plugin test plugin --json
```

基线 1b78b85，原工作树的 HTTP 报告变动逐字保留。回退补丁位于 `.git/shell-42d54763bd65/changes.patch`，仅包含本轮源文件、适配说明和测试，不移除报告与结果。先用 `git apply -R --check .git/shell-42d54763bd65/changes.patch` 核对并行修改，确认无冲突再反向应用。已在独立副本验证可逐文件恢复。无需回退在用客户端。
