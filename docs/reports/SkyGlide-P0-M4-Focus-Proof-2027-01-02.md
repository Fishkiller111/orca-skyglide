# P0/M4 隔离候选前台身份复核 · 2027-01-02

**本轮在读取豆包窗口前被保护机制拦截。** 新会话只提交 1 次后台观察，未取得页面或帧，立即停止。真实豆包工作调用合成工具 0 次，三项业务场景均未提交。无需重复人工切窗。[上一轮记录](SkyGlide-P0-M4-Focus-2027-01-02.md)保持原样。

## 实测证据

本机 SkyGlide 0.9.2 调试构建，基线 61ddf9b 加已有 P0 工作树。候选 SHA-256 为 `3c8d8fa06c5f090d2b4f4305a2404f3b2e3bbee1492779fdc55ec2cadeb785c1`。豆包工作 2.43.5 进程路径已核对。独立 stdio MCP 初始化成功，控制侧仅列出一个 skyglide 工具。新构建无提示预检及受限 status 均确认已有辅助功能权限。旧窗口号只用于限制候选范围，本轮未能重新确认绑定。

唯一一次带过滤条件的 observe 返回以下脱敏记录。

```text
P0 focus=unrelated_foreground main=true cf_mode=false ax=ax_cannot_complete worker=unavailable identity=other
```

- 系统给出了不同于目标的正进程号，路径查询成功，但与已核验的 Orca 安装路径不匹配。没有记录前台应用名、实际路径、窗口号、标题或内容。
- 本次采样位于主线程。采样时没有活动的 Core Foundation 循环模式，单个瞬时值无法证明事件循环缺失或因果关系。
- 主线程辅助功能查询返回 -25204。按本机 SDK 的 AXError.h，这是通信未能完成，可能发生在读取焦点应用或焦点窗口时，现有记录无法细分。原工作线程也没有取得有效身份。已有权限不能保证通信成功。
- 用合成编号离线重放判断函数，4 项断言通过。原观测被拒，仅纠正身份仍因 AX 通信失败被拒，仅纠正两路 AX 仍因身份不符被拒，单独缺少工作线程回读也被拒。无法据此归因于用户操作、豆包窗口过期或事件循环。

## 改动与回归

此前仅排除目标进程，可能误接受其他前台应用，多类失败也共用一个错误。仅改显式启用的调试候选 `--p0-doubao-stdio` 路径。

- `daemon/src/engine/p0_stdio.rs` 以系统实测前台 PID 查询可执行路径，要求精确匹配 `/Applications/Orca.app/Contents/MacOS/Orca`。试验前对该安装包按标识 com.stablyai.orca、Apple 锚点和开发团队 6CX3WHS9HZ 做了静态签名验证。运行时核对路径，未做动态签名验证。首次通过后锁定进程与窗口，后续变化停止。
- `daemon/src/platform/macos_ax.rs` 加入主线程与循环模式标志、前台进程及焦点窗口读取，核对窗口归属及非零编号。保留工作线程独立回读。缺失、空窗口、目标在前台、无关前台、归属或编号冲突及接管分别拒绝。
- `daemon/src/mcp/tools.rs` 在成功观察和动作之后再次核对。保留原权限、审批、目标窗口及接管检查，未改变默认启动方式。

离线选定回归 **39/39**（13 + 3 + 11 + 6 + 6），涵盖同名异路径、缺失、目标在前台、窗口冲突、切窗、进程变化、后台约束和参数分流。格式与 Clippy 通过。未运行全量测试。以下命令在仓库根目录执行，使用空临时 HOME，保留已有 Rust 工具和依赖缓存。

```bash
export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
export HOME="$(mktemp -d)" CARGO_TARGET_DIR="$PWD/daemon/target" CARGO_INCREMENTAL=0
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_BUILD_JOBS=4 NO_PROXY='*'
unset SKYGLIDE_TASK_DIR SKYGLIDE_TASKS SKYGLIDE_MCP_URL
cargo fmt --manifest-path daemon/Cargo.toml --all -- --check
cargo clippy --offline --locked --manifest-path daemon/Cargo.toml --all-targets -- -D warnings
cargo test --offline --locked --manifest-path daemon/Cargo.toml --bin skyglide-daemon --lib --test p0_frame_recheck --test p0_safety --test v18_background_multilane_tests
cargo build --offline --locked --manifest-path daemon/Cargo.toml --bin skyglide-daemon
```

另测普通版本查询返回 0.9.2，模拟任务专用 stdio 初始化与列出五工具后退出码 0，非法隔离参数 3/3 拒绝。限制普通初始化条件下 `--p0-check-ax` 返回 true，测试 HOME 零条目。这些仅覆盖候选启动分流和模拟协议。

## 清理与回退

本轮动作 0，未创建对话、添加连接、发送提示或启动业务 mock。控制进程关闭标准输入后退出码 0，复核进程已消失，无监听端口，空的实测 HOME 已移除。连接设置无本轮改动可撤销，未读到管理页，无法核对历史连接。已部署程序摘要保持 `bbaddbe475c75a9ff405c7613a63ebe5f42a4c47756c2dd241cf77d4c8dc731c`。未修改系统权限、签名或客户端。

本地备份位于 `.git/focus-b47fe52a790a/before/`。同目录上一级保留 regression.log、precheck.txt、replay.txt 和仅含本轮三处源码变更的 focus.patch。已在隔离副本反向应用并逐文件比对备份一致。需要回退时先运行 `git apply -R --check .git/focus-b47fe52a790a/focus.patch`，确认无并行冲突后再执行去掉 `--check` 的命令。保留更早 P0 修改。

**下一步最低条件**为候选进程在同一图形会话内实测到可信 Orca 前台进程，且两路焦点查询一致返回其同一非零窗口。若继续诊断，优先区分图形会话归属与两个焦点属性的失败阶段，仅记布尔值和原因码。本轮未验证可见模型、真实工具发现、参数、第三作品唯一留言草稿与未发送状态、缺失或歧义停止、最终回复与回执一致性。
