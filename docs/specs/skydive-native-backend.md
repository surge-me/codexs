# Skydive 原生后端规格（skydive-v1 · Codexs 本地终结）
> 现行结论：本页记录 Skydive 原生后端（`skydive.mode = "native"`）实现口径；2026-12-29 起按 273 方案重做为「planner + 执行器」两层，285–288 起 planner 照 freefall 移植（§4.4、§5.4）。
> 协议调研结论与未验证清单见同目录协议调研篇，证据见 `docs/evidence/skydive/`；状态词：`confirmed` = 代码、测试或实测读数可复核；`unverified` = 未在真实 Skydive.exe 会话上联调或证据未落盘。
> 证据：`docs/evidence/skydive/2026-12-26-233-rust-webrtc-spike.md`（webrtc-rs/opus/openh264）；补证：`docs/evidence/skydive/2026-12-26-233-implementation-details.md`（batch_seq、Update 字段、通道 label 等）。
> 修订记录：2026-12-26 初版（233 轮，`exec-docs233`）；同日补证回填（233 轮，`exec-docs233b`）；同日复核修复同步（233 轮，`exec-fix233`）；2026-12-28 模型 `say` 改以 `computer.ink` `text1` 屏幕文字送达（`computer.label` 被客户端拒绝，252 轮，`exec-252`）；
> 2026-12-29 274/275/276 轮（`exec-274`/`exec-275`/`exec-276`）planner 两层与控制层世代门、执行器提示词/`report`/参数摘要/去重、Guardian 默认 off、默认值调整与页面 Planner 卡。
## 1. 配置（`SkydiveConfig`）
- 位置：`crates/codexs-core/src/skydive_config.rs`（734 行）+ `crates/codexs-core/src/skydive_planner_config.rs`（645 行，planner 配置拆出）
  + `crates/codexs-core/src/skydive_provider.rs`（147 行，provider 地址解析）；读写 `data/fake_services.json` 的 `skydive` 块，不发网络请求。`confirmed`
- 两种模式：`native`（默认）由 Codexs 本地终结；`proxy` 原样转发外部 skydive-v1 服务。仅 `mode == "native"`（`is_native()` 忽略大小写与首尾空白）走原生分支；其它值（含拼错）均走 `proxy` 转发。`confirmed`
- 读取：`from_services()` 缺块回落默认（`native`）；`from_value()` 类型不符的字段回落默认值（`mode` 缺省/类型不符回落 `proxy` 兼容旧转发配置），未知键忽略；`mode` 读取时去空白转小写。`confirmed`
- 规范化：`trimmed()` 去首尾空白、枚举转小写、空枚举回落默认（`mode` 空值回落 `proxy`）、`base_url` 去尾 `/`；非法枚举保留小写原值供 `problems()` 报错。`confirmed`
| 字段 | 类型 / 取值 | 默认 | 说明 |
|---|---|---|---|
| `mode` | 字符串：`proxy` / `native` | `native` | 运行模式；仅 `native` 走原生后端（缺块默认 native，已有块缺 mode 回落 proxy） |
| `base_url` | 字符串 | `""` | proxy = 转发目标；native = 主控模型 OpenAI 兼容地址 |
| `api_key` | 字符串 | `""` | 非空时带 `Authorization: Bearer` |
| `model` | 字符串 | `""` | proxy = `X-Skydive-Model`；native = 主控模型名 |
| `vision` | 布尔 | `true` | 主控是否接收屏幕 JPEG 帧 |
| `audio` | 字符串：`asr` / `native` / `none` | `asr` | asr = 先转写；native = WAV 直接送主控；none = 忽略音频 |
| `asr` | 对象：`base_url` / `api_key` / `model` | 空端点 | `audio=asr` 时调 `/v1/audio/transcriptions` |
| `guardian` | 对象：`mode` / `base_url` / `api_key` / `model` | `mode=off` | `main` 复用主控；`separate` 用独立端点；`off` 默认关闭（不调模型直接 allowed） |
| `planner` | 对象：`enabled` / `mode` / `tools` / `model` / `interval_seconds` / `review_on_report` / `reasoning_effort` / `service_tier` / `instructions` / `brief` | `enabled=false`、`mode=step`、`tools=full`、`model=""`（跟随本机 Codex 配置）、间隔 `15`、报告触发 `true`、`reasoning_effort=low`、其余空 | 默认关闭；`mode` step/continuous、`tools` limited/full；`model` 留空 = 跟随本机 Codex 配置（Limited 空回落 `gpt-6.3-astra`）；`service_tier` `fast` 请求时发 `priority`、`default`/空不发；旧 `mode on/off` 兼容为 `enabled`（`on`→true），旧 `base_url`/`api_key` 不读 |
| `reasoning_effort` | 9 档：`none` `xlow` `low` `medium` `high` `xhigh` `2xhigh` `3xhigh` `max` | `low` | 写系统提示词，并映射为顶层 `reasoning_effort` 随主控请求发送（§5.1）；planner 用独立 `planner.reasoning_effort`（§5.4） |
| `speed` | 3 档：`deliberate` / `balanced` / `fast` | `balanced` | 仅写入系统提示词当前默认档位 |
| `frame_interval_ms` | 整数 200–10000 | `200` | 抽帧间隔（毫秒） |
| `max_frames` | 整数 1–32 | `1` | 每轮最多送帧数（默认只送最新帧） |
### `problems()` 规则
- `proxy` 模式直接返回空（不校验任何字段）。`confirmed`
- `native` 模式先经 `trimmed()` 再逐项检查，以下任一成立即产出一条问题：`confirmed`
  1. `base_url` 为空；`model` 为空。
  2. `audio` 不在 `asr` / `native` / `none`。
  3. `audio == "asr"` 且 `asr.base_url` 或 `asr.model` 为空（`api_key` 不要求）。
  4. `guardian.mode` 不在 `main` / `separate` / `off`；`guardian.mode == "separate"` 且 `guardian.base_url` 或 `guardian.model` 为空。
  5. mode 非 step/continuous、`tools` 非 limited/full、`interval_seconds` 非 5..=3600、`model` 非空时超 128/含空白控制字符、`reasoning_effort` 非 `[a-z_]{1,32}`、`service_tier` 非空须同格式、`instructions`/`brief` 超 2000 字。
  6. `reasoning_effort` 不在 9 档；`speed` 不在 3 档；`frame_interval_ms` 不在 200..=10000；`max_frames` 为 0 或大于 32。
- `vision` 与各 `api_key` 不做必填校验；默认值调整：274/276 `max_frames` 8→1、`frame_interval_ms` 1000→200、`guardian.mode` main→off；300 `mode` native、`reasoning_effort` low。`confirmed`
- 写回：`apply_to_map()` 只覆盖已知键，保留 `skydive` 块内未知键、`asr`/`guardian`/`planner` 嵌套未知键以及文件其它块。`confirmed`
## 2. 信令 `POST /realtime/sd`
- 路由：`config/routes.toml` 的 `skydive_realtime`（host `chatgpt.com`，method `*`，path `/realtime/sd`，handler `skydive_proxy`）。`confirmed`
- 分支：`crates/codexs-server/src/service_proxy.rs::skydive_proxy` 先读 `SkydiveConfig::from_services(...).is_native()`；
  为真调用 `skydive::handle_signaling`（`crates/codexs-server/src/skydive/signaling.rs`），否则原样转发（见 §2.4）。`confirmed`
### 2.1 原生分支校验顺序
1. 取 `trimmed()` 配置并调 `problems()`；非空 → `HandlerError` 503（`codexs.handler_error`，detail 含「Skydive 原生后端配置不完整：…」）。`confirmed`
2. 请求体 > 10 MiB（10,485,760 字节）→ 413，原始错误体 `{"error":{"message":"The Skydive offer exceeds the 10 MiB limit."}}`。`confirmed`
   - 路由读取上限：`router::body_limit` 对 host `chatgpt.com` 的 `/realtime/sd`（method `*`）用 12 MiB（`SKYDIVE_OFFER_READ_LIMIT`，
     给 handler 留 10–12 MiB 余量），其余 4 MiB（`MAX_BODY_BYTES`）；4–10 MiB 可到 handler，>10–12 MiB 由 handler 回 413，>12 MiB 由 router 回 413 `codexs.handler_error`。`confirmed`
3. 非合法 JSON → 400 `The Skydive offer body is not valid JSON.`；顶层非对象 → 400。`confirmed`
4. `session` 缺失/非对象 → 400；`session` 序列化 >8 MiB → 413、`state_snapshot` 序列化 >7 MiB → 400（错误串见 §2.3）；`session.type != "skydive"` → 400；`session.computer` 缺失/非对象 → 400。`confirmed`
5. `transport` 缺失或非对象 → 400；`transport.type != "webrtc"` → 400；`transport.sdp` 缺失或空串 → 400。`confirmed`
6. `session.input` 校验见 §2.2。`confirmed`
7. 生成会话 ID：`sd-` + 16 字节随机数的小写十六进制（共 35 字符，形如 `sd-<32hex>`）；失败 → 500。`confirmed`
8. `transport::accept_offer(sdp)` 失败 → 500（detail 含「Skydive WebRTC offer 处理失败：…」）。`confirmed`
9. 成功 → 201 `{"session":{"id":"sd-<32hex>"},"transport":{"type":"webrtc","sdp":<answer>}}`，`Content-Type: application/json`。`confirmed`
- 400/413 响应体 `{"error":{"message":"…"}}`（非统一 `codexs.handler_error` 形状）；503/500 走统一错误体；201 前以 `tokio::spawn(session::run(...))` 启动会话任务，answer >1 MiB（1,048,576 字节）在 `accept_offer` 报错 → 500。`confirmed`
### 2.2 `session.input` 规则
- 缺省或 `null` → 初始请求为空串；非数组 → 400；数组长度 > 8 → 400。`confirmed`
- 每项必须是对象；`content` 缺省/`null` 视为空文本，存在则必须是对象或数组；对象取 `content.text`（缺省/`null` 空串、存在须字符串）；
  数组取首个 `type=="input_text"` 且 `text` 为字符串的项，无则空串；元素非对象或 `text` 非字符串报错；`text:null` 视为缺省；细节见 [freefall 子篇](skydive-protocol-freefall.md)。`confirmed`
- 每条 `content.text` 按 UTF-8 字节数 ≤ 2048（逐项检查，不是整组总长）；只取首项（下标 0）的 `text` 作为初始请求，其余项只做校验。`confirmed`
- `session.computer` 只校验是对象，内部字段（`platform`、`reasoning_effort` 等）不解析；`history` 与 `state_snapshot.revision` 只用于
  `session.created` 回显（§4.1）；`session.context`（字符串）经 `parse_screen` 解析 `Screen <宽>×<高>`（乘号接受 `x`/`X`，数值 1..=16384），
  失败时兜底 `controlling a <宽>x<高>`（`x`/`X`/`×`，同数值范围），缺失/不符回落 `DEFAULT_SCREEN_SIZE`（1024×576）；`parse_inspect` 解析 `inspect <宽>×<高>`
  （客户端自用 inspect 图尺寸，仅日志对照；送检帧尺寸以解码帧为准，真机 1024×576 = Screen ≠ inspect 1504×846）；其余字段忽略。`confirmed`
