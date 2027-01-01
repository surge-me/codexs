# Codexs 架构契约（v0.1，实现方必须遵守）

> 现行结论：本页是 crate 边界、配置格式、路由清单、admin API、日志与 CLI 的冻结契约。
> 任何实现偏离本页 ⇒ 先改本页并说明理由，再改代码。

## 1. 工作区与职责

| crate | 职责 | 不做什么 |
|---|---|---|
| `codexs-core` | 配置模型、账号、档位目录、Skydive 配置（`skydive_config`）、JWT、路由清单解析与匹配、Statsig 快照、用户设置、路径展开、错误类型 | 不做网络 I/O；不构造 HTTP 响应 |
| `codexs-server` | HTTPS 假后端（chatgpt.com / auth.openai.com / ab.chatgpt.com）+ admin API + 请求日志 + 路由分发 + 响应构造 + Skydive 原生后端（信令/WebRTC/媒体/模型代理循环） | 不直接改 Codex 客户端文件 |
| `codexs-ctl`（二进制 `codexs`） | 控制面 CLI：server 生命周期、账号/档位/开关/设置、auth.json、hosts、cert、Codex config.toml、doctor | 不自己监听端口；只经 admin API 或文件读写 |
| `codexs-ui`（二进制 `codexs-ui`，eframe/egui） | Codex 设置页风格的桌面界面：左侧 7 组（概览 / 账号 / 模型与助手 / 功能开关 / 增强功能 / 偏好与配置 / 本地服务）共 12 页（概览、账号与套餐、模型与接口、Skydive、官方功能开关、实验性功能、个性化增强、压缩续接、账号偏好、客户端配置、服务与诊断、运行日志），页内再按主题加二级分类标题；复用 `codexs-ctl` 库与 `codexs-core`；正常启动时清理残留后端并拉起，退出前停掉后端 | 不自己监听端口；写文件一律经 `codexs_ctl::files::write_with_backup` |

依赖方向：`codexs-server → codexs-core`，`codexs-ctl → codexs-core`，`codexs-ui → codexs-core + codexs-ctl`；server 与 ctl/ui 互不依赖。

`codexs-server` 额外依赖（Skydive 原生后端）：`webrtc = "=0.17.5"`（DTLS 走 rustls + ring）、`opus 0.4.0`、`openh264 0.9.10`、
`image 0.25`（`jpeg` 特性）；OpenH264 与 libopus 静态链接，构建需 MSVC C++ 工具链与 cmake，nasm 可选（缺失时自动降级纯 C/C++）。
证据：`docs/evidence/skydive/2026-12-26-233-rust-webrtc-spike.md`。

## 2. 配置：`config/codexs.toml`

字段与 `codexs-core::config::CodexsConfig` 一一对应（`deny_unknown_fields`，拼错键直接报错）：

```toml
[server]
chatgpt_listen = "127.0.0.2:443"   # chatgpt.com / auth.openai.com
ab_listen      = "127.0.0.1:443"   # ab.chatgpt.com
admin_listen   = "127.0.0.1:8787"  # 仅回环
[server.tls]
ca_cert = "data/certs/ca.crt"
ca_key  = "data/certs/ca.key"
chatgpt_cert = "data/certs/backend.crt"
chatgpt_key  = "data/certs/backend.key"
ab_cert = "data/certs/server.crt"
ab_key  = "data/certs/server.key"
chatgpt_san = ["chatgpt.com", "*.chatgpt.com", "auth.openai.com", "api.openai.com", "*.openai.com", "chat.openai.com"]
ab_san = ["ab.chatgpt.com"]
validity_days = 3650

[data]
dir = "data"
account = "fake_account.json"            # 相对 data.dir
user_settings = "fake_user_settings.json"
services = "fake_services.json"
statsig_snapshot = "ab_initialize.json"

[routes]
manifest = "config/routes.toml"
responses_dir = "config/responses"

[plans]
catalog = "config/plans.toml"

[unmodeled]
mode = "error"      # "error" = 404 + 错误体；"empty" = 200 {}
status = 404

[log]
file = "logs/server.jsonl"
level = "info"

[client]
codex_home = "~/.codex"
hosts_file = "{system_root}/System32/drivers/etc/hosts"
codex_exe  = "{program_files}/WindowsApps/OpenAI.Codex_*__2p2nqsd0c76g0/app/resources/codex.exe"
```

`[client] codex_exe` 可选（缺省空路径，与 `config.rs` 的 `#[serde(default)]` 一致）；路径占位符只支持 `~`、
`{system_root}`、`{program_files}`（`{program_files}` 读 `ProgramFiles` 环境变量），未知 `{...}` 报错；
路径段内可含 `*` 通配（枚举匹配目录，取最终文件 mtime 最新者）。详见 `crates/codexs-core/src/paths.rs` 与
`docs/specs/experimental-features.md` §4。

本地开发 CA 与叶子证书：`codexs cert init [--force]`、`codexs cert ensure` 与 UI 诊断「重新生成证书」共用
`codexs_ctl::certificates::ensure_or_init`。CA 缺失时生成自签本地开发 CA（CN=`Codexs Local Development CA`，
有效期 `max(3650, tls.validity_days×2)` 天、上限 36500 天）；已有 CA 保持不变，并校验 BasicConstraints CA=true、
KeyUsage keyCertSign、自签与 SPKI/`ca.key` 匹配；`--force` 在任何写盘前先备份旧 CA 与叶子，再强制重建。
叶子由 `codexs-core::certs::ensure_leaf` 按当前 CA 签发/重签，校验 CA 签名与 issuer、SAN、过期、CRL 分发点、
叶子 cert/key SPKI 匹配；损坏叶子按需重签。`codexs-server` 启动、CLI 与 UI 均先备份旧 cert/key 再写；
成对写入失败时恢复旧文件或清理新建文件。叶子写入 CRL 分发点 `http://<admin_listen>/codexs/crl`
（`0.0.0.0`/`localhost` 归一为 `127.0.0.1`，`[::]` → `[::1]`）；CA 私钥兼容旧 PKCS#1（`RSA PRIVATE KEY`）与
新生成的 PKCS#8，由 `load_ca_key_pair` 统一加载。`ca.key` 仅用于本地开发，不得提交到公开仓库或分发。
admin 路由 `GET /codexs/crl` 用 CA 现签空 CRL（DER，`application/pkix-crl`，`nextUpdate` = 今天 UTC + 7 天，AKI = CA 的 SKI）。
原因：schannel 客户端（如 Skydive.exe 的 URLSession / libcurl）默认做吊销检查，证书无分发点时以 `CRYPT_E_NO_REVOCATION_CHECK` 拒绝握手。

## 3. 路由清单：`config/routes.toml`

`[[route]]` 数组，按文件顺序匹配、先到先得（具体模式写在宽模式之前）。字段见 `codexs-core::routes::RouteDef`：

- `id`：唯一，日志与 admin API 用它；`handler`：`static` 或动态 handler 名；`host` 缺省 = 任意；
- `method` 缺省 `GET`，`*` = 任意；`path`：精确 / `{param}` 单段占位 / 末尾 `*` 前缀；
- `static` 必须给 `body`（相对 `responses_dir` 的 JSON 文件）；`status` 可选。

