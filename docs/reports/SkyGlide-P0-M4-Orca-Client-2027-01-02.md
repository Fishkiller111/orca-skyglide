# P0/M4 · 完整 Orca 客户端隔离候选

**候选已构建，未接管当前桌面。** 旧插件、用户级 LaunchAgent、原插件开发目录及用户配置保持原样。新候选复用原面板和 Swift 悬浮客户端，保留语音、审批、停止和主动前台演示入口。只有共享服务执行动作。真机焦点、按压、语音及用户看到的悬浮效果仍未验收，不放行。

## 本机现状

2027-01-02，Orca 列出 local.skyglide 为运行中的开发插件。只读提取当前配置的 devPluginPaths，工作区内唯一被纳入的根是 `/Users/mima0000/code/orca-skyglide/plugin`。Orca 的开发监视器按开发根订阅，并检查父目录的根绑定。全程没有改动该目录或其绑定。前后 devChangeCount=2、restarts=0。旧 daemon 与新待命服务的 PID 和启动时间均未变。两个引擎、当前安装的管理脚本和启动定义做了文件摘要复核。

旧版 17420 在一次只读健康检查中返回 idle，17441 无监听。idle 只代表该次旧版没有报告活动执行通道或打开的语音会话，不能排除马上到来的新请求。因此即使 idle，离线替换工具也会拒绝有监听的情况。没有真实插件加载、账号操作、音频采集、前台动作或发送。此前[待命版](SkyGlide-P0-M4-Shared-Service-2027-01-02.md)缺少完整控制接口，且辅助功能检查返回 false，本轮没有重试真实 AX 查询。

## 交付与隔离

候选目录为 `/Users/mima0000/code/orca-skyglide/.git/m4-4a0fb9a8d35b/client`。包含完整开发插件 plugin、SkyGlide Overlay.app、skyglide-daemon 和 artifacts.json 摘要。它们是本地调试产物。可复跑的[构建脚本](../../adapters/orca-shared/build.py)只向新的隔离目录写出文件，基于当前原插件生成，结构不匹配时停止。未修改安装中的精简插件。

| 组件 | 已实现边界 |
|---|---|
| [共享引擎](../../daemon/src/engine/shared.rs) | 同一用户 Unix 套接字上的 /mcp 与独立 /console 权限。Agent 凭据不能使用控制接口，console 凭据不能充当 Agent。拒绝 Origin 和重复鉴权头。仅持有有效租约的客户端可操作控制面板。控制通道不提供旧的任意 MCP 转发 |
| [完整插件](../../adapters/orca-shared/attach.ts.in) | 使用原面板、原设置和语音管理逻辑。连接指定实例，拒绝第二个控制者。仅允许启动自己的悬浮客户端，不回收端口、不写守护进程 PID、不调用旧引擎下载或启动流程。原“重启”变为“重新连接”。全局 Skill 安装和卸载在共享版禁用 |
| [悬浮传输](../../adapters/orca-shared/console.ts) | 原生 URLSession 所需的 HTTP、事件流及实时 WebSocket 只经临时 127.0.0.1 随机端口转接。限具体方法与路径，每次启动随机密钥，拒绝未授权与跨域请求，不转发调用方凭据，不把控制密钥放入 URL。关闭悬浮客户端即关闭连接和端口。此桥只转发请求，不能独自执行桌面动作 |
| 语音与 drive | 打开面板先静音。用户点麦克风才启动音频传输，静音时可提交文字。原指针、审批 HUD、双 Esc 停止路径保留。首次及重连采用后台，面板显式 drive 只影响当前交互，Agent 默认保持后台。禁止通过配置关闭接管或审批保护。后台焦点未知仍由原引擎拒绝 |
| 交接 | 6 秒续租，20 秒无续租允许重新认领，旧实例标识失效。健康检查包含在途请求、脱离客户端的草稿任务、活动通道、审批和语音。断线不重发。语音提交须有 UUID，处理前落盘，同键重放拒绝。新的人工提交会生成新键，未知结果必须先核对 |

权限边界是当前本机用户，能任意读取同用户文件的进程不受角色名隔离。旧插件与同机其他既有网络入口不由新协议自动保护。切换仍需选择维护窗口，确认独立 App、旧插件和第三方自定义服务都不再接收新请求。WebSocket 存续、语音打开或任务未结束时不得交接。人工切换不具备跨宿主原子性。故障退出若遗留语音打开或结果未知，需核对后处理，不强停或盲重试。

## 本轮新增验证

见[脱敏记录](../../bench/p0/m4/results/orca-client-2027-01-02.txt)。