### 2.3 状态码汇总
| 条件 | 状态 | 响应 |
|---|---|---|
| native 配置 `problems()` 非空 | 503 | `codexs.handler_error`，detail 含「Skydive 原生后端配置不完整」 |
| 请求体 > 10 MiB | 413 | `{"error":{"message":"The Skydive offer exceeds the 10 MiB limit."}}`（路由读取上限 12 MiB；>12 MiB 由 router 回 413 `codexs.handler_error`） |
| `session` 序列化 > 8 MiB / `state_snapshot` 序列化 > 7 MiB | 413 / 400 | `{"error":{"message":"The Skydive session exceeds the 8 MiB limit."}}` / `{"error":{"message":"The Skydive task snapshot exceeds the 7 MiB limit."}}` |
| JSON 非法 / 字段缺失 / 类型不符 / input 超限 | 400 | `{"error":{"message":"…"}}` |
| 会话 ID 生成失败 / offer SDP 处理失败 | 500 | `codexs.handler_error` |
| 成功 | 201 | `{"session":{"id":"sd-<32hex>"},"transport":{"type":"webrtc","sdp":"…"}}` |
### 2.4 `proxy` 分支（保留）
- 原样转发到 `{skydive.base_url}{path}`（`config/routes.toml` 的 `/realtime/sd`）；透传请求 `Content-Type` / `Accept`、请求体与 query；`api_key` 非空带 `Authorization: Bearer`；`model` 非空带 `X-Skydive-Model`。`confirmed`
- `base_url` 留空 → 503 `codexs.handler_error`（detail 含「Skydive 接口未配置」，文案提示去「Skydive」页填写或改为「Codexs 原生后端」）。`confirmed`
- 上游非 2xx 原样透传状态、响应体与 `Content-Type`；上游 `cf-mitigated` 原样加入 `extra_headers`（缺了不补）；连接失败 → 502 `codexs.handler_error`；超时 120 秒。`confirmed`
## 3. 传输与媒体
### 3.1 WebRTC（webrtc-rs 0.17.5）
- 依赖：`webrtc = "=0.17.5"`（默认特性为空集，DTLS 走 rustls + ring）、`opus 0.4.0`、`openh264 0.9.10`、`image 0.25`（`jpeg`）。`confirmed`
- 构造：`MediaEngine::register_default_codecs()`（含 H.264 与 Opus）、`SettingEngine::set_include_loopback_candidate(true)`、
  `set_sctp_max_message_size_can_receive(256 KiB)`（超 65,536 字节入站事件仍能到达 `parse_client_event` 记 `too_large` 忽略，不关通道）、默认拦截器；`RTCConfiguration.ice_servers` 为空 → 仅 host 候选（含回环候选），无 STUN/TURN。`confirmed`
- 手工信令：`set_remote_description(offer)` → `create_answer(None)` → `gathering_complete_promise()` → `set_local_description(answer)` →
  等收集完成（上限 10 秒）→ 取 `local_description().sdp`；answer ≤ 1 MiB。`confirmed`
- 数据通道：客户端以 `negotiated=true`、id 0、label `""`、protocol `""`、ordered/reliable（无部分可靠性）预建，不做 DCEP；
  服务端在 `create_answer` 前用相同参数 `create_data_channel("", ordered=true, negotiated=0)` 配对（补证 §3 `confirmed`）；等待通道打开 15 秒，超时记日志并关闭连接。`confirmed`
- 媒体轨（客户端→服务端，单向）：`on_track` 按轨类型把 RTP payload 交给 `MediaStore`；视频轨 `screen` → H.264；音频只收主轨：`audio` 恒收、含 `system`（大小写不敏感）忽略并记日志、其它未知 id 仅首条接收（`compare_exchange`）之后忽略；其它轨忽略；服务端不发送媒体轨。`confirmed`
- 抓拍时钟（`capture.rs`，252 轮）：`CaptureClockBuilder` 作为 `Interceptor` 挂在默认拦截器之后，`RTCPReader::read`里 downcast `SenderReport` → `CaptureClock::on_sender_report(ssrc, ntp_time, rtp_time)`；视频轨 `on_track` 先
  `set_video_ssrc(track.ssrc())`，已知视频 SSRC 时忽略其它 SSRC 的 SR（音频轨 48 kHz 时钟不覆盖视频 90 kHz 映射，复核 F1）；`on_video_rtp(rtp_ts)`记录最新视频 RTP 时间戳（同帧多分片只计一帧）。webrtc-rs 不会自动消费接收端 RTCP，`on_track` 为每条轨
  `tokio::spawn` 循环 `receiver.read_rtcp()`（空批或出错退出），否则拦截器链不被驱动（实测 `rtcp_reads=0`、`sr=0`）。`confirmed`
- 换算 `map_rtp_to_ntp_ms`：`ntp_raw*1000/2^32 + delta*1000/90000`（i128；`delta = rtp_ts - sr.rtp_ts` 按 i32 回绕），
  四舍五入到毫秒 = 候选基准 base。真机 12-28 的 13 个含命令会话（SR 小数 0.25–0.92，另 12-27 0.17 气泡会话）实测：Picture ID ∈ {base, base+1}（相位逐会话不同：0.17/0.25/0.61/0.92 两态混现，0.37 以 base+1 为主，0.68/0.80 以 base 为主；base+2 从未命中）；单候选
  （round 或 ceil）必有一类会话大面积 `skipped [stale_context]`（02:01 会话 57/64 条动作、02:34 会话 53/102、02:41 会话 76/110 有回执动作）。所有命令统一发候选对 `[base, base+1]`（`capture_candidates`；相邻 Picture 间隔 16–17ms，至多命中一条）。`confirmed`
- 诊断：`transport.rs` 记前 4 个视频 RTP 包（`ts/arr_ntp_ms/ext_profile/ext`）与入站 RTCP 摘要，`session.rs` 汇总日志带
  `rtp_frames/sr/rtp_probe/rtcp_reads/rtcp_packets/rtcp_probe`；通道 15 秒未打开时记 `data_channel_open_timeout` 并带 `pc/ice/signaling/dtls/sctp` 状态。`confirmed`
