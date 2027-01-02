# P0/M4 后台焦点核验与缺失时的动作保护

**暂缓放行。** 本轮唯一一次真机只读检查在读取前台应用时失败，未进入窗口查询。隔离面板没有启动。另在普通执行器独立复现并修复了焦点未知时仍会执行后台动作的问题。两项发现不能互相替代。详见[脱敏记录](../../bench/p0/m4/results/ax-stage-2027-01-02.txt)。

## 一次真实检查

2027-01-02 17:28:31 北京时间。0.9.2 本地调试构建，基于 1b78b85 加工作树修改。候选 SHA-256 为 `0ab0c92112cdeb9b761365185bffa9ea378ff8dd51ea1eea0cd7c3710194c608`。Orca 安装包静态签名检查和候选无提示 AX 预检通过。新独立会话使用空 HOME、空 PATH 的 SkyGlide MCP stdio，只列出 skyglide，无网络套接字。

仅向候选发送一次 background status，总往返约 1.4 毫秒，返回错误。

```text
P0 focus=unrelated_foreground main=true cf_mode=false ax=ax_app_cannot_complete worker=unavailable identity=other
```

- 总拒绝原因为前台进程未匹配受信 Orca 路径，未记录其他应用身份或内容。与此同时，主线程对系统级对象调用 AXUIElementCopyAttributeValue 读取 AXFocusedApplication 返回 -25204，尚未读取 AXFocusedWindow。工作线程未取得可用身份。没有依据判定谁切了窗口、锁屏、权限变更或具体系统故障。
- [上轮 17:19:27](SkyGlide-P0-M4-Receipt-Panel-2027-01-02.md)为 identity=orca、ax_cannot_complete，当时未细分属性。本轮结果只约束本次请求，不能倒推上轮。
- 拒绝后立即停止。面板启动请求 0、按压请求 0、独立面板回执 0。点击次数、焦点是否保留、鼠标是否移动均无实测判定。stdio 已退出，退出码 0 是进程正常关闭，工具调用失败。临时面板包与预检目录已移除，无新增常驻服务、配置或权限变更。没有接触豆包、浏览器或真实账号。

## 共享依赖与超时

