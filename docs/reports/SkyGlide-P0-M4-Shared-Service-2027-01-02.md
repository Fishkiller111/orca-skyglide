# SkyGlide P0/M4 · 用户级独立服务验收

**独立服务已安装、正在待命，真实后台操控暂不放行。** 2027-01-02 19:43 北京时间，当前用户 Aqua 会话的 launchd 已启动 local.skyglide.shared，实例前缀为 `10e4345f`，当时 PID 21164、父进程 PID 1。新服务不依赖 Orca 进程维持运行。CLI 与四个协议客户端都拿到了同一实例的回执。实际 Orca 插件、Codex、豆包工作尚未迁移。[脱敏证据](../../bench/p0/m4/results/shared-service-2027-01-02.txt)和[验收要求](../plans/SkyGlide-2.0-Development-Plan-2027-01-02.md#63-放行门槛)分开记录。

## 当前阻塞与决策

1. 独立进程自己报告 `accessibilityTrusted=false`。此前[命令环境的候选](SkyGlide-P0-M4-PostLogin-2027-01-02.md)通过权限预检，接着读取 AXFocusedApplication 时出现 -25204。本次在权限层就停止，实际调用该属性 0 次，无法判定 -25204 是否恢复。未请求授权，未操作真实界面、账号或合成面板，实际按压 0 次。没有重做用户的一次性指令。
2. 原插件仍监听 127.0.0.1:17420。初查 PID 3444，接入前为 16798，后者启动时间与修改仓库插件 worker 的时间在同一秒，可能为开发插件热重载。没有向其发送退出信号。无法证明期间连接从未中断。接入前后旧 CLI 链接、插件缓存和独立 App 引擎摘要未变。新服务不接管旧端口，也未修改旧版 HTTP 权限策略。旧版的暴露面仍需随迁移关闭。
3. 当前 `legacyListener=true`、`enabled=false`、`acceptingActions=false`。只有服务状态、协议发现和已有任务查询或取消可能受理。**需要用户决定是否为独立服务单独授予辅助功能权限，以及何时在无在途任务时切换旧插件。** 本轮未代改权限、安装替代插件或切换宿主。仅停止旧插件也不会使待命服务自动获得权限。无需重启或来回切窗。

## 接入与撤销

已安装的程序位于 `/Users/mima0000/.skyglide-service/skyglide-daemon`，为本地 0.9.2 调试候选，SHA-256 为 `f69bb6b6b7d30cd41dbc40fe755b86d6d6705fc299a2136955035c5f70005b5f`。启动定义位于 `/Users/mima0000/Library/LaunchAgents/local.skyglide.shared.plist`。登录时自动启动，异常退出由 KeepAlive 恢复，节流值 8 秒。未实际重新登录。进程持有文件锁，重复启动在绑定套接字之前失败。

从任意目录检查当前状态，命令只访问共享服务。

```sh
python3 -B "$HOME/.skyglide-service/shared-service.py" status
"$HOME/.skyglide-service/skyglide-daemon" cli --shared cli status
```

支持本地标准输入输出 MCP 的宿主，command 使用上面的可执行文件绝对路径，args 按下表填写。仅配置所需角色，避免同名新旧服务并用。没有把密钥写进命令行、仓库或宿主配置。

| 调用方 | args | 允许范围 |
|---|---|---|
| Orca 共享插件 | `["--shared-mcp","orca"]` | 后台精确观察和单次按钮动作、任务 |
| Codex | `["--shared-mcp","codex"]` | 同上，独立记录与会话 |
| 豆包工作 | `["--shared-mcp","doubao"]` | 仅服务状态和五个受限草稿工具 |
| 其他 Agent | `["--shared-mcp","agent"]` | 同上。多宿主应分配不同名称 |
| 用户本地 CLI | `cli --shared cli status` | 默认后台。仅交互角色接受显式 drive |

- 共享插件包为 `/Users/mima0000/.skyglide-service/orca-plugin`。与旧版使用相同插件标识，需按正常插件审批流程替换。包仅提供 MCP 及状态命令，不管理引擎进程，不含旧版语音、设置面板或悬浮指针。旧版主动演示能力保留在原客户端，不能把新包称为全部功能等价替换。
- 若客户端只支持 HTTP 地址，不应把它指向旧版网络入口。可用宿主允许的 Shell 调用同一个本地程序，例如 `"$HOME/.skyglide-service/skyglide-daemon" cli --shared doubao status`。新角色可由本机用户执行 `"$HOME/.skyglide-service/skyglide-daemon" --shared-grant agent2 tasks` 创建，已有名称拒绝覆盖。不要给受限宿主交互角色。
- 迁移时先备份旧插件来源及设置，确认没有未决操作，再按批准的变更窗口停用旧引擎启动方。确认独立进程已受信且旧端口均空闲后，才可运行 `python3 -B "$HOME/.skyglide-service/shared-service.py" activate`。该命令只解除服务待命，不代表获得真实界面验收。若旧端口重现，拒绝新的操作请求。检测只覆盖默认 17420 和 17441，在途动作和其他自定义端口仍需迁移前人工核实。
- 撤回动作权限用 `standby`。从当前部署回到原入口用以下卸载命令，管理脚本先核对安装文件、plist 和实际 job 的路径。卸载停止独立进程并撤销登录启动，保留私有目录、凭据和去重账本，防止未知结果被重复提交。将来需要恢复才执行 restore，恢复会重新检查环境。若当时已经替换宿主插件，还需恢复先前备份的宿主配置。

```sh
python3 -B "$HOME/.skyglide-service/shared-service.py" uninstall
# 仅在决定再次启用时运行
python3 -B "$HOME/.skyglide-service/shared-service.py" restore
```

## 实现与限制

[入口](../../daemon/src/main.rs)复用原有 Rust 引擎与[草稿协议](../../daemon/src/mcp/tasks.rs)，[私有接口](../../daemon/src/engine/shared.rs)只把 /mcp 挂载在用户 Unix 套接字上，不启动网络服务、账号发现、语音或宿主存活监控。客户端断线既不停止引擎，也不自动重发。管理目录 0700，套接字和角色文件 0600。每次请求校验角色及随机凭据，拒绝 Origin、重复认证头、越权和无凭据请求。每一角色用自己的持久化任务空间，动作会话再按角色和调用者 session 分隔。**信任边界是本机用户**，角色凭据不能证明发起者的应用签名。拥有该用户全部文件和 Shell 权限的程序也能读取其他角色授权，不能依靠角色名称隔离恶意同用户代码。

共享入口默认 background。通用 observe 和 act 必须明确 app、pid、windowId 与 session，后者仅允许最新帧中唯一、启用的原生按钮和单行 `click frame:<帧号>:#<编号>`，须带 request_id，CLI 为 --request-id。按压前持久化去重意图。后台拒绝按坐标猜测及确认键补发，焦点未知停止。草稿请求沿用同一 request_id 查询，断线使用同一角色的 draft-status --request-id，结果未知时核对，不重发。原插件和 App 在仓库中加入已激活标志检查，已安装的历史版本不自动获得该改动。共享版插件从设计上不含旧端口回收逻辑。

## 分层证据

| 层级 | 已完成 | 仍未验证 |
|---|---|---|
| 本机正式路径的调试候选 | 真实 LaunchAgent、CLI 状态、私有套接字、未认证返回 403。四个独立 stdio 客户端并发握手、发现 6 个工具和读取状态，断开重连后实例相同。检查时无 IP 监听 | 重登、关闭正在使用的 Orca、真实多宿主和真实设备动作 |
| 真实隔离 LaunchAgent | 临时 HOME 与随机 label，杀死本次隔离 job 后约 10 秒检查到新实例。卸载、恢复、再卸载，临时 job 已不存在 | 不对在用服务做故障注入 |
| 插件和独立 App | 共享插件通过 Orca validate/check，模拟 SDK 实际执行状态命令返回相同实例。原插件 31/31，Swift 20 文件类型检查通过 | 未安装替代插件，未操作 App |
| 合成桌面与真实传输 | 5 个客户端，断开后同角色 4 个重复请求只导航一次，重启重放 0。跨角色查账、越权、零窗号、错会话、未授权、错误令牌、Origin、重复认证、失效授权均拒绝。歧义、无权限、焦点缺失和接管按预期暂停。后台及显式 drive 替身按钮回归均通过 | 真实站点、真实发言、焦点保持、鼠标及剪贴板真机验证 |
| 原接口回归 | Rust 147/147，Clippy 全目标零警告。冻结对照 249 条与变体 400 条通过。原 CLI 与模拟 MCP 各 40/40 成功，反例各 10/10，错窗和误报各 0 | 不能作为新共享服务的宿主成功率。未达到每个真实入口 34/40、反例 10/10 与安全项要求 |

可复跑命令从仓库根目录执行。回归使用隔离 HOME 与原 Cargo 缓存。安装命令仅适用于未安装的新环境。

```sh
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_BUILD_JOBS=4
cargo build --manifest-path daemon/Cargo.toml --offline --locked --bin skyglide-daemon --example p0_fixture
python3 -B bench/p0/m4/shared_check.py
bash bench/p0/reproduce.sh
# 首次安装才执行，已有路径不会被覆盖
python3 -B scripts/shared-service.py install --bin daemon/target/debug/skyglide-daemon
```

本轮工作树基线在 `.git/m4-e728f675e638`，含 prior.patch、before/src.tar、修改前候选、接入前摘要 live-before 和本轮 source.patch。补丁逆向检查通过，在临时副本还原 13 个已有文件，逐字节比对全部一致。若要恢复源码先检查并行改动，再用 `git apply -R --check .git/m4-e728f675e638/source.patch`，确认后去掉 --check。新增文件单独保留或归档。不要直接重置整个工作树。没有发布。
