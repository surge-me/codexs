# Skydive 协议调研（skydive-v1）：能否在 Codexs 里做标准 API 兼容后端
> 现行结论：本页是 skydive-v1 协议与可行性结论的现行口径；证据篇归档在 `docs/evidence/skydive/`，
> 命令 schema 子篇见 [skydive-protocol-commands.md](skydive-protocol-commands.md)。
> 原生后端实现规格见 [skydive-native-backend.md](skydive-native-backend.md)。
- 调研日期：2026-12-26（只读逆向；未改产品代码、未改 `data/`、未启停服务、未提交 git）
- 对象：Codex 桌面端自带的电脑操控助手 Skydive（`Skydive.exe`，Swift + WinUI3，uiAccess）与 OpenAI 后端的 `skydive-v1` 协议
- 二进制：`C:\Program Files\WindowsApps\OpenAI.Codex_26.1218.6710.0_x64__2p2nqsd0c76g0\app\resources\skydive\Skydive.exe`
  （13,895,984 字节，SHA-256 `889a934f2d68cb5109c9bd70bc2dc812cd0b8c76342bd1e9e2c909fa94f7366a`，x86_64 PE）与同目录
  `SkydiveRTC.dll`（10,467,120 字节，libwebrtc 封装）
- 方法：IDA 9.4 无头反编译（`Skydive.exe.i64`，38,991 个函数）+ 全量字符串检索；SkydiveRTC.dll 用 Python（pefile+capstone）。
  REA 已打开两个目标，但本客户端未刷新出 `search_strings`、`open_binary` 报 ambiguous，改用 IDA/Python（见 §8）
- 状态词：`confirmed`＝有反编译或字节证据；`unverified`＝推断或未定位
- 证据篇（相对链接）：[信令与鉴权](../evidence/skydive/2026-12-26-skydive-signaling.md)、
  [数据通道](../evidence/skydive/2026-12-26-skydive-datachannel.md)、
  [命令与 safety](../evidence/skydive/2026-12-26-skydive-commands-safety.md)、
  [媒体与模型](../evidence/skydive/2026-12-26-skydive-media-models.md)、
  [实现补证 233][补证233]

[补证233]: ../evidence/skydive/2026-12-26-233-implementation-details.md

## 锚映射表

| 老路径 | 新路径 |
|---|---|
| `docs/specs/skydive-protocol.md` §5.3 | `docs/specs/skydive-protocol-commands.md` |

## 0. 结论摘要
- **可行性结论**：**能做「skydive-v1 兼容后端」，但工程量大**。必须同时实现五块：① HTTPS 信令
  `POST https://chatgpt.com/realtime/sd`（201 返回 `session.id` + WebRTC SDP answer）；② WebRTC 终结：DTLS/SCTP 数据通道
  （label 空串）+ 接收客户端单向 H.264 视频轨 `screen` 与 Opus 音频轨 `audio`；③ 主控多模态模型代理循环（视频帧 + 音频/转写 +
  事件历史 → 命令/文本）；④ 命令生成（`computer.commands`：`batch_seq`、`begin/delta/ready/cancelled`、33 种命令、`results` 回收）；
  ⑤ 服务端 Guardian 安全审查（`computer.safety.started/finished` 严格顺序）。`confirmed`（协议面）/ 工程量评估
- **单向媒体**：无服务端→客户端媒体轨、无 TTS；服务端→客户端只有数据通道 JSON 事件。`confirmed`
- **模型角色**：主控视觉操控模型（需视频+音频输入）、ASR（可选，`unverified`）、Guardian 安全审查、会话启动设置/模型目录/
  速度、用量/计费。`confirmed`（角色存在）/ `unverified`（ASR 与转写承载）
- **现状**：`skydive_proxy` 按 `skydive.mode` 分支：`proxy`（默认）原样转发 `/realtime/sd` 到 `skydive` 块 `base_url`
  （`base_url` 留空 → 503；`model` → `X-Skydive-Model`）；`native` 由 Codexs 原生后端本地终结（信令 + WebRTC 数据通道/媒体 +
  标准 OpenAI 兼容模型代理循环，配置见 `codexs-core::skydive_config`，UI 在「Skydive」页）。实现口径见
  [skydive-native-backend.md](skydive-native-backend.md)。`confirmed`（代码/测试）
- **关键硬约束**：请求体 ≤10 MiB（session 8 MiB、snapshot 7 MiB）、201 answer ≤1 MiB、通道单事件 ≤65,536 字节、
  `input.accepted` 的 `delivery` 固定 `"inference_transport"`、Guardian 顺序强校验、`tool.call` 客户端不执行。
- **落地形态（已落地）**：原生 handler 终结 WebRTC + 本机模型适配已实现（`mode="native"`，只支持标准 OpenAI 兼容接口：
  `/v1/chat/completions`、`/v1/audio/transcriptions`）；`proxy` 分支保留原样转发外部 skydive-v1 服务。
## 1. 客户端身份与本地集成
- `Skydive.exe` 是 Codex 包内的独立进程，由 app 经包激活（`launchSkydive`）启动；app 通过命名管道
  `\\.\pipe\codex-skydive-<32hex>` 先写 `{"home":<CODEX_HOME>,"token":<hex>}\n`，之后走设置读写（`cursorSpeed`、
  `launcherShortcut`、`virtualKeyboardInput`、`taskMemory` 等）。`confirmed`
- Skydive 自己再起 `codex app-server`（子进程，`CODEX_CLI_PATH`）取对话上下文/工具；相关串：`Skydive app server confirmed session.created`、
  `Skydive app server restored revision `、`Could not send a Skydive app-server event.`。`confirmed`（字符串级）
- 版本串 `26.1221.1797907610`；遥测 `POST https://chatgpt.com/ces/v1/rgstr`（`X-OpenAI-Authorization`）。其它 HTTP 端点：
  `https://chatgpt.com/backend-api/wham/usage`、`https://chatgpt.com/backend-api/conversation/voice/skydive/feedback/complete`、
  `https://chatgpt.com/backend-api/tbo/primary`、`https://ab.chatgpt.com`、`https://api.openai.com/auth`、`https://api.openai.com/profile`。`confirmed`
- 隐私披露串：`Skydive sends a live view of your screen to OpenAI and can click and type across apps.`、
  `When your mic is on, Skydive sends audio to OpenAI.`。`confirmed`
- 引擎与偏好（D 证据篇 §6）：UserDefaults `skydive.servers.v1`（引擎列表 JSON）、`skydive.roundRobinEngines`（布尔）、
  `skydive.selectedServer`（选中 id）；列表来自本地偏好，不是服务端下发（`unverified`）。`EngineConfiguration{url,tokenCommand}`、
  `EngineBackend{driver,transceiver}`；不支持抛 `Unsupported engine.`。默认引擎 `the local computer`；
  `Custom engines require a development build.`、`Token commands require a development build.` → 兼容后端可只配本地默认引擎，
  自定义引擎仅开发构建可用。`confirmed`
