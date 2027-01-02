# M4 · 候选版隔离启动与豆包后台验收，2027-01-02

**隔离启动和权限预检通过，第一次只读观察在焦点检查时被拒绝。** 没有读取豆包页面内容，没有重试或切到前台。豆包工作真实宿主调用次数为 0，不能判定兼容。

## 本轮变化

调试版显式参数 `--p0-doubao-stdio PID WINDOW_ID SESSION` 使用现有 SkyGlide MCP 的标准输入输出传输。启动分支先验证参数和当前进程已有 AX 权限，核对指定 PID 可执行路径，随后使用默认安全策略创建引擎。没有调用通用 bootstrap、账号发现、Dock 与应用预热、网络监听或 HTTP 路由。状态请求只返回版本及 AX 布尔值。发布构建拒绝该选项，普通入口沿用原路径。

测试进程只接受固定的豆包工作应用、PID、窗口号、会话和 background。每次重新核实进程路径和权限。观察与动作还要求前台可独立确认，原有安全检查、接管监测、窗口锁和审批保留。仅接受过滤观察、只读查找“管理”和受限的最新帧操作。禁用可选截图、自动 OCR、坐标和键入回退。测试连接及提交路径未在真机验证，受限操作列表不能作为能完成配置或回退的证明。只有确认清单、临时条目及其撤销方式后才可编辑。

## 验证记录

- 调试候选 0.9.2 的 SHA-256 为 `afc243ea5582cb29fe2bf8ec900fd67a3580a442b8dbd39bbe560fc3b6efe163`。原在用文件仍为 `bbaddbe475c75a9ff405c7613a63ebe5f42a4c47756c2dd241cf77d4c8dc731c`。未替换、重新签名或改变系统权限。
- 选定的 Rust 测试 38/38 通过，包括入口、原生 MCP 模拟驱动、帧复核、接管和多会话回归。新增范围检查覆盖前台、预览、非目标进程和窗口、跨会话、额外开关、任意坐标、旧编号、多命令、打开网址、语音及应用发现等拒绝条件。独立进程错误参数拒绝 4/4。普通版本查询返回 0.9.2，格式和严格 Clippy 通过。未重跑完整套件或发布构建。
- 同一文件在隔离环境运行 `--p0-check-ax` 得到 `{"accessibilityTrusted":true}`。此值仅代表该构建和启动环境的辅助功能权限。
- 真实候选以空 HOME、空 PATH、临时 TMPDIR、无效网络主机配置启动。PID 36117，绑定豆包工作 2.43.5 的已核实进程 23384、上轮主窗号 20072，独立会话 `m4-db-beef6164dc8d`。窗号在本轮只是预先限定的目标，尚未实际复核。初始化协议 2025-03-26，工具清单仅有 `skyglide`。受限状态只返回 version 和 permissions，AX 为 true。运行时检查该进程无网络套接字、临时目录为空。该操控通道未提供给豆包。
- 第一次 `observe` 请求含“管理”“插件”“添加”等过滤词，返回 `P0 foreground not independently confirmed`。此处要求非目标进程拥有可核实的非零前台窗口号。可能是前台身份或窗口号缺失，也可能是目标进程当时已在前台。本轮未收集其他应用信息，不能进一步归因。该请求在调用观察执行器前已返回，未发生点击、输入、提交或任何后续界面请求。
- 发出 EOF，候选退出码 0，已核实其进程消失并移除空临时目录。在用进程 81902、豆包工作 23384 均保留。没有启动模拟服务、创建对话、修改连接、授权或付费。没有临时配置需要复原。未读取模型名称或连接清单。真实工具发现、实参、草稿与未发送状态、缺失、歧义及最终答复一致性均无样本。

## 最小人工步骤

请将豆包工作停在「插件 · 技能 → 管理」的无私人内容清单，然后切回普通 Orca 主窗口并保持豆包窗口不最小化。不添加或授权。后续另开独立会话，先确认前台与目标窗口身份，再确认连接可隔离和恢复。若仍无法核实前台窗口，继续保持停止。

## 复跑与回退

以下是本轮离线检查命令。真实验收不可直接复用旧 PID、窗口号或会话。

```sh
(
set -e
export CARGO_TARGET_DIR="$PWD/daemon/target" CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_BUILD_JOBS=4 NO_PROXY='*'
export RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}" CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
export HOME="$(mktemp -d)"
unset SKYGLIDE_TASK_DIR SKYGLIDE_TASKS SKYGLIDE_MCP_URL
cargo fmt --manifest-path daemon/Cargo.toml --all -- --check
cargo clippy --offline --locked --manifest-path daemon/Cargo.toml --all-targets -- -D warnings
cargo test --offline --locked --manifest-path daemon/Cargo.toml --bin skyglide-daemon --lib --test p0_frame_recheck --test p0_safety --test v18_background_multilane_tests
cargo build --offline --locked --manifest-path daemon/Cargo.toml --bin skyglide-daemon
)
```

源码回退补丁 `.git/stdio-beef6164dc8d/isolation.patch` 已通过反向检查，并在隔离副本逐文件恢复比对。回退前先运行 `git apply -R --check .git/stdio-beef6164dc8d/isolation.patch`，确认无后续冲突才可反向应用。上一候选文件在同目录的 `before/skyglide-daemon`。不需要改动已安装客户端。
