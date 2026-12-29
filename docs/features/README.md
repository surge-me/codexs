# features

功能说明：用户可见行为与其判据。

> 现行结论：v0.1 已交付四件套（`codexs-core` / `codexs-server` / `codexs-ctl` / `codexs-ui`），对照旧 `local_backend.py` 的逐路由契约见 `docs/specs/legacy-backend-inventory-routes.md`。

| 功能 | 行为 | 判据 / 位置 |
|---|---|---|
| 伪后端（伪装的后端） HTTPS（chatgpt.com / auth.openai.com） | 监听 `127.0.0.2:443`，按 `config/routes.toml` 分发 438 条路由（150 static + 288 动态） | `crates/codexs-server/src/router.rs`；`docs/architecture/contracts.md` §3 |
| ab 快照服务（ab.chatgpt.com） | 监听 `127.0.0.1:443`；`/v1/initialize*` 返回 `data/ab_initialize.json` 原样字节，其余 204 | `router.rs`；冒烟：字节与快照一致 |
| 未建模路由显式报错 | 默认 404 + `{"error":{"code":"codexs.unmodeled_route",...}}` + JSONL 日志 + 计数；`[unmodeled] mode="empty"` 可兼容旧 `200 {}` | `config/codexs.toml` `[unmodeled]`；`codexs admin unmodeled` |
| 档位与限额窗口 | 档位目录在 `config/plans.toml`：Pro 三档只给周窗口（604800s），其余档位 5h + 周 | `wham_usage` handler；`codexs account set --plan` |
| 用户设置持久化 | `GET/PATCH /backend-api/settings/user`、`account_user_setting` 等读写 `data/fake_user_settings.json`（每次请求从磁盘读最新值、进程级写锁读-改-写、原子写，`_` 前缀键不外泄）；`data/` 下 account / user_settings / statsig / services 与 `routes.toml` / `plans.toml` 外部改动后下一次请求自动刷新快照（`auto_reload` 事件），UI 保存后主动通知 `/reload` | `handlers.rs`、`handlers_personalization.rs`、`refresh.rs`；`codexs settings ...` |
| Statsig gate 开关 | `POST /backend-api/wham/statsig/bootstrap` 注入 user 后返回 `statsigPayload`；gate 名 → ID 用 `h = 31*h + c`（`codex-app-skydive` → `1240807495`） | `codexs feature get/enable/disable` |
| Magpie 上游 | `/backend-api/codex/models` 反代 Magpie 后按 `slug` 去重并把带 `slug` 的条目统一标 `visibility: "hide"`（TASK-253：Magpie 每小时把自己的插件模型再合一次，原样反代会每小时后多一份重复模型）；`/backend-api/codex/wham/models`、`/backend-api/wham/models` 映射为 webview 目录（同 slug 重复时可见条目优先于隐藏条目），`/backend-api/models` 等目录映射按 slug 保留第一条；上游地址取 `data/fake_services.json` 的 `magpie` 块 | `handlers_extra.rs`；失败 502/500 + `handler_error` 日志 |
| 模型接口转发（标准 OpenAI 兼容适配） | 捕获 Codex 自家模型端点并转换成标准 OpenAI 协议：输入框预测（读本地会话 rollout 最近 6 条消息 → `{base}/v1/chat/completions` → 回 Codex 预测结构）、图像生成/编辑（→ `{base}/v1/images/generations|edits`，覆盖 `model`）、转写（→ `{base}/v1/audio/transcriptions`）、实时语音（WebRTC → `POST {base}/v1/realtime/calls` multipart `sdp`+`session`，回 answer SDP + `location` 头 / connections JSON）、听写流式（WebSocket 帧级翻译：Codex 听写 JSON ↔ OpenAI Realtime 转写 `wss://…/v1/realtime?intent=transcription`，上游不支持时显式降级为 `/v1/audio/transcriptions` 整段转写并记 `dictation_fallback`）；`base_url` 可填根地址、`/v1` 地址或完整端点地址；电脑操控实时通道（cua）为 OpenAI 专有通道，原样转发；Skydive 按 `mode` 分支（见下一行）；`base_url` 留空 → 503 并提示去「模型与接口」页填写（Skydive 的 proxy 分支提示去「Skydive」页或改原生后端） | `service_openai.rs` / `prediction_adapter.rs` / `voice_adapter.rs` / `dictation_translate.rs` / `ws_client.rs` / `openai_url.rs`；codexs-ui「模型与接口」页「Codex 各服务的模型接口」（含「将请求」URL 预览） |
| Skydive 原生后端 | （选项名：native「Codexs 自己处理（用下面填的模型接口）」、proxy「转发给外部 Skydive 服务（需另有服务端）」） `skydive.mode=proxy`（默认）原样转发外部 skydive-v1；`mode=native` Codexs 本地终结 `POST /realtime/sd`：WebRTC 数据通道 + H.264/Opus 媒体轨 + OpenAI 兼容模型代理循环（planner 两层：策略模型+执行器、世代门；主控 `/v1/chat/completions`、ASR `/v1/audio/transcriptions`；Guardian 默认 off（可复用主控/独立端点）；默认 max_frames 1/200ms、VAD 1200ms、JPEG 85），下发 `computer.commands`/`computer.safety.*`；201 带 `OpenAI-Cache-Expires-At`（ISO8601 UTC +300 秒；proxy 透传），首事件 `session.created` 回显 `state_snapshot.revision`、`history`、`window_index: 0`（缺项即断），配置存 `data/fake_services.json` 的 `skydive` 块（UI「Skydive」页）；原生只支持 OpenAI 兼容接口；思考强度→reasoning_effort（xlow→minimal、xhigh/2xhigh/3xhigh/max→xhigh）；`input_video_capture_ntp_ms` 取 SR 四舍五入 base、命令发 `[base, base+1]`；`Frame size` 取解码帧尺寸（真机 1024×576=Screen 非 inspect） | `crates/codexs-core/src/skydive_config.rs`、`crates/codexs-server/src/skydive/`、`crates/codexs-ui/src/pages_skydive.rs`；`docs/specs/skydive-native-backend.md` |
| admin API | `/health` `/routes` `/requests` `/unmodeled` `/stats` `GET /codexs/crl` `POST /reload` `POST /shutdown` | `codexs admin ...`、`codexs server ...` |
| 控制台 CLI `codexs` | status / doctor / server / logs / admin / account / auth / feature / settings / hosts / cert / codex-config；写文件前备份 + 原子写 | `docs/guides/quickstart.md`；`crates/codexs-ctl/src/` |
| 证书管理 | 启动/UI 重签经 `ensure_leaf`（缺 SAN、过期或缺 CRL 分发点才用 CA 重签）；`codexs cert show/ensure` | `crates/codexs-core/src/certs.rs` |
| 桌面设置界面 `codexs-ui` | 对齐 Codex 设置页的 eframe/egui 窗口（左侧 7 组分组导航 + 侧栏搜索 + 右侧说明式单列，页头统一操作栏、控件悬停有说明）：概览 / 账号（账号与套餐）/ 模型与助手（模型与接口、Skydive）/ 功能开关（官方功能开关、实验性功能）/ 增强功能（个性化增强、压缩续接）/ 偏好与配置（账号偏好、客户端配置）/ 本地服务（服务与诊断、运行日志），共 12 页；页内再用二级分类标题（`theme::subsection_header`）按主题分块，文案为白话，后台线程执行重活（含 `/health` 轮询）；正常启动时清理残留后端并拉起、退出前停掉后端（TASK-247）；界面主题固定为 freefall 深色 token，`~/.codex/config.toml` 只读 `[desktop]` 字号；写文件经 `write_with_backup`；各页细节见下方「codexs-ui 页面」 | `crates/codexs-ui/src/`；`docs/guides/quickstart.md` §7 |

