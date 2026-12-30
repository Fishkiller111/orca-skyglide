<p align="center">
  <img src="docs/assets/banner.gif" alt="Orca SkyGlide v0.9 Beta — 原生 macOS 计算机操控、全双工实时语音与双轨后台多通道 CUA" width="100%" />
</p>

<p align="center">
  <a href="README.md">English</a> &nbsp;·&nbsp; <strong>简体中文</strong>
</p>

<p align="center">
  <a href="https://github.com/Fishkiller111/orca-skyglide/releases">
    <img src="https://img.shields.io/github/v/release/Fishkiller111/orca-skyglide?include_prereleases&style=flat-square&color=38BDF8&label=Release" alt="Release" />
  </a>
  <a href="https://github.com/Fishkiller111/orca-skyglide/actions/workflows/ci.yml">
    <img src="https://img.shields.io/github/actions/workflow/status/Fishkiller111/orca-skyglide/ci.yml?branch=main&style=flat-square&label=CI%20(macOS)" alt="CI (macOS)" />
  </a>
  <img src="https://img.shields.io/badge/macOS-Apple%20Silicon%20%C2%B7%20Rust%20%2B%20Swift%206-818CF8?style=flat-square" alt="macOS Apple Silicon Rust + Swift 6" />
  <img src="https://img.shields.io/badge/Architecture-Dual--Track%20Multi--Lane%20%C2%B7%20Voice--First-34D399?style=flat-square" alt="Dual-Track Multi-Lane Voice-First" />
  <a href="LICENSE">
    <img src="https://img.shields.io/badge/License-MIT-A855F7?style=flat-square" alt="MIT License" />
  </a>
</p>

<h1 align="center">Orca SkyGlide</h1>

<p align="center">
  专为 <strong>Orca</strong> 打造的净室开源原生 macOS Computer-Use 引擎 —— 融合亚 60&nbsp;ms Rust <code>AXObserver</code> 守护进程、双轨不抢焦点多通道后台执行、Skydive 极光液态玻璃窗口光晕与光学指针，以及支持 4 种云端协议与本地离线模型的全双工实时语音灵动岛。
</p>

<p align="center">
  <sub>致敬 OpenAI Skydive / <code>dsh-skydive</code> 的交互理念，100% 净室原创 Rust、Swift 6 与 TypeScript 实现，基于 MIT 协议开源。</sub>
</p>

> [!NOTE]
> **0.9.2 · 构建 93**　独立版内置引擎、通用 Skill 和豆包工作专用 Skill。只需运行 SkyGlide.app，无需安装或启动 Orca。

---

## 视觉展示

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/assets/showcase-aurora-glow.png" alt="Active Skydive Mode — 极光窗口光晕与液态玻璃光学指针" width="100%" />
      <p><strong>Active Skydive 模式 · 极光光晕与光学指针</strong><br /><sub>环绕目标窗口的 3 层流动锥形极光边框、曲线贝塞尔彗尾轨迹、双波折射点击涟漪、无遮挡毛玻璃动作胶囊、顶部状态 HUD（<code>Esc×2</code>）以及无边框 <code>440×68pt</code> 实时语音悬浮岛。</sub></p>
    </td>
    <td width="50%" valign="top">
      <img src="docs/assets/showcase-dual-track.png" alt="双轨多通道后台 CUA 与语音 ↔ Agent 双向闭环" width="100%" />
      <p><strong>双轨多通道 CUA &amp; 语音 ↔ Agent 双向闭环</strong><br /><sub>前台主动轨（<code>drive</code>）承载实时语音与视觉引导；后台多通道轨（<code>/skyglide</code> 默认 <code>background</code>）通过 <code>NSWorkspace(activates=NO)</code> + <code>CGEventPostToPid</code> 并行操作独立窗口，零抢焦点。</sub></p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/assets/showcase-panel-settings.png" alt="语音优先主界面与极简 3 标签设置" width="100%" />
      <p><strong>语音优先入口 &amp; 极简 3 标签设置</strong><br /><sub>克制的渐进式信息披露：单张聚焦云端 Realtime 卡片、最新 Live 模型一键快选芯片、默认折叠的高级设置、系统钥匙串隔离，以及本地离线 Qwen3-ASR / Apple Metal Whisper 预设。</sub></p>
    </td>
    <td width="50%" valign="top">
      <img src="docs/assets/showcase-benchmarks.png" alt="Apple M4 实测性能与低回合加速" width="100%" />
      <p><strong>Apple M4 实测性能 &amp; 低回合加速</strong><br /><sub>55&nbsp;ms 无过滤 Chrome AX 感知、35&nbsp;ms / 185 字符增量差分（<code>-90.6%</code>）、双通道并行 <code>1.89×</code> 加速且零抢焦点、Layer&nbsp;0 批量 <code>apply</code> <code>4.51×</code>、本地 Metal Whisper 热推理 57&nbsp;ms、空闲叠加层 CPU <code>0.0%</code>。</sub></p>
    </td>
  </tr>
