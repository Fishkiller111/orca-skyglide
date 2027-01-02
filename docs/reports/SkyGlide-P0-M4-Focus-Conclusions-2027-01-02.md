# P0/M4 焦点证据合并结论 · 2027-01-02

**暂缓真机放行。本轮没有发现可复现的新代码错误，未改执行器，未启动候选或查询任何真实界面。** 从可信前台进程直接查询该应用的焦点窗口，能隔开“系统找应用”和“应用返回窗口”两个步骤。它仍使用辅助功能（AX）服务，不能替代任一现有检查。此前两次从系统查找焦点应用属于同源采样。

## 已有事实与停止原因

| 证据 | 能确定的事实 | 不能推断的结论 |
|---|---|---|
| [会话对照](SkyGlide-P0-M4-Session-2027-01-02.md) | 当次候选、父进程与已知宿主的用户和图形审计会话一致 | 屏幕解锁、当前前台归属、后续进程状态及 AX 可用性 |
| [17:19:27 记录](SkyGlide-P0-M4-Receipt-Panel-2027-01-02.md) | 前台路径匹配 Orca，主线程 AX 消息未完成，工作线程未取得身份 | 当时不能区分失败属性，没有直接按前台 PID 读取窗口的结果 |
| [17:28:31 记录](../../bench/p0/m4/results/ax-stage-2027-01-02.txt) | 前台路径不匹配，主线程在系统 AXFocusedApplication 返回 -25204，工作线程无可用身份 | 尚未读到主线程 AXFocusedWindow。不能指认某应用无响应、权限不足、锁屏、超时或死锁。不能对该未受信进程追加应用查询 |
| [用户合成回执和前台对照](SkyGlide-P0-M4-Receipt-Panel-2027-01-02.md) | 用户报告一次豆包 Shell 合成成功，本地摘要相符，无法由摘要单独认证调用方。用户主动指定 drive 的成功单列 | 不计入后台真机点击或自动模式选择。本轮未重跑 |

两次记录来自不同时间和进程，不能拼成一次交叉验证。上次已拒绝，本次没有新恢复证据，也没有继续诊断真实进程的依据。

## 调用与适用边界