## codexs-ui 页面

- 模型与接口：含「Codex 各服务的模型接口」（按「语音与听写 / 输入框预测 / 图像生成 / 电脑操控 / 模型列表」五类分块：transcribe / voice / dictation / prediction / images / cua + Skydive 跳转 / magpie；各服务块默认收起、点开编辑，
  已配置标题带「 · 已配置」；接口地址按标准 OpenAI 兼容地址解析，每块下方「将请求」显示最终 URL；预测块内三处开关（桌面端 / 服务端 / Statsig gate `4290031608`）
  可直接切换并带「全部打开（3 项）」按钮；cua 标注 OpenAI 专有；Skydive 块改为「已移至『Skydive』页配置」说明 +「去 Skydive 页」跳转按钮；
  「主模型：Codex 原生模型（默认）」开关（只影响主模型，候选 15 个内置原生模型）+
  各服务「改用其他家的接口」开关（关 = Codex 原生不转发，开 = 走其他家））。
- Skydive：电脑操控助手后端配置页（运行模式 proxy/native，选项名「转发给外部 Skydive 服务（需另有服务端）」/「Codexs 自己处理（用下面填的模型接口）」、主控模型与 vision/audio、ASR、Guardian、默认思考强度/速度、抽帧间隔与每轮最多帧数、策略规划（Planner）卡（模式分段、端点 3 字段、间隔秒、报告触发开关））；
  页面视觉（261）：hero 深空渐变带（Drop 标 + 状态胶囊）+ 卡片分区，运行模式/音频/Guardian 用胶囊分段控件。
  保存时只覆盖 `data/fake_services.json` 的 `skydive` 块已知键、先自动备份原文件，保存后通知本地服务重载；细节见 `docs/guides/quickstart.md` §7 与
  `docs/specs/skydive-native-backend.md`。原生后端把模型回复 `say` 以屏幕文字气泡下发（`computer.annotations.clear` + `computer.ink`
  `text1`，坐标取 offer `session.context` 的 `Screen W×H` 坐标空间；命令带 `input_video_capture_ntp_ms` = 入站 RTCP Sender Report
  换算的最新视频帧抓拍 NTP 毫秒（四舍五入为 base），客户端按它匹配抓拍队列，每条命令（气泡与动作）按候选 `[base, base+1]` 连发（基准 0 只发 0；258 轮）。语音输入（255 轮）：麦克风音频走
  WebRTC 音频轨，服务端 VAD 检测句尾 → ASR 转写即用户请求 → 照常回气泡。真机验证：文字显示在 Skydive 屏幕顶部（规格 §4.3、§5.2、§7）。
