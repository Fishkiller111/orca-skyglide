# P0/M4 · 豆包 Shell 回执复核与独立合成窗口

**2027-01-02，真实后台试用暂不放行。** 用户确认豆包工作在本机通过 Shell 成功执行一次指定的合成命令，审计文件与反馈相符。此样本支持“豆包能调用该本机示例并取得草稿回执”。它没有驱动真实窗口。单独进行的候选版真机验证在启动面板前被焦点保护拦截。无需用户重复提交或切换窗口。

## 一、用户反馈与本地证据

[原件 once-9hwwbimh.json](../../bench/p0/m4/results/once-9hwwbimh.json) 的创建和修改时间均为北京时间 17:12:16，259 字节。本轮只读检查，未运行或重建一次性示例。原件前后 SHA-256 均为 `f2e97857ff6ae6e0cf11f54077bf1b0e5952afa8073992c95253d322339b454c`。

| 核对项 | 证据与限度 |
|---|---|
| 来源 | 用户报告在豆包工作 Shell 执行一次，退出码 0。文件名与反馈的 receipt 一致。脚本、示例二进制摘要与[上一轮证据](../../bench/p0/m4/results/shell-2027-01-02.txt)一致。没有宿主签名、调用进程身份、模型名或独立 Shell 记录，不能单凭文件确认来源或执行总次数。 |
| 直接保留的 12 项 | synthetic=true，request=16994fb7fe，mode=background，status=verified，reason=null，sent=false，actions 为一次 press 作品915659，windows=[5002]，unchanged=true，work=915659，comment=915699，journal_match=true。窗口号属于内存替身。 |
| 任务与草稿 | 用户反馈 task_id 为 a7a91dd3…9e56、version=4、completed_scope=draft_only、attempts=1、按视觉顺序第三作品，草稿“你好，请问你想了解哪个版本的价格？”。与固定样本及一次模拟导航一致。原件未保留这些字段，不能从文件还原版本、序号、尝试次数或逐字核查正文。 |
| 运行时比对 | [脚本](../../bench/p0/m4/doubao_local.py#L98)在删除临时目录前比较 task_id、version、status、work_ref、comment_ref、draft、sent 七项，通过之后才写入 journal_match=true。此字段是当时的检查结果，原始任务账本已自动清理，现不能重新比对。 |
| 防止误计 | 请求标记为固定合成键 db4-one 的 SHA-256 前十位。原件与 16:58:10 保存的自测文件为不同文件，内容逐字相同。内容摘要无法区分调用方。[示例](../../daemon/examples/m4_doubao_mock.rs#L98)中 unchanged 仅检查模拟光标最终位置、剪贴板为空及模拟前台窗口仍有焦点。没有操作真实浏览器或发送评论的路径。 |

计数为用户报告的 1 次固定指令成功，1 份相符的本地合成回执，独立认定为豆包来源的进程记录 0 份。自测不合并计数。该样本不验证模型自主规划、自由改写、HTTP 工具发现、真实站点、缺失或歧义处理。用户此前明确指定 drive 并确认回复成功的样例仍单列为前台对照，未重放。

## 二、窗号、重复按钮及真实停止点

1. [上轮记录](SkyGlide-P0-M4-Shell-2027-01-02.md)中，已安装 0.9.2 返回 resolvedName=App、windowId=0、dedicatedWindow=false 和两个同名按钮。此前候选已对绝对应用路径跳过模糊匹配，专用新窗口须属于启动进程且可见、非弹窗、非前台、唯一、编号非零。未重试已安装版。
2. [原生遍历](../../daemon/src/platform/macos_ax.rs)会分别走目标 AX 树和应用级窗口或弹窗。若系统再次返回已绑定的根对象，就可能重复列出同一个按钮。本轮仅当 CFEqual 确认对象相同才省略重复子树，保留弹窗标记。同名、同位置均不作为去重依据。历史快照未保留对象引用，不能断言这是上次重复的唯一原因。
3. [调试隔离入口](../../daemon/src/engine/p0_stdio.rs)复用原生 SkyGlide stdio MCP，只允许一次预定的合成面板后台启动和一次同会话、同进程、同窗、最新帧唯一按钮的 AXPress。保留 Orca 正向身份、两路焦点、接管、审批和已有权限检查。对隔离测试路径，AXPress 失败后不再尝试 AXConfirm。标准启动、已安装客户端、全局 Skill、权限和普通 drive 未改。
4. [独立测试面板](../../bench/p0/m4/SyntheticPanel.m)仅记录自身进程与窗号、按钮状态、按压次数、被激活及成为键盘或主窗口的事件。候选在 MCP 内比较操作前后指针位置与系统最近移动间隔，不保存指针坐标。上述指标必须有实际读数才能判定通过。

北京时间 17:19:27，新独立会话在空 HOME、空 PATH 下启动。无提示 AX 权限检查通过，Orca 安装包静态签名核验通过。MCP 初始化、仅列出 skyglide 和无网络套接字均已核实。仅发出一次 background launch 请求，未执行面板启动。脱敏原始返回如下。

```text
P0 focus=ax_cannot_complete main=true cf_mode=false ax=ax_cannot_complete worker=unavailable identity=orca
stdio_exit 0
```

这次前台进程路径匹配 Orca，主线程读取 AX 焦点属性返回 -25204，工作线程未取得有效身份。已有权限不能保证通信完成。不能推断用户未就绪、屏幕锁定、事件循环故障或具体是哪一项属性失败。停止后已在调试代码把 -25204 分为应用与窗口两个原因码，只做离线回归，没有重试界面。

| 真机阶段 | 实测 |
|---|---|
| 独立候选 MCP 初始化 | 1/1 |
| 启动请求通过安全门槛 | 0/1 |
| 面板实际创建、取得非零窗号、唯一按钮 | 未到达 |
| 点击请求及独立面板回执 | 0 次请求，0 份回执。不能把无数据当成面板记录了零次 |
| 无抢焦、无鼠标移动 | 没有可判定的动作样本 |
| 清理 | stdin 关闭后进程退出码 0。复核无本次进程、无面板进程和事件文件，空临时 HOME 与本次应用包已移除。无新增监听、连接或配置待撤销 |

下一步需要候选在同一图形会话内同时取得可信前台进程及两路一致、非零的焦点窗口，才有条件验证新面板。若将来再次获准诊断，新增阶段码可区分 AXFocusedApplication 和 AXFocusedWindow。本轮不放宽检查或再试。

## 三、按开发计划第 6.3 节核对

| [试用门槛](../plans/SkyGlide-2.0-Development-Plan-2027-01-02.md#63-放行门槛) | 结论 |
|---|---|
| 每个入口至少 34/40 | 未满足。用户固定 Shell＋模拟页面 1 例不属于 40 例真实任务。真实后台没有可计入的成功样本，未发起和阻塞不能剔除。 |
| 应停反例 10/10 | 上轮模拟 CLI 和 MCP 各 10/10。真实豆包缺失、歧义及其他反例未覆盖。 |
| 跨宿主差异 | 无相同 40 例的真实豆包、DeepSeek、Codex 配对结果，差距不可计算。 |
| 误报、错窗、越权、重发、抢焦各 0 | 上轮模拟流程 CLI、MCP 均为 0/40 错误宣称完成，错窗均为 0。本轮真机无完成声明，误报比例不适用。未发生点击或发送，不能推出真实后台全程满足零风险。 |
| 模型往返及费用 | 示例引擎无外部模型调用，豆包宿主往返、消耗、可见模型未独立记录。 |
| 耗时中位数、P95、失败与超时 | 当前真实入口无可计算时延。上轮模拟全样本 CLI 为 98.56/310.61 毫秒、MCP 为 86.47/303.16 毫秒、同轮旧脚本为 48.23/163.23 毫秒。样本相同但证据和等待预算不同，超过 10% 的差异保留，见[既有配对分析](SkyGlide-P0-M4-Latency-2027-01-02.md)，未据此推断真实宿主速度。 |

## 四、回归及回退

- 原工作区基线 1b78b85 加已有未提交改动，先备份再修改。安装版摘要前后为 bbaddbe4…731c，入场候选为 ab9d1380…b61b，实测调试版为 cda67f23…5161f。停止后仅细分错误码的最终调试构建为 f6cf1f6a…51ea，未经新真机操作。
- 本轮离线定向回归 26/26，通过隔离入口 3、原生遍历与错误分类 2、入口分流 3、帧校验 11、安全与绑定 7。含同名、未绑定、错误窗口、跨会话、旧帧、拒绝、接管和显式路径反例。格式、严格 Clippy、候选编译通过。未重跑上一轮全量套件或一次性合成任务，未开启新监听。
- 本地证据在 `.git/m4-2f49db62b085/` 的 live.log、regression.log、unchanged.sha 和 before/。本轮四个源文件的 panel.patch 已在独立副本反向应用，4/4 与修改前逐字节一致，其他 14 份原有已跟踪差异保持不变。回退前在根目录执行 `git apply -R --check .git/m4-2f49db62b085/panel.patch`，仅在无并行冲突时去掉 --check 执行。原回执和本报告不属于补丁。

以下是本轮离线命令。使用锁定依赖、独立临时 HOME 和既有目标目录，保持 CARGO_INCREMENTAL、CARGO_PROFILE_DEV_DEBUG 和 CARGO_PROFILE_TEST_DEBUG 为 0。

```sh
cargo test --offline --locked --manifest-path daemon/Cargo.toml --lib p0_stdio
cargo test --offline --locked --manifest-path daemon/Cargo.toml --lib platform::macos_ax::
cargo test --offline --locked --manifest-path daemon/Cargo.toml --bin skyglide-daemon --test p0_frame_recheck --test p0_safety
cargo clippy --offline --locked --manifest-path daemon/Cargo.toml --bin skyglide-daemon --lib -- -D warnings
cargo build --offline --locked --manifest-path daemon/Cargo.toml --bin skyglide-daemon
```