</table>

---

## 为什么选择 Orca SkyGlide？

| 对比维度 | 纯截图 CUA | 单模式 AX 驱动 | **Orca SkyGlide（`v0.9 Beta`）** |
| --- | --- | --- | --- |
| **感知延迟** | 每次截图 500–2,000&nbsp;ms | ~150–400&nbsp;ms 遍历 | **`55 ms`** AX + 自动 URL · **`35 ms`** 增量差分（`-90.6%`） |
| **LLM 回合数** | 单流程 6–12 回合 | 4–8 回合（拆散调用） | **2–3 回合**（`observeAfter` + 批量 `apply` + `open_url`） |
| **并发能力** | 锁死整块屏幕 | 单一全局光标互斥 | **多通道并行**（双通道 `1.89×` · **0 次抢焦点**） |
| **语音交互** | 无 / 外置听写 | 按住说话外壳 | **4 协议全双工实时语音** + 本地离线 ASR |
| **视觉反馈** | 黑盒 / 粗糙红框 | 静态框选或无反馈 | **Skydive 极光液态玻璃**光晕 + 120&nbsp;Hz 弹簧指针 |
| **隐私与安全** | 逐帧上传云端 | 常伴随强抢焦点 | **本地优先**、密码框硬拒、**失联默认拦截 HUD**、`Esc×2` |

---

## 双轨架构与语音 ↔ Agent 双向闭环

SkyGlide 将**面向人的前台语音编排**与**面向 Agent 的后台多通道执行**彻底解耦，并通过双向语音/证据链路闭环：

- **前台主动轨（`mode: "drive"`）**：仅在你点击侧边栏 **进入 SkyGlide 模式** 或打开实时语音悬浮岛时显式激活。渲染 3 层极光窗口光晕边框、液态玻璃光学虚拟指针与琥珀色风险确认 HUD。复杂任务可通过 `skyglide_agent_handoff` 自动附带高清截图与 Apple Vision OCR 摘要转交给 Orca Agent。
- **后台多通道轨（`mode: "background"`，`/skyglide` MCP 与 CLI 默认）**：按 `(session, pid, windowId)` 隔离在 64 帧 `FrameCache` 与每窗口 `LaneManager` 锁中。借助原生 `NSWorkspace(activates=NO)`、4 检查点 `FocusRestoreGuard`、`AXPress` 与 PID 定向 `CGEventPostToPid`，实现**零光标跃迁、零光晕/HUD 闪烁、零抢焦点**。
- **双向语音回传（`voice_say`）**：后台任务完成后，调用 `voice_say`（`POST /voice/say`）将结论安全注入实时语音会话（4 种协议均支持轮次防冲突排队），并在 `< 5 ms` 内同步悬浮岛字幕；语音关闭时仅安全缓存，绝不偷开麦克风。

### 支持的实时语音与本地离线引擎

| 层级 | 服务商 / 引擎 | 协议 / 传输方式 | 亮点与一键快选模型 |
| --- | --- | --- | --- |
| **云端实时** | **OpenAI GPT-Live Sessions** | `wss://.../v1/live/sessions`（`openai_live_sessions`） | `gpt-live-1.1`、`gpt-live-1` · 连续 24&nbsp;kHz 全双工时钟与回声门控打断 |
| **云端实时** | **OpenAI Realtime** | `wss://.../v1/realtime`（`dot` / `hyphenated_relay`） | `gpt-realtime-2.1`、`gpt-realtime-2`、`gpt-realtime-mini` · 兼容官方与中转 |
| **云端实时** | **Google Gemini Live** | `BidiGenerateContent`（`gemini_live`） | `gemini-3.8-live`、`gemini-live-duplex-1`、`gemini-2.5-flash-native` · 支持会话续连 |
| **云端实时** | **阿里 Qwen-Omni** | DashScope Realtime（`qwen_omni`） | `qwen3-omni-flash-realtime`、`qwen-omni-turbo-realtime`、`qwen2.5-omni-7b` |
| **本地离线** | **Qwen3-ASR 0.6B（MLX）** | 本地回环自动发现（`127.0.0.1:17861/8000/8178`） | 零云端密钥 · 自动探测本机运行的 `mlx_audio.server` |
| **本地离线** | **Apple Metal Whisper** | 进程内 `whisper-rs` + Metal（`local-whisper`） | M4 热推理 **`57 ms`** · HTTPS 下载 + 固定 SHA-256 校验 |
| **本地离线** | **Apple `SpeechAnalyzer`** | macOS 15+ 原生端侧识别 | 零下载 · 离线环境开箱即用兜底 |