[隔离入口](../../daemon/src/engine/p0_stdio.rs#L215)在主线程同时收集两路结果，另用 NSWorkspace 和进程路径确认前台身份。调试面板复用既有 skyglide 的 status，一次性检查成功才允许进入启动流程，失败后不能在原会话重新检查。启动和动作仍分别复核。没有新增监听或独立操控工具。

| 核验路径 | 实际读取顺序 | 证据边界 |
|---|---|---|
| [主线程](../../daemon/src/platform/macos_ax.rs#L666) | 新建系统级对象 → AXFocusedApplication → PID → 在返回的应用对象上读 AXFocusedWindow → 窗口所属进程、非零窗号及 CG 对照 | 本次失败点在第一个属性 |
| [工作线程与普通后台共用](../../daemon/src/platform/macos_ax.rs#L3100) | [另建系统级对象](../../daemon/src/platform/macos_ax.rs#L736) → 同一个 AXFocusedApplication 属性 → PID → 按 PID 重建应用对象 → AXFocusedWindow 和窗号 | unavailable 覆盖系统对象、应用属性、PID、重建对象或工作任务失败。仅缺窗号会保留 PID，不能把本次 unavailable 指定为某个错误码 |

两路使用不同对象，共享系统 AX 服务和第一项查询，因此可能同时受影响。NSWorkspace 返回进程也无法证明焦点窗口。普通后台不会要求前台必须是 Orca，用通用焦点监测守住原进程和窗口。隔离验收额外要求指定前台、双路一致、窗口所有权和指针检查。不能从隔离拒绝推算普通后台的真机失败率。

按 Apple [消息超时说明](https://developer.apple.com/documentation/applicationservices/1459345-axuielementsetmessagingtimeout)及 SDK HIServices/AXUIElement.h 第 387–402 行，单位是秒，类型 Float，与 Rust f32 一致。对系统级对象设置会影响整个进程，对其他对象设置只影响该实例，另一等价对象不继承。零用于恢复默认或跟随全局。项目[四处设置](../../daemon/src/platform/macos_ax.rs#L3406)为 0.08、0.25、0.15、0.25 秒，只用于系统界面扫描的局部应用对象，未核验设置返回值。对象由 CfOwned 释放，焦点路径重新创建对象，未发现系统级超时设置。不能把扫描所用的 80–250 毫秒当作本次预算。

Apple [属性读取接口](https://developer.apple.com/documentation/applicationservices/1462085-axuielementcopyattributevalue?language=objc)与 SDK AXError.h 将 -25204 标为 kAXErrorCannotComplete，表示消息未能完成。1.4 毫秒是整次本地请求耗时，未单独计时 AX 调用。没有长时间等待的证据，也不能据此认定超时或拒权。未延长超时、增加轮询或更改系统权限。

[线程实验](../../daemon/src/engine/p0_stdio.rs#L483)模拟主线程在同步分支等待工作线程发信。工作线程可在主线程让出前发信，等待它的异步后续代码只能在让出后运行。符合 Tokio [join!](https://docs.rs/tokio/latest/tokio/macro.join.html) 和 [spawn_blocking](https://docs.rs/tokio/latest/tokio/task/fn.spawn_blocking.html) 的调度方式。同步查询若卡住，会拖延组合任务。在这条代码路径未见工作线程同步回调主线程的等待环。实验不覆盖系统服务内部，cf_mode=false 只是一次瞬时采样，未证实死锁，未修改线程模型。

## 普通引擎的独立缺陷

[先写失败用例](../../daemon/tests/p0_safety.rs#L152)，模拟没有活动进程和只有 PID 没有焦点窗号两种状态，各测 act、launch、apply、task、后台 workflow、drive 父流程内显式后台子步骤。全部使用替身。旧逻辑把未知和确定变更分开，只在明确变更时停止，稳定的空窗号还可能被算作保持焦点。部分入口检查过晚，内联子步骤可能沿用父流程的前台监测状态。

| 12 个注入用例 | 动作记录 | 新开模拟窗 | 声称焦点保持 |
|---|---:|---:|---:|
| 修复前 | 12 | 2 | 5 |
| 修复后 | 0 | 0 | 0 |

[FocusWatch](../../daemon/src/engine/focus.rs) 要求后台输入前获得正 PID 和非零窗号，缺失时返回 `background_unavailable: focus_unconfirmed`。[执行器](../../daemon/src/engine/executor.rs)在操作入口核实，启动应用前再检查一次。[工作流](../../daemon/src/engine/workflow.rs#L594)为前台父流程的后台子步骤独立核实。原有草稿路径已要求完整焦点，不归为同一缺陷。普通 observe、preview、用户明确选择的 drive 路径未更改。保守影响是只含等待或读取的计划若通过上述可执行入口提交，缺少焦点时也会停止。采样不能排除两次采样间极短的切换。

## 离线验证与放行

- Rust 格式、全目标 Clippy、调试候选与 p0_fixture 构建通过。库、二进制、集成及文档测试合计通过 147，失败和忽略均为 0。含焦点消失、同 PID 短暂换窗、接管、越权、主动 drive 模拟路由。插件检查及 31/31 测试通过。
- [冻结对照](../../bench/p0/reproduce.sh)复用 61ddf9b 基线，249 条记录和 400 条变体校验通过。249 含不同对照组，不能相加当作真实任务数。不可达后置条件的误报由基线 50/50 降至 0/50。CLI 与模拟 MCP 固定任务各 40/40 成功、10/10 正确停止，误报各 0/40，错窗各 0。变体各 163/163 成功、37/37 正确停止。两种入口的 30 个模拟传输场景及 CLI 丢响应恢复通过，丢响应后仅导航一次，未重提。并发、拒绝、崩溃后保留未知及旧版回退检查通过。
- 本次固定任务全部尝试 P50/P95 毫秒为 CLI 100.51/314.66、模拟 MCP 82.44/287.73、同轮分步脚本 47.18/152.60。成功子集依次为 100.91/230.96、82.97/139.38、47.53/124.80。分步脚本与任务路径的保障和等待条件不同，仍见[原配对分析](SkyGlide-P0-M4-Latency-2027-01-02.md)。本轮未单独估计新增核验开销，不能宣称真实时延达标。
- [计划 6.3](../plans/SkyGlide-2.0-Development-Plan-2027-01-02.md#63-放行门槛)要求每个拟支持入口真实成功至少 34/40，反例 10/10，误报、错窗、越权、重复发送及抢焦均为零。真实任务本轮没有启动，没有完成声明，真实误报率不适用，不能以模拟统计放行。既有一次性合成回执未重跑或改写，用户指定 drive 成功仍单列为前台对照。没有新增外部模型或真实宿主任务证据。
- **当前无需用户操作。** 下次真机面板验证的必要条件是同一图形会话一次只读检查能确认受信前台，并且两路都取得一致的有效进程与非零焦点窗号。满足前不发起面板操作，不要求重复切窗、改权限或替换程序。

## 复核及回退

以下是离线复核命令。使用独立 HOME，保留原 CARGO_HOME 和 RUSTUP_HOME，关闭增量构建及调试符号。冻结对照执行 reproduce.sh 的样本与基线校验、36 行起各项，输出放在本地备份子目录 bench。Shell 对照只导入 shell_check 的 lost_response 与 exercise，对记录所列 15 种场景各跑 cli 和 mcp，未运行脚本主入口。

```sh
cargo fmt --manifest-path daemon/Cargo.toml --check
cargo clippy --manifest-path daemon/Cargo.toml --locked --offline --all-targets -- -D warnings
cargo test --manifest-path daemon/Cargo.toml --locked --offline --test p0_safety missing_focus_must_not_authorize_background_input
cargo test --manifest-path daemon/Cargo.toml --locked --offline --lib --bins --tests --no-fail-fast
cargo test --manifest-path daemon/Cargo.toml --locked --offline --doc
cargo build --manifest-path daemon/Cargo.toml --locked --offline --bin skyglide-daemon --example p0_fixture
python3 -B bench/p0/verify.py .git/m4-115d6e8edc8e/bench
node scripts/ci-check-plugin.mjs
SKYGLIDE_NO_SPAWN=1 /Applications/Orca.app/Contents/Resources/bin/orca plugin test plugin --json
```

本地备份目录 `.git/m4-115d6e8edc8e` 保存修改前工作树副本、候选和本轮五文件补丁 focus.patch。补丁 SHA-256 为 `d17bb4075491f92dfe25d1d0f2be8b6f7a3711e72d728c5f9db8bf3ba18819bd`。已验证 `git apply -R --check .git/m4-115d6e8edc8e/focus.patch`，在临时副本反向应用后 5/5 文件与本轮前逐字节一致，未回退实际工作树。如需撤销，仅在核实无并行冲突后对本轮补丁执行同命令去掉 --check，再重建本地候选。撤销会恢复旧的误放行风险。已安装 CLI、一次性回执、原合成脚本及其示例二进制的 SHA-256 均保持不变。