- 其它本地偏好键（不是线事件）：`skydive.modelSpeed`、`skydive.showReasoningEffort`、`skydive.reasoning`、`skydive.recording`、
  `skydive.startupModels`；`skydive.reasoning` 把 0..8 映射为 `none/xlow/low/medium/high/xhigh/2xhigh/3xhigh/max`（`sub_1402C9110`）。`confirmed`
## 2. 信令
### 2.1 URL 与方法
- 最终请求：`POST https://chatgpt.com/realtime/sd`。客户端内部先用 `https+skydive-v1://chatgpt.com/realtime/sd` 经
  `sub_1408AA8A0` 校验（scheme `https+skydive-v1`、host `chatgpt.com`、path ∈ {"","/","/realtime/sd"}），`sub_1408AAC00` 改写成
  `https://chatgpt.com/realtime/sd?dcid=0`，`sub_140890960` 再删 query。**无 Accept 头**。`confirmed`
- **不跟随重定向**：`SkydiveTransceiver.RejectRedirects` 的 delegate 见证 `0x140034BA0` 在 willPerformHTTPRedirection 回
  `completionHandler(nil,nil)`，3xx 原样返回并按非 201 处理。`confirmed`
### 2.2 请求头
| 头 | 值 | 说明 |
|---|---|---|
| `Authorization` | `Bearer <token>` | token 经 `sub_140828500` 清洗（字符集 `[A-Za-z0-9-._~+/=]`）；缺失/非 Bearer 走鉴权失败 |
| `ChatGPT-Account-ID` | `<accountID>` | 条件发送（URL=2 且非空），同样经 `sub_140828500` 清洗 |
| `OAI-Client-Version` | `26.1221.1797907610` | 全局 `0x140C42F68/70`，`sub_1403660E0` 写 |
| `User-Agent` | `Skydive/1.0 (<platform>) SkydiveEvents/1` | 先设 `Skydive (Windows)`，后被 `sub_140890960` 覆盖（后缀 17 字节） |
| `Content-Type` | `application/json` | `sub_140890960` 设置；无 Accept |

- 响应头 `OpenAI-Cache-Expires-At`（`0x140B3BD40`）：201 后读取并随结果返回。`X-Skydive-Preview`（`0x140B3B8B0`）是
  `EngineConfiguration` 的名字，**不是信令头**。`confirmed`
### 2.3 请求体
```json
{"session":{"type":"skydive","computer":{"platform":"windows","reasoning_effort":"medium",
  "command_extensions":["..."],"timing":{"sleep_mode":"...","relative":true,"command_extensions":true,
  "client_monotonic":true},"keyboard":{"kind":"..."},"drawing":{"supported":true},"previews":[...],"inspect":true},
  "frame_telemetry":true,"model":"<slug>","history":{...},"state_checkpoint":{...},"context":{...},
  "dot_id":"...","input":[{"type":"message","content":{"type":"input_text","text":"..."},"submission_id":"..."}],
  "state_snapshot":{...}},
 "transport":{"type":"webrtc","dcid":0,"sdp":"v=0...","instant_connection":true}}
```

- `session` 必填 `type:"skydive"`、`computer`；条件键：`frame_telemetry`、`model`（trim 后非空）、`history`（HistorySession 编码）、
  `state_checkpoint`、`context`、`dot_id`、`input`、`state_snapshot`（`sub_1408947F0` 去尾 `}`，把 `,"state_snapshot":` 拼在 session
  对象尾部，再接 `sub_1408739C0()` 的 snapshotJSON 补 `}`）。`confirmed`
- `computer` 键：`platform`、`reasoning_effort`、`command_extensions`、`timing`{`sleep_mode`,`relative`|`elapsed_credit`,
  `command_extensions`:true,`client_monotonic`:true}、`keyboard`{`kind`,…}、`drawing`{`supported`,…}、`previews`、可选 `inspect`:true。`confirmed`
- freefall 观测：`drawing.supported` 可为数组 `["ink","annotations.clear"]`（真机布尔 `true`）；`timing` 可含 `client_action_freshness`；`platform` 仅 `macos`/`windows`。见 [freefall 子篇](skydive-protocol-freefall.md)。
- `input`：`sub_1408908B0` 过滤 ≤8 条且总长 ≤2048；每项 `{type:"message",content:{type:"input_text",text},submission_id}`；`content` 也可为数组 `[{type:"input_text",text}]`（freefall，见子篇）。
  `transport`：`type:"webrtc"`、`dcid:0`、`sdp`=offer；可选 `instant_connection`:true（由 reserving 标志推断，`unverified`）。
### 2.4 大小限制
| 项 | 上限 | 错误串 / 证据 |
|---|---|---|
| snapshot | 7 MiB | `The Skydive task snapshot exceeds the 7 MiB limit.`（50 @`0x140B326D0`） |
| session | 8 MiB | `0x140B37790` |
| 最终 body | 10 MiB | `The Skydive offer exceeds the 10 MiB limit.`（`0x140B37740`） |
| bootstrap 任务与文件 | 7 MiB | `Skydive tasks and files exceed the 7 MiB bootstrap limit.`（57 @`0x140AC0C90`） |
| 应用上下文（custom instructions） | 32,768 字节 | `Skydive application context exceeds the server's 32,768-byte limit. Try shortening your custom instructions.` |
### 2.5 201 响应
- 必须为 `{"session":{"id":"<非空>"},"transport":{"type":"webrtc","sdp":"<非空>"}}`，body ≤1 MiB；校验 `sub_140895C50`
  （id 非空、type=="webrtc"、sdp 非空）。body >1 MiB → `Invalid WebRTC answer.`（22 @`0x140B3BD20`）；解码/校验失败 →
  `Invalid Skydive session answer.`（31 @`0x140B37AA0`）。`confirmed`
- **必须带响应头 `OpenAI-Cache-Expires-At`**：ISO8601 UTC（如 `2026-12-27T15:27:21Z`），且必须是未来时间。客户端 201 后
  `value(forHTTPHeaderField:)` 读取（`0x1408ACDF4`），交 `sub_1408AD7F0` 解析并判过期；头缺失/解析失败/已过期时在 `sub_140857CC0`
  抛 `Missing or expired WebRTC reservation.`（`0x140857E6D`）并释放 LocalPeer → `skydive_rtc_destroy`，服务端随即收不到客户端
  STUN/DTLS（表现为 15s `data_channel_open_timeout`）。`confirmed`（2026-12-27 frida 实测）