请求体编码口径：动态 handler 读 JSON 时先按 UTF-8 解码，失败回退 GBK（Windows 下经系统代码页 936 严格转换，非 Windows 直接视为失败）；
UTF-8 与 GBK 都失败时返回 400 `codexs.handler_error` 并记日志（不静默 200）；空体视为 `{}`，可解码但 JSON 语法非法仍按旧语义视为空补丁。

动态 handler 名（server 侧 `handlers::dispatch` 注册表；`config/routes.toml` 的 `handler` 只能取下表的值或 `static`）：

| handler | 说明（响应形状以 `docs/specs/legacy-backend-inventory.md` 为准） |
|---|---|
| `oauth_token` | POST auth.openai.com `/oauth/token` → `token_response(account)` |
| `auth_accounts` | auth.openai.com `/api/accounts` → 单账号列表 |
| `auth_session` | `/api/auth/session` → `sessionToken` + user |
| `accounts_check_v4` | `/backend-api/accounts/check/v4-2023-04-27`、`/v5` |
| `accounts_check_wham` | `/backend-api/wham/accounts/check`、`/backend-api/api/codex/accounts/check` |
| `accounts_optimized_check` | `/backend-api/accounts/optimized/check` |
| `accounts_workspace_settings` | `/backend-api/accounts/{id}/settings` |
| `me` | `/backend-api/me` |
| `wham_profiles_me` | `/backend-api/wham/profiles/me` |
| `profiles_me` | `/backend-api/profiles/me`、`/profiles/me/page` |
| `billing_info` | `/backend-api/payments/billing_info` |
| `aura_identity` | `/backend-api/aura/identity` |
| `aura_site_status` | `/backend-api/aura/site_status`（`{"feature_status":{"agent":false,"page_content":false}}`；两字段是阻止位，`true` 会触发 `site_status_blocked`） |
| `wham_usage` | `/backend-api/wham/usage`（窗口取自 `PlanCatalog`；query `source=skydive` 时响应增加与 `rate_limit` 同值的 `skydive_rate_limit`，其它 query 不变） |
| `wham_models` | `/backend-api/codex/wham/models`、`/backend-api/wham/models`（读 Magpie 上游） |
| `models_catalog` | `/backend-api/models`、`/backend-api/models/`、`/backend-api/tpp/models`、`/backend-api/tpp/models/`（读 Magpie 上游；TASK-236 补 models 尾斜杠变体） |
| `codex_models` | `/backend-api/codex/models`（反代 Magpie 后按 `slug` 去重、带 `slug` 条目统一标 `visibility: "hide"`，防止 Magpie 每小时把插件模型再合一次导致重复；仅 200 且含 `models` 数组时改写，非 200/非 JSON/无 `models` 数组原样透传；缺 `magpie` 块 500、上游失败 502）（TASK-253；`magpie_proxy` 保留为通用原样反代，无路由引用） |
| `pricing_config` | `/backend-api/checkout_pricing_config/configs/{cc}` |
| `daily_workspace_usage` | `/backend-api/wham/usage/daily-workspace-user-credit-usage`（query `balance_unit`） |
| `settings_user` | `/backend-api/settings/user`（GET 读；PATCH/PUT/POST 写 `UserSettings`；读写均以磁盘 `fake_user_settings.json` 为准：`load_fresh` 读盘、`update` 进程级写锁读-改-写，读失败 500 不回退内存）（TASK-217） |
| `settings_account_user_setting` | `/backend-api/settings/account_user_setting`（query `feature`/`value` 写；同上走磁盘单一真源） |
| `daybreak_safety_training` | `/backend-api/settings/daybreak_safety_training`（同上走磁盘单一真源） |
| `user_system_messages` | `/backend-api/user_system_messages`（GET 全量文档；PATCH 合并写 `data/fake_personalization.json`，14 项 feature 与 `UserSettings` 联动，同步段走 `update`）（TASK-217） |
| `user_granular_consent` | `/backend-api/user_granular_consent`（`_granular_consent` 落盘不回显；走磁盘单一真源） |
| `wham_settings_user` | `/backend-api/wham/settings/user`（扁平 cloud 偏好；PATCH/PUT/POST 合并写 `data/fake_cloud_prefs.json`，含 `user`） |
| `statsig_bootstrap` | POST / GET `/backend-api/wham/statsig/bootstrap`（handler 不读请求体，回 `{"statsigPayload":…}`；TASK-236 补 GET） |
| `wham_remote_control` | `/backend-api/wham/remote/control*`（`/mfa_requirement` → `{requirement:"not_required"}`；`/clients` → `{items:[],cursor:null}`、`DELETE /clients/{id}` → `{}`；`POST /client/pair` → `{environment_id}`；`/refresh` 结尾 → `{}`）（TASK-208 P2-7） |
| `wham_browser_settings` | `/backend-api/wham/browser/settings`（GET 读；写方法合并 `preferences` 与 `rule_updates` 落盘 `data/fake_browser_settings.json`，`revision` 递增并回完整文档）（TASK-208 P2-6） |
| `notifications_settings` | `/backend-api/notifications/settings`（GET 分类/选项；写方法按 `updates`/`page_slack` 合并写 `data/fake_notifications.json`） |
| `settings_voices` | `/backend-api/settings/voices`（按 `spoken_language`/`voice_mode` 返回声音目录，含 `selected`） |
| `saved_credentials_item` | `/backend-api/saved-credentials/*`（DELETE → `{"status":"deleted"}`） |
| `password_manager_1password` | `/backend-api/password-managers/1password` |
| `mcp_jsonrpc` | `/backend-api/ps/mcp`、`/backend-api/wham/apps`（JSON-RPC；通知 204） |
| `plugin_detail` | `/backend-api/ps/plugins/{plugin_id}`（写作风格插件返回顶层 raw；其它 id 保持旧占位；`disabled_skill_names` 按 `data/fake_skill_state.json` 联动）（TASK-208 技能联动） |
| `plugin_canonical_app` | `/backend-api/ps/plugins/canonical-app/{app_id}`（写作风格 app 返回顶层 `plugin_id` + raw；`disabled_skill_names` 按 `data/fake_skill_state.json` 联动） |
| `ps_plugins_installed` | `/backend-api/ps/plugins/installed`（已安装返回 `[raw]`，状态存 `data/fake_plugins.json`；`disabled_skill_names` 由 `handlers_extra7::plugins_installed` 按 `data/fake_skill_state.json` 回填） |
| `ps_plugins_enable` | POST `/backend-api/ps/plugins/{plugin_id}/enable`（置 `enabled=true`） |
| `ps_plugins_install` | POST `/backend-api/ps/plugins/{plugin_id}/install`（置已安装/启用并写 `installed_at`） |
| `ps_plugins_uninstall` | POST `/backend-api/ps/plugins/{plugin_id}/uninstall`（置未安装/停用并清空 `installed_at`） |
| `ps_plugins_write_noop` | POST `/backend-api/ps/plugins/{plugin_id}/disable|ensure|archive` 与 GET `/archive` → `{}`（不改 PID 状态机） |
| `memories_item` | `/backend-api/memories/{memory_id}`（DELETE → `{"success":true}`；其余 → 记忆对象）与 `/memories/{memory_id}/status`（PATCH → `{"success":true}`，其余 `{}`） |
| `trusted_contact` | `/backend-api/trusted_contact` 与 `/trusted_contact/{id}`（写方法读 body 生成联系人，id 路径回显 id；DELETE → `{"success":true}`；其余 → `{"contacts":[]}`） |
| `ps_v2_connector_auth_methods` | `/backend-api/ps/v2/connectors/{connector_id}/auth_methods` → `{"auth_methods":[]}` |
| `aip_connector_detail` | `/backend-api/aip/connectors/{connector_id}`（连接器对象；`links` 回 `{}`） |
| `aip_connector_link` | `/backend-api/aip/connectors/{connector_id}/link` → `{"link":null}`；`/aip/connectors/links/{id}` GET → `{"link":null}`，PATCH/POST/DELETE → `{"success":true}` |
| `aip_connector_tos` | `/backend-api/aip/connectors/{connector_id}/tos` → `{}` |
| `accounts_mfa_enroll` | POST `/backend-api/accounts/mfa/enroll` → `{session_id, factor:{id}}`（过消费点 zod） |
| `accounts_email_action` | POST `/backend-api/accounts/{change_email,add_email}/{begin,verify}` → `{"success":true}` |
| `subscriptions_renew_action` | GET `/backend-api/subscriptions/renew/preview`、POST `/renew` → `{currency:"USD",renewal_date:null,schedule_replacement_type:null,default_payment_method:null}` |
| `payments_stripe_client_bootstrap` | GET `/backend-api/payments/stripe_client_bootstrap` → `{publishable_key, currency, additional_setup_payment_method_types}` |
| `payments_payment_method_action` | POST `/payments/payment_method/default|backup` → `{"success":true}`；`/{id}/finalize` 回 `canonical_payment_method_id` 与 `mandate_status:"active"` |
| `wham_user_rules` | GET/PUT `/backend-api/wham/user-rules`（按 `dotId` 读写 `{dotId,instructions,revision}`，落盘 `data/fake_user_rules.json`） |
| `code_review_repo` | `/backend-api/wham/settings/code_review/{repo_id}` |
| `credential_reconcile` | `/backend-api/flora/browser/credential-operations/{opid}/reconcile` |
| `conversation_detail` | `/backend-api/conversation/{cid}`（`path.count('/')==3`） |
| `conversations_root` | `/backend-api/conversations`（PATCH 读 body） |
| `transcribe` | POST `/backend-api/transcribe`（`transcribe` 块 `base_url` 或 `api_key` 为空、或请求体为空 → `{"text":""}`；否则 `POST {base}/v1/audio/transcriptions`（地址规范化，填根地址 / `/v1` 地址 / 完整端点均可），解析上游 `text`，非 200 → 502）（TASK-224） |
| `skydive_proxy` | `/realtime/sd`（host `chatgpt.com`；`skydive.mode` 为 `native`（忽略大小写与首尾空白）时走 Codexs 原生后端 `skydive::handle_signaling`：校验 offer 后 201 返回 `session.id` + SDP answer（响应头 `OpenAI-Cache-Expires-At` = 当前时间 + 300 秒的 ISO8601 UTC；客户端缺失该头会销毁连接）；数据通道首事件 `session.created` 回显 offer 的 `state_snapshot.revision`、`history` 并带 `window_index: 0`（缺任一项客户端销毁连接），400/413/503/500 语义与数据通道事件面见 `docs/specs/skydive-native-backend.md`；`proxy`（默认）原样转发到 `skydive` 块 `{base_url}{path}`，`model` → `X-Skydive-Model`，上游的 `OpenAI-Cache-Expires-At` 响应头原样透传，`base_url` 留空 → 503） |
| `voice_proxy` | `/realtime/v1/voice/connections`、`/backend-api/wham/realtime/calls`（host `chatgpt.com`；`voice` 块留空 → `calls` 与 `connections` 统一 503 + 可读 `detail`（实现见 `handlers_extra7.rs::voice_proxy_ext`、`voice_adapter.rs`）；配置后适配为 OpenAI GA WebRTC `POST {base}/v1/realtime/calls` multipart `sdp`+`session`：calls 类去 `delegation`/`initial_items`/`voice_session_id`、`voice`→`audio.output.voice`、`type:"realtime"`、`model` 覆盖，回 answer SDP + `location: /v1/realtime/calls/<call_id>`；connections 类 `{app,transport}` → 同上游，回 `{call_id, transport:{sdp}}`；上游非 2xx 透传；缺 SDP → 400）（TASK-225） |
| `cua_proxy` | `/realtime/cua`（host `chatgpt.com`；OpenAI 专有通道，原样转发到 `cua` 块 `{base_url}{path}`，`model` → `X-Cua-Model`；留空 → 503） |
| `prediction_proxy` | `/backend-api/codex-app-server/prediction`（host `chatgpt.com`；`prediction` 块 `base_url` 留空 → 503、`model` 留空 → 503；仅支持 thread 类请求：先只读查 `{codex_home}/state_5.sqlite` 的 `threads.rollout_path`（相对/绝对路径，须在盘；失败忽略），未命中再在 `sessions` 与 `archived_sessions` 递归找 `-{threadId}.jsonl` / `-{threadId}.jsonl.zst`（多命中取 mtime 最新）；明文倒读、zst 流式解压（多帧）均只留尾部 ≤4MB 窗口，再取最后 6 条 user/assistant 消息（过滤 AGENTS.md / `<…>` 注入）→ `POST {base}/v1/chat/completions`（body 仅 `{model, messages}`，Bearer 头）→ 取 `choices[0].message.content` 去引号截断 → 回 `{suggestion, responseId, sourceTurnId, sourceThreadId, model, generationTrigger}`；会话不存在 / 空建议 / 非 thread 类 → 404，文件存在但读取/解压失败 → 500 `codexs.handler_error`，上游非 200 → 502；404/503 业务拒绝体 `{"detail":"…"}`，上游非 200/连接失败 502 走 `codexs.handler_error`）（TASK-224、TASK-236） |
| `dictation_proxy` | `/backend-api/dictation/stream`、`/backend-api/dictation/v2/stream`（host `chatgpt.com`；`dictation` 块 `base_url` 留空 → 503；带 `Upgrade: websocket` 的请求由 Codexs 回 101 并启动帧级翻译器，详见下方「听写流式翻译器」；非升级请求仍普通转发到 `{base}{path}`）（TASK-225） |
| `images_proxy` | `/backend-api/codex/images/generations`、`/backend-api/codex/images/edits`（host `chatgpt.com`；`images` 块 `base_url` 留空 → 503；映射为 `POST {base}/v1/images/generations` 或 `…/v1/images/edits`（地址规范化；base 粘了另一个图像端点时替换尾段）；JSON 请求体是对象且配置了 `model` 时覆盖 `model`；不带 `X-Images-Model`；上游状态/体/Content-Type 透传）（TASK-224） |
| `no_content` | 204 空体（`/backend-api/codex/analytics-events*`、`/ces/*`） |
| `notifications_center` | `/backend-api/notifications/counts` → `{unread_count,read_count,total_count}`；`/notifications/grouped` → `{items:[],counts,next_cursor:null}`；`/notifications/mark-read` → `{}`（TASK-205 P1-16） |
| `automations` | `/backend-api/automations`（GET/POST 同体）与 `/automations/query` → `{items,cursor:null}`；`/automations/save` 建/改、`/automations/set_status` 切启停、`/automations/remove` 删，落盘 `data/fake_automations.json`；`/automations/schedule_policy` → `{minute_schedule_available:true,max_iterations_per_hour:-1}`；`/automations/run-on` → `{}`；`/automation/{automation_id}` → 任务对象（未知 404）（TASK-205 P1-17） |
| `pins` | GET `/backend-api/pins` → 固定项数组（可按 `item_type` 过滤）；POST/DELETE `/pins/{item_type}/{item_id}` 落盘 `data/fake_pins.json` 并回 `{"success":true}`（TASK-205 P1-18） |
| `record_voice` | `/backend-api/record/settings/preferences`（GET 读；写方法合并 `featureEnabled` 并同步 `configuredFeatureEnabled`）、`/record/notes` → `{notes:[],nextCursor:null}`、`/record/hosted-meetings`（POST 建会话回 `{session_id,state:"queued"}`）、`/conversation/voice/status` 回显 `voice_status_request_id`，落盘 `data/fake_record.json`；另 `GET /record/hosted-meetings/active` → `{items:[],next_cursor:null}`、`GET /record/hosted-meetings/{session_id}` → 会议对象（未知 404 + `{"detail":"Hosted invitation not found"}`）、`POST .../cancel` → 回显 `session_id` 且 `state:"complete"`、`DELETE /record/notes/{note_id}` → `{}`（`deleted_note_ids` 落盘）、`GET /record/calendar/agenda` → 空议程（TASK-205 P1-15、TASK-208） |
| `tbo_onboarding` | `/tbo/{tbo_id}/computers` → `{thread_id,computers:[],local_computer_access_disabled_by_admin:false}`；`/tbo/onboarding/connections` → `{provider,can_skip,disclosure_markdown,google_disclosure_markdown,connectors:[]}`（TASK-205 P1-20） |
| `tbo_by_thread`（static，`status = 404`） | GET `/backend-api/tbo/by-thread/{thread_id}` → 404 `{"error":{"message":"local fake backend: no tbo profile for this thread","type":"invalid_request_error","code":"not_found"}}`；客户端 `VZiT.p` 把 404 当 null（该线程无 tbo 档案），路由写在 `tbo_computers` 之前（TASK-219） |
| `favicon_ico`（static，`status = 404`，host `chatgpt.com`） | GET `/favicon.ico` → 404 `{"error":{"message":"local fake backend: no favicon","type":"invalid_request_error","code":"not_found"}}`；客户端 webview 启动时请求一次，建模后不计入未建模（TASK-223） |
| `ps_skill` | GET `/ps/plugins/{plugin_id}/skills/{skill_name}` → 技能对象（含 `skill_md_contents`/`included_files`/`status`）；POST `.../enable|disable` → `{}`，开关落盘 `data/fake_skill_state.json`（TASK-205 P1-21/22） |
| `wham_user_preferences_configs` | GET `/wham/settings/configs/user-preferences` → `{configs:{},security_review_credits_available:false}`（TASK-205 P1-32） |
| `accounts_notices` | `/backend-api/accounts/restrictions/notice` → `{"restriction":null}`；`/accounts/warnings/notice` → `{"warning":null}`；`/accounts/data_usage_for_training` → `{"data_usage_for_training":"permitted"}`（TASK-205 P1-6/7） |
| `accounts_sessions_revoke` | POST `/backend-api/accounts/sessions/revoke`、`/accounts/logout_all`、`/accounts/trusted_devices/revoke`、`/trusted_devices/revoke`、`/client_applications/{client_id}/permissions/revoke` → `{}`（TASK-205 P1-5） |
| `accounts_security` | `/backend-api/accounts/security_settings/info` → `{advanced_protection_mode_enabled:false,aas_eligible:false}`；`/accounts/security_settings/advanced_protection_mode/disable` → `{}`；`/cyber_verification/status` → `{tac1_enabled:false}`；`/accounts/security/session_review/acknowledge`、`/accounts/deactivate` → `{}`；`/accounts/transfer/copy|recover` → `{success:true}`；`/accounts/transfer/status` → `{status:"succeeded"}`；`/accounts/user_events` → `{events:[],next_cursor:null}`（TASK-207 P1-1/2/3/43、P2-18） |
| `payments_wallet` | `/accounts/{account_id}/customer-balance` → `{balance:0,currency:"USD",balances:{usd:0},has_redeemed_gift_card:false}`；`.../complete_payment/invoice_details` → 三个 false；`/payments/invoice-expensing` → `{enabled:false,eligible:false,destination:null,email:null}`；`/payments/invoice-expensing/{invoice_id}/send` → `{}`；`/payments/billing/mandate-authorization` → `{status:"not_required"}`；`/payments/checkout/{processor_entity}/{checkout_session_id}` → 回显 + `show_ads_credit_banner:false`；`POST /payments/payment_method` → `{status:"not_required",client_secret:null}`（TASK-207 P1-34/35、P2-16） |
| `ps_v2_links` | `POST /ps/v2/links/credentials` → 回显 `{id,connector_id}`；`/ps/v2/links/{link_id}` → `{id,name,is_read_only:false}`；`POST /ps/v2/links/siwc/start` → `{status:"fallback"}`；`/ps/v2/service_accounts/{id}/workspace_connections` → `{available:true,links:[]}`、`.../workspace_connections/{link_id}` → 回显；`.../link_shares` → `{links:[]}`；`/ps/v2/workspace_connections/deployment_choices` → `{allowed:false,catalog_lookup_failed:false,choices:[]}`（TASK-207 P1-24/27/28） |
| `aip_connectors_v2` | `POST /aip/connectors/links/{noauth,oauth,api_key}`、`/aip/connectors/mcp`、`/mcp/refresh_actions`、`/mcp/oauth_config`、`/service_accounts/links/list|api_key`、`DELETE /service_accounts/links/{link_id}`、`/aip/connectors/batch`、`/email/{send_email,unsend_email,send_email_status}`、`/github/has_installations` 的最小结构（TASK-207 P1-25） |
| `ps_plugin_detail` | 7 个内置插件（box/salesforce/slack/notion/gmail/google-drive/google-calendar）的 `GET /ps/plugins/{id}` → 顶层 raw（含非空 `canonical_app_id`/`release`）；`write_like_me` 委托 `plugin_detail`；`disabled_skill_names` 按 `data/fake_skill_state.json` 联动（TASK-207 P1-46、TASK-208） |
| `ps_plugin_admin` | `GET /ps/plugins/{plugin_id}/templates/{template_id}` → 模板对象；`POST .../instantiate` → `{connector}`；`GET /ps/plugins/admin/{plugin_id}` → `{id,scope:"GLOBAL",workspace_id:null}`；`GET /ps/plugin-shares/{share_key}` → `{plugin_id:"",share_key}`；`/ps/connectors/by-template` → `{connectors:[]}`（TASK-207 P1-26/29/30） |
| `wham_code_hosting` | `GET /wham/github/installations/v2` → `{app_installation_url:null}`；`/wham/github/list-repositories` → `{repositories:[],total_count:0}`；`POST /wham/gitlab/operations/read-discussions` → `{activityItems:[],currentUser:null}`；`/read-media` → `{contentsBase64:"",mimeType:"application/octet-stream"}`；其余 `/wham/gitlab/operations/*` → `{}`（TASK-207 P1-41） |
| `startups_benefits` | `/startups/benefits/eligibility` → `{eligible:false,api_org_id:null,workspace_id:null}`；`/partners` → `{partners:[]}`；`/accounts/{id}/api-organizations` → `{organizations:[]}`；其余 `/startups/benefits/*` → `{}`；`/product-account-links/.../ads-benefits/{program_id}` → `{}`；`.../shipyard_{api,workspace}_credits/claim` → `{outcome:"no_credit",...}`；其余 `/product-account-links/*` → `{}`（TASK-207 P1-36） |
| `profiles_bazaar` | `/user_segments/{business_upsell,codex_surface_usage}` → `{}` / `{segments:{}}`；`/bazaar/{history,preferences}` → `{...,cursor:null}`；`DELETE /bazaar/profile`、`POST /settings/user/bazaar/consent/seen` → `{}`；`/profiles/me/page/pins`（含 `DELETE .../pins/{pin_id}`）→ `{pins:{items:[]},page_version:1}`；`.../pin_options` → `{items:[],next_cursor:null}`；`/profiles/v2/me/page/pins` GET → `{items:[],page_version:1,max_pins:8}`、PUT → `{pins,pinned_ids:[],page_version:1,max_pins:8}`；`/profiles/me/sticker-layout` → `{placements:[],layout_version:1}`；`/profiles/me/stats/streak` → `{current_streak_days:0}`（TASK-207 P1-37/38/39） |
| `flora_settings` | `/flora/browser/{passkeys/{id},form-fill,handoff,qr-code,preview/availability,preview/startup}`、`/flora/subagent/thread/turns`、`/flora/browser/password-managers/{provider}/access-requests[/status]`、`POST /password-managers/1password/enrollment`、`/password-managers/*` → `{}`、`/flora/workspace/reset` → `{}`、`/dictation/{custom_dictionary,words,...}` 字典列表、`POST /dictation/upload-asset` → `{}`、`POST /memories/about_you/summary/{regenerate,stream}` → SSE `started`/`section_types`/`done`（TASK-207 P1-40/44/10、P2-17） |
| `notifications_read` | POST `/backend-api/notifications/{notification_id}/read`、`/notifications/groups/workspace_join_requests/read`、`/notifications/pages/{page_id}/read`、`/notifications/conversation/{conversation_id}/claim_seeded`、`/pages/mentions/inbox/{notification_id}/read`，DELETE `/notifications/subscription/deregister` → `{}`（TASK-208，TASK-205 欠账） |
| `automation_runs` | `POST /automation/{id}/run` → `{run_id,history_run_id}` 并落盘 `data/fake_automation_runs.json`；`GET /automation/{id}/run/{idempotency_key}` → JSON 字符串 `"completed"`；`GET /automation/{id}/runs` → `{runs:[...],cursor:null}`；`GET /automation/{id}/runs/latest` → `{latest_update:null,last_run}`；`GET /automation/{id}/runs/{run_id}` → `{run,latest_update:null,metadata}`（未知 404）；`POST .../runs/{run_id}/read` → `{}`；`GET /automation/{id}/execution_threads` → `{threads:[],cursor:null,has_more:false}`；`GET /automation/{id}/latest_backing_run` → `{latest_update:null,last_backing_run:null}`；`POST /automations/generate_creation_prompt` → `{prompt}`（TASK-208，TASK-205 欠账） |
| `wham_memories_import` | GET `/backend-api/wham/memories/import` → `{memories:[]}`（TASK-208 P2-15） |
| `workspace_admin` | `/accounts/{account_id}/` 下 `users`/`invites`/`teams`/`workspace_policy` 子路径最小空结构：`/users` → `{items:[],total:0,has_more:false}`；`/users/owner_count` → `{total_count:0}`；`/users/seat_type_counts` → `{seat_type_counts}`；`/users/{user_id}` GET → 用户对象、写方法 → `{success:true}`；`onboarding_information` → `{role:"",departments:[]}`；`/invites` GET → `{items:[],total:0}`、POST → `{invites:[]}`、DELETE → `{}`；`/invites/request` POST → `{outcome:"requested"}`；`/{invite_id}` PATCH 与 `/resend` → `{success:true}`；`/teams` GET → `[]`、POST/PATCH → 团队对象；`/teams/avatars` → `{avatars:{}}`；`/members` GET → `[]`；`/activities`/`/sites`/`/spaces` → `{items:[],next_cursor:null}`；`/join` → 团队对象；`/workspace_policy` → `{workspace_policy:""}`；`/acknowledge` → `{policy_hash,last_acknowledged_at}`（TASK-208 P2-14） |

