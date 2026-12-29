# skydive-protocol · freefall 2026-12 协议笔记对照（子篇）

> 现行结论：本文件是[主篇][main]的 freefall 协议笔记子篇，收录信令观测与版本门槛、`computer.command.results`
> 字段口径、`memory.*` 事件与 `gzip-binary-v1`、`session.created` 回显差异与宽松校验策略。
> 来源：只读对照 GitHub `colonelpanic8/freefall`（commit `dfcc2e4a`）的 `docs/protocol.md` 与配套源码；
> 外部引用写 `colonelpanic8/freefall docs/protocol.md#L行号`（源码写 `colonelpanic8/freefall src/protocol.rs#L行号`）。
> 状态词：`confirmed`（freefall 实测或源码）/ `unverified`（我方推断或未取到）。
> 对照报告：`docs/evidence/diagnosis/2026-12-28-259-freefall协议对照与Skydive缺口.md`。

[main]: skydive-protocol.md

## 1. 信令观测与版本门槛（freefall 2026-12）

- URL `POST https://chatgpt.com/realtime/sd`，Bearer + `ChatGPT-Account-ID`，不跟随重定向，`--probe` 不建会话
  （`colonelpanic8/freefall docs/protocol.md#L7`）。
- UA `Freefall/<ver> (<os>) SkydiveEvents/1`，不发 `oai-client-version`；12 月起 `<26.1215.40051` → 403（`40050` 被拒、
  `40051` 通过）、省略可通过、UA 不影响结果（`colonelpanic8/freefall docs/protocol.md#L9`）。我方 native 不校验版本；
  proxy 不转发客户端 `OAI-Client-Version` / `User-Agent`（省略可通过）。
- 精简 offer：`platform`、`command_extensions:["hangup"]`、`drawing.supported:["ink","annotations.clear"]`、
  `reasoning_effort`、`timing{sleep_mode:"relative",client_monotonic,client_action_freshness}`、`context`；
  `transport{type:"webrtc",dcid:0,sdp}`（`colonelpanic8/freefall docs/protocol.md#L17-38`）。真机 `drawing.supported` 记布尔
  `true`，两种形态服务端都接受；我方不解析该字段（主篇 §2.3 注记）。
- `input.content` 可为对象或数组 `[{"type":"input_text","text":…}]`
  （`colonelpanic8/freefall src/protocol.rs#L202`、`colonelpanic8/freefall docs/protocol.md#L55`）；
  我方 `parse_input` 两种都收：数组取首个 `type == "input_text"` 且 `text` 为字符串的项的 `text`，没有则空串；
  数组项 `text:null` 视为缺省跳过（与对象形态一致），不报错。
- 通道打开后校验 session：未知键/不支持值 → `error`（`code:"invalid_session"`、
  `message:"Unsupported field in session.computer."`，路径在 `param`）（`colonelpanic8/freefall docs/protocol.md#L40`）。
- `reasoning_effort` 服务端收 `none/xlow/low/medium/high/xhigh`，拒 `minimal`；拒 `computer.speed`/`computer.model_speed`/
  `session.speed`/`session.service_tier`；`session.model:"skydive"` → 模型不可用；远程速度选项为空
  （`colonelpanic8/freefall docs/protocol.md#L40`）。
- `computer.platform` 仅 `macos`/`windows`；`linux`/`ios`/`android` → `invalid_value`
  （`Supported values are macos, windows.`）（`colonelpanic8/freefall docs/protocol.md#L44`）。
- 平台修饰键/named hotkey 表；`computer.keyboard` 的 `keys`/`symbolic_hotkeys` 只能追加；macOS 静默丢弃
  `volume_up/alt/super`，Windows 丢弃所有 named hotkey；缩短列表不删默认
  （`colonelpanic8/freefall docs/protocol.md#L46-51`）。
- `GET /backend-api/wham/usage?source=skydive` 优先 `skydive_rate_limit` 回退 `rate_limit`；`--probe` 读 `tbo/primary`
  的 `selection.available`（`colonelpanic8/freefall docs/protocol.md#L11`）。我方 `wham_usage` 在 `source=skydive` 时
  增加 `skydive_rate_limit`（与 `rate_limit` 同结构同值）；`tbo/primary` 保持 `selection:null`。
- 错误展示：只展示选中 JSON 字段、限长、剥离 access token/account ID；`cf-mitigated: challenge` 单列；丢弃非结构化 body
  （`colonelpanic8/freefall docs/protocol.md#L13`）。我方 proxy 对 skydive 块原样透传上游 `cf-mitigated`（缺了不补）。
- 音频轨 `opus/48000/2`、20 ms 帧；桌面端双输入时另发 send-only `system-audio` 轨
  （`colonelpanic8/freefall docs/protocol.md#L66`）；我方只接收主音频轨 `audio`（或首条未知轨），含 `system`（大小写不敏感）
  的轨忽略并记诊断日志。

## 2. `computer.command.results` 字段口径

- 命令交付：`batch_seq` + `updates`；只执行 `op:"ready"`；`begin`/`delta` 可独立批；按连接跟踪 command ID；
  每个完成命令按序回一条结果；`timestamp` 为整数微秒（`colonelpanic8/freefall docs/protocol.md#L158`）。