- answer 的 `a=candidate:` 行按 offer 候选 IP 集合过滤（`sub_140849040`+`sub_1408AEAB0`，仅 scheme == `http` 时执行；https 官方路径不过滤（按 R4））； **answer 候选 IP 必须在 offer 候选集合内**。`confirmed`
- `session.id` 之后必须与数据通道首事件 `session.created.session.id` 一致（`sub_14087DD30`），否则 `Skydive session.created did not match the WebRTC answer.`（56 @`0x140B356E0`）。`confirmed`
- 同一校验还要求 `session.created.session` 回显 offer 请求的 `state_revision`、`history` 与 `window_index`，见 §4.3。`confirmed`
### 2.6 错误响应与重试语义
| 条件 | 客户端行为 |
|---|---|
| 401 | `TransceiverAuthenticationError`（空 payload） |
| 非 201、body ≤64 KiB、`{"error":{"message":"forbidden"}}`（任意状态） | `SkydiveAppStartupError` |
| 403 其它 / 空 body | `TransceiverAuthenticationError`（默认文案 `TC rejected…`） |
| 其它非 201 | `Transceiver rejected the WebRTC offer (HTTP <status>).`；408/429/5xx 可重试 |
| 3xx | 不跟随（RejectRedirects），按非 201 处理 |

- `ErrorResponse{error:{3×String}}` 第 1 个 String 为 message；嵌套字段名未取到（`unverified`）。分类回调 `sub_14086FBA0`：
  0=forbidden、1=main_dot_unavailable、2=main_dot_recap_un…、4=其它/无 message。
- `TransceiverAuthenticationError` 默认描述（149 字符 @`0x140B311A0`，`sub_14086F540`）：
  `TC rejected the signaling credentials. Check that your work account has TC access and that any custom Token Command supplies the correct credentials.`
  （同句提 Token Command，推断 TC=Token Command，`unverified`）。
### 2.7 客户端本地 reservation 与回退
- 预约完全由客户端生成/持久化，非服务端下发：`Ticket{sdp,key,cert,answer,sessionID?,expiry,dotID?,historyID?,digest}` 用密钥串
  `Skydive WebRTC reservation v1`（`0x140B2E230`）加密后写 SQLite `rtc_reservation(singleton INTEGER PRIMARY KEY, id TEXT, pid INTEGER, encrypted BLOB)`
  （`0x140AC2490`）；普通 offer 成功后即写（`sub_140857CC0`→`sub_14085CE70`）。`confirmed`
- 下次启动解密并校验过期/URL/鉴权头后，经 `skydive_rtc_create_v5` + `skydive_rtc_watch_reservation` + `skydive_rtc_try_answer`
  重放（`sub_14085B4A0/14085B590`、`sub_1408313C0`）。重放失败且错误为 `WebRTCReservation.ChannelUnavailable` → 日志
  `Reserved WebRTC channel did not open. Trying a regular offer.`（61 @`0x140A964E0`）→ 回退普通 offer。`confirmed`
- 相关错误串：`The signaling endpoint changed.`（31 @`0x140B2D830`）、`Missing Skydive session ID.`（27 @`0x140B2D6E0`）、
  `Missing or expired WebRTC reservation.`（38 @`0x140B2EBB0`）、`Transceiver refused the WebRTC reservation (STUN <n>).`（前缀 49 @`0x140B2D890`）。`confirmed`
- 对后端的含义：同一 `Authorization` + 同一 URL 可重复 POST，每次返回新的 `session.id` 与 SDP answer 即可； 是否所有错误类型都回退普通 offer `unverified`。
## 3. 传输与媒体
### 3.1 WebRTC 参数
- `skydive_rtc_create_v5(0, "", cb×5, ctx, key, cert, candidateLines)`（`sub_140846030` @`0x1408463DE`，DLL 导出 `0x1808A1060`）：
  **无 ICE 服务器入参**；SkydiveRTC.dll 无 STUN/TURN URL（仅 libwebrtc 通用 `stun:`/` turn: `）→ 推断仅 host 候选（`unverified`）。`confirmed`
- 数据通道是 DTLS/SCTP `webrtc-datachannel`；label 客户端传空串 `""`、protocol `""`、`negotiated=true`、id 0、ordered/reliable
  （无部分可靠性），不做 DCEP（补证 §3；DLL 内 `Skydive` 字面量不是 label）；`ordered` 字段名属推断（`unverified`）。 `confirmed`（label=""、negotiated、id、reliable）
- SDP 侧：DLL 含 libwebrtc 标准 munging 检测与 H264/VP8/Opus 支持；是否只接受特定 codec/transport 未证实（`unverified`）。 answer 的 host 候选：App 层按 offer 候选 IP 集合过滤 answer 候选（§2.5）；未发现客户端拒绝 127.0.0.1 host 候选的专门代码，
  但若 offer 无该 IP 候选则会被过滤。`confirmed`
### 3.2 媒体轨
| 方向 | 轨 / 通道 | 编码 / 格式 | 说明 |
|---|---|---|---|
| 客户端→服务端 | 视频轨 `screen`（send-only） | H.264（profile-level-id `42e01f` 等） | Windows.Graphics.Capture 或 DXGI Desktop Duplication，NV12；`configure_video/admit_video/video_result/finish_video` |
| 客户端→服务端 | 音频轨 `audio`（send-only） | 48 kHz 单声道 s16le → Opus | float 立体声下混为 int16，每 960 样本调 `skydive_rtc_audio_v2`（10 ms 帧）；Opus 在 DLL 内编码 |
| 服务端→客户端 | 无媒体轨 | 仅数据通道 JSON 事件 | 无接收导出、无 PCM/视频回调、无 TTS |

- 视频背压：`ModelCaptureStream` 上限 32 MiB（`0x2000000`）或 1799 帧（`0x707`）；超限报 `Remote video exceeded the model queue.` /
  `The model has fallen too far behind the video. Disconnect and reconnect.`。音频上行缓冲：≥1,440,001 样本（30 s@48k）报
  `TC has not consumed 30 seconds of microphone audio. Reconnect to continue.`；>8 MiB 报
  `The model has not consumed its audio for too long. Reconnect to continue.`。`confirmed`
- 无服务端媒体 / 无 TTS：`confirmed`（DLL 导出 26 个全是发送/控制/统计，无接收 API；Skydive.exe 未导入 `skydive_rtc_video`）。
  `takeModelAudio(allowDurable:)` / `sendTimedModelPCM(to:)` 是上行麦克风缓冲方法名，不是事件；`{"type":"audio_clear"}` 是
  客户端→服务端清空本地队列；`inline_audio`/`buffered_audio`/`audio_source_sequence` 是本地 SQLite 字段，不是线字段。