服务端状态文件写回前备份（TASK-241）：`crates/codexs-server/src/state_store.rs` 统一 11 个状态文件
（`fake_cloud_prefs.json`、`fake_notifications.json`、`fake_personalization.json`、`fake_plugins.json`、`fake_user_rules.json`、
`fake_automations.json`、`fake_pins.json`、`fake_record.json`、`fake_skill_state.json`、`fake_automation_runs.json`、
`fake_browser_settings.json`）的读取与写回。读取时区分缺失（回默认、不备份）、不可读/JSON 损坏/根节点非对象（`Unreadable`/`Corrupt`）、
含未知键/未知字段/错误类型值/被默认值替换的字段等将被丢弃内容（`Lossy`，判据逐文件见 `state_store.rs` 调用方）；写回时若带问题先在同目录备份
`<file>.bak-<YYYYMMDD-HHMMSS>`（同秒冲突依次加 `-1`/`-2`），并记 `state_file_backup` 事件（WARN，`detail = "file=<名> reason=<原因> backup=<备份名>"`），
再原子写新内容；备份失败返回 500 `codexs.handler_error`（信息含「备份失败，未覆盖原文件」）且不写盘；干净文件写入不备份；写回成功后磁盘干净，下一次写不再备份。
GET 路径仍回默认/合并结果（兼容旧后端），不改响应体；`fake_record.json` 写回保留全部未知键，仅损坏/不可读时备份；通知设置的未知分类原样追加保留，不算 Lossy；
通知设置已知分类的 `name`/`description`、选项 `name` 与默认值不同或 `enabled` 非布尔（写回会被默认值替换）算 Lossy。