- 解码线程化：每条视频/音频轨各起一个专用 `std::thread`，经 `std::sync::mpsc::sync_channel`（视频 256、音频 1024）接收 RTP payload；tokio 读循环只做 `try_send`，队列满则丢弃并计入 `MediaStore::dropped_packets()`，读循环结束 drop 发送端使线程退出。`confirmed`
- PeerConnection 进入 `Failed` / `Closed` / `Disconnected` 时通知会话结束。`confirmed`
### 3.2 媒体处理（`media.rs`）
- 视频：`H264Packet::depacketize` 解包为 Annex-B（单 NAL / STAP-A / FU-A；STAP-A 先做长度前缀预检，畸形计入错误）；`openh264` 解码 YUV → RGB8 → JPEG（质量 85，275 轮由 80 上调），存入环形缓冲，最多保留最近 64 帧；解包/解码/编码错误只计数不 panic。`confirmed`
- FU-A 累计上限：未出帧分片累计字节 > 4 MiB（`MAX_FUA_PENDING_BYTES`）时重建 `H264Packet`、`decode_errors += 1` 并清零累计；出帧时清零。`confirmed`
- 音频：`OpusPacket::depacketize` 透传后交 libopus 解码为 48 kHz 单声道 s16le PCM，追加到 30 秒缓冲（1,440,000 样本；超限丢最旧）；解码后送 `VoiceDetector` 做句尾检测（§5.2）。`confirmed`
- 分锁与统计：`MediaStore` 拆为 `video: Mutex<VideoState>` 与 `audio: Mutex<AudioState>`（视频解码/JPEG 与音频Opus 解码不再互斥），`frames_decoded`/`decode_errors`/`dropped_packets` 用原子计数；公开方法签名不变。`confirmed`
- `take_audio_wav()`：缓冲不足 4,800 样本（100 ms）返回 `None` 且保留缓冲；足够则取空并包成 44 字节 RIFF/WAVE 头 + s16le 数据；重置句内 VAD。`confirmed`
- `clear_audio()` 清空 PCM 并重置 VAD（含噪声底）；`sample_frames(interval_ms, max)`：帧数 ≤ `max` 时全部返回；否则从最新帧向前按`interval_ms` 间隔取至多 `max` 帧后反转（最新帧总在末尾）；`max_frames=1`（默认）即取最新 1 帧。`confirmed`
- 统计读数：`frames_decoded`、`frames_stored`（≤64）、`audio_samples`（≤1,440,000）、`audio_packets`（累计解码 Opus 包）、`voice_utterances`（VAD 句数）、`decode_errors`。`confirmed`
- 帧新鲜度（305）：`MediaStore` 记录最近一次视频帧解码时刻，`frame_fresh(max_age)` 在无帧或超过 max_age 时为假；`executor` 以 2 秒窗口判 `fresh_epoch() == Some(0)`（捕获代次恒 0，照 freefall `Freshness`），`next_sample` epoch 恒 0。`confirmed`
| 常量 | 值 | 位置 / 说明 |
|---|---|---|
| `MAX_OFFER_BYTES` | 10 MiB（10,485,760） | `signaling.rs` 请求体上限 |
| `MAX_SESSION_BYTES` / `MAX_SNAPSHOT_BYTES` | 8 MiB（8,388,608）/ 7 MiB（7,340,032） | `signaling.rs` session 序列化 >8 MiB → 413 / `state_snapshot` 序列化 >7 MiB → 400 |
| `SKYDIVE_OFFER_READ_LIMIT` | 12 MiB（12,582,912） | `router.rs` `/realtime/sd` 路由读取上限（其余 4 MiB） |
| `MAX_ANSWER_BYTES` | 1 MiB（1,048,576） | `transport.rs` answer 上限 |
| `SCTP_MAX_MESSAGE_SIZE_CAN_RECEIVE` | 256 KiB | `transport.rs` 入站数据通道消息上限 |
| `RTP_CLOCK_HZ` | 90,000 | `capture.rs` 视频 RTP 时钟频率（抓拍时钟换算） |
| `CAPTURE_WAIT` / `CAPTURE_POLL` | 200 ms / 4 ms | `agent.rs` 等下一帧抓拍（`input_video_capture_ntp_ms` 严格递增）上限 / 轮询间隔 |
| `RTP_PROBE_LIMIT` / `PROBE_LIMIT` | 4 / 4 | `transport.rs` 视频 RTP 包诊断摘要 / `capture.rs` RTCP 包诊断摘要条数上限 |
| `NTP_UNIX_EPOCH_OFFSET_MS` | 2,208,988,800,000 | `transport.rs` NTP 纪元（1900）到 Unix 纪元（1970）的毫秒差（诊断到达时刻） |
| `VIDEO_PAYLOAD_CAP` / `AUDIO_PAYLOAD_CAP` | 256 / 1024 | `transport.rs` 专用解码线程有界队列容量 |
| `MAX_FUA_PENDING_BYTES` | 4 MiB | `media.rs` FU-A 未出帧累计上限 |
| `VOICE_*`（`media.rs`） | 起音 60ms / 句尾静音 1200ms / 预卷 300ms / 句尾保留 200ms / 单句 20s / RMS 下限 350 | `media.rs` 语音活动检测（§5.2；275 轮句尾 600ms→1200ms） |
| `SEND_TIMEOUT` | 10 秒 | `session.rs` 数据通道发送超时 |
| `OVERFLOW_CAP` | 256 条 | `session.rs` overflow 与单次结果上限 |
| `MAX_INPUT_ITEMS` / `MAX_INPUT_TEXT_BYTES` | 8 条 / 2048 字节 | `signaling.rs` `session.input` 限制 |
| `MAX_EVENT_BYTES` | 65,536 字节 | `events.rs` 数据通道单事件上限 |
| `CACHE_EXPIRES_TTL_SECS` / `CACHE_EXPIRES_HEADER` | 300 秒 / `OpenAI-Cache-Expires-At` | `signaling.rs` 201 头名与有效期 |
| `DEFAULT_SCREEN_SIZE` | (1024, 576) | `commands.rs` 模型坐标空间默认尺寸（offer `context` 缺失/解析失败时） |
| `REPLY_BUBBLE_MAX_CHARS` | 600 字符 | `commands.rs` 回复气泡文字上限（超出截断并以 `…` 结尾） |
| `REPLY_BUBBLE_CHAR_WIDTH` / `REPLY_BUBBLE_MARGIN` / `REPLY_BUBBLE_TOP_DIVISOR` / `INK_TEXT1_SIZE` | 7 / 24 / 9 / 10.7 | `commands.rs` 气泡居中估算字宽 / 边距 / 纵向位置 = 高度 ÷ 除数（上限 高度 ÷ 2）/ `text1` 字号 |
| `SESSION_WINDOW_INDEX` | 0 | `events.rs` `session.created.session.window_index` 固定值 |
| `MAX_HISTORY_ECHO_BYTES` | 32,768 字节（`MAX_EVENT_BYTES / 2`） | `events.rs` 回显 `history` 的大小上限，超限整键不回 |
| `MAX_STORED_FRAMES` | 64 帧 | `media.rs` 视频环形缓冲 |
| `AUDIO_SAMPLE_RATE` / `MAX_AUDIO_SAMPLES` | 48,000 Hz / 1,440,000 样本（30 秒） | `media.rs` 音频缓冲 |
| `MIN_AUDIO_SAMPLES` | 4,800 样本（100 ms） | `media.rs` 生成 WAV 的最小样本数 |
| `CHANNEL_TIMEOUT` | 15 秒 | `session.rs` 等通道/等打开超时 |
| `MESSAGE_CHANNEL_CAP` / `TRIGGER_CHANNEL_CAP` | 64 / 4 | `session.rs` 入站消息与 turn 触发队列 |
| `CHAT_TIMEOUT` | 120 秒 | `model.rs` 主控与 Guardian chat 超时 |
| `MAX_EXPLANATION_CHARS` | 512 字符 | `guardian.rs` / `events.rs` explanation 上限 |
| `ERROR_CHARS` / `GUARDIAN_CONTEXT_CHARS` | 500 / 2000 字符 | `agent.rs`/`executor.rs` 日志摘要 / Guardian 历史上下文 |
| `DEFAULT_HISTORY_MAX` | 40 条 | `prompt.rs` 历史保留条数 |
| `COMMAND_SUMMARY_MAX_CHARS` | 120 字符 | `prompt.rs` 历史入队行参数摘要上限（含 `…`） |
| `JPEG_QUALITY` / `MAX_OPUS_FRAME_SAMPLES` | 85 / 5,760 样本（120 ms） | `media.rs` JPEG 质量（275 轮 80→85）/ 单包解码上限 |
| `FRAME_INTERVAL_MS_MIN/MAX` / `MAX_FRAMES_MAX` | 200–10000 / 32 | `skydive_config.rs` 抽帧与帧数上限 |
| `MAX_QUEUE` / `MAX_ITEM` / 报告与 observations 上限 | 6 / 240 字符 / 16 条；memory 1600、text 480、报告 512、label 256 字符 | `planner/codex.rs` 队列与校验；`planner/task.rs` 截断与去重 |
| `PLANNER_INTERVAL_MIN/MAX`、`QUIET_GRACE` / `QUIET_TICK`、`MAX_CONTINUOUS_REVIEW_FAILURES`、`PLANNER_DEFAULT_TOOLS` / `MODEL` / `EFFORT` | 5–3600 秒、2 秒 / 250 ms、3 次、`full` / `gpt-6.3-astra` / `low` | `skydive_planner_config.rs` 默认与范围；`planner.rs` 调度与连续失败上限 |
| planner 超时（Limited / Full / PREPARE）与 `MAX_RESPONSE_BYTES` | 25 / 90 / 180 秒 / 1 MiB | `planner.rs`（Limited/Full）、`planner/codex/agent.rs`（PREPARE）、`planner/codex.rs`（响应体上限） |
## 4. 事件与会话
### 4.1 生命周期
- 数据通道打开后服务端立即发 `session.created`：`session.id`＝answer 会话 ID，并回显 offer 的 `session.state_snapshot.revision`
  （→ `state_revision`）与 `session.history`（→ `history`），另带 `window_index: 0`；客户端 `sub_14087DD30` 逐项比对，
  缺任一项即销毁连接（2026-12-28 frida 实测，主规格 §4.3、R3）。`history` 序列化超过 `MAX_HISTORY_ECHO_BYTES`（32,768 字节）时整键不回，避免 `serialize_limited` 截短 `id`/`type`。`confirmed`
- 典型顺序：`session.created` → `input.text.append` → `input.accepted`（`delivery:"inference_transport"`，`submission_id = client_event_id`）→
  模型轮次 → `computer.safety.started` → `computer.safety.finished` → `computer.commands`（`begin` 与 `ready` 两条）→ `computer.command.results`（触发下一轮）→ … → `session.close` → `session.closed`。`confirmed`
- 会话结束条件：收到 `session.close`、数据通道关闭、PeerConnection 失败/关闭/断开、或 turn worker 报错。结束时中止语音 watcher 与 worker、
  关闭连接并记 `skydive_v1_session` 汇总日志（turns / commands / frames / frames_stored / audio_samples / audio_packets / voice_utterances / decode_errors）。`confirmed`
- 发送超时：数据通道文本发送（`SessionInner::send` 与主循环的 `session.created`/`input.accepted`/`session.closed`）统一包 `SEND_TIMEOUT`（10 秒）；超时按发送失败处理，结束会话并关 PC；发完 `session.closed` 等 150ms 再关 PC（防 SCTP 尾帧被丢）。`confirmed`
- 会话日志：信令成功时打开 `LogSink`（`log.file`/`log.level`）并以 `Arc<LogSink>` 传入 `SessionConfig`→`SessionInner`；`skydive_v1_event`/`skydive_v1_session`
  经 `RequestLog` 写 JSONL 文件与控制台（host `chatgpt.com`、method `POST`、path `/realtime/sd`、handler `skydive_proxy`）；句柄打开失败回退 stderr。`confirmed`
### 4.2 客户端→服务端事件
| 事件 | 处理 |
|---|---|
| `input.text.append` | `event_id` 存在时回 `input.accepted`（`client_event_id` 回显，`delivery:"inference_transport"`，`submission_id = client_event_id`）；`source` 唯一取值 `"typed"`；planner 启用时交 `planner.submit_text`（含 `/planner` 命令，不进执行器）；否则写入历史与当前请求、`bump_generation()` 并触发一轮 turn |
| `input.append` | `event_id` 存在时回 `input.accepted`（不带 `submission_id`；`input.append` 结构未证实）；只记日志，不触发 turn，不解析 `input` 内容 |
| `computer.command.results` | 经 `collect_command_results` 过滤后写历史并送下轮 turn：世代门（§4.4）丢弃 `stale_generation`；`display_only` 只记历史不唤醒；候选组（§5.3）命中照常、`skipped [stale_context]` 丢弃、整组未命中报第一条 skipped 并唤醒；>256 条截断留 256 条 |
| `session.close` | 回 `session.closed`（固定 `reason:"server_closed"`）后结束会话 |
| `audio_clear` | 清空 PCM 缓冲并重置 VAD（噪声底重新初始化） |
| `tool.result.submit` | 只记日志 |
| `telemetry.report` | 只记日志 |
| `client.error` | 只记日志：`client.error code=… command_id=… message=…`（`code`/`command_id`/`message` 均可缺，非字符串视为缺省；每字段截断 400 字符）；不触发 turn、不回事件 |
| 未知合法 `type` | 记 `unsupported_event` 日志并忽略 |
- `input.text.append.source`：补证确认唯一取值 `"typed"`（`sub_1404EBC90`，补证 §4）；文本 >8192 客户端报错（完整文案 `unverified`）。`confirmed`
- `input.accepted`：`delivery` 必须为 `"inference_transport"`；待确认投递要求 `submission_id` 非空且等于 `client_event_id`，否则客户端报 `Skydive input receipt did not match its submission.`（补证 §4）。`confirmed`
- `client.error`：`{type:"client.error", code?, command_id?, message?}`；2026-12-28 真机实测：命令执行失败时客户端上报`code:"command_failed"`、`command_id:"cmd-N"`、`message:"Could not execute <命令原文>: <原因>"`；服务端只记日志，不送回模型
  （命令失败本身经 `computer.command.results` 的 `failed [execution_failed]` 回传）。`confirmed`（真机日志）
- 单事件上限 65,536 字节（UTF-8）；超限、非法 JSON、结构不符均记日志后忽略，不关闭通道；二进制消息与非法 UTF-8 同样记日志忽略。SCTP 接收上限 256 KiB 使 >65,536 字节事件能到达 `parse_client_event` 并记 `too_large`（低-2）。`confirmed`
- `type` 合法字符集：ASCII 字母数字与 `-._`，非空且 ≤80 字符。`confirmed`
- turn 串行执行：触发队列容量 4，满时并入 overflow（每条去掉 `output`，只留 `command_id/status/code/timestamp`，上限 256 条，超出丢最旧并记 `turn_trigger_overflow_dropped`）；运行期间到达的触发在下一轮合并（结果累积），
  请求取 `SessionInner.request` 最新值。`confirmed`
- 仅数据通道发送失败会让 turn 返回 `Err` 并结束会话；模型错误、非法回复等以 `error` 事件回报后继续会话。`confirmed`
### 4.3 服务端→客户端事件与 `batch_seq`
- `session.created`、`session.closed`、`input.accepted`、`computer.safety.started`、`computer.safety.finished`、`error`、`computer.commands` 由 `events.rs` 构造，
  序列化保证 ≤65,536 字节（超限截短最长字符串或从尾部丢弃 updates）。`confirmed`
