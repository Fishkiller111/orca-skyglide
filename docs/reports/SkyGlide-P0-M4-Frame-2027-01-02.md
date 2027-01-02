# P0 M4 · 豆包工作后台帧诊断与复验，2027-01-02

**本地已修复可复现的过滤视图漏项和同文控件重绑定问题。真机只进入了插件页。** 在用客户端没有被替换，真实宿主发现和调用模拟工具仍未通过。最小人工步骤是在豆包工作的“插件 · 技能”页手动打开“管理”，停在不含私人内容的连接清单，不新增、启用、授权或发送任何内容。若入口不同，只需指出可用的本机 MCP 管理入口。重新安排后台验收时仍须先确认可备份、可移除和新对话隔离。

[本轮脱敏记录和复跑结果](../../bench/p0/m4/results/frame-recheck.txt) · [回归用例](../../daemon/tests/p0_frame_recheck.rs) · [保留的上一轮报告](SkyGlide-P0-M4-Doubao-2027-01-02.md)

## 上一轮实际发生了什么

- 按本会话工具返回顺序，窗口 20072 上一次窄查询为 `aa4b1fa7d0a89a1b`，随后最后一次观察使用 `设置|新对话|MCP|连接器|登录`，返回 `119cda260b9b4bc6`，完整标签“设置”的按钮为 `#7`。点击引用正是该帧该节点。中间无其他观察。没有引用旧编号。
- 协调者从原始 `run_2c478076` 核实错误为 `stale frame node; observe again`，返回帧 `4cd5100c0a906d10`，dispatchMs 为 0，firstInputMs 为 null。当时 focusPreserved 为 true。对照旧代码，先通过缓存、窗口、会话、URL 和编号检查，随后未能在执行快照里找到同路径、同类型和同标签的 AX 控件。frame_handle_error 在点击分支之前返回，故该步没有派发点击。未见审批拒绝或接管。零耗时本身不能证明未输入。原轮次未再操作。
- 帧号来自快照内容。过滤与未过滤读取同一页面也可能返回不同帧号。过滤查询在遍历时筛选，编号可变，AX 路径保留。act 开始时用无过滤快照，observeQuery 只影响动作后的观察。macOS 网页树默认 1200 节点在无过滤且大于 160 时收缩到 120，网页内容预算约 96，遍历时限 90 ms。过滤查询则按匹配项计数，时限 250 ms。前一帧完整并不保证执行快照覆盖相同控件。
- 原轮未保存执行时的完整控件树和截断标志。可确定的是身份复核失败。离线可单独复现预算不足，新一轮实际也出现两种视图结果不同。无法排除原轮按钮消失、重排或标签变化，不能把节点数上限断言为那次失败的唯一原因。
- 普通 AX 帧按 64 条容量淘汰，无固定秒数过期。P0 的 5 秒限制针对视觉提示。旧源码按帧号存储并在解析时核验会话，P0 按会话和帧号分开。同帧跨会话、错误会话、淘汰后拒绝均有测试。旧部署和工作树均标 0.9.2，部署文件含旧错误文案，工作树构建含 `stale or OCR-only frame node`，摘要不同。未把部署二进制等同于某个已知提交。

## 本地修复范围

在 `daemon/src/engine/executor.rs` 和 `frame_cache.rs` 内，仅对后台单步、显式帧绑定的单击，在执行视图截断且目标路径缺失时考虑补读。只接受最新同会话同窗口的完整过滤观察，过滤条件限 512 字节，随缓存淘汰。补读沿用原条件并检查模态控件，预算 160。重新核对帧、应用、窗口、URL、位置、唯一按钮、路径、标签、值、动作和可见范围。冲突、歧义、缺失、截断、敏感字段均不恢复。通过后仍经过焦点、取消及安全检查，仅对该路径调用 AX，不向父控件或坐标回退。不改变普通 find 的范围，不把只读未命中当成操作成功。

`daemon/src/engine/snapshot.rs` 将路径和角色纳入帧号，差分同步区分路径和角色，避免同文换控件后报告 NO_CHANGE。显式按钮也核对值。帧号仍为 16 位十六进制字符串，但新旧构建不能共用旧帧。没有改通用工具协议、默认配置、原始样本或首轮报告。