增强设置（个性化增强，TASK-242）：`codexs-server` 作为伪后端（伪装的后端），把设置页「个性化」文档（`data/fake_personalization.json`）
与 `data/fake_user_settings.json` 翻译成一段风格指令，写入 `codex_home/AGENTS.md` 的 Codexs 托管块
（`<!-- codexs:enhance:personalization:begin -->` / `<!-- codexs:enhance:personalization:end -->`），由 Codex 作为用户指令注入。
同步在 `user_system_messages` / `settings_user` / `settings_account_user_setting` 写成功后触发；写前备份、无变化不写不备份、
标记异常报错不改文件、符号链接跟随真实目标写入；同步全程持跨进程锁 `data/.enhance_sync.lock`（结束即删）；
开关存 `data/enhance_state.json`；字段映射与失败语义见 `docs/specs/enhanced-settings.md`。

增强设置（压缩续接，TASK-244）：在 `codex_home/AGENTS.md` 追加第二个 Codexs 托管块
（`<!-- codexs:enhance:continuity:begin -->` / `<!-- codexs:enhance:continuity:end -->`），要求上下文压缩摘要写「接续状态」、压缩后从它继续未完成动作；
`sync_all` 一次读一次写只备份一次（任一块标记异常即报错不改文件），同持 `data/.enhance_sync.lock`；
开关 `continuity_enabled` 存 `data/enhance_state.json`（缺失按开启）；日志沿用 `enhance_personalization_synced` / `enhance_personalization_failed`。