- 本地录制（非协议）：`skydive.recording`、`recording_microphone`、`recording_trailing_seconds`；`audio/wav` 与 `image/jpeg` 同属 `HistoryAttachment.MediaType`。
## 4. 数据通道协议（v1）
### 4.1 通道与消息形态
- 通道是 libwebrtc DataChannel，由客户端创建：Swift `sub_140846030` 调 `skydive_rtc_create_v5(0, "", cb×5, ctx, cert, key, sdp)`；
  `SkydiveDataChannel` 只是 Swift 枚举名（`$s18SkydiveTransceiver18SkydiveDataChannelOMa`）。补证确认 label `""`、protocol `""`、ordered=true、
  reliable、`negotiated=true`、id 0（服务端同参数自建通道配对，不做 DCEP）；`ordered` 字段名属推断（`unverified`，补证 §3）。`confirmed`
- `SkydiveEvents/1` 不是通道 protocol 参数，而是信令 HTTP 请求 `User-Agent` 的尾部（`Skydive/1.0 (<平台>) SkydiveEvents/1`，`sub_140890960` @0x14089275C；同函数设 `Content-Type: application/json`）。`confirmed`
- 文本消息 = JSON 对象（`skydive_rtc_send_v2(..., binary=0)`，`sub_1408468B0`）；另有 `binary=1` 的历史块发送路径
  （`sub_14083F710`，失败报 `Could not send a Skydive history chunk.`）。事件是扁平 JSON：公共字段只有 `type`（判别器）与按事件
  出现的 `event_id`（客户端生成 UUID 字符串）、`client_event_id`；没有统一的 `session/reply_sequence/rpc_attempt` 外层信封。`confirmed`
- 入站解码 `sub_140884BA0`：>65,536 字节拒收（tag=1）→ `JSONDecoder.decode(SkydiveAppEvent.self)`（`sub_140885200`，24 个字段键）；
  未知 type（合法标识符：字母数字与 `-._`，≤80 字符）→ `unsupported_event`；JSON 非法 → `invalid_json`；结构不符 → `invalid_event`；
  拒收只记日志（`skydive_v1_event`/`unsupported_event`），不关通道。对应文案 `sub_140864B40`：`Skydive event exceeds 65,536 bytes.`、
  `Skydive event contains invalid JSON.`、`Skydive event does not match the v1 protocol.`。`confirmed`
### 4.2 事件目录（type / 方向 / 字段 / 语义）
| type | 方向 | 字段（JSON） | 语义 |
|---|---|---|---|
| `session.created` | S→C | `{type, session:{id, state_revision, history, window_index}}` | 首事件；`session.id` 须等于 answer 会话 ID；其余三项须回显 offer 请求值（§4.3） |
| `session.closed` / `session.close` | S→C / C→S | `{type, reason}`：`client_closed`/`expired`/`protocol_error`/`server_closed`；`{type, event_id}` | 服务端关会话 / 客户端主动关闭 |
| `computer.commands` | S→C | `{type, batch_seq:int, updates:[…]}` | 下发命令批次（命令 schema 见 §5 与命令子篇） |
| `computer.command.results` | C→S | `{type, event_id, results:[…]}` | 命令执行结果回报 |
| `computer.label.updated` / `computer.inspect.started` | S→C | `{type, label_id, title?}`；`{type, input_video_capture_ntp_ms}` | 更新屏幕元素标签 / inspect 计时（线键名 `input_video_capture_ntp_ms` 已确认；`observed_at_ntp_ms` 仅 AppLog/遥测字段） |
| `computer.safety.started` / `finished` | S→C | `{type, check_id}`；`{type, outcome, explanation?, check_id}`，outcome=`allowed`/`blocked`/`cancelled`/`unavailable` | Guardian 检查开始/结束（顺序强制见 §5.5） |
| `tool.call` | S→C | `{type, call_id}` | 客户端**不执行**，直接回 `tool.result.submit{call_id,status:"failed",output:"Tool not declared by Skydive."}` |
| `tool.result.submit` | C→S | `{type, event_id, call_id, status, output}` | 提交工具结果（客户端对 tool.call 的失败回执） |
| `error` | S→C | `{type:"error", error:{client_event_id?, code, message, session?}}` | 服务端错误 |
| `client.error` | C→S | `{type, event_id, …, code, command_id, message}` | 客户端上报错误（第 3 键名 `unverified`） |
| `input.text.append` / `input.append` | C→S | `{type, event_id, text, source:"typed"}`；`{type, event_id, input:{…}}` | 用户文本输入（`source` 唯一 `"typed"`，>8192 客户端报错）/ 结构化输入（内部字段 `unverified`） |
| `input.accepted` | S→C | `{type, delivery:"inference_transport", client_event_id, submission_id?}` | 输入回执；待确认投递要求 `submission_id == client_event_id`，不符报 `Skydive input receipt did not match its submission.` |
| `computer.input.nack` | C→S | `{type, event_id, nack, held_modifiers:[…]}` | 输入 nack 上报（`sub_1404E7D00`） |
| `telemetry.report` / `telemetry.frame` | C→S / S→C | `{type, event_id, records:[TelemetryRecord]}`；`{type, frame_id, observed_at_ntp_ms}` | 遥测 / 帧遥测 |
| `memory.update` / `memory.update.chunk` | S→C | `update` 含 `base_revision/update_id/…`；`chunk` 含 `update_id/index/count/data` | 任务状态同步（详见 [freefall 子篇](skydive-protocol-freefall.md)） |
| `memory.updated` | C→S | `{update_id, outcome:"committed", revision}` | 客户端提交回执 |
| `memory.attachment.request` / `unavailable` | C→S / S→C | `{transfer_id, attachment_id, update_id, index, count}`；`memory.attachment.unavailable` 取代 chunk | 附件请求 / 不可用（不打开远端文件） |
| `memory.history.request` / `page` | S→C / C→S | `{origin_revision, page_index, stream}` → JSON 分块或 `gzip-binary-v1` 24 字节头 | 向客户端要本地历史 / 历史分页 |
| `task.activate/dismiss/finish` | C→S | 字段未解（`A task submission requires a submission ID.`） | 任务生命周期 |
| `confirm.cancel` / `canvas.list` / `annotations.clear` | C→S | 字段未解 | 确认/画布/批注控制 |
| `audio_clear` | C→S | 原样 `{"type":"audio_clear"}`（无 event_id） | 清空模型音频缓冲 |

- `skydive.reasoning`、`skydive.recording` 是本地偏好键，不是数据通道事件（与 `skydive.modelSpeed` 等并列）。`confirmed`
- `SkydiveAppEvent.Keys` 的 24 个字段名（`sub_14087E620`）：`history window_index type session id updates title outcome explanation error code message`
  `reason delivery client_event_id batch_seq update chunk state_revision submission_id label_id check_id call_id input_video_capture_ntp_ms`。`confirmed`