- `computer.safety.started`：`{"type":"computer.safety.started","check_id":"chk-N"}`；`computer.safety.finished`：`{"type":"computer.safety.finished",
  "check_id":"chk-N","outcome":"…","explanation":"…"}`；`explanation` 仅在 `outcome == "blocked"` 时输出，按字符截断到 512。`confirmed`
- `error`：`{"type":"error","error":{"code":"…","message":"…"}}`；原生循环会发 `model_error` 与 `invalid_model_reply`。`confirmed`
- `computer.commands`：`{"type":"computer.commands","batch_seq":N,"updates":[…]}`。每条 Update 必带完整 `command`、`command_id`、
  `input_video_capture_ntp_ms`（Int64）；`begin` 与 `ready` 各发一条事件且 `command` 同一份；`cancelled_update` 同形，`ready` 不能只带
  `command_id`（补证 §2）。`input_video_capture_ntp_ms` 取最新视频帧的抓拍 NTP 毫秒（§3.1）；客户端在 `sub_1404EEBE0` 按它到抓拍队列精确匹配 Picture，传 0 或不匹配 → `skipped [stale_context]` 并跳过命令（252 轮真机 + frida/IDA 实证）。`confirmed`
- `batch_seq`：客户端期望初值 = 1（补证 §1）；实现 `BatchSeq::new(DEFAULT_FIRST_BATCH_SEQ)` 从 1 起，严格相等后 +1，不等抛错且不重置；同批 `updates` 可多条；回绕用 `wrapping_add`；E2E 断言首轮为 1、2。`confirmed`
- `ready` 的 `command` 与 `begin` 的 `command` 是否做合并/差异、执行器实际取哪份：`unverified`（补证 §2 未见比较代码）。
- `check_id` 按 Guardian 检查次数递增（`chk-1`、`chk-2`…）；`command_id` 按已下发命令次数递增（`cmd-1`、`cmd-2`…）；两套编号独立。`confirmed`
- `events.rs` 另有 `computer.inspect.started`、`computer.label.updated`、`telemetry.frame` 构造器，原生循环当前不发送。`confirmed`
- 回复文字气泡（252 轮）：客户端没有「助手回复文本」事件，屏幕文字只能走 `computer.*` 绘制命令。`say` 非空时 `commands::reply_bubble_actions`
  生成 `computer.annotations.clear` + `computer.ink`（`tool:"text1"`、`size:10.7`、`points:["x,y"]`、`text` = `sanitize_bubble_text`：空白折叠、
  去首尾、截断 600 字符；x 按 `字符数×7` 居中留 24 边距，y = `max(高度÷9, min(24, 高度÷2))`），Ink 字段与 `type` 同层（`sub_140888790`
  case 24 → `sub_140888320`，protocol-commands §4）；`validate_ink` 对 text1 另校验 points 恰 1 个、无 speed、text 非空无 LF/CR。两条命令
  走 `safety.*` 与 `begin`/`ready`、不调 Guardian，命令号记入 `display_only`，结果只记历史不触发新 turn。`confirmed`（证据见 §7）。
- 抓拍候选（2026-12-28）：`input_video_capture_ntp_ms` 匹配不上即 `skipped [stale_context]`。`capture_candidates(base)`：基准 > 0 发`[base, base+1]`（回复气泡 clear 候选都在 ink 之前；模型动作同用此候选对，见 §5.3），基准为 0 只发一条 0。不按回执重发
  （`skipped` 回执攒批延迟：23:23:27 `cmd-2` 晚 600ms）。`confirmed`（E2E 与真机）。
- 真机结果（2026-12-28）：`computer.label` 在此版客户端（26.1218.6710.0）必失败（`Key label X,Y : TEXT is unavailable…`，整条命令串被送进
  文本 DSL 解析器 `sub_1407FF3F0`，`text ` 前缀无效，见 252 devlog）。改用 `computer.ink` `text1` 后 22:54:40、23:04:36、23:21:47（UTC）
  等轮次 `cmd-2 succeeded`，截图可见屏幕顶部（起点 (75,64)、字高约 19px）的 `say` 文字；候选版 13 轮 say 会话 12 轮 ink 命中（base 6、+1 6，23:30:32 一轮无回执 `unverified`）。`confirmed`
### 4.4 控制层（`SessionControl`：世代门与 planner 接线）
- `session.rs::SessionControl`：`generation: AtomicU64`、`cmd_gen: Mutex<HashMap<String,u64>>`、`planner: Option<Arc<planner::Planner>>`、`command_meta`（`directive`/`kind`/`reply`）；
  方法 `bump_generation()`/`current_generation()`/`register_command_gen(id, generation)`/`is_stale(generation)`（`generation < 当前`）/`register_command(id, kind, reply)`/`take_command_meta(id)`。`confirmed`
- 用户输入：planner 启用时 `input.text.append` 与语音转写交 `planner.submit_text`（`/planner` 命令不进执行器；新目标/修正经 `revise` → `task.hold()` → `release`，`changed` 取消在途 review）；
  无 planner 时沿用 `bump_generation()` + 触发 turn；`audio=native` 的 Wav 仍递增世代并交执行器（`(voice message)`）；`SessionInner.control` 由主循环、语音 watcher、执行器共用。`confirmed`
- `release`：`SessionHost::release`（`review` 注入前同步调用）与 session 主循环分支共用 `executor::perform_release`：bump 世代 + 清 `candidates`/`display_only`/`overflow` + 日志 `planner_release generation=…`。`confirmed`
  并异步 `send_release_command` 发 `computer.release` begin+ready（`next_capture_ntp_ms`、`display_only` + `register_command_gen`、不调 Guardian、不写入队历史，日志 `planner_release_command command_id=…`）。`confirmed`
- 命令世代与回执：每条 `register_command_gen(command_id, generation)` 并 `register_command(command_id, kind, reply_text)`；结果经 `report_command` 调 `planner.command(directive_id, kind, succeeded, reply)`，
  过期结果 `drop_command`；登记过且 `gen < 当前` 的结果记 `stale_generation command_id=… gen=… current=…` 丢弃（不写历史、不唤醒；候选组 Hit/AllSkipped 同口径；无登记不过期）。
- 轮次世代与事件门控：`run_turn` 进入取 `generation`；模型返回/say 气泡前/Guardian 通过后查 `is_stale`（`stale_generation reply/say/action`），气泡命令登记世代；
  原始 `input.accepted` → `planner.accepted`；`computer.label.updated` 与 `computer.label` 动作 → `planner.label`；`computer.safety.started/finished(blocked)` → `safety_started/finished`；
  `computer.confirm` 前 → `confirmation_started`、结果 → `confirmation_finished(approved)`；`computer.stop`/`computer.hangup` → `paused=true`；`SessionHost::send_event` 本地 `accepted(event_id)` 并注入。
- `computer.confirm.cancel` 仅 `planner.confirming()` 时调 `confirmation_finished(false)`（有 target 仍 `drop_command` 且按 `confirming()` 守卫）；确认未通过/取消经 `SessionHost::notice` 上屏。`confirmed`
## 5. 模型映射
### 5.1 主控模型（执行器）
- 端点：`POST {base_url}/v1/chat/completions`（`openai_url` 规范化：根地址 / `/v1` 地址 / 完整端点；`ws(s)://` 转 `http(s)://`）。`confirmed`
- 请求：`{"model","messages","temperature":0.2,"stream":false}` + 可选顶层 `"reasoning_effort"`（主控带；Guardian 与 planner 不带，planner 用自身配置）；
  `Content-Type: application/json`；`api_key` 非空带 `Authorization: Bearer`；超时 120 秒。`confirmed`
- `reasoning_effort` 映射（`model::api_reasoning_effort`）：none→none、xlow→minimal、low/medium/high 原样、xhigh/2xhigh/3xhigh/max→xhigh，
  未知不发送；Magpie 与 OpenAI 兼容接口都读顶层 `reasoning_effort`；每轮记 `model_request frames=… jpeg_bytes=… base64_bytes=… frame_size=WxH inspect=WxH reasoning_effort=…`
  （frame_size = 解码帧尺寸，无帧 `none`；inspect = offer context 值，仅对照）；有动作时记 `model_actions raw=…`（截断 1000 字符，核对模型输出坐标空间）。`confirmed`
- 响应：取 `choices[0].message.content`（字符串，或数组内 `type=="text"` 的 `text` 拼接）；非 200、非 JSON、缺字段或类型不符返回错误。`confirmed`
- 系统提示（英文，275/287/312 口径）：角色为 Windows 桌面执行器，服从 `[Planner]` 文本（Directive/Queue/Message/Hold 是指令来源），一次只做一个动作或一组明确动作、动作后等结果；只输出一个 JSON 对象 `{"say":"…","report":"…","actions":[…]}`；
  `say` 气泡单行且不得以 `[To Planner]` 开头、`report` 以 `[To Planner] …` 交付 planner 不显示给用户、可空；不重复已成功动作除非失败或帧未变；30 种客户端可执行 `computer.*` 命令参数要点（去 `box`/`circle`/`label` 三条，
  `computer.ink` 字段与 `type` 同层：tool、gesture、color、size、speed、text、points，pen/pen2..pen7 的 `size` 须 4.0–9.0，否则客户端报 `Invalid pen size. Use 4.0...9.0.`）；坐标用用户消息里的 `Screen size` 空间（原点左上、x 向右、y 向下；
  客户端映射物理显示，勿输出物理像素或归一化坐标 0-1/0-1000；有 `Frame size` 时按 `round(pixel×Screen/Frame)` 换算；最多 `max_frames` 帧、最新帧最后、按最新帧报坐标；`computer.move` 绝对坐标正例）、语音（转写即用户请求，勿答「听不到」）、turn 结束规则（freefall operator：结果返回后再被调用；
  防复述、工作做完或遇未满足前提即结束本轮，只有新用户消息或 `[Planner]` 消息才开启下一轮；做完/受阻/等用户留空 `actions`；`computer.sleep`/`computer.wait` 只等刚做动作的屏变，不为再被调用而加；客户端无法执行的命令不换命令重试，报告并结束本轮）、`Current defaults: …`；`speed` 只进提示词。`confirmed`
- 命令语义段（Semantics）：drag 按住 button+move+release、scroll 负 dy 向下、hold character 跨命令保持物理键（Windows/Linux）、Windows 无 named hotkey（优先 hold/press/release 组合键）；release 无参释放全部。`confirmed`
- 消息序列：`system`；历史非空时追加一条 `user`（`History::render()` 的 `[role] text` 多行文本，最多保留 40 条）；最后一条 `user` 的 content 数组含：文本（请求、`Screen size: WxH`、
  可选 `Frame size: WxH`（取实际附带的最新抽帧解码尺寸，有帧时才输出；真机 1024×576 = Screen，不是 inspect）、`Frames attached: N`、可选 `Voice transcript:`、可选 `Previous command results:`）、
  每帧 `image_url`（`data:image/jpeg;base64,…`，`vision=true` 时按 §3.2 抽帧）、可选 `input_audio`（`format:"wav"`，`audio=native` 时）；`build_user_content` 经 `spawn_blocking` 执行。`confirmed`