2026-12-26 路由覆盖审计补齐（`handlers_gap.rs`）：路由 438 条（150 static + 288 动态）；TASK-236 新增
`models_catalog_trailing`（`/backend-api/models/`）与 `wham_statsig_bootstrap_get`（GET）后为 440 条（150 static + 290 动态）。新增 handler：
`entitlements`、`auth_oauth`、`auth_device`、`codex_remote_control`、`codex_sites`、`dictation_stream_connect_info`、
`flora_cca_executor`、`meetings_stream`、`tbo_primary`、`tbo_item`、`wham_workspace_messages`、`wham_thread_estimates_query`、
`conversation_by_id`、`conversation_messages`、`accounts_users_name`、`onboarding_recommendations`、`wham_shared_threads_item`、
`codex_notification_subscriptions`、`estuary_content`、`sentinel_assets`（另 `wham_profiles_username_check`、`wham_profiles_me_photo` 在 `handlers.rs`）。
未做：`/backend-api/codex/responses`、`/backend-api/f/conversation`、`codex-cloud-backend.chatgpt.com`、`api.openai.com`、`api.chatgpt.com`、`/api/codex/*` 别名；
`/backend-api/celsius/ws/user` 保持静态 `{}`（客户端读 `.websocket_url`，缺失时退避重连并回落轮询，本批不做 WS 升级）。