---

## 通用 `/skyglide` 技能与 MCP / CLI 速查

可在 **Orca**、**Antigravity**、**Claude Code**、**Codex** 与 **Gemini CLI** 中直接调用 Streamable HTTP MCP（独立版端口 `17441`，插件端口 `17420`）或内置零依赖 `skyglide` CLI。

| MCP `op` | CLI 等价命令 | 默认模式 | 用途 |
| --- | --- | --- | --- |
| `observe` | `skyglide observe <app> [--since latest]` | `background` | 裁剪 AX 树、自动提取浏览器 `url`、可选 OCR / SoM JPEG 或增量差分 |
| `launch` | `skyglide launch <app> [--url <url>]` | `background` | 静默启动应用/网址（`activates=NO`），支持 `--new-window` 与 `observeAfter` |
| `apply` | `skyglide apply <app> --spec <json>` | `background` | Layer&nbsp;0 零 LLM 确定性批量表单、勾选、菜单与回读校验 |
| `act` | `skyglide act <app> --plan "..."` | `background` | 单回合多步 DSL 动作串（`open_url`、`fill`、`click #N`、`wait_for`）并附带 `observeAfter` |
| `workflow` | `skyglide workflow --spec <json>` | `background` | 跨窗口宏编排，串联 `observe`/`apply`/`act`/`task`/`watch` 与 `{{vars}}` |
| `task` | `skyglide task "<goal>"` | `background` | Layer&nbsp;1 流式 DSL 规划（免 Key 复用 Orca 登录 CLI 或 BYOK SSE） |
| `lanes` | `skyglide lanes` | 只读 | 查看实时后台并行通道与前台锁状态 |
| `voice_say` | `skyglide voice-say "<text>"` | 隐私安全 | 将后台 Agent 结论回传至实时语音悬浮岛播报/字幕 |
| `agent_handoff` | `skyglide handoff "<prompt>"` | 转交 | 附带截图与 OCR 摘要将复杂任务转交给 Orca Agent 会话 |
| `stop` | `skyglide stop [--session id \| --all]` | 安全 | 按通道精确停止或全局紧急急停 |

> 完整 DSL 语法与跨窗口工作流示例请见 [`docs/guide.md`](docs/guide.md) 与 [`skills/skyglide/REFERENCE.md`](skills/skyglide/REFERENCE.md)。

---

## Apple M4 实测基准

在 **Apple M4（`darwin arm64`）** 真实桌面窗口上测得（详见 [`bench/results/v1.0-latest.md`](bench/results/v1.0-latest.md) 与 [`docs/plans/`](docs/plans/) 实测报告）：

| 基准项 | 实测结果 | 说明 |
| --- | --- | --- |
| MCP `initialize` 握手 | **`0.75 ms` p50** | `status`：`7.66 ms` · `apps`（8 个应用）：`6.10 ms` |
| Chrome 无过滤 AX `observe` | **`55 ms` 守护进程** | 含 `< 1 ms` 自动提取当前标签页 `url`（HTTP 墙钟 `85.3 ms`） |
| 增量 `observe(since: "latest")` | **`35 ms` · `185 chars`** | 相比 1,958 字符全量树**减少 `90.6%` 载荷** |
| 多步 CUA 回合压缩 | **`8 回合（~60 s）→ 2–3 回合（~12–18 s）`** | 借助 `observeAfter` + `open_url` + `wait_for` 端到端提速 **~3.5–5×** |
| 双通道后台并行执行 | **`950.9 ms` vs `1,799.8 ms`（`1.89×`）** | `Orca` + 后台窗口并行 · **0 次抢焦点** |
| Layer&nbsp;0 批量 `apply`（5 动作） | **`73.55 ms` vs `331.62 ms`（`4.51×`）** | 1 次 MCP 调用替代 5 次往返 |
| Layer&nbsp;1 流式 SSE `firstInputMs` | **`80 ms`** | 首行就绪即派发，无需等待流结束 |
| Layer&nbsp;2 纯 Rust 1080p SoM | **`6–8 ms`** | 64 个 `#N` 编号 + 10×10 网格 + 8×8 Blake3 瓦片差分 |
| 本地 Apple Metal Whisper（热） | **`57 ms`** | 进程内 `whisper-rs` Metal 硬件加速 |
| 叠加层空闲 CPU | **`0.0%`** | 无光晕与语音会话时零后台轮询 |