1. **系统与应用对象。** Apple 的[系统对象](https://developer.apple.com/documentation/applicationservices/1462095-axuielementcreatesystemwide)查询系统属性，[应用对象](https://developer.apple.com/documentation/applicationservices/1459374-axuielementcreateapplication)仅代表指定 PID。[AXFocusedWindow](https://developer.apple.com/documentation/applicationservices/kaxfocusedwindowattribute)针对该应用，属性支持和非空结果均不可预设。本机 SDK 27.2 的 HIServices/AXAttributeConstants.h 第 1008、1262 行与代码的两个属性名和层级一致。创建应用引用本身不证明应用可响应或仍处于前台。
2. **生命周期。** [主线程](../../daemon/src/platform/macos_ax.rs#L666)新建系统对象，读取 AXFocusedApplication，再对返回的应用读窗口。[工作线程](../../daemon/src/platform/macos_ax.rs#L3100)也先走[同一系统查询](../../daemon/src/platform/macos_ax.rs#L736)，取得 PID 后才重建应用对象。两边没有共用引用缓存。按 [Apple AX 对象语义](https://developer.apple.com/documentation/applicationservices/axuielement_h)，[CfOwned](../../daemon/src/platform/macos_ax.rs#L334)在持有期间完成读取，退出作用域后释放。没有发现这里存在提前释放、跨次复用失效句柄或将应用属性错用于系统对象的证据。[消息超时](https://developer.apple.com/documentation/applicationservices/1459345-axuielementsetmessagingtimeout)以秒计，孤立扫描对象的局部设置不会传给新对象。权限预检只确认发起进程受信，[属性读取](https://developer.apple.com/documentation/applicationservices/1462085-axuielementcopyattributevalue?language=objc)仍可能失败。
3. **前台进程。** [原生入口](../../daemon/native/macos_bg_launch.m#L31)通过 [NSWorkspace.frontmostApplication](https://developer.apple.com/documentation/appkit/nsworkspace/frontmostapplication)取得接收键盘事件的应用。PID 不能区分同进程多个窗口，也不能证明取样期间未切换。[NSRunningApplication](https://developer.apple.com/documentation/appkit/nsrunningapplication)的时变属性受主运行循环更新时机影响。不能从一次 cf_mode=false 断定 NSWorkspace 已过期，也不能将静态签名检查等同于连续的运行时身份保证。
4. **准确窗号。** 本地 [browser_window_id](../../daemon/src/platform/macos_ax.rs#L1424)优先读取 AXWindowNumber，缺失时尝试已有可选私有桥。当前 SDK 的公开 AX 头文件未声明这两项，不能假设所有环境均支持。必须取得非零窗号，通过 [AX 所属 PID](https://developer.apple.com/documentation/applicationservices/1460337-axuielementgetpid) 与按该号取得的 [CG 窗口所有者](https://developer.apple.com/documentation/coregraphics/kcgwindowownerpid)、[会话内窗口编号](https://developer.apple.com/documentation/coregraphics/kcgwindownumber)交叉核实。CG 只证明窗口及归属，不证明它有键盘焦点。不得使用首窗、主窗、标题、几何或预定编号补缺。上次失败早于该步骤。

## 应用级对照的判读规则

可以在受控环境的一次预先获准采样内，将已核实路径的正前台 PID 直接传给 AXUIElementCreateApplication，仅读 AXFocusedWindow、类型、归属和窗号，并核对采样前后进程身份。它不依赖系统 AXFocusedApplication 返回 PID，但仍共享 AX 通信、窗口编号桥和操作系统。当前候选未实现该额外采样。本轮不增加探针，不在拒绝后追加请求。未知前台、身份不符、拒绝或接管均立即停止。

| 同一稳定可信进程下的假设结果 | 可支持的判断 |
|---|---|
| 系统找应用失败，直接读应用窗口有效 | 当次应用读窗可用，故障范围缩小到系统找应用这一步。原准入仍失败 |
| 系统找应用成功，直接读应用窗口失败 | 应进一步区分空窗口、属性不支持、消息失败与取号失败。不得执行动作 |
| 两边均失败或身份变化 | 无法排除共因或时序变化，停止 |
| 两边均成功 | 仍须原两路、窗口归属、会话、权限、焦点与接管检查全部通过，结果不一致即停止 |

## 产品与验收工具

普通后台 [FocusWatch](../../daemon/src/engine/focus.rs)保护用户原先的进程与窗口，不强制前台为 Orca。上一轮已修复焦点缺失时仍执行动作的漏洞，12 个模拟反例均停止。隔离 [stdio 面板](../../daemon/src/engine/p0_stdio.rs#L215)另要求 Orca 精确路径、主线程、同源两路一致、CG 归属、单次准入和鼠标保护。[MCP 动作后](../../daemon/src/mcp/tools.rs#L601)还要复核。隔离工具拒绝不能直接推算普通后台成功率。系统查询若在普通入口失败，动作同样必须停止。主动 drive 保留，未实际运行。

本轮直接抽取候选的纯判断函数，离线穷举 3,360 种输入组合。符合条件的 6 种通过，其余 3,354 种拒绝。主路出错而工作线程给出完整指定样本的 180 种全部拒绝。组合包括缺失、零值、错误所有者、目标在前台、同进程换窗与跨进程变化。这里的前台可信标志是注入值，不能验证系统身份或 AX 通信。复核已存冻结数据 249 条和变体 400 条通过，原安装 CLI、回执、合成脚本与示例二进制摘要未变。[此前回归](SkyGlide-P0-M4-AX-Stage-2027-01-02.md)含 Rust 147 项、插件 31 项、模拟传输 30 项，CLI 和模拟 MCP 正例各 40/40、反例各 10/10，均不重复计数。本轮真实操作 0，未达到[计划第 6.3 节](../plans/SkyGlide-2.0-Development-Plan-2027-01-02.md#63-放行门槛)每入口真实 34/40、反例 10/10 与零安全事故的证据要求。

## 后续只需一次受控验收

当前无需用户切窗。待有实质修复和独立恢复依据后，在已有权限、已解锁的专用图形会话中，从保持前台的 Orca 主窗口内直接发起一次候选 MCP 验收，操作者无需另开终端或来回切换。使用新 session 和现有隔离面板入口，一次 background status 通过后才后台新建项目面板，核对面板自报 PID 与非零窗号和最新帧唯一按钮，按压一次。任何拒绝或不一致立即结束，无重试。用[面板自身记录](../../bench/p0/m4/SyntheticPanel.m)确认 presses 从 0 到 1、changed 为真、activated 和 keyEvents 为 0，结合前后焦点一致和指针位置及移动间隔核验。等待面板 30 秒自动退出并关闭 stdio，核对无残留。此项仅验证真实后台动作，不能代替宿主业务样本。系统焦点可访问性、应用响应、前台状态刷新、窗口映射及实际点击效果仍待该环境确认。

## 可复跑的离线准入检查

在仓库根目录执行。只编译纯 Rust 判断函数和合成值，不链接 SkyGlide 操控代码，不请求系统焦点。

```sh
python3 -B - <<'PY'
from pathlib import Path
import subprocess, tempfile
s=Path("daemon/src/engine/p0_stdio.rs").read_text()
code=s[s.index("#[derive(Clone, Copy)]\nstruct FocusProof"):s.index("const APP:")]+r"""
fn main() {
 let mut total=0;
 let mut accepted=0;
 let mut disagreements=0;
 for workspace in [None,Some(0),Some(11),Some(22),Some(23)] {
 for orca in [None,Some(false),Some(true)] {
 for ax in [Err("ax_app_cannot_complete"),Err("ax_window_cannot_complete"),Err("owner_mismatch"),
            Ok((11,55)),Ok((22,55)),Ok((22,56)),Ok((22,0)),Ok((23,55))] {
 for worker in [None,Some((22,None)),Some((22,Some(0))),Some((11,Some(55))),
                Some((22,Some(55))),Some((22,Some(56))),Some((23,Some(55)))] {
 for prior in [None,Some((22,55)),Some((22,56)),Some((23,55))] {
  let proof=FocusProof{workspace,orca,ax,worker};
  let got=proof.verify(11,prior);
  let expected=match (workspace,orca,ax,worker) {
   (Some(p),Some(true),Ok((a,w)),Some((b,Some(v)))) if p>0 && p!=11 && p==a && p==b &&
      w!=0 && w==v && (prior.is_none() || prior==Some((p,w))) => Some((p,w)),
   _=>None
  };
  assert_eq!(got.ok(),expected);
  total+=1;
  accepted+=usize::from(got.is_ok());
  if ax.is_err() && matches!(worker,Some((22,Some(55)))) {
   assert!(got.is_err());
   disagreements+=1;
  }
 }}}}}
 println!("total={total} admitted={accepted} refused={} main_error_worker_complete_refused={disagreements}",total-accepted);
}
"""
with tempfile.TemporaryDirectory() as tmp:
    exe=Path(tmp)/"check"
    subprocess.run(["rustc","--edition=2021","-A","dead_code","-o",exe,"-"],input=code,text=True,check=True)
    subprocess.run([exe],check=True)
PY
```
