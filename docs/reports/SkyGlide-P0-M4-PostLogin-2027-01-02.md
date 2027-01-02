# P0/M4 重新登录后的一次后台复验

**仍未放行。** 北京时间 2027-01-02 19:21:46，受信 Orca 前台进程匹配，候选已有辅助功能权限，候选与发起进程均在当前用户的图形审计会话。系统读取前台应用仍返回 -25204，未取得焦点窗号。唯一一次后台 status 被拒后即退出，未请求启动面板或点击。

## 重启前后差异

| 样本 | 前台进程路径匹配 Orca | 主线程辅助功能查询 | 工作线程 |
|---|---|---|---|
| [17:19:27](SkyGlide-P0-M4-Receipt-Panel-2027-01-02.md) | 是 | 消息未完成，当时未区分属性 | 无可用身份 |
| [17:28:31](SkyGlide-P0-M4-AX-Stage-2027-01-02.md) | 否 | AXFocusedApplication 失败 | 无可用身份 |
| 19:21:46，本次 | 是 | AXFocusedApplication 失败 | 无可用身份 |

系统启动时间已变为 19:01:49，控制台用户匹配。上一次构建目录已不存在。本轮用仓库 1b78b85 与保留的工作树、原 Cargo.lock、相同调试配置离线重建。候选 0.9.2 的 SHA-256 与 17:28:31 完全相同。Orca 安装包静态签名核验通过。独立空 HOME 和空 PATH，无提示权限检查返回 true。使用原项目 SyntheticPanel 源码及原 plist 只在临时目录准备面板。没有修改源码、在用客户端、权限或连接。

## 本次脱敏记录

下方为本轮本地 MCP 调用端记录。会话仅留摘要前缀，未采集窗口内容或指针坐标。

```text
2027-01-02T19:21:46 0ab0c92112cdeb9b761365185bffa9ea378ff8dd51ea1eea0cd7c3710194c608 AX=true session_tag=23c2685e
stdio skyglide only, protocol 2025-03-26 same Aqua asid, no internet socket
request status
response status ms 1.8 error True
STOP P0 focus=ax_app_cannot_complete main=true cf_mode=false ax=ax_app_cannot_complete worker=unavailable identity=orca []
stopped RuntimeError 
stdio_exit 0 launch_requested False receipt_exists False
```

[身份判断](../../daemon/src/engine/p0_stdio.rs#L31)已通过前台进程路径匹配。[主线程](../../daemon/src/platform/macos_ax.rs#L701)在系统对象上调用 AXUIElementCopyAttributeValue 读取 AXFocusedApplication 时命中 [−25204 的属性分类](../../daemon/src/platform/macos_ax.rs#L681)，未进入 AXFocusedWindow 或窗号映射。[工作线程](../../daemon/src/platform/macos_ax.rs#L3100)依赖同一个系统查询，返回值没有细分失败点，不能当成另一份独立的错误码证据。1.8 毫秒是本地请求总耗时。cf_mode=false 只反映当次采样。没有足够证据认定具体系统原因、超时、主线程互锁或权限变动。

本次说明在前台进程匹配的情况下，系统查找焦点应用这一步仍然可以失败。无需再次切窗或重新登录。普通后台入口也使用该系统查询，但没有隔离面板专用的 Orca 路径要求。本轮没有测试普通入口，不能推算其实际成功率。

## 验收与清理

- 仅一次新 session 的 background status，失败 1/1。面板启动请求 0，点击请求 0，面板回执 0。没有可核验的非零焦点或目标窗号，唯一按钮、独立计数 0→1、短暂抢焦与指针保持均未测。不能把零请求计作安全动作验收通过。
- stdio 正常退出，退出码 0 只说明进程关闭。运行时无网络套接字，退出后复核本轮候选及面板进程均为 0。临时面板包、会话标识文件及两个空 HOME 已清理，候选旁无面板包或回执。保留本地构建产物和脱敏证据。安装 CLI 与用户原合成回执摘要未变，未重做豆包或真实业务操作。
- **下一步只做有区分度的对照。** 若有已获准且能正常读取焦点的受控图形环境，优先在相同环境对照已知正常的 SkyGlide 入口与该摘要的候选，核实各自实际启动身份和同一属性的结果。仅当正常入口确实能读出焦点应用、候选失败时，才有依据优先排查候选启动上下文。两个入口都失败也不能直接指认某个系统组件。现有证据不足以更改保护机制，不再追加相同预检。当前无需用户操作。
- [计划第 6.3 节](../plans/SkyGlide-2.0-Development-Plan-2027-01-02.md#63-放行门槛)要求的真实每入口至少 34/40、反例 10/10 和安全项零事故仍缺实测。此前模拟覆盖、用户合成回执及主动 drive 对照分别保留在[合并报告](SkyGlide-P0-M4-Focus-Conclusions-2027-01-02.md)，不重复计数。
