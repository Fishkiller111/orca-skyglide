# M4 增量记录 · 后台 find 漏项，2027-01-02

**只做了离线验证。** 已修复单步后台查找在截断快照里漏掉刚观察到的唯一按钮的问题。真机未重试，未开关应用、改连接、申请权限或替换客户端。豆包真实调用成绩不变。

## 版本和原因

核对[上轮记录](../../bench/p0/m4/results/frame-recheck.txt)和本次只读文件摘要，当时在用 0.9.2 对应的缓存二进制仍为 `bbaddbe475c7…`，没有上次的按钮补读特征。上轮本地调试版为 `84970ab1a6b5…`，本次为 `ab93b1d992fa…`。上轮源码与封存摘要相符。上轮的 `omitted_button` 仅接受显式帧单击，`find` 与仓库原版本的搜索分支相同，未复用补读。因此只使用上轮候选也没有解决本次遗漏。没有把历史测试程序当作部署二进制。

- `observe(query)` 在遍历中先筛选，再按匹配数截取。支持竖线分词和部分正则，最终可匹配短角色、标签或非敏感值。原 `act` 先读无过滤快照，`find` 只在其中按标签做字面子串匹配，英文忽略 ASCII 大小写，最多列五项。引号由解析器移除。`observeQuery` 控制后续回读，不能扩大之前的查找范围。上轮确实看见标签为“管理”的按钮和文字，字面匹配条件本身能匹配该标签。
- macOS 网页树无过滤时，默认 1200 上限被收缩到 120，网页分到约 96 项，最多访问 2000 项、预算 90 ms。带过滤通常最多访问 4500 项、预算 250 ms，网页深度上限均至少 36。相同控件树下，改变预算即可把这个按钮排出无过滤索引。真机未保存完整树、耗时和截断状态，仍不能排除当时的页面变化。
- 原模拟驱动声明辅助功能权限被拒后仍返回控件树。已让模拟读树像 macOS 驱动一样直接报权限错误。此前草稿任务另有权限检查，原生权限逻辑未改动。

## 修复边界

仅当后台单条 `find` 在截断索引中零命中，且最新同会话、同进程、同窗口的完整过滤观察含同名查询项和唯一相同标签按钮时，才复用上轮的独立补读。缓存只能提供校验条件。必须重新读树并通过原有帧、路径、角色、值、位置、动作、权限和窗口等检查。补读结果仅说明核实了一个按钮，不给出跨快照裸编号，不点击。下一步操作仍需重新核实当前帧。普通命中、仅部分匹配、表达式、值搜索、多步计划、其他角色和点击权限未扩展。多个普通命中仍是列表，不能据此认定目标唯一。

## 新证据

[脱敏输出](../../bench/p0/m4/results/find-recheck.txt) · [Rust 回归](../../daemon/tests/p0_frame_recheck.rs) · [独立 CLI 对照](../../bench/p0/m4/find_probe.py)

| 合成对照 | 实际观察 |
|---|---|
| 160 项预算，24 层容器 | 常规查找列出按钮和子文本两项，3 次读取 |
| 120 项预算，直接子节点或 24 层容器 | 修复前直接子节点报零，修复后两种均独立确认唯一按钮，4 次读取。未产生输入 |
| 不同会话、同进程异窗、前后重名、零宽、窗外、禁用、安全字段、弹窗、改名、改路径、无先前帧、两种权限拒绝、超深、完整无匹配 | 16/16 未报命中，零输入。隐藏仅测试几何裁剪 |
| 同一个 CLI、同一组合成数据、上轮两段查询串、独立回环端口 | 历史测试服务报零，当前候选核实一个按钮。模拟驱动没有原生 120 项收缩，故在 1200 预算下使用 1180 个前置节点。两个进程已退出，端口关闭，临时目录已移除 |

专项 11/11，完整 Rust 135/135，格式和严格 Clippy 通过。隔离故障脚本通过，五工具模拟服务边界 16/16、业务 3/3。零输入依据是模拟驱动动作记录。常规 act 的计时字段包括成功的只读步骤，不能单独作为输入证据。

## 后续后台入口

CLI 支持显式 `--url` 指向独立回环端口，已用模拟驱动验证，无需替换客户端或改全局开关。切换 CLI 文件而仍指向原端口，执行的仍是原服务。真实候选能否沿用现有系统权限尚不确定。两份文件均为临时签名且标识不同，不能从在用进程的授权推定候选获权。本轮未启动原生候选。普通服务启动会发现账号并初始化其他组件，单独关闭预热不足以隔离。现有五工具服务也不提供通用 find。

后续如另行获准，应先在不启动账号发现的独立 SkyGlide 测试入口中，只检查候选已有权限及后台窗口绑定。若权限不足、出现提示或无法隔离，停止。不得把通用模拟测试服务连接到豆包。沿用现有部署的最小人工步骤仍为在“插件 · 技能”中手动打开“管理”，停在无私人内容的清单，不添加、不授权。仅当连接可备份、移除且测试对话可隔离时，才能另行验证真实宿主。

## 复跑与回退

在仓库根目录，使用独立临时 HOME，沿用本机已缓存的 Cargo 依赖。历史测试二进制缺失或摘要不符时，对照脚本明确跳过历史端。

```sh
(
set -eo pipefail
export CARGO_TARGET_DIR="$PWD/daemon/target" CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_BUILD_JOBS=4 NO_PROXY='*'
export RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}" CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
export HOME="$(mktemp -d)"
unset SKYGLIDE_TASK_DIR SKYGLIDE_TASKS SKYGLIDE_MCP_URL
cargo test --manifest-path daemon/Cargo.toml --offline --locked --test p0_frame_recheck -- --nocapture
cargo fmt --manifest-path daemon/Cargo.toml --all -- --check
cargo clippy --manifest-path daemon/Cargo.toml --offline --locked --all-targets -- -D warnings
cargo test --manifest-path daemon/Cargo.toml --offline --locked
cargo build --manifest-path daemon/Cargo.toml --offline --locked --bin skyglide-daemon --example p0_fixture --example m4_doubao_mock
python3 -B bench/p0/m4/find_probe.py
python3 -B bench/p0/faults.py --old .git/p0-796df8f38abb/p0_fixture
python3 -B bench/p0/m4/doubao_preflight.py
)
```

本轮改动涉及 executor.rs、mock.rs 和 p0_frame_recheck.rs。已在副本反向还原并逐文件比对。回退前执行 `git apply -R --check .git/find-12b43ed4cb4a/find.patch`，确认无其他修改冲突后再按需反向应用。另可移走本轮新增的 CLI 脚本、证据和报告。保留原计划和前轮结果。