- 结果示例：`event_id`、`type`、
  `results[{command_id,status,timestamp},{command_id,status:"failed",code:"execution_failed",timestamp}]`、
  顶层 `held_modifiers:[]`（`colonelpanic8/freefall docs/protocol.md#L162-172`）。
- 元素键：`command_id`（必填）、`status`（必填）、`code?`、`timestamp`（整数微秒，自客户端单调起点）、`output?`
  （`colonelpanic8/freefall docs/protocol.md#L158`、`colonelpanic8/freefall docs/protocol.md#L167-168`）；`status` 含 `failed` + `code:"execution_failed"`
  （`colonelpanic8/freefall docs/protocol.md#L168`）。
- `held_modifiers` 在 results 信封顶层（`colonelpanic8/freefall docs/protocol.md#L170`）；我方 IDA 记元素级
  `held_modifiers`，两处我方均未消费，元素级位置标 `unverified`。
- 服务端拒绝不支持的 result 字段；freefall 本地记失败；命令循环等新帧才允许输入，连续抓帧失败退出
  （`colonelpanic8/freefall docs/protocol.md#L174`）；我方 `events.rs` 容忍未知字段（兼容）。

## 3. `memory.*` 事件、方向与 `gzip-binary-v1`

- Updates：`memory.update`（S→C，`update` 含 `base_revision/update_id/upsert_tasks/files/items`）；
  `memory.update.chunk`（S→C，独立事件，`chunk` 含 `update_id/index/count/data`，`count` 1..1024，`data` base64
  ≤65,536 字符）；校验 `base_revision`，先原子替换档案再回 `memory.updated`（C→S，`{update_id,outcome:"committed",revision}`）；
  最近 128 次可确认相同重试；同 ID 不同内容终止会话；分块更新须按序（`colonelpanic8/freefall docs/protocol.md#L85`）。
- Pages：`memory.history.request`（S→C，`{origin_revision,page_index,stream}`）→ `memory.history.page`（C→S）；
  至多 200 条、最新优先、同时间按 ID；page 0 固定视图；空档案等首个 update 至多 3 s
  （`colonelpanic8/freefall docs/protocol.md#L86`）。
- `gzip-binary-v1` 帧头 24 字节：2×u64 BE（revision,page）+ 2×u32 BE（chunk,count）+ ≤32 KiB 压缩 JSON；
  JSON 回退 base64 分块（`colonelpanic8/freefall docs/protocol.md#L86`）。
- 附件：`memory.attachment.request`（C→S，`{transfer_id,attachment_id,update_id,index,count}`）→ 只回
  `memory.attachment.unavailable`（S→C），取代 `memory.attachment.chunk`；不打开远端命名文件
  （`colonelpanic8/freefall docs/protocol.md#L87`）。
- 限额：档案 10,000 条/32 MiB；update 与 snapshot ≤7 MiB；session JSON ≤8 MiB；不能服务任意历史 revision
  （`colonelpanic8/freefall docs/protocol.md#L87`）。
- 我方 native 信令限额落地：`session` 序列化 >8 MiB → 413 `The Skydive session exceeds the 8 MiB limit.`
  （真机该串文本未取到，按 7/10 MiB 同格式推断，`unverified`）；`state_snapshot` 序列化 >7 MiB → 400
  `The Skydive task snapshot exceeds the 7 MiB limit.`（真机串）。
- 历史恢复：task_memory 在 offer 加 `history` 与 `state_snapshot`；旧 history ID + `resume:true` 未隔离哪个字段起作用；
  重连新初始提示在首个 history page 或 `session.created` 后 1.5 s 经 `input.text.append` 发一次
  （`colonelpanic8/freefall docs/protocol.md#L79-83`）。恢复路径我方未实现（全新会话可不发不问）。

## 4. `session.created` 回显差异

- freefall 称服务端回显归一化 `session.computer`（含 `reasoning_effort`）
  （`colonelpanic8/freefall docs/protocol.md#L40`），客户端声明 drawing 时 `session.created` 返回 `style_profile:"ink"`
  （`colonelpanic8/freefall docs/protocol.md#L95`）。
- 我方只回 `id/state_revision/history/window_index`（主篇 §4.3）；真机校验只要求这三项回显（2026-12-28 frida 实测），
  freefall 与真机均不依赖 `computer`/`style_profile`，未加以免解码风险。

## 5. 宽松校验策略

- 真实服务通道打开后校验 `session.computer` 并报 `invalid_session`（路径在 `param`）
  （`colonelpanic8/freefall docs/protocol.md#L40`）；我方 native 在 201 前只校验 `session.type`/`computer` 对象/
  `transport.type`/`sdp`/`input`，有意宽松、不拒未知键（主篇 §2.3、§2.6）。
- 需要调试时可在日志打印未知 `computer` 键；不改 201 前校验顺序（真机不依赖 `param`，我方 400/413 只出
  `{"error":{"message"}}`）。

## 6. 不做项

- `tbo/primary` 的 `selection.available`、`style_profile`/`session.computer` 回显、`oai-client-version` 门槛校验、
  ICE-TCP 候选、parent planner、`@ff` 本地动作、native stdin 传输、多行 text1 均不跟（见对照报告 §4 N）。
