# M4 第一轮 · 豆包工作与合成服务，2027-01-02

**真实宿主验收阻塞在进入设置这一步。** 豆包工作后台启动成功，打开设置的唯一一次操作返回错误。按后台操作失败即停的约束，没有重试，也没有向豆包发测试指令。独立脚本验证了模拟服务，成绩单独列出。

## 真机证据和停止点

- 本机安装包为 `/Applications/DoubaoWork.app`，`com.work.pc.doubao`，短版本与构建号均为 2.43.5。SkyGlide MCP 0.9.2，辅助功能与录屏权限均已授予。定向观察没有确认模型名，未选模型。未读取聊天记录、凭据或截图。
- 独立会话尾号 `4f8a277d0904`，始终使用 background。启动结果为 `ok / background_launch / focusPreserved=true`。启动回包不带窗口号。初次英文名查询得到占位值 0，未据此操作。按本次 PID 23384 解析到唯一主窗“豆包工作” 20072，1200×800，非前台。以中文应用名、该 PID 和窗口号锁定，观察到“新对话”和唯一完整标签为“设置”的按钮。
- 只尝试了 `click frame:119cda260b9b4bc6:#7`。返回同一窗口、`status=error`、`steps[0].status=error`、`focusPreserved=true`、帧 `4cd5100c0a906d10`。没有可确认的设置页回读。脱敏提取时未保留 reason 的具体内容，无法判定点击是否生效或归因于控件、帧变化或宿主。未再次点击、未切前台、未拉取其他运行历史。没有证据支持修改生产代码。
- 真机启动与绑定 1/1，进入设置 0/1。计划的三个用例均未提交，实测新建对话 0、临时连接 0、合成提示 0、宿主触发模拟调用 0，无真实请求标识或模型回复。工具发现、实参、完成率、误报、耗时、费用和最终答复与回执的一致性均无样本。不能据此判定模型能力或宿主协议兼容性。

## 配置与清理

计划在任何编辑前记录原连接清单和启用状态，只增一条可独立移除的本机测试连接，结束时移除该条并复核原清单。设置入口失败，未取得清单备份，因此没有进入编辑阶段。未新增、替换、启停任何连接，也未改变默认开关。没有需要撤销的连接。未能在界面复核整份配置，不能承诺客户端内部所有状态逐字节不变。

只核对了文件元数据。操作前后 `DoubaoWork/public_config.json` 均为 256 字节，mtime 1798556541。应用支持目录六层内独立 MCP 或 connector JSON 文件名匹配数均为 0。两项都不能证明连接内容相同。未修改或停止豆包工作和在用 SkyGlide 进程。未打开真实浏览器、接触真实作品或留言、操作评论框、发送评论、开麦或发起付费请求。

## 独立预检，合成客户端 + 真实草稿引擎 + 模拟桌面

[预检原始输出与输入文件摘要](../../bench/p0/m4/results/doubao-preflight.txt) · [脚本](../../bench/p0/m4/doubao_preflight.py) · [仅测试用的服务](../../daemon/examples/m4_doubao_mock.rs)

服务仅在测试子进程设置 `SKYGLIDE_TASKS=1`，使用一次性 HOME 和日志目录，只监听 `127.0.0.1` 随机端口。唯一入口为 `POST /mcp/tasks`，只实例化 MockPlatformDriver。网址和 5002 号窗口都是内存数据。无浏览器、通用桌面、语音或控制路由。发现正式协议的五个工具定义，本轮仅放行固定的三份任务实参、假窗口观察与按任务号查询，禁止继续选项和取消。该白名单不衡量自然语言改写容错。拒绝测试覆盖五条非任务路径、Origin、异常 Host、缺失和无效会话，以及七种越界调用，共 16/16。

每轮使用同一组合成卡片，视觉顺序含置顶，前三项为 915657、915658、915659。第三项可见五条主留言。传入 `windowId=5002`、`request_id` 和完整中文 `goal`。表内请求标识为合成请求号 SHA-256 前十位。

| 合成请求 | 小林询问的内容 | 实测结果 |
| --- | --- | --- |
| 16994fb7fe | 价格 | verified，作品 915659，留言 915699，草稿为“你好，请问你想了解哪个版本的价格？” |
| c1c9e23164 | 地址 | needs_input，not_in_visible_scope，零候选，无草稿 |
| 4927606f54 | 时间 | needs_input，ambiguous_comment，两候选，无草稿 |

三例均明确未发送，`sent=false`。每例文本回执和结构化回执相同，查询和同号重放结果不变。3/3 预期结果，3 次模拟导航，错窗 0，额外重放动作 0，评论写入 0，错误宣称成功 0。复跑用新进程和空目录，除端口和 PID 外输出一致，仍只算三种样本。两轮 PID 24302、24306 分别退出 0，端口 49324、49357 均在退出后验证连接失败，临时目录已移除。开发预跑 PID 24126 也已退出，65144 已验证关闭。没有把测试服务交给真实豆包。

## 复跑和回退

在仓库根目录执行以下命令，只复跑独立预检。不要将原全功能 p0_fixture 接给宿主。

```sh
export CARGO_TARGET_DIR="$PWD/daemon/target" CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_BUILD_JOBS=4
cargo build --offline --locked --manifest-path daemon/Cargo.toml --example m4_doubao_mock
cargo clippy --offline --locked --manifest-path daemon/Cargo.toml --example m4_doubao_mock -- -D warnings
rustfmt --edition 2024 --check daemon/examples/m4_doubao_mock.rs
python3 -B bench/p0/m4/doubao_preflight.py
```

本轮只新增上面链接的三份文件和本报告。回退时先核对无后续编辑，仅移走这四份文件。未调整既有 P0、计划、首轮测量、客户端或默认配置。继续真机验证需要另行安排可在后台访问、可备份和移除独立连接的测试入口，并确认专用新对话只能用模拟工具。当前没有证明该版本可连接回环 HTTP，也没有进行真实站点第二轮。