- 官方功能开关（原「实验功能」页）：34 条具名 gate（33 条具名功能 +「输入框预测」`4290031608`）按 7 类分块（输入与对话 / 会话与历史 / 界面与项目 /
  存储与性能 / Daybreak 与 Dot / 工具与网络 / 模型、账户与其它）；具名配置开关 6 个配置 35 个布尔参数按配置分 6 类；
  服务端功能开关 10 个（含输入框预测）分 2 类（输入与额度 / 账号安全与 Flora 浏览器）；其余 1410 条编号开关仍在「高级：全部开关」折叠区；
  分类表在 `crates/codexs-ui/src/feature_categories.rs`，单测保证每个开关恰好出现一次。
- 实验性功能（Codexs 自带增强，非官方）：按 3 类分块（模型与档位：全档位解锁、强制显示全部思考档位；持续模式与压缩：全模型持续模式、关闭自动压缩；守护：持续模式守护）；
  规格见 `docs/specs/experimental-features.md`。
- 个性化增强（独立页，原「增强设置」子页签）：Codexs 作为伪后端（伪装的后端）把 Codex 桌面端『个性化』的六项设置与自定义指令翻译成风格指令，
  写入全局 `AGENTS.md` 的 Codexs 个性化托管块（`codex_home/AGENTS.md`，符号链接跟随真实文件写入）；显示开关与状态（已生效并同步 / 未同步 / 已关闭 / 出错）、
  目标文件、托管块是否存在与错误、逐行摘要当前个性化设置并等宽只读预览指令；底部「立即同步」「刷新」。
- 压缩续接（独立页，原「增强设置」子页签）：在 `AGENTS.md` 追加续接托管块，要求压缩摘要写「## 接续状态」、压缩后从它继续未完成动作（提示词级约束、新回合生效、不能保证 100%）；
  显示开关、状态、错误与续接指令只读预览；底部「立即同步」「刷新」。两页共用守护：界面存活时每 10 秒自动补同步，错误横幅 60 秒节流；规格见 `docs/specs/enhanced-settings.md`。
- 账号偏好：7 个已知偏好项按 3 类分块（隐私与权限 / 界面与回答 / 密码与语音）；未知键收在「高级：自定义项」。
- 客户端配置：`[desktop]` 60 个布尔开关，相关 13 个按 3 类分块（输入与预测 / 语音与听写 / 界面与显示），其余 47 个收在「全部桌面开关」；`[features]` 91 条中文名、198 个已知键，可添加/删除。
- 服务与诊断 / 运行日志：体检 9 项按 4 类分块（服务与连通 / 域名与证书 / 配置与数据 / 账号与请求）；见 `docs/guides/quickstart.md` §7。