### 4.3 会话生命周期
- 顺序：信令（§2）→ answer（含 `session` 与 `transport` SDP）→ 建 PeerConnection 与数据通道 → 服务端在通道打开后发首事件 `session.created`。
  超时 `Timed out waiting for Skydive session.created.`；提前关闭 `Skydive closed before session.created.`；重复
  `Duplicate Skydive session.created.`；id 不符 `Skydive session.created did not match the WebRTC answer.`；恢复不符
  `Skydive did not restore the requested task state revision.`。`confirmed`
- `session.created.session` 必须回显 offer（`sub_14087DD30`，2026-12-28 frida 实测，`confirmed`；旧结论「三项均可省略」已推翻，见 R3）：
  `state_revision`＝offer 的 `session.state_snapshot.revision`（缺失/不等 → `Skydive did not restore the requested task state revision.`）；
  `history`＝offer 的 `session.history`（id/number/resume/retention_days/remaining_items 逐字段相等，缺失/不等 → `Skydive did not
  restore the requested history session.`）；`window_index` 恒要求存在且 ≥0（缺失/负值 → 同报 history session）。`session.closed.reason` 四值（`sub_140882600/2A0`）：
  `client_closed`、`expired`、`protocol_error`、`server_closed`。`confirmed`
- 错误码（`error.error.code` 或相关事件，逐项归属 `unverified`）：`rate_limit_exceeded`、`revision_conflict`、`state_resync_required`、
  `history_unavailable`、`history_store_unavailable`、`history_writer_fenced`、`history_checkpoint_failed`、`task_state_conflict`、
  `history_already_started`、`input_delivery_unconfirmed`、`inspection_pending`、`inspection_timeout`、`model_busy`、`forbidden`、
  `model_not_found`、`input_too_large`。`confirmed`（码表）
### 4.4 用户输入与工具调用
- 文本输入：`input.text.append{type,event_id,text,source}`，`source` 唯一取值 `"typed"`（补证 §4）；文本 >8192 客户端报错 （完整文案 `unverified`）。结构化输入 `input.append{type,event_id,input}`（结构 `unverified`）。
- 回执：`input.accepted{type,delivery:"inference_transport",client_event_id,submission_id?}`；`delivery` 必须等于 `inference_transport`
  （19 字符），否则 `Invalid Skydive input receipt.`；待确认投递要求 `submission_id` 非空且等于 `client_event_id`，否则
  `Skydive input receipt did not match its submission.`；不回执时结果码 `input_delivery_unconfirmed`（超时值 `unverified`）。`confirmed`
- 输入大小：`Unexpected input-size rejection.`（`sub_14037B820`）；`Skydive application context exceeds the server's 32,768-byte limit.` 属信令引导的 custom instructions，不是通道事件。`confirmed`
- 工具：后端发 `tool.call{type,call_id}`；**客户端不执行任何 tool.call**，直接回
  `tool.result.submit{type,event_id,call_id,status:"failed",output:"Tool not declared by Skydive."}`（`sub_140395420` case 12）。
  后端应使用 `computer.commands` 而非工具调用；`tool.call` 是否带 name/arguments `unverified`。`confirmed`（失败回执）
### 4.5 历史与恢复（全新会话可不实现）
- 信令 bootstrap 携带 `state_snapshot`、`state_checkpoint`、`session.history`（`SkydiveAppBootstrap`）；结构 `TaskStateSnapshot`/
  `HistoryList`/`HistorySession`/`HistoryItem`/`TaskStateMutation`。校验串：`Invalid Skydive history session.`、
  `A Skydive history session requires a matching snapshot or checkpoint.`、`Skydive did not restore the requested history session.`、
  `Invalid deferred Skydive tasks.`、`The Skydive task snapshot exceeds the 7 MiB limit.`、`Unsupported field in session.history.`、
  `Unsupported field in session.state_snapshot.`。`confirmed`
- `memory.history.request/page`、`memory.attachment.*`、`memory.update` 仅在恢复/附件路径触发；全新会话后端可不发不问。`unverified`（触发条件）
### 4.6 最小兼容后端的事件面
- 必发（S→C）：`session.created`（首事件，id 与 answer 一致，并回显 offer 的 `state_revision`/`history` 与 `window_index`，§4.3）、
  `computer.commands`、`tool.call`（若用工具，客户端只回失败）、`error`（建议）、`session.closed`（关闭时）。`confirmed`
- 必收并容忍（C→S）：`input.text.append`、`computer.command.results`、`tool.result.submit`、`telemetry.report`、`session.close`、
  `audio_clear`；其余（`input.append`、`client.error`、`computer.input.nack`、`memory.*`、`task.*`、`confirm.cancel`、`canvas.list`、`annotations.clear`）按需出现，可忽略未知 type。`confirmed`
- **客户端不会发 `computer.safety.*`**：这两个事件只有解码分支，没有发送调用（C 证据篇 confirmed 无发送点）。`confirmed`
## 5. computer.commands 命令与 safety/Guardian
### 5.1 信封与 Update
- 线格式：`{"type":"computer.commands","batch_seq":N,"updates":[Update,…]}`；解码只读 `type`、`batch_seq`（key 15，Int，必填）、
  `updates`（key 5，[Update]，必填），顶层无 `session`/`event_id` 要求。`Update` 字段（8 个，`0x140C2AF58`）：`op`、`command`、
  `preview`、`append`、`field`、`command_type`、`command_id`、`input_video_capture_ntp_ms`。`confirmed`
- Update 必填键（补证 §2 `confirmed`）：`op`（0=begin、1=delta、2=ready、3=cancelled）、`command`（完整命令对象，任何 op 缺即
  keyNotFound）、`command_id`、`input_video_capture_ntp_ms`（Int64，≤0 存 nil）；`ready` 不能只带 `command_id`。
- 状态机（补证 §2）：`begin`/`ready` 同路径（`ready` 额外查 Guardian 挂起槽，`begin` 不查）；`delta` 直接入队；`cancelled`
  仅在 `command_id` 匹配挂起 id 时 `Task.cancel()`；无 begin→ready 的 `command_id` 相等校验；重复 `command_id` 跳过。`confirmed`
- 语义仍 `unverified`：`ready` 的 `command` 与 `begin` 是否合并/差异及执行器取哪份；`preview`/`append`/`field`/`command_type`
  精确语义；`cancelled` 是否必回 `computer.command.results`。
### 5.2 batch_seq 与未闭合状态编辑
- `batch_seq` 期望初值 = **1**；每个 `computer.commands` 必须**严格等于**期望值，随后 +1（在遍历 updates 之前）；不等抛
  `Expected Skydive command batch <期望>, received <实收>.`（前缀 32 @`0x140AB9820`）；错误不重置，同批 `updates` 可多条；
  回绕陷阱 `BUG()`（无回绕）。`confirmed`（补证 §1）