- 历史与去重：入队行带参数摘要 `queued cmd-N computer.click {"button":"left"}`（`prompt::command_summary`：type + 去 type 紧凑 JSON，≤120 字符含 `…`；`prompt::queued_line`）；
  结果行 `cmd-N succeeded` 保留；同轮相同动作 JSON 只发一次（`prompt::SeenActions`，重复记 `duplicate_action_skipped` 日志）；回复气泡命令同样走 `queued_line`。`confirmed`
- 模型 `say`：非空写历史并记 `say:` 日志；有 planner 且以 `[To Planner]` 开头时 `observe(trim, true)` 并记 `planner_report`；否则以 `annotations.clear` + `computer.ink`（`tool:"text1"`）下发气泡（§4.3）；`say` 不发事件。`confirmed`
- 模型失败：记 `model_error: …` 并发 `error`（`code:"model_error"`，message 截断 500 字符）结束本轮；会话继续。`confirmed`
  回复解析失败：记 `invalid_model_reply: … raw=…`、截断回复写历史并发 `error`（`code:"invalid_model_reply"`）；合法但 `say`/`report`/`actions` 都空记 `model_reply_empty`。
### 5.2 音频、语音输入与 ASR
- 客户端没有语音事件：麦克风音频只经 WebRTC 音频轨上行（Opus 48 kHz 单声道，23:51 会话音频轨 SR `PacketCount: 149`）。`media.rs` 的 `VoiceDetector` 检测句尾
  （帧 RMS；起音 60ms、句尾静音 1200ms 或 1200ms 无新帧（275 轮由 600ms 上调）、预卷 300ms、句尾只留 200ms、单句最长 20s；阈值 `max(噪声底×3, 350)`，噪声底只在非说话段慢速自适应），
  句尾（静音帧与无新帧超时两条路径）裁剪 PCM（预卷 300ms、句尾只留 200ms）并 `notify_one`；`session.rs` 语音 watcher 立刻取走本句 WAV 并做 ASR（与正在跑的 turn 并行），把转写/`Wav` 作为 `TurnTrigger.voice` 入队（多条转写按序空格拼接 `merge_voice`，不丢用户说的话；`Wav` 取最新；
  队列满丢弃并记 `turn_trigger_overflow_dropped voice=true`）；`voice_utterance` 带 `speech_rms`；设 `SKYDIVE_VOICE_DUMP_DIR` 时把空转写 WAV 落盘。`confirmed`（单测；真机见 §7）
- `audio=asr`：仅语音轮次取 `take_audio_wav()`；有 WAV 则 `POST {asr.base_url}/v1/audio/transcriptions`（multipart：`file` 为 `audio.wav`、
  `model`、`response_format=json`；`api_key` 非空带 Bearer；响应取 `text`）；转写即本轮用户请求（写历史、回写 `SessionInner.request`、作 Guardian 请求），
  转写非空时：有 planner 则 `planner.submit_text`（不入 turn 队列、不直接 bump），否则 `bump_generation()` 并入队；失败记 `asr_error` 并跳过本轮；空转写记 `voice_transcript_empty` 不调主控（短句最终帧为空由桥回落增量文本，见 doubao-ime-speech TASK-014）。
  `audio=native`：WAV 以 `input_audio` 送入主控，请求记为 `(voice message)`。`audio=none`：记 `voice_ignored`。打字轮次不取麦克风缓冲。`confirmed`
### 5.3 命令校验、Guardian 与下发
- 动作先经 `commands::validate_command`（33 种 `computer.*` 后缀、无参命令只允许 `type`、参数按命令 schema 校验、公共可选键 `drawing_id`/`style` 若出现须为字符串/对象；`hotkey` 只校验 `name` 为非空无空白字符串；客户端按 bootstrap
  `acceptedShortcuts` 集合校验，Skydive.exe 无静态表、常见取值 `unverified`，补证 §5）。校验失败写入历史 `rejected: <原因>` 并跳过，不发 safety 事件、不发命令。`confirmed`
- `computer.ink` 校验（`commands::validate_ink`）：字段与 `type` 同层，`tool` 必填且在 `INK_TOOLS`、`gesture` 可选且在 `INK_GESTURES`、
  `color` 可选字符串、`size`/`speed` 可选有限数、`text` 可选字符串、`points` 必填非空数组且每项为含逗号、只由 `0-9+-.,` 组成的 `"x,y"` 点串。`confirmed`
- 校验通过后依次发 `computer.safety.started` → 调 Guardian → 发 `computer.safety.finished`。客户端只在 `ready` 检查 Guardian 挂起槽，`begin`/`delta` 不查（补证 §2）。`confirmed`
- Guardian 端点：`guardian.mode == "separate"` 用独立端点，`off` 时 `guardian_disabled` 不调模型直接 `allowed`（仍发 safety.started → finished；**默认 off**，275/276 轮调整），其余复用主控；
  请求为一次 `chat/completions`（超时 120 秒，不带 `reasoning_effort`），system 为 Guardian 提示词，user 文本含用户请求、单个动作的格式化 JSON 与历史末尾 2000 字符上下文；不带帧与音频。`confirmed`
- Guardian 提示词含动作词汇表（`computer.sleep`=等毫秒非睡眠、`computer.wait`=等屏变、绘图类只画覆盖层不改数据；名字像破坏性但词汇表定义为等待/读屏/绘图的不要拦），并要求只输出 `{"outcome":"allowed|blocked|cancelled|unavailable","explanation":"…"}`；解析容忍前后文字与代码块，
  取首个 `{` 到末个 `}`；坏 JSON 或未知 outcome → `unavailable`；`explanation` 仅 `blocked` 保留并按字符截断 512。`confirmed`
- Guardian 模型调用失败：记 `guardian_error` 日志，按 `unavailable` 处理并继续发 `computer.safety.finished`（不发 `error` 事件）。`confirmed`
- `outcome != "allowed"`（含 `blocked`/`cancelled`/`unavailable`）：写入历史 `blocked: <outcome>`（有 explanation 时追加），停止后续动作，不发命令。`confirmed`
- `allowed`：每个动作按 `capture_candidates(base)` 发候选对 `[base, base+1]`（base≤0 只发一条 0），每条候选分配独立 `cmd-N`、
  `register_command_gen(command_id, generation)`，各发两条 `computer.commands`（先 `begin`、后 `ready`，都带完整 `command`、`command_id` 与 `input_video_capture_ntp_ms`，`command` 同一份），
  候选登记进 `CandidateGroups`（组号递增），仅首条候选写历史 `queued cmd-N <type>`（带参数摘要，§5.1）；结果按 §4.2 过滤（组内至多命中一条）。`confirmed`
- `input_video_capture_ntp_ms` 由 `agent::next_capture_ntp_ms` 取：读 `CaptureClock::latest_capture_ntp_ms()`，若 ≤ 本会话已用最大值
  （`SessionInner.last_capture_ms`）则最多等 `CAPTURE_WAIT`（200 ms，每 4 ms 轮询）直到出现更大值；尚无 SR/视频帧或超时仍无更大值发 0（客户端会 `stale_context` 跳过）；候选对两条都 `fetch_max` 推进已用最大值。`confirmed`
- 显示用命令（回复气泡 `computer.annotations.clear` / `computer.ink`，§4.3）不调 Guardian：照发 `computer.safety.started` 与
  `computer.safety.finished(allowed)`，`command_id` 记入 `display_only`，其后 `begin`/`ready` 与历史 `queued` 同其它命令；
  每条按 `capture_candidates(base)` 发 `[base, base+1]`（clear 候选都在 ink 之前）。模型动作仍逐个走 Guardian，`blocked` 时停止后续模型动作（已发出的气泡命令不受影响）。`confirmed`
### 5.4 策略规划（planner 层，照 freefall 移植）
- 模块 `skydive/planner.rs` + `planner/{task,codex,codex/agent}.rs` 照 freefall 移植；默认关闭、Step、Full（`tools=full`）；`model` 默认空=跟随本机 Codex 配置。`confirmed`
- 有效模型 `effective_planner_model`（委托 `effective_planner_model_with`，本机 model 可注入）：配置非空用配置；空+Full 读 `CODEX_HOME`/`~/.codex/config.toml` 的 `model`（读不到空串）；空+Limited 回落 `gpt-6.3-astra`。`confirmed`
- 7 种工具与 schema：`set_directive`/`set_plan`/`update_queue`/`message_skydive`/`wait_for_update`/`ask_user`/`finish_task`；`valid_line` 非空、≤max 字、无控制字符、无 U+2028/U+2029、不含 `@ff`；
  `validated`：`memory` ≤1600 字、`text` 单行 ≤480（`has_text` 才可非空，否则必须空）、`queue` 仅 `set_plan`/`update_queue` 且 1..=6 条、每条 ≤240；`into_exchange` 供下轮重放。`confirmed`
- `available_tools` 动态：起点 `set_directive`（step）/`set_plan`（continuous），总有 `ask_user`/`finish_task`；directive 非空加 `message_skydive`/`wait_for_update`，continuous 且 accepted 加 `update_queue`。`confirmed`
- Limited：`POST https://chatgpt.com/backend-api/codex/responses`；`model` 取 `effective_planner_model`（空回落 `gpt-6.3-astra`）；`tools`（`strict:true`）/`tool_choice:"required"`/
  `parallel_tool_calls:false`/`reasoning.effort`/`include:reasoning.encrypted_content`/`input`（exchange 重放 + `context.to_string()` + `input_image` JPEG）/可选 `service_tier`；
  `~/.codex/auth.json` 的 `tokens.access_token`（Bearer）与 `tokens.account_id`（`chatgpt-account-id`）；`post_sse` 用公共 DNS（UDP 1.1.1.1/8.8.8.8）+ SNI `chatgpt.com` 绕过 hosts，响应 ≤1 MiB，超时 25 秒；
  `decode` SSE `data:`：`output_item.done` 取 status null/completed、跳 commentary、收 reasoning encrypted、单个 `function_call`（`call_id` ≤256）；`response.completed` 返回；error/failed/incomplete 报错。`confirmed`
- Full：`codex app-server`（stdio）；`thread/start`（`model`=有效模型，空省略）+`turn/start`（outputSchema=decision_schema）；`item/completed` 取唯一 `agentMessage`、`turn/completed` 完成返回；90 秒；`PREPARE` 180 秒。`confirmed`
- 决策失败诊断（305，D16）：`Agent::review` 在 `decision` 失败时记 trace `planner.decision_failed`（`error` 用 `{e:#}` 含 serde 原因、`raw` 截 800 字符）再返回错误；`planner.rs` 的 `Review failed` 日志/notice 用 `{error:#}`。`confirmed`
- Full JSON 约束（306/308）：Full 段追加只输出 JSON 对象（无说明/围栏）；`memory`≤1600、`text` 单行≤480、`queue` 0–6 项（`set_plan`/`update_queue` 1–6，每项单行 ≤240）；Limited 不变。`confirmed`
- 决策提取与重试（306/308）：`decision` 先原样解析；失败剥离首尾围栏（不按行删，单行围栏/字符串内反引号均可）取首个平衡 `{…}` 再按 `deny_unknown_fields` 解析。`confirmed`
  `Agent::review` 决策失败后同一 thread 追加 1 轮 `turn`（input 为固定修复文案、schema 同上），最多 1 次；仍失败才返回错误，最终失败 trace 记 `planner.decision_failed`（raw 为最终输出；修复轮 turn 失败时 raw 为首轮输出、error 带 `retry failed`）。`confirmed`