未在清单命中的请求 → `[unmodeled]` 策略处理，并记 `unmodeled_route` 日志 + 计数 + 最近 200 条环形缓冲。
`/backend-api/*` 兜底（旧版 `200 {}`）**不再**作为路由写入清单：未建模一律走 `[unmodeled]` 策略，默认 404 + 错误体。

上游地址：Magpie 网关取 `data.services`（`fake_services.json`）的 `magpie` 块 `{ "base_url": "http://127.0.0.1:3425", "token": "magpie" }`；
`codex_models`（原 `magpie_proxy`）/ `wham_models` / `models_catalog` 读它（缺该块 → 500 `codexs.handler_error` + 日志，不静默）；`transcribe` 读 `transcribe` 块。
上游 HTTPS 默认用公共根证书（`webpki-roots`）校验证书；自签或企业根 CA 的上游需设环境变量
`CODEXS_UPSTREAM_CA_BUNDLE=<PEM 路径>` 追加信任根，否则 502 TLS 握手失败（实现见 `main.rs::tls_connector`）。

服务转发（Codex 自家模型端点）：`skydive_proxy` / `voice_proxy` / `cua_proxy` / `prediction_proxy` / `dictation_proxy` / `images_proxy`
分别读 `skydive` / `voice` / `cua` / `prediction` / `dictation` / `images` 块 `{ "base_url": "", "api_key": "", "model": "" }`；`base_url` 留空 → 503 `codexs.handler_error`
（提示去「模型与接口」页填写；`skydive_proxy` 的 proxy 分支例外：提示去「Skydive」页设为「Codexs 自己处理（用下面填的模型接口）」并填主控模型接口，或改为「转发给外部 Skydive 服务」并填外部服务地址；
`voice` 的 `calls` 与 `connections` 统一 503 + 可读 `detail`，实现见 `handlers_extra7.rs::voice_proxy_ext`、`voice_adapter.rs`）。
`skydive` 块另有 `mode` / `vision` / `audio` / `asr` / `guardian` / 档位等原生配置（`mode` 缺省 `proxy`）；`mode` 为 `native` 时不经转发，走 `skydive::handle_signaling`。
请求体读取上限例外：`router::body_limit` 对 host `chatgpt.com` 的 `/realtime/sd`（路由 method `*`）用 12 MiB，其余请求仍 4 MiB（`MAX_BODY_BYTES`）；
`/realtime/sd` 请求体 >10 MiB 由 handler 返回规格 413（见 `docs/specs/skydive-native-backend.md` §2.1），>12 MiB 由 router 回 413 `codexs.handler_error`。
接口地址按标准 OpenAI 兼容地址解析（`openai_url.rs` 的 `openai_url` / `openai_images_url` / `append_query` / `ws_scheme_to_http`）：根地址、带 `/v1` 的地址、
完整端点地址都拼成同一上游 URL；`api_key` 非空带 `Authorization: Bearer`。
- 输入框预测（`service_openai.rs` + `prediction_adapter.rs`）：见上表；仅 404/503 的业务拒绝（缺 `threadId`/会话/`expectedTurnId`/模型/无建议）返回 `{"detail":"…"}`，
  会话定位先查 `state_5.sqlite` 的 `threads.rollout_path`（只读、`busy_timeout` 100ms，失败即回退；明文缺失时探测同名 `.jsonl.zst` 兄弟）
  再扫 `sessions/`/`archived_sessions/`（`.jsonl` 与 `.jsonl.zst`，后缀不区分大小写；zst 用 `ruzstd` 流式解压保留尾部 ≤4 MiB 窗口；依赖 `rusqlite`、`ruzstd`）；
  文件存在但读取/解压失败（含 0 字节 zst）返回 500 `codexs.handler_error`（不再静默当 404 无会话）；多帧 zst 在帧边界被整帧截断时无法察觉（zstd 多帧格式限制），返回已解出的部分历史；
  上游非 200、连接/解析失败（502）与 `base_url` 未配置（503）走统一 `codexs.handler_error` 错误体；客户端把 404/502/503 等当作「无预测」。
  该 HTTP 路由只服务 durable 主机线程与 chatgpt 会话；本地线程（host `local`）走 Electron 主进程 cumberbatch 原生预测（`thread/sample`），
  要求线程 `modelProvider == "openai"`（提供方随线程持久化在 `state_5.sqlite` 的 `threads.model_provider`：新建线程取 `config.toml` 的 `model_provider`；
  改配置不改旧线程，桌面端打开/resume 也不改写——只有 Magpie 在配置变化时迁移当时打开的会话；其余旧线程用 `codexs threads migrate-provider`
  或 codexs-ui 预测区「迁移旧线程到 openai（先备份）」按钮迁移，先备份、锁内更新 `threads`/`local_thread_catalog` 并 `catalog_revision + 1`；
  迁移前已加载进运行中 app-server 内存的旧线程会把旧提供方写回，需在退出 Codex 桌面端后迁移，或迁移后重启 Codex 桌面端再跑一次核对），
  且 `/backend-api/wham/predictions/config`
  （静态文件 `config/responses/wham_predictions_config.json`）须带客户端 schema 必需字段 `is_enabled`、`prompt`、`prompt_version`、`prediction_reasoning_effort`
  （可选 `prompt_with_schema`、`prediction_model`、`unsupported_models`、`live_sample_rate`、`catch_up_sample_rate`）；缺必需字段客户端判 `Prediction configuration unavailable`。