- `Command inside an incomplete Skydive state edit.`（48 @`0x140AB9850`）由未完成的 `memory.update` 分块槽触发，**不是**
  begin→ready 的编辑状态（补证 §1）。`confirmed`
### 5.3 33 种 computer.<suffix> 命令
- `command.type` 必须以 `computer.` 开头；剥前缀后查 33 项表（`sub_1401B7EF0`，表头 `0x140C17210`），查不到抛
  `Unsupported Skydive command <type>`（前缀 28 @`0x140B352B0`）。`confirmed`
- 公共可选键：`drawing_id`、`style`（`Style` 键：`fill/stroke/color/width/text_style`，类型 `unverified`）。
- 常用参数类型：坐标对象 `{"absolute":UInt}` 或 `{"relative":Int}`（仅 move 的 x/y）；`Point` = `[Int,Int]`；字符串参数非空且无空白
  （`Invalid Skydive command argument.`）；`button` 为无空白字符串。`confirmed`
- 命令清单：`move click drag scroll press hold hotkey text sleep wait stop hangup release inspect box fill rect line platter`
  `circle arc polyline label canvas ink angle confirm confirm.cancel canvas.list annotations.clear task.activate task.dismiss task.finish`。
  **完整参数表、Ink 子结构与命令错误串见 [skydive-protocol-commands.md](skydive-protocol-commands.md)**。
### 5.4 computer.command.results
- 信封：`{"type":"computer.command.results","event_id":"<uuid>","results":[…]}`（构造 `sub_1404F0520`，发送 `sub_1404F3BF0`）。`confirmed`
- 元素键：`command_id`（必填）、`status`（必填）、`code?`、`timestamp`（整数微秒，自客户端单调起点）、`output?`；`held_modifiers` 在 results 信封顶层（元素级 `held_modifiers` 为我方 IDA 记法，`unverified`）。`confirmed`
- `status`：`succeeded`、`skipped`、`interrupted`、`failed`（失败带 `code`，如 `code:"execution_failed"`）；`skipped` + `code:"stale_context"` 表示输入上下文过期，会先攒在队列里，
  **攒到 32 个**再统一 flush（`sub_1404E3AB0` / `sub_1404EB650`）。`confirmed`
- `held_modifiers` 映射：`alt`→`option`、`right_alt`→`right_option`、`win`→`cmd`、`right_win`→`right_cmd`，其余原样（results 信封顶层字段；见 [freefall 子篇](skydive-protocol-freefall.md)）。`confirmed`
- `output`：0/1 为两种静态 output 对象、2 为无、其它为 `{"canvases":[…]}`；`outcome`/`explanation`/`error` 不属于 results 元素，
  而属于服务端事件（`computer.safety.finished` / `error`）。`confirmed`（键）/ `unverified`（各形态对应命令）
- 另一条客户端回执路径：`input.text.append` 的结果也以 `computer.command.results` 回报（`succeeded`/`skipped`+`stale_context`/`interrupted`）。
### 5.5 safety / Guardian 顺序规则
- `computer.safety.started`：`{type, check_id}`；`computer.safety.finished`：`{type, check_id, outcome, explanation?}`，
  `outcome` ∈ `allowed`/`blocked`/`cancelled`/`unavailable`；`explanation` 仅在 blocked 时解，长度 ≥513 丢弃为 nil。`confirmed`
- 顺序规则（`sub_140395420`，`confirmed` 除注明外）：
  1. **ready 之前必须已收完 started→finished(allowed)**：`ready` 进入时若未决检查槽非空（started 已收、finished 未收）→
     `The engine sent an action before Guardian cleared it.`（53 @`0x140AB98B0`）；`begin`/`delta` 不查该槽（补证 §2 `confirmed`）。
  2. **不得重叠检查**：safety.started 时未决槽已有值 → `The engine started overlapping Guardian checks.`（47 @`0x140AB9B20`）。
  3. **blocked 时 check_id 必须与挂起检查一致**：不一致 → `Guardian denied a different check.`（34 @`0x140AB9AA0`）。
  4. **allowed 后清挂起槽**并继续；**非 allowed** 走停止/阻断路径（`sub_1404EA560`），不执行该动作；cancelled/unavailable 是否与
     blocked 同路径 `unverified`。
  5. **单槽互斥**：同一时刻只允许一个未决检查；`check_id` 与 `command_id` 是两套独立 id，未发现直接比较/关联。
  6. 客户端不会自行发送 `computer.safety.*`；`confirm` 与 Guardian 未发现直接代码耦合（`unverified`）。
### 5.6 最小合法序列（JSON 草案）
> `batch_seq` 期望初值 = 1（补证 §1）；每条 Update 必带完整 `command`、`command_id`、`input_video_capture_ntp_ms`
> （补证 §2）；safety 必须先于 `ready`（§5.5）。`session.created` 等握手见 §4.3。

```json
{"type":"computer.safety.started","check_id":"chk-0001"}
{"type":"computer.safety.finished","check_id":"chk-0001","outcome":"allowed"}
{"type":"computer.commands","batch_seq":1,"updates":[{"op":"begin","command":{"type":"computer.move","x":{"absolute":100},"y":{"absolute":200}},"command_id":"cmd-0001","input_video_capture_ntp_ms":0}]}
{"type":"computer.commands","batch_seq":2,"updates":[{"op":"ready","command":{"type":"computer.move","x":{"absolute":100},"y":{"absolute":200}},"command_id":"cmd-0001","input_video_capture_ntp_ms":0}]}
```

- 之后客户端回 `computer.command.results`：`{"type":"computer.command.results","event_id":"<uuid>","results":[`
  `{"command_id":"cmd-0001","status":"succeeded","timestamp":<integer microseconds>}]}`（执行路径必回，重复/跳过路径可能不回，补证 §5）。
  需要用户确认时：`{"op":"ready","command":{"type":"computer.confirm","at":[100.0,200.0],"ms":5000.0,"action":"click"},`
  `"command_id":"cmd-0001","input_video_capture_ntp_ms":0}`；`confirm` 的 at/ms/action 校验 `confirmed`，`confirm.cancel` 为独立命令。