本地复现核心基准（零外部 npm 依赖）：

```sh
make bench
```

---

## 快速开始

### 1. 在 Orca 中安装（预编译 Apple Silicon 安装包）或下载独立客户端
- **macOS 独立客户端（无需安装 Orca）**：前往 [`standalone-v0.9.2`](https://github.com/Fishkiller111/orca-skyglide/releases/tag/standalone-v0.9.2) 下载 `SkyGlide-standalone-v0.9.2-macos-arm64.dmg`，核对 `SHA256SUMS.txt` 后将 `SkyGlide.app` 拖入“应用程序”（临时签名，未经 Apple 公证）。
- **Orca 插件**：打开 **Orca → Plugins → Install Plugin**，填入 `https://github.com/Fishkiller111/orca-skyglide`（或直接加载本地 `./plugin`）。
- 仅 Orca 插件首次启用时自动从 [`v0.9.2`](https://github.com/Fishkiller111/orca-skyglide/releases/tag/v0.9.2) 下载并 SHA-256 校验 `skyglide-macos-arm64-v0.9.2.tar.gz` 至 `~/Library/Caches/orca-skyglide/bin/`，无需本机安装 Rust 或 Swift 工具链。

#### 独立版安装与旧版迁移

1. 将 App 放到固定目录再打开。等状态显示 `:17441`。关窗口会保留菜单栏服务，退出 App 会停止服务。重新打开后，客户端可用同一地址重连。端口冲突时检查重复运行的副本和插件自定义端口。
2. 在宿主中添加 Streamable HTTP MCP，工具名为 `skyglide`，地址为 `http://127.0.0.1:17441/mcp`。旧版插件的默认地址仍是 `http://127.0.0.1:17420/mcp`。迁移时删除指向旧端口的 `SKYGLIDE_MCP_URL` 或改为新地址，整个任务使用同一个服务。
3. 以下命令安装豆包工作专用 Skill（含两个只读助手），并仅显示版本和权限。若装在个人应用程序目录，将第一行改成 `APP="$HOME/Applications/SkyGlide.app"`。

```sh
APP=/Applications/SkyGlide.app
bash "$APP/Contents/Resources/scripts/install-skill.sh" --doubao
"$APP/Contents/Helpers/skyglide-daemon" cli --port 17441 status | python3 -c 'import sys,json; s=json.load(sys.stdin); print(s["version"],s["permissions"])'
```

也可下载[豆包专用 Skill ZIP](https://github.com/Fishkiller111/orca-skyglide/releases/download/standalone-v0.9.2/skyglide-doubao-v0.9.2.zip)，解压整个文件夹到宿主技能目录。豆包工作请用本地电脑模式，重新加载 `/skyglide-doubao`。安装器将技能链接至 `~/.agents/skills/skyglide-doubao`，也支持 `--skills-dir`。如有旧目录或其他链接，先移到技能目录外备份。去掉 `--doubao` 可另装通用 Skill 和 `~/.local/bin/skyglide`，此操作可将旧插件缓存链接切换到 App。用原命令加 `--status` 检查，或加 `--uninstall` 解除链接。只读助手与上述状态筛选需要 Python 3，可选本机 OCR 需要 Swift 和 Vision。下载源码时也可用 `bash scripts/install-skill.sh --doubao`。

状态、观察和指定动作无需模型账号。自动规划、云端语音按需配置，旧插件的密钥和语音模型不会自动迁移。只有 Orca 插件面板和 `agents`、`handoff`、`agent_read` 等 Orca 会话操作需要 Orca。退出独立版后可用 `"$APP/Contents/MacOS/SkyGlide" --check-engine` 单独检查内置引擎，检查完自动停止。

### 2. 从源码构建（macOS 15+ · Apple Silicon）
```sh
git clone https://github.com/Fishkiller111/orca-skyglide.git
cd orca-skyglide
make build-app  # dist/SkyGlide.app
```
使用 `python3 scripts/test-standalone.py` 可在独立版退出后检查包内引擎和模拟窗口。可选的 `make build-all` 将编译 Release 版 Rust 守护进程（`skyglide-daemon`）与零依赖 Swift 6 叠加层（`SkyGlide Overlay.app`），完成严格 ad-hoc 签名并原子安装至 `~/Library/Caches/orca-skyglide/bin/`。

### 3. 安装通用 `/skyglide` 技能
```sh
bash scripts/install-skill.sh
```
Orca 插件用户也可在 **SkyGlide → Settings → System** 中一键安装或卸载。

### 4. macOS 权限清单
- **辅助功能（Accessibility）** *（必需）*：`系统设置 → 隐私与安全性 → 辅助功能` → 独立版授权 **SkyGlide**，插件版授权 **Orca**。直接在终端运行服务时按系统提示授权。
- **录屏与系统录音（Screen Recording）** *（可选，用于 Vision / SoM / Handoff 截图）*：给对应应用授权并退出重开。升级后按系统提示复核权限。
- **麦克风（Microphone）** *（按需懒加载，仅语音模式）*：启动或重载时绝不申请；仅在你点击 **进入 SkyGlide 模式** / 解除静音时触发。

---

## 安全、隐私与随时接管

- **零静默开麦**：插件启动、热重载与后台 MCP 调用均不会自动开启麦克风。
- **严格不抢前台契约**：后台 `observe` / `apply` / `act` / `task` / `workflow` 绝不抢占键盘焦点、绝不挪动物理鼠标、绝不弹出光晕边框或 HUD。
- **失联即拦截风险确认 HUD**：涉及删除、发送、支付、转账等高危词与危险快捷键（如 `cmd+q`）时，自动暂停在琥珀色毛玻璃确认卡片（`Return` 仅允许本次 / `Esc` 拒绝）；无 UI 订阅者时强制失败关闭（fail-closed），密码框（`AXSecureTextField`）无条件硬拒。
- **一键人类接管**：任意位置连按两次 **`Esc`（450&nbsp;ms 内）**、点击悬浮 HUD 的 **停止** 按钮，或直接移动物理鼠标（`yieldOnMouseMove`）即可立即中止。
- **回环鉴权与钥匙串隔离**：服务仅监听本机。管理接口使用临时令牌，MCP 仅供可信本机客户端使用。独立版使用自己的系统钥匙串，插件使用 Orca `secrets:own`。

---

## 路线图

- [x] **`v0.1`–`v0.3`**：净室 Rust `AXObserver` 守护进程、三层引擎、纯 Rust SoM、毛玻璃风险确认 HUD、跨窗口工作流
- [x] **`v0.9.0-beta.1`（`0.9 Beta`）**：SHA-256 自动二进制引导、本地 Metal Whisper 与 `Qwen3-ASR`、通用 `/skyglide` 技能、4 协议全双工实时语音悬浮岛（含原生 OpenAI GPT-Live `/v1/live/sessions` 与连续 24&nbsp;kHz 回声门控）、双轨不抢焦点多通道后台 CUA、Skydive 极光液态玻璃全视觉重构、极简 3 标签设置
- [x] **`v0.9.1` / `standalone-v0.9.1`**：原生 macOS 独立客户端 `SkyGlide.app`、执行证据与状态分离、失败原因保留、按会话复用规划进程、系统窗口号精确匹配、中文快捷路径与有界回读校验
- [ ] **`v0.9.x` 公测打磨**：社区反馈修复、Apple Developer ID 公证安装包、扩展更多应用模板
- [ ] **`v1.0.0` 正式版**：正式上架 Orca 插件目录

---

## 许可证与文档

- **[MIT 许可证](LICENSE)** —— 净室开源软件。
- **[使用指南与 DSL 速查](docs/guide.md)** · **[故障排查手册](docs/troubleshooting.md)** · **[架构设计](docs/architecture.md)** · **[更新日志](CHANGELOG.md)** · **[安全政策](SECURITY.md)** · **[贡献指南](CONTRIBUTING.md)**