- Planner 提示可见（306/308）：`SessionHost::notice` 日志后经 `send_notice_bubble`（`display_only`、`register_command(…, None)`、`notice_lock` 串行）只发 `computer.ink` `text1`。`confirmed`
  不发 `annotations.clear`/不写 History/不回灌 reply；`Planner: ` 前缀，超 200 字留首 120+`…`+尾 70；同文案 5 秒内不重复；`capture_ms==0` 等首帧/SR ≤5 秒，超时记 `planner_notice_skipped capture_ms=0`。`confirmed`
- 状态：`Task{goal, updates(16), memory, directive, queue, last_message, waiting_for_user}`；`Dispatch{text, accepted, event_id, sent_at(age_seconds)}`；
  `Progress{directive_number, queue_number, succeeded, failed, recent_actions, observations, reports(16), new_reports, blocking_reports, idle_from, quiet_from}`；`accept`/`update`/`hold` 照 freefall。
- `[To Planner]` 报告：`observe(text, reply)` trim 空→false；前缀→`Report{directive_number, queue_number, text ≤512}`，空或同三元组重复忽略；
  blocking 关键词（`?`/need input/blocked/stuck/cannot/can't/unable/error/failed/confirm/permission/approval）计 blocking_reports、push reports、new_reports+=1；否则 Reply(≤512)/Label(≤256) 入 observations（去重）。
- `command`：sleep/wait 不 stir；成功计 `succeeded`（动作类设 `idle_from`），失败计 `failed`；`recent_actions` 归一 kind 合并计数；返回 `observe(reply)`；`stop`/`hangup` 置 `paused=true`。
- 调度 `review_at`：urgent→last；有报告且 `review_on_report`→`min(interval,5)` 秒；continuous 时 `quiet_from>last`→`min(next,(quiet+2s).max(last+5s))`；否则 `last+interval`。
- `review`：`review_at` → `next_frame()`（epoch 恒 0）→ context（continuous 加 input_idle_seconds；brief 首次）→ Limited 25s/Full 90s → 复查 `fresh_epoch`（2 秒内有帧才 `Some(0)`）→ apply → trace。`confirmed`
  `outcome.release` 先 `host.release()` 再 `send_event`，随后 notice。`confirmed`
- 守卫与 `apply`：`FinishTask` 遇新报告丢 `late_report`；`UpdateQueue` 遇新 blocking 丢 `late_blocking_report`+urgent；WaitForUpdate 需 directive；AskUser/FinishTask hold 并发 `HOLD` 文本事件；
  `FinishTask` 清 task；`AskUser` 设 `waiting_for_user`；扣快照、memory 替换、exchange 更新。`confirmed`
- `dispatch`：`SetDirective`/`SetPlan` 校验 `plan==(mode==Continuous)`；已 accepted 同文（plan 同 queue）丢 `duplicate`；`UpdateQueue` 需 continuous+accepted；`MessageSkydive` 需 directive；
  事件 `[Planner] Directive/Queue/Message`（UpdateQueue 带 orders），`marker_text` 清控制字符；SetDirective/SetPlan hold+directive_number+1；queue 非空 queue_number+1、last_message=None；MessageSkydive 记 last_message。
- `revise`：hold→release、`urgent=true`、`changed`（取消在途）；`submit_text` 非 `/planner` 调 `revise(|s| s.task.get_or_insert_default().update(text))`（照 freefall 原样：新输入取消在途 review，`urgent` 立即重评）；
  pause/resume 走 `revise`，interval/reports 走 `update_planner_review` 的 `reschedule`（status 直接返回）；`observe`/`label`/`command` 的 `reschedule` 不取消在途（仅移动 `wait_for_review` 截止）；
  `run` 的 `select!` 只有 `changed` 与 `review` 两支；`apply` 只查 `late_report`/`late_blocking_report`（无 stale/`input_revision`）。
- 本机适配：连续失败 3 次 pause+notice；`changed` 重置 agent/failures；Unavailable/Cancelled 不清 task（非 Allowed 仍 break 留日志）；
  safety/confirmation 门控 `active()`；`safety_finished(blocked)` 仅 Blocked 清 task/`confirming` 并发 blocked 通知；未批准 confirmation 清 task+release 经 `SessionHost::notice` 提示（仅 `confirming()`）。`confirmed`