## 6. 模型能力需求与 Skydive 功能页设计
### 6.1 模型角色清单
| 角色 | 输入 | 输出 | 状态 / 证据 |
|---|---|---|---|
| 主控视觉操控模型（engine） | 视频轨 `screen` + 音频轨 `audio` + 事件历史（输入/结果/安全请求/历史） | `computer.commands`、`computer.label.updated`、`computer.inspect.started`、`computer.safety.finished`、`memory.*`、`task.*`、历史条目 | `confirmed`（角色/通道）；需视频+音频输入 |
| 语音识别（ASR） | 音频轨 PCM（48 kHz 单声道 s16le / Opus） | 文本转写（服务端内部） | `unverified`：客户端无转写事件，是否回传未证实 |
| 语音合成（TTS） | — | — | **不存在**（`confirmed` 无承载）；替换后端无需 TTS |
| 安全审查 Guardian | 动作/屏幕/上下文（由服务端组装） | `computer.safety.started/finished`（`allowed`/`blocked`/`cancelled`/`unavailable` + `explanation`） | `confirmed`（服务端判定、客户端强制执行） |
| 会话启动设置 / 模型目录 / 速度 | 账户/版本/语言/CODEX_HOME（`sub_1400AEF50` 构造 JSON + SHA-256） | `SessionModelCatalog`、`ModelSpeedOptions{Option{label,caption,model}}` | `confirmed` 结构；端点路径 `unverified` |
| 用量 / 计费 | 账户/会话 | `wham/usage`、`ces/v1/rgstr`、feedback、`tbo/primary`；`blocked_model_slug` 属 usage 字段 | `confirmed`（端点串） |

- 任务/记忆/标题/摘要辅助（`Shorten the spoken request summary to at most 512 UTF-8 bytes.`、`<task_notes task_id=...>` 等）
  更像同一主控模型的对话轮次（`unverified`）。
### 6.2 reasoning、速度与 blocked_model_slug
- `reasoning_effort` 是任务提交/信令 `computer` 字典里的线字段（`sub_140890960`），所属事件精确 type 与方向 `unverified`；
  `skydive.reasoning` 是本地偏好（9 档：`none/xlow/low/medium/high/xhigh/2xhigh/3xhigh/max`），`skydive.showReasoningEffort` 控制显示。`confirmed`
- 速度档：`deliberate | balanced | fast`；速度选项带 `model` slug，随任务提交发送；`skydive.modelSpeed` 本地偏好；
  `supports_model_speed` 来自 `ab.chatgpt.com` Statsig。`confirmed`
- `blocked_model_slug` 属 usage 接口（`wham/usage`），不是 v1 事件字段；模型不可用/忙时客户端有 `model_unavailable`、
  `model_busy`、`This Skydive model is unavailable`、`This request is too long for the model. Shorten it and submit again.`、
  `switchModelAndRetry`、`retryingModelSpeed`。`confirmed`
### 6.3 Codexs「Skydive」功能页设计（历史草案；现行实现见 `docs/specs/skydive-native-backend.md`）
- 定位：与现有「模型与接口」页的 `skydive` 块并列/合并，从「只填转发地址」升级为「Skydive 后端能力配置」。
- 区块与字段：
  - **主控模型**：接口地址、密钥、模型 slug、是否支持视觉输入（必填能力）、是否支持音频输入（原生音频 or 需 ASR）；说明「主控必须能接收视频帧 + 音频/转写，输出 `computer.commands` 命令」。
  - **语音识别模型（可选）**：接口地址、密钥、模型（默认 `/v1/audio/transcriptions` 风格）；标注 `unverified`：协议未证实服务端是否回传转写文本；未配置且主控不支持音频时给出显式告警。
  - **安全审查 Guardian 模型**：复用主控（默认）/ 独立接口地址 + 密钥 + 模型；审查策略（允许/阻断/取消/不可用）、`explanation` 上限 512 字符；说明客户端强校验 `started→finished` 顺序，Guardian 失败应按 `unavailable` 处理。
  - **默认思考强度**：9 档（`none`…`max`），对应 `reasoning_effort` / `skydive.reasoning`。**默认速度**：`deliberate` / `balanced` / `fast`。
  - **模型目录与用量**：目录端点（startup settings，路径 `unverified`，可先用静态目录兜底）、用量端点（`wham/usage`，
    展示 `blocked_model_slug` 原因）；缓存形态参考 `skydive.startupModels` = `{profile, fetched, models}`。
  - **能力说明（只读）**：无 TTS；`tool.call` 客户端不执行；服务端→客户端只有数据通道 JSON 事件。
### 6.4 与标准 OpenAI 兼容 API 的映射思路
| 协议环节 | 标准 OpenAI 兼容映射 | 备注 / 缺口 |
|---|---|---|
| 信令 `POST /realtime/sd` | 不映射到标准 API；由 Codexs 原生 handler 或独立 skydive 服务实现 | 需 SDP answer、`session.id`、≤1 MiB、候选 IP 过滤 |
| 主控代理循环 | 每轮：视频帧（JPEG/PNG data URL）+ 音频/转写 + 事件历史 → `POST {base}/v1/chat/completions`（或 `/v1/responses`），要求模型输出结构化 JSON 命令 | 需自己维护历史、采样（首帧 + ≤1 帧/秒）、重试 |
| 视频轨 `screen` | 服务端解码 H.264 → 抽帧 → 作为 `image_url` 输入 | 需 Rust WebRTC + H.264 解码栈；标准 API 无轨概念 |
| 音频轨 `audio` | 模型支持 `input_audio` 时直接送 PCM/WAV；否则调 `POST {base}/v1/audio/transcriptions`（ASR 角色）→ 文本 | ASR 为可选角色，是否回传转写 `unverified` |
| Guardian | 单独一次模型调用（同主控或小模型），输出 `allowed`/`blocked`/`cancelled`/`unavailable` + `explanation` | 必须在 `computer.commands` 的 `ready` 之前发 `started→finished` |
| `computer.commands` / `results` | 模型输出 → 解析为 33 种 `computer.*` 命令 → `begin`/`ready`；`results` 回填下一轮上下文 | `batch_seq` 严格 +1；`stale_context` 攒 32 条 flush |
| 启动设置 / 模型目录 | 目录端点（`SessionModelCatalog` + `ModelSpeedOptions`） | 路径/响应 schema `unverified`，可静态兜底 |
| 用量 / 计费 | `/backend-api/wham/usage`（Codexs 现有 `wham_usage` 或代理） | `blocked_model_slug` 属 usage 字段 |
| TTS | 无映射 | 协议无服务端语音承载（`confirmed`） |
## 7. 可行性与风险
### 7.1 需要实现的组件
| 组件 | 要求 | 现状 / 缺口 |
|---|---|---|
| `/realtime/sd` 信令 handler | 解析请求体与限额；生成 `session.id` + SDP answer；201 ≤1 MiB；错误码/重试语义；不跟随重定向 | 现有 `skydive_proxy` 只原样转发；原生 handler 或代理到外部 skydive 服务 |
| Rust WebRTC 栈 | DTLS/SCTP 数据通道（label 空串）、host-only ICE、接收 H.264 视频轨 `screen` 与 Opus 音频轨 `audio` | 仓库内尚无 WebRTC/媒体解码依赖；需选型（如 webrtc-rs 或 libwebrtc 绑定，未验证） |
| H.264 / Opus 解码 | H.264 抽帧（首帧 + ≤1 帧/秒）、Opus→PCM（48 kHz 单声道） | 与背压上限（32 MiB / 1799 帧；30 s / 8 MiB 音频）配合 |
| 代理循环与状态机 | 收 `input.text.append`/`computer.command.results`/`telemetry.report`；发 `computer.commands`/`safety.*`/`input.accepted`/`session.closed`；`batch_seq` 严格递增 | 需实现 33 种命令生成、`stale_context` 32 条 flush、`tool.call` 失败回执容忍 |
| 模型适配 | 主控（视频+音频）、Guardian、ASR（可选）、启动设置/模型目录、用量/计费 | 标准 OpenAI 兼容 API 无 WebRTC/命令语义，需兼容层自行翻译 |
| 安全与合规 | 服务端 Guardian 判定；blocked 后停止任务；隐私披露与本地同意 | 客户端强校验 safety 顺序；`blocked` 时 `check_id` 必须匹配 |
### 7.2 限制与风险
- **客户端版本漂移**：`OAI-Client-Version: 26.1221.1797907610`、UA 格式、事件目录、校验规则与命令表可能随版本变化；
  需版本探测/适配层，并以真实客户端联调为准。