- 图像生成/编辑（`service_openai.rs`）：见上表；`base_url` 未配置 → 503 `codexs.handler_error`，上游连接失败 → 502 `codexs.handler_error`，
  上游响应状态/体原样透传；不使用 `{"detail":"…"}`。
- 转写（`handlers_extra.rs`）：见上表；未配置/空请求体 → 200 `{"text":""}`，上游失败/非 200/解析失败 → 502 `codexs.handler_error`；不使用 `{"detail":"…"}`。
- 实时语音（`voice_adapter.rs`）：见上表；`voice_adapter::voice_proxy` 把 `location` 放进 `HandlerResponse.extra_headers`，经 `router.rs` 的 `finalize_response` 写成响应头。
- 听写流式（`dictation_translate.rs` + `ws_client.rs`）：见上表；降级与错误记 `dictation_fallback` / `dictation_stream_error` 事件（带 host/method/path/route_id/handler）。
  **听写流式翻译器**：上游 `wss://…/v1/realtime?intent=transcription`（`Authorization: Bearer`），`session.start`→`session.update`（`type:"transcription"`、
  `audio.input.format{type:"audio/pcm",rate:24000}`、`audio.input.transcription.model`（缺省 `gpt-4o-mini-transcribe`，`language` 取 `-` 前 2 字母小写）、
  `turn_detection.server_vad`）；`audio.append`→`input_audio_buffer.append`（非 24kHz 线性重采样到 24kHz）；上游 `speech_started/stopped`、
  `transcription.delta/completed/failed`、`error` 映射为 Codex `speech.started/stopped`、`transcript.delta/segment/final/failed`、`session.error`（全部带 `sequence_no`）；
  `session.close` 追加静音触发 VAD 收尾并等待未完成 utterance（≤5s）后补 `transcript.final`、回 `session.updated{status:"closed"}`；
  上游连接/握手失败或 `session.update` 被拒 → 显式降级缓冲模式（`provider_mode:"buffered"`，记 `dictation_fallback` 事件）：收齐 PCM 封装 WAV 后
  `POST {base}/v1/audio/transcriptions` multipart → `transcript.final`。
- 电脑操控实时通道（cua）是 OpenAI 专有通道：仍按旧口径原样转发到 `{base_url}{path}`（`api_key` → `Authorization: Bearer`，`model` → `X-Cua-Model`），界面标注建议留空。
  Skydive 的 `proxy` 分支同样原样转发（`model` → `X-Skydive-Model`）；`native` 分支由 Codexs 本地终结，见 `docs/specs/skydive-native-backend.md`。
`transcribe` 块（`/backend-api/transcribe`）未配置（`base_url` 或 `api_key` 为空）或请求体为空时回 `{"text":""}`。

## 4. Admin API（`admin_listen`，明文 HTTP，仅回环）

| 方法 | 路径 | 返回 |
|---|---|---|
| GET | `/health` | `{ok, version, uptime_ms, account:{plan_type,email}, routes, unmodeled_count, listeners:[...]}` |
| GET | `/routes` | `{count, routes:[{id, host, method, path, handler}]}` |
| GET | `/requests?limit=N` | `{items:[RequestLog...]}`（最近 N 条，缺省 50，上限 500） |
| GET | `/unmodeled` | `{count, items:[RequestLog...]}` |
| GET | `/stats` | `{requests_total, unmodeled_total, by_status:{...}}` |
| POST | `/reload` | 重新加载 account / user_settings / routes / plans / statsig；`{ok, reloaded:[...]}` |
| GET | `/enhance/personalization` | 个性化增强状态：`{enabled, in_sync, block_present, instruction, target_path, resolved_path, error, state_error, doc_error}` |
| POST | `/enhance/personalization` | body `{"enabled": bool}` 切换开关并同步：状态 + `changed`/`backup`/`notice`；请求体非法 400、失败 500 `{"error":"…"}` |
| POST | `/enhance/personalization/sync` | 立即同步两个托管块（个性化 + 压缩续接）到 `codex_home/AGENTS.md`：状态 + `changed`/`backup`；失败 500 `{"error":"…"}` |
| GET | `/enhance/continuity` | 压缩续接状态：`{enabled, block_present, in_sync, state_error, error}` |
| POST | `/enhance/continuity` | body `{"enabled": bool}` 切换压缩续接开关并同步两块：续接状态 + `changed`/`backup`/`notice`；请求体非法 400、失败 500 `{"error":"…"}` |
| GET | `/codexs/crl` | 用 CA 现签的空 CRL（DER，`Content-Type: application/pkix-crl`）；叶子证书 CRL 分发点指向本路由；CA 缺失/解析失败 500 文本「生成 CRL 失败：…」 |

自动刷新：`data/` 下 `fake_account.json`、`fake_user_settings.json`、`ab_initialize.json`、`fake_services.json` 以及 `config/routes.toml`、`config/plans.toml`
任一文件被外部改动（UI 保存或手工编辑）后，下一次 `AppState::runtime()` 比对 `(mtime, len)` 发现变化即整体重载快照并清空静态响应缓存，记 `auto_reload` 事件
（detail 为变化文件 basename）；加载失败保留旧快照、记 `auto_reload_failed` 事件（WARN），同一组失败指纹在冷却期（10s）内不重试不重记日志，冷却期过后静默重试一次
（失败只更新失败时刻、不重复记日志，成功则记 `auto_reload`）。`config/responses/*.json` 不纳入 stamps 监视：`/reload` 或任意一次自动重载成功都会清空静态响应缓存，
其后下一次静态请求重读响应文件。
codexs-ui 每次保存（账号、用户设置、功能开关快照、配置开关、服务端开关、服务接口）成功后主动调用 `POST /reload`，失败时在横幅提示（可点「重载配置」重试）（TASK-217/218/220）。

codexs-ui 保存设置采用「按基线 diff 合并 / 读改写」防覆盖（TASK-240）：`fake_user_settings.json`、`~/.codex/config.toml`（客户端配置 / 模型与接口 / 预测桌面端开关）、
`fake_services.json` 保存时先读最新磁盘内容，只写入相对加载基线有变化的字段/键，不覆盖外部（Codex 客户端 / 服务端 / CLI / 守护）在界面打开期间写入的其它改动；
Codex 配置页的 `[desktop]` / `[features]` / `[plugins]` 布尔开关与用户设置页的布尔项点击即保存：保存表单以磁盘基线为底，只应用被点击的一个键，避免顺带写入同页未保存的文本编辑；
写失败时界面回滚该开关并显示原因，写成功后只同步该键的基线与表单值。
提供方（`[model_providers.*]`）保存是对最新磁盘文本做读改写（改名/删除默认提供方联动 `model_provider`）；预测桌面端开关与「全部打开」只带桌面端预测键做 diff 并同步基线该键，不重载其它表单；
`ab_initialize.json` 的 gate / 具名配置开关切换前从磁盘重读快照、只改目标项（不再用界面内存旧快照整份写回），进入功能开关页 / 模型与接口页时重读快照；
`config.toml` 相关表单在任一处保存后从磁盘重载互相同步，但有未保存改动的表单保留内存值不被静默覆盖；设置页读盘失败时禁止保存与编辑（不写空对象），用户未修改时进页采用磁盘新行；
`[features]` 只删除基线里有而表单里移除的键，不删外部新增键；「改用其他家的接口」打开但未填接口地址时保存报错。