## 6. 模块与测试
### 6.1 模块表
| 文件 | 行数 | 职责 |
|---|---|---|
| `crates/codexs-core/src/skydive_config.rs` | 734 | `SkydiveConfig` 读取、规范化、`problems()` 校验（含 planner）、写回、`pub use local_codex_provider_base_url`、内联 18 测试 |
| `crates/codexs-core/src/skydive_provider.rs` | 147 | `local_codex_provider_base_url()`：读 `CODEX_HOME`/`~/.codex/config.toml` 解析 provider 地址，过滤 `/backend-api`，指定 `model_provider` 失败不落到其它 provider，内联 2 测试 |
| `crates/codexs-core/src/skydive_planner_config.rs` | 645 | `PlannerConfig` 10 字段/默认值（tools=full、model 空）、`PLANNER_DEFAULT_TOOLS`、`local_codex_model`（`codex_config_path_from` 可注入）、旧 `mode on/off` 兼容、`trimmed`/`problems`/`request_service_tier`/`apply_to_map`、内联测试 11 条 |
| `crates/codexs-server/src/skydive.rs` | 33 | 模块入口与 `handle_signaling` |
| `crates/codexs-server/src/skydive/signaling.rs` | 390 | `POST /realtime/sd` 原生分支：校验、session/snapshot 大小检查、`input` 数组 content、会话 ID、201、日志句柄、`parse_screen`/`parse_inspect` |
| `crates/codexs-server/src/skydive/transport.rs` | 427 | WebRTC 接受 offer、answer、数据通道与轨道收集（主音频轨选择 CAS + 忽略诊断）、解码线程、RTCP 读循环与抓拍时钟挂载 |
| `crates/codexs-server/src/skydive/capture.rs` | 288 | 抓拍时钟：`Interceptor` 读入站 RTCP Sender Report，视频 RTP 时间戳 → 抓拍 NTP 毫秒、诊断摘要 |
| `crates/codexs-server/src/skydive/session.rs` | 739 | 会话主循环、事件分发、`SessionControl` 世代门与 planner release 监听、turn 触发队列、语音 watcher、`merge_voice`、planner 后台循环/帧 watcher 启动、worker 传 host、超时/overflow、汇总日志；`collect_command_results`/`handle_planner_event` 传 `PlannerHost` |
| `crates/codexs-server/src/skydive/agent.rs` | 749 | turn 循环（带 `PlannerHost`）、语音轮次、媒体采集、执行器调用、Guardian、回复气泡、候选对与 `CandidateGroups`、命令下发与世代检查、`stale_generation`/`collect_command_results`（confirm 未通过/取消经 host notice）、planner report/say/safety/confirmation 回执（仅 `Blocked` 清 task 并发 notice）、`notice_lock` |
| `crates/codexs-server/src/skydive/executor.rs` | 794 | `SessionHost`（`PlannerHost` 实现：`[Planner]` 文本注入、`release`→`perform_release`、帧 watcher、报告/命令回执、`notice` 经 `send_notice_bubble` 上屏）、`perform_release`/`send_release_command`（`computer.release`）、`CONFIRM_NOT_GRANTED`/`report_command`/`drop_command`（`confirming` 守卫）/`handle_planner_event`；`#[cfg(test)] e2e_support`（假 OpenAI/SSE 服务、H264 帧注入）；气泡/notice/`reply_text`/`session_context_text`/`planner_notice` 辅助在 `bubble.rs`（248 行） |
| `crates/codexs-server/src/skydive/planner.rs` | 755 | `Planner`/`State` 调度（`run`/`review_at`/`wait_for_review`/`review`）、`apply`/`Outcome::dispatch`、`revise`/`submit_text`、`observe`/`command`、`confirming`、`sample`/`next_frame`、`PlannerHost`（含 `release`）/`Trace`；`safety_finished(blocked)` 同时清 `confirming` |
| `crates/codexs-server/src/skydive/planner/task.rs` | 432 | `Dispatch`/`Task`/`Progress`/`Report`/`Action`/`Observation`、`observe`/`command`/`accept`/`hold`、blocking 报告、内联 1 测试 |
| `crates/codexs-server/src/skydive/planner/codex.rs` | 718 | `effective_planner_model_with`/`effective_planner_model`、`Tool` 7 种与 schema、`Arguments`/`Call`/`valid_line`/`validated`/`into_exchange`、`instructions`（Full 段 JSON 约束，queue 项单行 ≤240）/`available_tools`/`request`、Limited `post_sse`/`decode`/auth、内联 2 测试 |
| `crates/codexs-server/src/skydive/planner/codex/agent.rs` | 644 | `Agent`（`codex app-server` JSON-RPC，`thread/start` 空模型省略字段）、`decision_schema`/`decision`（原样/首尾围栏剥离提取、`deny_unknown_fields`）/`Agent::review`（1 次修复重试、失败记 `planner.decision_failed`）/`record_tool`、`PREPARE`/`prepare_planner`、内联 1 测试（fake app-server；其余迁 `planner_wiring_tests.rs`） |
| `crates/codexs-server/src/skydive/media.rs` | 695 | H.264→JPEG 环形缓冲（q85）、Opus→PCM/WAV、VAD 句尾检测（1200ms）与裁剪、抽帧与统计、`frame_fresh`、FU-A 上限 |
| `crates/codexs-server/src/skydive/planner/text.rs` | 70 | `marker_text`/`unique_id`/`text_event`（照 freefall 文本事件构造）、`mode_of`/`tools_of`、`ReviewChange` |
| `crates/codexs-server/src/skydive/model.rs` | 185 | OpenAI 兼容 `chat/completions` 客户端（`reasoning_effort` 9 档映射）、WAV 封装、ASR 转写调用 |
| `crates/codexs-server/src/skydive/events.rs` | 420 | 客户端事件解析、服务端事件构造与 65,536 字节上限处理 |
| `crates/codexs-server/src/skydive/commands.rs` | 574 | 33 命令校验、回复气泡 `reply_bubble_actions`、`begin`/`ready`/`cancelled`（带 `input_video_capture_ntp_ms`）、`BatchSeq` |
| `crates/codexs-server/src/skydive/prompt.rs` | 385 | 执行器系统提示（30 命令、turn 结束语义、`[Planner]`/`report`/`say` 约束、单动作、坐标约定、语义段）、用户轮文本、回复解析、`command_summary`/`queued_line`/`SeenActions`、有界历史 |
| `crates/codexs-server/src/skydive/guardian.rs` | 304 | Guardian 提示词（含动作词汇表）、用户文本、回复解析与 explanation 截断（含内联测试） |
| `crates/codexs-ui/src/pages_skydive.rs` | 798 | 「Skydive」页：加载、表单（含 Planner 卡调用）、校验提示、保存备份与重载通知 |
| `crates/codexs-ui/src/pages_skydive/planner.rs` | 557 | 页面「策略规划（Planner）」卡常量与渲染（启用/模式/工具/模型/间隔/报告触发/思考强度/服务档/指令/简报；工具默认 full、模型占位显示本机 Codex 配置 model、service_tier 文案说明仅 Codex 后端生效、本机取决于网关）与单测 |
| 测试文件 | 行数 | 测试数 | 覆盖 |
|---|---|---|---|
| `crates/codexs-server/src/skydive/commands_tests.rs` | 504 | 31 | 33 命令校验、ink 顶层字段与点串、text1 约束、回复气泡 `reply_bubble_actions`、更新信封与 `BatchSeq` |
| `crates/codexs-server/src/skydive/capture_tests.rs` | 113 | 7 | 抓拍时钟：SR 映射（四舍五入）、RTP 回绕、最新帧、SR 替换、SR 小数毫秒（真机向量）、候选对两态向量、非视频 SSRC 忽略 |
| `crates/codexs-server/src/skydive/events_tests.rs` | 609 | 25 | 事件解析/构造与上限 |
| `crates/codexs-server/src/skydive/prompt_tests.rs` | 465 | 20 | 执行器提示词（30 命令、turn 结束语义、pen size 4.0–9.0、`[Planner]`/`report`/`say`、单动作、ink 键名、文字气泡、语音、坐标约定、Frame size 换算、命令语义段）、用户文本、回复解析、`command_summary`/`queued_line`/`SeenActions`、历史 |
| `crates/codexs-server/src/skydive/model_tests.rs` | 365 | 15 | chat 客户端（含 `reasoning_effort` 发送/省略与 9 档映射）、WAV、multipart 转写 |
| `crates/codexs-server/src/skydive/media_tests.rs` | 533 | 18 | H.264/Opus 编解码、`frame_size()`、`frame_fresh`、VAD 句尾 1200ms/起音/噪声底/超时（含裁剪）/清除、抽帧、缓冲上限、畸形包、JPEG 85 |
| `crates/codexs-server/src/skydive/native_tests.rs` | 681 | 19 | 信令 400/413/503/500、路由 body 上限、proxy 转发与 `cf-mitigated`、input 对象/数组校验、8/7 MiB 限额、`parse_screen`/`parse_inspect` |
| `crates/codexs-server/src/skydive/native_e2e_tests.rs` | 800 | 8 | 本机回环 WebRTC E2E（气泡+抓拍候选、Guardian blocked、say 气泡、气泡+动作、model_error、世代门丢弃旧结果、planner Limited 指令/报告/队列更新、HOLD 发 `computer.release`） |
| `crates/codexs-server/src/skydive/native_e2e_guardian_tests.rs` | 42 | 1 | 本机回环 E2E：Guardian off 直接放行 + 主控请求体 `reasoning_effort:"medium"` |
| `crates/codexs-server/src/skydive/native_e2e_planner_tests.rs` | 433 | 5 | 本机回环 planner E2E：`/planner` 暂停恢复、Guardian Unavailable/Cancelled 保留 task、Blocked 清 task+notice、confirm 未通过/cancel（带/无 target）notice 上屏（无 `annotations.clear`、`capture_ms>0`）、`safety.started/finished` check_id 配对 |
| `crates/codexs-server/src/skydive/planner_tests.rs` | 797 | 11 | SSE decode 假流/校验、`available_tools`/`instructions`/请求、`decision_schema`/decision、`review_at`、`apply`/`dispatch`（late_report/late_blocking_report/duplicate/HOLD）、`observe`/`command`/safety/confirmation/`submit_text`、stale epoch、Limited 假 SSE 端点 |
| `crates/codexs-server/src/skydive/session_tests.rs` | 799 | 16 | overflow/`merge_voice`；世代门；`run_turn`/session 接线源码扫描；`SessionHost` release/reply/context 与 `CommandMeta`（后两项迁 `planner_wiring_tests.rs`）；B1 帧新鲜度与模型调用期间新帧、B3 `host.release` 先于注入；notice 专用通道（仅 ink/无 History/无 reply）、capture_ms 等待/跳过、首尾截断/限流与接线源码锁 |
| `crates/codexs-server/src/skydive/agent_tests.rs` | 94 | 4 | 候选对/候选组、Guardian off、B5 blocked 语义源码锁（`Blocked` 判定、notice、非 Allowed break） |
| `crates/codexs-server/src/skydive/planner_wiring_tests.rs` | 780 | 18 | B3 review 先 `host.release()` 再 `send_event`、B4 无 pending confirm 的 cancel 不清 task、B5 safety 语义（blocked 清 confirming）、confirm 未通过/cancel notice、`drop_command` 守卫（旧结果/旧 target 不清新 task）、D16 错误链/修复轮失败 trace；agent 内联测试迁入（协议/模型注入/失败 trace）、决策围栏剥离（单行/反引号）、1 次修复重试、会话辅助迁入 |
| `crates/codexs-server/src/skydive/planner_input_tests.rs` | 374 | 6 | 在途 review 被新输入经 `changed` 取消后以最新 task（含 update）立即重评、`/planner pause` 仍取消并暂停、空闲 planner 被新输入唤醒、`observe`/`command` 的 `reschedule` 不取消在途、语音转写与文字输入同走 `submit_text`、源码锁（`revise`/`apply`/`submit_text`） |
| `crates/codexs-ui/src/pages_skydive_tests.rs` | 799 | 21 | 导航、读写往返、校验提示（含 planner）、模式联动、文案扫描、状态机、token/AA、占位/偏高提示（`base_ph_from`/`base_desc_from` Some/None 两态） |
| `crates/codexs-ui/src/ff_ui/forms.rs`（内联） | 247 | 3 | 接口地址占位/说明 Some/None 两态与不含 `/backend-api`、主控模型占位跟随本机 Codex model（回落 `gpt-5`）、`max_frames_high_note` 边界 |
| `crates/codexs-ui/src/pages_skydive/planner.rs`（内联） | 557 | 5 | Planner 10 字段文案/分段表、默认值（enabled=false/step/full/model 空/15/true/low/空）、模型占位（本机 Codex 配置 model）、`tier_desc` 组合文案、读写往返保留未知嵌套键、校验提示含 planner 文案 |
### 6.2 测试读数
- 工作区 `cargo test --workspace`：305 1083；306 1089；308 1098（core 182/ctl 113/server 526/ui 277）；309 1104；311 1107（server 535）；312 1107；313 1104（server 532）；clippy/fmt 退出码 0。`confirmed`
- 增量：285–288 planner 拆出；299–300 适配；302 provider；305 接线；306 codex 1/wiring 8/session 2；308 wiring +7/E2E +2；309 input 6；311 +3；312 提示词；313 回退 309/311（input 9→6，`skydive/` 225 条，含 E2E 14 条）。`confirmed`
  1. `e2e_turn_guardian_commands_and_results_roundtrip`：`input.text.append` → `input.accepted` → `safety.started/finished(allowed)` → `computer.commands`（`batch_seq` 1/2）→ 结果触发第二轮 → `session.closed`。
  2. `e2e_guardian_blocked_sends_no_commands`；3. `e2e_model_failure_sends_error_event`；4. `e2e_say_becomes_on_screen_label`；5. `e2e_say_bubble_precedes_model_action_and_guardian_checks_only_action`；
  6. `e2e_guardian_off_allows_action_and_sends_reasoning_effort`；7. `e2e_planner_limited_directive_report_update_queue`（假 SSE）；8. `e2e_planner_hold_releases_stale_commands`（发 `computer.release`）；
  9. `e2e_planner_pause_resume_via_command`；10. `e2e_generation_gate_discards_stale_command_results`；11. `e2e_planner_guardian_unavailable_and_cancelled_keep_task`；
  12. `e2e_planner_guardian_blocked_clears_task_and_notices`；13. `e2e_planner_confirm_not_granted_notices_on_screen`；14. `e2e_planner_confirm_cancel_notices_on_screen`。
- 结构门禁 `scripts/check-rust-structure.py --root .`：215 个 `.rs` 文件，超限 0、绝对路径 0、unsafe 0。`confirmed`（312 轮读数）
## 7. 未验证与边界
- **真机联调（2026-12-28，252 轮）**：真实 Skydive.exe 接受 host/回环候选、codec、H.264 与数据通道；`input_video_capture_ntp_ms=0` 被 `skipped [stale_context]`（§3.1）。改 `computer.ink` `text1` 后，`say` 文字在真机屏幕顶部显示（22:54–23:21 截图；
  证据 `docs/evidence/skydive/2026-12-28-252-ink-text1-runtime.md`）；`computer.label` 必失败（§4.3）。首次点击偶发 `data_channel_open_timeout` 原因 `unverified`；`skipped [stale_context]` 回执攒批规则 `unverified`。
  312（12-29 会话 `sd-f78d674e`）：5 句语音 → 13 次 `model_request`、9 条 `say:`、83 条命令；03:05Z pen size 3.0/3.5/2.5 被拒（`Invalid pen size. Use 4.0...9.0.`），circle/box 报 `Key … is unavailable…`；未真机复测。`unverified`
- **语音输入（2026-12-28，255 轮）**：23:51 UTC 真机会话客户端上行音频轨（SR `PacketCount: 149`）但 `turns=0`（无语音触发）。加 VAD+ASR 触发后真机 00:09–00:22 UTC 多次语音出转写并回气泡（「听不听得到？」→「听得到，很清楚…」）；
  短句（约 1.1s 含 0.3–0.5s 语音）空转写根因：豆包最终帧 `text:""` 而增量有字（「喂」），桥（doubao-ime-speech 014）已改最终为空回落增量并真机返回「喂」；回复慢 = 静音等待 1.2s（275 后）+ ASR 1.2–2.9s + 主控 2–17s（一次 66s，Magpie/上游）；`audio_clear` 时机 `unverified`。
- **planner 照抄 freefall（285–299）**：Limited 直连真实 `chatgpt.com` 在本机 hosts 劫持下未真机验证（公共 DNS 绕过为推断）；Full 端到端（`codex app-server` + magpie，默认 full 留空跟随 Codex 配置）未真机实测；
  `audio=native` 绕过 planner 直给主控；`gpt-6.3-astra` 在 magpie 是否可用未知（仅 Limited 空模型回落）；旧配置 `planner.mode on/off` 兼容映射（`on`→`enabled=true`、`off`→false，`mode` 取 `step`），旧 `base_url`/`api_key` 不再读取；
  E2E 用假 SSE 端点、真机时延未测；`guardian.mode` 默认 off 改变安全语义（页面可改回 main/separate）；旧 `max_frames`/`frame_interval_ms`/`guardian.mode` 不迁移；`sample_frames` 在 `max_frames=1` 时取最新帧。`unverified`