- **大小与数量硬限制**：body 10 MiB、session 8 MiB、snapshot 7 MiB、answer 1 MiB、通道事件 65,536 字节、应用上下文 32,768 字节、
  视频队列 32 MiB/1799 帧、麦克风 30 s、音频缓冲 8 MiB、`input` ≤8 条且总长 ≤2048。
- **无 TTS**：不能向客户端推送语音；模型语音输出无处承载（`confirmed`）。
- **`tool.call` 不执行**：客户端对任何 `tool.call` 只回 `status:"failed", output:"Tool not declared by Skydive."`；
  后端不要依赖工具调用做本地能力，应改用 `computer.commands`。
- **Guardian 顺序强校验**：`ready` 前必须 `started→finished(allowed)`；重叠检查、blocked 时 `check_id` 不符都会报错；
  单槽互斥；`check_id` 与 `command_id` 无直接关联（不能靠 id 绑定）。
- **settings 端点路径未验证**：`SessionModelCatalog`/`SessionStartupSettings` 的具体 HTTP 路径/方法/响应 schema `unverified`；
  可能需要抓包或继续逆向才能接真实模型目录。
- **媒体与通道细节未联调**：通道 label `""`、`negotiated=true`、id 0、reliable 已确认（补证 §3）；`ordered` 字段名、codec/transport
  接受条件 `unverified`；仅 host 候选是“未发现 STUN/TURN 配置”的推断。
- **模型能力门槛**：主控需视频+音频输入；标准 OpenAI 兼容模型可能只支持文本/图像，需要帧采样 + ASR 降级，延迟与成本上升。
- **逆向证据边界**：只读逆向、未在真实会话上联调；部分地址/字段来自 Hex-Rays 反编译与字符串换算，见 §8。
## 8. 边界与未验证项
### 8.1 逆向边界
- 只读逆向：未改产品代码、未改 `data/`、未启停服务、未在真实 Skydive 会话上联调（未抓包、未真实连接 OpenAI 后端）。
- 工具切换说明：REA 本客户端未刷新出 `search_strings`，且 `open_binary` 报 `capability_unavailable`（ambiguous: ghidra, ida），
  未提供复用已分析 `.i64` 的路径；改用 IDA 9.4 无头批处理（`agentA`/`agentB` 副本库，母本 `master/Skydive.pristine.i64` 未动）
  与 Python（SkydiveRTC.dll 用 pefile+capstone；REA 共享引擎被 Skydive.exe 占用）。
- 地址约定：Skydive.exe 基址 `0x140000000`，SkydiveRTC.dll 基址 `0x180000000`；Swift 长字符串真实文本 = 代码指针 +0x20。
### 8.2 未验证清单汇总
- **信令（A）**：ErrorResponse 嵌套 `error` 的 3 个字段名；`skydive_rtc_create_v5` 内部 RTCConfiguration 逐指令核对；
  `reserving`→`instant_connection` 映射与语义；STUN 拒绝条件里闭包与 Timing Int 含义；预约失败是否全类型回退；
  `sub_1408AA8A0` 返回值 1、`sub_1408AD260` 谓词语义；async 续体精确状态迁移；`Skydive tasks and files…7 MiB` 引用点上下文。
- **传输（A/D）**：通道 label `""`、`negotiated=true`、id 0、reliable 已确认（补证 §3）；仍 `unverified`：`ordered` 字段名
  （`+0x01=1` 为字节事实）、是否只接受特定 codec/transport、仅 host 候选（推断）、create_v5 回调 5（cb5）语义。
- **数据通道（B）**：`SkydiveEvents/1` 是否被服务端校验；`client.error` 第 3 键名；`input.append.input` 内部结构；
  `input.text.append.source` 其它取值；`computer.input.nack` payload 全集；`memory.*` 字段级映射；
  `task.*`/`confirm.cancel`/`canvas.list`/`annotations.clear` 字段与方向；`input.accepted` 不回执超时值；错误码逐项归属；
  历史块 binary 消息对端承载形态。（`computer.inspect.started` 键名 `input_video_capture_ntp_ms`、`source="typed"` 已确认，补证 §4）
- **命令与 safety（C）**：`ready` 的 `command` 与 `begin` 是否合并/差异；`cancelled` 是否必回 results；`input_video_capture_ntp_ms`
  新鲜度检查规则；`delivery` 1 与 2 的差别、`0` 的超时时长；`output` 三种形态对应命令；status 的 v99 映射条件；
  cancelled/unavailable 后续动作；两条模型提示文本的触发条件；Ink.CodingKeys 键 2/3/4/6 键名；Style 字段类型；
  telemetry.report 载荷结构；confirm 与 Guardian 隐藏耦合。（`batch_seq` 初值 1、Update 必填键与状态机已确认，补证 §1/§2）
- **模型与媒体（D）**：`reasoning_effort` 所属事件确切 type 与方向；startup settings 具体 HTTP 路径/方法/响应 schema；
  `SessionModelRoute`/`ModelSpeedSelection` 字段与语义；`the local computer` 确切语义；服务端是否回传 ASR 转写、推理文本是否实时流式；
  `modelHotkey` 未找到；`audio_clear` 触发 UI 场景；WASAPI loopback 是否混入上行音频。
- **设置/用量端点**：模型目录端点路径 `unverified`；`wham/usage` 的 `blocked_model_slug` 已确认属 usage 字段。
### 8.3 复现材料
- IDA 库副本：`agentA/Skydive.exe.i64`、`agentB/Skydive.exe.i64`、`agentB/dll/`；脚本 `agentA/run_re.sh`、`dump.sh`、
  `re_helper.py`、`agentB/ida.py`、`agentB/re2.py`；产物 `dec_*.txt`、`scanstr_*.txt`、`strtable.txt`；证据篇见页首。
