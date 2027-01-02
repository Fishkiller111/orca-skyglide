# M4 复测与原始数据

[时延、误差、权限和放行结论](../../../docs/reports/SkyGlide-P0-M4-Latency-2027-01-02.md) · [首轮报告](../../../docs/reports/SkyGlide-P0-2027-01-02.md)

在项目根目录运行。所有脚本仅处理合成数据或本机回环服务。无需启动豆包、真实浏览器或语音。测试不向现有 17420 或 17441 服务提交请求。

```sh
# 不重新构建或跑样本，只核对 900 条配对记录、256 条诊断记录并重新统计
python3 -B bench/p0/m4/summarize.py bench/p0/m4/results
# 已有本机调试构建时执行协议和持久化断言
python3 -B bench/p0/m4/bridge_check.py
python3 -B bench/p0/m4/journal_check.py
# 需要新的时延采样时执行。输出位于新建的系统临时目录
bash bench/p0/m4/replay.sh
```

`replay.sh` 使用仓库的 daemon/target，限制 4 个构建线程，关闭增量和调试符号。依赖已缓存的 Rust 工具和锁定依赖。默认读取本机冻结的 61ddf9b 桌面替身。其他机器可先运行 `bash bench/p0/reproduce.sh`，将其输出目录下 old/p0_fixture 的绝对路径传给 `M4_OLD_FIXTURE`。无本机修复前副本时，脚本通过 `journal.patch` 对临时源码反向应用本次修复，原目录保持不变。每次重跑需要临时构建空间。

- `paired.py` 单线运行。每轮随机种子从 7200 递增，打乱 50 个样本，按样本序号与轮数轮换六个入口的先后次序。每例新建独立目录、服务进程和随机端口。L 和 L2 对同一旧脚本分别使用旧、新执行器。preB 和 preC 表示修复前 CLI 和 MCP，B 和 C 表示修复后。初始化及一次无导航预热单独记录，重复请求在终态后计时，超出 5 秒的任务不能通过。
- `profile.py` 只在构建副本计时，生产二进制无探针。16 个样本每个版本、每个入口、每种冷热条件各跑两次。进程创建至端口就绪记录为 startup_ms，单独的 HTTP 初始化记录为 init_ms，CLI 会话建立含在 CLI 调用内。任务日志中的 sync_* 包括临时文件写入、同步、重命名和目录同步，不含读取和锁等待。injected 是替身并发页面加载时间，不计入各段之和。poll 表示实际睡眠时间。residual 包含启动、调度、传输、序列化、其他验证和测量开销，不能单独解释为网络时间。
- `summarize.py` 按最近秩计算中位数和 P95。每个样本 ID 的三次测量合为一簇，用同一组样本 ID 对各入口进行 2,000 次有放回重采样，固定种子 7200。差值第一个数为逐次配对差的中位数，第二个数为两个总体 P95 相减。所有时间单位为毫秒。
- `results/paired.jsonl` 保留六组原始动作和计时，`profile-cold.jsonl` 和 `profile-warm.jsonl` 保留诊断数据，`summary.json` 为汇总。主试验在第 888 条结束后曾被宿主中断，核准原有 888 条和调度前缀一致后只追加剩余两个完整样本组，共 12 条。
- `original-protocol.jsonl` 来自沿用原脚本的额外一次 B、C 检查，可用 `python3 -B bench/p0/run.py --lanes BC --out <新路径>` 重跑。`bridge.txt`、`journal.txt`、`faults.txt`、`hosts.txt` 和 `rust.txt` 分别记录协议、持久化、故障、宿主注入和 Rust 回归。历史首轮结果在上一级 results 原样保留。