- **planner 接线修复（305）**：B1 2 秒帧窗口 + epoch 恒 0；B2 发 `computer.release`；B3 `host.release()` 先于注入；B4 cancel 仅 `confirming()` 清 task；B5 仅 `Blocked` 清 task + notice；D16 trace 带 `{e:#}`/raw。未联调。`unverified`
- **`batch_seq` 与 Update 字段**：`batch_seq` 期望初值 1、严格相等后 +1、错误不重置、同批多条（补证 §1 `confirmed`）；每条 Update 必带完整 `command`、`command_id`、`input_video_capture_ntp_ms`（≤0 视为无值），
  `ready` 不能只带 `command_id`（补证 §2 `confirmed`）。仍 `unverified`：`ready` 的 `command` 与 `begin` 是否合并/差异及执行器取哪份、`cancelled` 是否必回 `computer.command.results`、`input_video_capture_ntp_ms` 新鲜度规则。
- **数据通道参数**：客户端 `negotiated=true`、id 0、label `""`、protocol `""`、ordered/reliable、无 DCEP（补证 §3 `confirmed`）；`ordered` 字段名属推断（`unverified`）；服务端以相同参数自建通道配对。
- **无 TTS**：协议没有服务端语音承载，服务端也不发媒体轨；模型 `say` 以 `computer.ink` `text1` 屏幕文字显示（§4.3、§5.1），不发声。`confirmed`（代码、E2E 与真机截图）；**`tool.call` 不执行**：原生后端不发 `tool.call`，收到客户端 `tool.result.submit` 只记日志。`confirmed`
- **`hotkey` 集合**：原生只校验 `name` 非空且无空白；客户端按 bootstrap `acceptedShortcuts`（`Skydive.acceptedShortcuts`）校验，Skydive.exe 无静态表，取值与端点 `unverified`（补证 §5）。`confirmed`（无静态表）/ `unverified`（取值）
- **历史/恢复与附件未实现**：除 `session.created` 回显 offer 的 `history` 与 `state_snapshot.revision`（§4.1）外，不处理 `session.history`/其它字段、`state_checkpoint`、`memory.*`；`input.append` 只回执不解析。`confirmed`
- **模型接口范围**：执行器/Guardian 只支持标准 OpenAI 兼容接口（`/v1/chat/completions`、`/v1/audio/transcriptions`），主控不调用 `/v1/responses`、模型目录或用量端点；
  planner Limited 走 `chatgpt.com/backend-api/codex/responses`、Full 走本机 `codex app-server`；`speed` 只写系统提示词；`reasoning_effort` 随主控请求发送（planner 用自身配置）；Guardian 不带。`confirmed`
- **proxy 分支**：保留原样转发外部 skydive-v1 服务，不解析信令、WebRTC、命令或模型循环；未配置 503 文案提示去「Skydive」页（或改原生后端）。`confirmed`
- **第三方模型适配（306/308）**：probe-306 复跑 3 次 Kimi 3/3 合法 JSON；308 增 notice 专用通道（capture_ms 等待/跳过、首尾截断）、confirm 取消/未通过上屏、blocked 清 confirming、围栏剥离、queue 240 字。未真机联调。`unverified`
- **抓拍口径与坐标（2026-12-28，258 轮）**：候选对 `[base, base+1]` 覆盖 Picture ID 两态（真机 03:00 会话 40 对动作 28 succeeded、2 对双跳走 AllSkipped）；残余约 0–12% 候选对双双跳过（疑似竞态，`unverified`）；
  exact 为整数毫秒边界未观测；同一组两条非 stale 结果（无效 hotkey）未去重、候选组无超时清理（结果丢失时残留到会话结束，不跨会话）；`computer.move` `{"absolute":N}` 是否同 `computer.ink` 按 Screen 空间缩放、非 16:9/125%–150% DPI/多显示器（尺寸由 context 与解码帧动态给出）未真机取证。
- **本机适配（300/302）**：默认 `mode=native`/`reasoning_effort=low`；已有块缺 `mode` 回落 `proxy`；`local_codex_provider_base_url()` 读本机 `config.toml` 供 UI 占位，过滤 `/backend-api`，指定 `model_provider` 失败不落到其它 provider；
  `max_frames>2` 仅提示；`service_tier` 仅 Codex 后端生效、本机取决于网关（`unverified`）；ASR/Guardian 占位用通用示例；主控模型占位跟随本机 Codex model（回落 `gpt-5`）；新建配置需填主控 `base_url`/`model`（默认 native 空配置显示 2 项校验问题）。`unverified`
## 修订记录
- 2026-12-26：初版（`exec-docs233`）；补证回填（`exec-docs233b`）；复核修复（233 轮，`exec-fix233`）：补路由上限 12 MiB、解码线程化/分锁/FU-A 上限、JSONL 日志、发送超时、overflow、ink 键归一化、trimmed mode 回落与 proxy 503 文案（§3.1/§4.1–§4.3/§5.3/§6/§7）。
- 2026-12-28：252 轮（`exec-252`）；回复 `say` 以 `computer.label` 文字气泡下发（§4.3、§5.1、§5.3）、`parse_screen`（§2.2）、抓拍时钟 `capture.rs` 与 `input_video_capture_ntp_ms` 精确换算（§3.1、§4.3、§5.3）、诊断日志、§6 读数与 §7。
- 2026-12-28：252 轮真机复测：`computer.label` 必失败（Key label 错，§4.3、§7），回退 `text ` 前缀，补 `client.error` 日志与 §6 读数；`computer.ink` `text1` 屏幕文字（Ink 字段同层、`points` 点串），气泡每条命令按抓拍候选 `[0, 1]` 连发两条（§4.3、§5.3、§6、§7）。
- 2026-12-28：255 轮语音输入（`VoiceDetector` VAD + watcher 侧 ASR 触发轮次、句尾裁剪、`speech_rms` 诊断，§3、§4.1–§4.3、§5.2、§6、§7）；252 复核修复（`session.closed` 后 150ms 再关 PC、text1 约束、`bubble_capture_candidates`、§4.2 表）。
- 2026-12-28：255 轮续（`exec-255b`）；桥 TASK-014 回落增量修短句空转写；复核 reviewer-255 修复（超时裁剪、语音回写 request、关闭先停 worker/watcher、§5.3/§6 更正）；待处理语音改拼接 `merge_voice`；Guardian 词汇表（`computer.sleep`=等毫秒）、系统提示语音说明。
- 2026-12-28：256 轮（`exec-256`）`reasoning_effort` 随主控请求发送（§1、§5.1）、Guardian `off` 选项（§1、§5.3）；257 轮（`exec-257`）防复述/持续观察提示、`model_error` 等日志、E2E 拆出 `native_e2e_guardian_tests.rs`（§5.1、§6）。
- 2026-12-28：258 轮（`exec-258`）；抓拍基准四舍五入 + 候选对 `[base, base+1]` + 候选组过滤（`CandidateGroups`）、`Frame size` 取抽帧解码尺寸（inspect 仅日志）、坐标约定与 `max_frames` 文案、`parse_inspect`（§2.2、§3.1、§4.2–§4.3、§5.1、§5.3、§6、§7）。
- 2026-12-28：260 轮（`exec-260`）；A 数组 content、B 主音频轨、F `cf-mitigated`、G `skydive_rate_limit`、H Semantics、J 8/7 MiB、K `parse_screen` 兜底（§2.1–§2.4、§3.1、常量表、§5.1、§6）。
- 2026-12-29：274/275/276 轮（`exec-274`/`exec-275`/`exec-276`）；planner 两层（§5.4）、`SessionControl` 世代门与报告回写（§4.4）、执行器提示词/`report`/参数摘要/去重（§5.1）、Guardian 默认 off（§1、§5.3）、
  默认值 max_frames 1 / frame_interval_ms 200、VAD 1200ms / JPEG 85、planner 常量、§6、§7；reviewer-276 复核修复（urgent、关 2 秒提前、`finished`/`waiting_for_user` 暂停执行器、`vision=false`、气泡登记世代）。
- 2026-12-29：285–289（`exec-285`–`289`）planner 照抄 freefall 重做；299（`exec-299`）默认 `tools=full`、`model=""`、`effective_planner_model`（Full 读 `config.toml`、Limited 回落 `gpt-6.3-astra`），UI 同步（§1、§5.4、§6、§7）。
- 2026-12-29：300 轮（`exec-300`）；本机适配：默认 `mode=native`、`reasoning_effort=low`，`local_codex_provider_base_url()` 读本机 Codex 配置供 UI 占位/说明，`max_frames>2` 偏高提示，`service_tier` 文案注明仅 Codex 后端有效（§1、§6、§7）。
- 2026-12-29：302 轮（`exec-302`）；301 复核修复：provider 拆 `skydive_provider.rs` 过滤 `/backend-api`、`effective_planner_model_with` 可注入、`service_tier` 文案、占位示例、§6 同步。
- 2026-12-29：305 轮（`exec-305`）；B1–B5/D16 修复：`frame_fresh`/epoch 恒 0、release、`host.release()` 先于注入、cancel 守卫、blocked 语义、决策失败诊断；拆 `bubble.rs` 等（§3.2/§4.4/§5.4/§6）。
- 2026-12-29：306 轮（`exec-306`）；Full 模式 JSON 约束、决策提取与 1 次重试、planner notice 上屏与限流（§5.4、§7）；agent 内联测试迁 `planner_wiring_tests.rs`（§6）。
- 2026-12-29：308 轮（`exec-308`）；307 复核修复 F1–F11：confirm 未通过/取消 notice 上屏、`drop_command` 守卫、notice 专用通道、capture_ms 等待/跳过、blocked 清 confirming、queue 240、围栏剥离、check_id 配对、稳定窗口、修复轮 trace（§4.4/§5.4/§6/§7）。
- 2026-12-29：309 轮（`exec-309`）新输入走 `revise_input`（不取消在途 review，`urgent` 立即重评，空闲唤醒）；311 轮（`exec-311`）310 复核 F1–F3：stale review 按工具丢弃或 apply 后重评（`input_revision`）、规格行号恢复（§3.1/§4.2/§5.4/§6）。
- 2026-12-29：312 轮（`exec-312`）；主控提示词照 freefall operator 语义：删「等待时不要停」改 turn 结束规则，`COMMAND_GUIDE` 去 `box`/`circle`/`label`（30 命令）、ink pen `size` 4.0–9.0（§5.1、§6、§7）。
- 2026-12-29：313 轮（`exec-313`）；撤销 309/311，planner 调度回退 freefall 原样：删 `revise_input`/`input_revision`/`apply_revision`/stale，新输入经 `revise`→`changed` 取消在途并立即重评，`select!` 只留两支（§4.4/§5.4/§6/§7）。