- 原面板 17 个 Orca 组件情景通过静态与渲染检查。Swift 悬浮客户端编译和本地签名验证通过，未启动。引擎、实时和语音桥三个相关测试集分别 39、17、7 项通过，合计 63。候选库、二进制及 fixture 的 Clippy 零警告。
- 隔离 HOME 中用真实插件 worker、替身 Orca SDK、真实 CLI 和 stdio MCP、合成桌面验证同实例。核验语音打开、关闭、悬浮 HUD 提示、事件流、角色拒绝、主动 drive 与 Agent 默认隔离、并发重连。WebSocket 升级为 101，使用无效上游和空密钥，未传输音频。无真实语音通话成绩。
- 隐藏临时套接字模拟服务故障，插件进入错误状态，没有另启服务。显式重连恢复后台。未认证、跨域、违规路由、配置降级及重复键均被拒绝。原调用方离开后，合成任务仍显示忙，最终为 unknown，只导航一次。
- [交接工具](../../adapters/orca-shared/handoff.py)在隔离目录测试旧端口未知、忙、空闲但仍监听、服务启用、已加载、锁冲突、重复切换及申请新授权失败，均阻止替换或回退。旧可执行文件替身、旧摘要和既有角色配置逐字节还原。没有在用户目录执行切换。
- 未测正式宿主加载、原生音视频、真实用户交互和真实焦点，更未满足[计划第 6.3 节](../plans/SkyGlide-2.0-Development-Plan-2027-01-02.md#63-放行门槛)的跨宿主放行线。

## 稳定路径、授权与后续交接

**当前不要给待命旧二进制或临时构建目录授权。** 新接口必须使用完整候选。已有本机产物无需再次编译。替换后使用的固定路径为 `/Users/mima0000/.skyglide-service/skyglide-daemon`。已安装版 CDHash 为 `dfceabe55e339db616ec80d3cd386220ea840612`，候选为 `431161382eeb56364d9f7ffbf70bb5e2c3349a94`，均为 ad hoc，标识 skyglide_daemon，无 Team ID。同一路径不能保证后续重新构建仍继承授权。候选 SHA-256 为 `056122dcf8bf816304044557f28bce1a135321b2d11d503097533b6740f058bc`。

以下仅供获准维护窗口执行。本轮没有执行切换或授权。

1. 暂停新请求。先运行 `python3 -B adapters/orca-shared/handoff.py check`。旧状态未知或忙时停下。确认所有原工作已结束后，经批准卸载原开发目录绑定或停用其启动方，保留原目录、设置、缓存和旧 Skill。再次确认 17420、17441 都为 absent。勿直接修改被监视目录。
2. 原精简服务本机处于待命。先核对启动身份和待命状态，若曾激活则先排空。运行下列命令。stage 只允许原 job、套接字、启用标记及两个旧监听均不存在且拿到单实例锁时进行。原二进制与摘要备份在 before-console，保留原任务目录和角色文件。restore 沿用原管理脚本，若系统已信任且无旧监听，可能自动激活，维护期间仍须冻结新请求。

```sh
cd /Users/mima0000/code/orca-skyglide
manager="$HOME/.skyglide-service/shared-service.py"
python3 -B "$manager" uninstall
python3 -B adapters/orca-shared/handoff.py stage --bundle "$PWD/.git/m4-4a0fb9a8d35b/client"
python3 -B "$manager" restore
python3 -B "$manager" status
```

3. 仅当最终路径的进程仍报告 `accessibilityTrusted=false`，由用户在系统设置的隐私与安全性 → 辅助功能中添加并启用上述固定路径。文件选择器可用 ⇧⌘G 输入完整路径。不授予其他权限。再次核对服务自身状态；确认受信且未启用时才运行 `python3 -B "$manager" activate`。权限通过也不等于焦点查询通过。下一次应先在专用会话做一次合成面板焦点核验，拒绝或接管立即停止。
4. Orca 仅加载 `~/.skyglide-service/full-plugin`，使用正常插件审批，保持原插件标识，同时只绑定一个开发目录。它提供 MCP 和完整面板。Codex、豆包、其他 Agent 分别用固定可执行文件加 `--shared-mcp codex`、`--shared-mcp doubao`、`--shared-mcp agent`。CLI 使用 `cli --shared cli status`。不得向 Agent 分发 console 授权文件。各入口先核对同一实例编号。
5. 回退时关闭语音并结束任务，先让完整客户端断开，撤销新开发目录绑定。运行管理脚本 standby，确认 `python3 -B adapters/orca-shared/handoff.py drained` 成功，再依次运行管理脚本 uninstall、`python3 -B adapters/orca-shared/handoff.py rollback`、管理脚本 restore。若旧版自动启用，先 standby 再恢复旧开发路径 `/Users/mima0000/code/orca-skyglide/plugin`。回退保留任务去重账本，不撤销已执行任务或系统授权。

## 本地复跑

在仓库根目录使用新隔离目录。不要覆盖已验证候选，重建后重新核实身份。脚本只在本机 ARM64 macOS 已有工具链验证。

```sh
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
cargo build --offline --locked --manifest-path daemon/Cargo.toml --bin skyglide-daemon --example p0_fixture
out="$PWD/.git/orca-client-$(date +%s)"
python3 -B adapters/orca-shared/build.py "$out"
python3 -B adapters/orca-shared/check.py "$out"
/Applications/Orca.app/Contents/Resources/bin/orca plugin check "$out/plugin" --json
```

本轮修改前原件在 `.git/m4-4a0fb9a8d35b/before/src.tar`，它包含非本轮修改，不可整体覆盖工作树。按单个文件核对差异，保留并行改动。