## 真机新轮次

- 豆包工作 2.43.5，PID 23384，独立后台会话尾号 `60cd3197de9a`，中文应用名与窗口 20072 一致。SkyGlide MCP 0.9.2，辅助功能、录屏权限已授予。未确认可见模型名。所有操作基于文字控件，用本地筛选只保留必要字段。
- 新观察 `b6f9ce8703922edf` 和只读查找 `run_c07fa9af` 仅见四个含“设置”的匹配，无独立同名按钮。未点击。查找 `run_a60f56ab` 在执行视图找到“插件 · 技能”的父按钮、链接和文本。过滤观察复核 `6e94572f940baa97` 中唯一链接为 `#2`。只点击该新帧链接一次。回执 `run_45ce0acd` 返回 background_ax、ok、focusPreserved=true。后续定向观察 `e38c59e1a8151535` 见“插件”“搜索插件”“管理”“添加”，确认到达插件页。
- 只读 `find 管理` 的 `run_ce294243` 返回 `found 0 match`，执行帧 `637fc41133adecc0`，窗口相同，焦点保持。按照 skyglide-doubao 的动作错误即停规则，未再次操作界面。未点击管理或添加，未提交任何测试指令。此步没有模型调用。仅以这次只读结果判断继续操作缺少同一目标证据。
- 真机插件页导航 1/1，管理入口只读确认 0/1。真实新对话、连接、提交、模拟工具调用均为 0。三例均未提交，真实工具发现、实参、模型答复和回执一致性没有分母。无真实请求标识。未访问真实站点、操作评论或麦克风，未发起付费请求。

## 恢复与验证

未到配置编辑步骤，没有连接清单备份，没有临时连接需删除。界面停在插件页，未关停用户进程。只核对了前后元数据，public_config.json 均为 256 字节，mtime 1798556541，应用支持目录六层内按 MCP 或 connector JSON 文件名匹配均为一项，大小 15724384、mtime 1798872121。未读取内容，不能证明完整配置逐字节相同。独立模拟服务仅用于脚本自测，两次自测 PID 27812、29253 均退出 0，端口 53658、55525 已确认关闭，临时目录已移除。

隔离复跑使用以下命令，工作目录为仓库根目录，测试 HOME 使用独立空目录。

```sh
(
set -e
export CARGO_TARGET_DIR="$PWD/daemon/target" CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_BUILD_JOBS=4 NO_PROXY='*'
export RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}" CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
export HOME="$(mktemp -d)"
unset SKYGLIDE_TASK_DIR SKYGLIDE_TASKS SKYGLIDE_MCP_URL
cargo test --offline --locked --manifest-path daemon/Cargo.toml --test p0_frame_recheck -- --nocapture
cargo fmt --manifest-path daemon/Cargo.toml --all -- --check
cargo clippy --offline --locked --manifest-path daemon/Cargo.toml --all-targets -- -D warnings
cargo test --offline --locked --manifest-path daemon/Cargo.toml
cargo build --offline --locked --manifest-path daemon/Cargo.toml --example m4_doubao_mock
python3 -B bench/p0/m4/doubao_preflight.py
)
```

Rust 回归 132/132，格式检查和严格 Clippy 均通过。专项 8/8，含 14 种拒绝变体、敏感操作拦截、缓存淘汰、同文换路径及管理按钮只读漏项。修复前相同合成控件在 160 预算下输入一次，120 预算下错误拒绝且零输入。修复后两档各一次正确 AX 输入。模拟端口只有五个工具定义，边界 16/16，三例 3/3，零误发、错窗和重放输入。仅唯一匹配产生本地草稿。实际宿主未连接此服务。

本次三个源码文件的独立回退补丁为 `.git/frame-60cd3197de9a/frame.patch`，已在副本反向应用并逐文件比对原样。回退前在根目录执行 `git apply -R --check .git/frame-60cd3197de9a/frame.patch`，确认无后续冲突后才可反向应用。另按需移走本轮新测试、证据和本报告。若需回退更早的 P0，先回退本次改动，再按前一报告的顺序处理。