codexs-ui 接管后端生命周期（TASK-247）：正常启动（非 `--smoke-render`、无 `CODEXS_UI_DIAG`）时后台先
`codexs_ctl::server::cleanup_leftovers` 再 `server start`，完成后横幅提示（有清理写明清理内容，失败报「后端启动失败：…」）；
退出前（`Drop for App`）再调一次 `cleanup_leftovers` 停掉后端，失败弹窗提示。`cleanup_leftovers` 的顺序：admin `/shutdown` 并等 `/health` 不可达 → 等候选 pid 自己收尾（≤2 秒）→
`run/server.pid` 兜底（仅当该 pid 映像名仍是 `codexs-server` 才 `taskkill /F`，防 pid 复用误杀）→ 按映像名清扫
`codexs-server.exe` / `codexs_server.exe` 残留进程（终止前逐个复核映像名）→ 删除残留 pid 文件；既无 pid 文件也无该进程时不探测 admin。
`/health` 轮询在后台线程执行（每 1 秒一次、同一时刻至多一个在飞请求），不再阻塞界面线程。
单实例锁 `ui.lock` 第二行记录 exe 映像名（Windows 下核对）：pid 存活且映像名一致才算活锁，pid 被复用时回收陈旧锁；
查询失败按存活处理（保守）；旧锁文件（仅 pid）维持原判。

## 5. 请求日志（JSONL，每行一个对象）

公共字段：`ts`（RFC3339）、`event`、`host`、`method`、`path`、`status`、`duration_ms`、`route_id`（未命中为 `null`）、`handler`、`error_code`（正常为 `null`）。

- `event = "request"`：已建模请求（含 static）。
- `event = "unmodeled_route"`：未命中清单；`error_code = "codexs.unmodeled_route"`（error 模式）或 `"codexs.unmodeled_empty"`（empty 模式）。
- `event = "server_start"` / `"server_stop"` / `"reload"` / `"handler_error"`。
- `event = "auto_reload"`（数据/路由/档位文件变化自动重载，`detail = "changed: <文件名,…>"`）/ `"auto_reload_failed"`（自动重载失败，WARN 级，`detail` 含错误原因；同一组失败指纹冷却期后静默重试不重复记）。
- `event = "state_file_backup"`（状态文件写回前备份，WARN 级，`detail = "file=<文件名> reason=<读取失败/JSON 损坏/含将被丢弃的内容：…> backup=<备份名>"`）（TASK-241）。
- `event = "enhance_personalization_synced"`（个性化增强同步成功，INFO，`detail = "target=<文件名> backup=<备份名|无>"`）（TASK-242）。
- `event = "enhance_personalization_failed"`（个性化增强同步失败，WARN，`detail` 为原样错误；不影响写 handler 的 HTTP 200）（TASK-242）。
- `event = "skydive_v1_event"` / `"skydive_v1_session"`：Skydive 原生会话事件与汇总，经 `LogSink` 写 JSONL 文件与控制台（host `chatgpt.com`、method `POST`、path `/realtime/sd`、handler `skydive_proxy`）。

控制台输出人类可读一行；文件写 JSONL。`log.level` 控制文件级别。

## 6. 错误体（所有非 2xx 统一形状）

```json
{"error": {"code": "codexs.unmodeled_route", "message": "…", "method": "GET", "host": "chatgpt.com", "path": "/backend-api/x"}}
```

例外：`auth.openai.com` 的 OAuth 端点（`/oauth/authorize`、`/oauth/siwc/browser-grants`、`/codex/device`）返回 501
`{"error":"unsupported","error_description":"…"}`（`handlers_gap.rs::auth_oauth`）；业务拒绝（如输入框预测 404/503、
会话不存在、`tbo`/`shared_threads`/`estuary` 404）返回 `{"detail":"…"}`。

handler 内部错误：`500` + `code = "codexs.handler_error"`，日志 `handler_error` 带 `detail`。

## 7. `codexs` CLI 子命令（v0.1）

```
codexs [--config PATH] status
codexs doctor
codexs server start|stop|restart|status|reload
codexs logs [-n N] [--json]
codexs admin health|routes|requests|unmodeled|stats
codexs account show
codexs account set [--plan P] [--email E] [--name N] [--user-id U] [--account-id A]
codexs auth write [--codex-home DIR]
codexs feature list [--all] | search <Q> | get <KEY> | enable <KEY> | disable <KEY>
codexs settings list | get <KEY> | set <KEY> <VALUE> | unset <KEY>
codexs hosts check | ensure
codexs cert show | ensure | init [--force]
codexs codex-config get <KEY> | set <KEY> <TOML_VALUE> | unset <KEY>
codexs enhance status | sync | on | off | preview | continuity on|off
```

- 全局 `--config PATH`；缺省按 `CodexsConfig::discover` 查找。
- 写任何文件前：同目录备份 `<file>.bak-<YYYYMMDD-HHMMSS>`；写用原子写；失败非零退出并打印原因。
- `cert init` / `cert ensure` 在 CA 缺失时完成首次初始化并生成两套叶子；`cert init --force` 先备份再强制重建本地 CA 与叶子。
- 退出码：0 成功；1 检查失败（doctor 有 FAIL）；2 用法/配置错误。
- `codexs doctor` 检查项含配置、hosts、证书、server admin `/health`、账号档位、未建模计数、数据文件、上游连通性、Codex `config.toml`；
  上游连通性探测 `fake_services.json` 的 `magpie.base_url` 与 `prediction.base_url`（`TcpStream::connect_timeout`，每个上游 ≤800ms，多地址主机名按剩余地址平分预算）：
  未配置跳过并注明「未配置」，全部可达 PASS，任一不可达或地址解析失败 WARN（带地址与后果提示；展示前去掉 URL 内嵌 userinfo）。
- `server start`：以 detached 子进程启动 `codexs-server --config <path>`，pid 写 `run/server.pid`；`stop` 先走 admin 再兜底终止 pid；`status` 读 admin `/health`。
- `codexs_ctl::server::cleanup_leftovers`：供 `codexs-ui` 启动/退出调用（清理残留后端，见上）；`codexs server start|stop|restart` 行为不变。
- `codexs enhance status | sync | on | off | preview | continuity on|off`：查看/手动同步/个性化与压缩续接开关/预览增强设置
  （写 `codex_home/AGENTS.md` 两个托管块与 `data/enhance_state.json`，口径见 `docs/specs/enhanced-settings.md`）；成功退出码 0，失败 1。

## 8. 验收命令

- `bash scripts/cargo.sh build --workspace`
- `bash scripts/cargo.sh test --workspace`
- `bash scripts/cargo.sh clippy --workspace --all-targets -- -D warnings`
- `bash scripts/cargo.sh fmt --all -- --check`
- `python scripts/check-rust-structure.py --root .`
