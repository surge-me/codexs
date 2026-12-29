# 假后端缺口补齐清单（2026-12-26）

> 现行结论：本页记录 2026-12-26「假后端完全补齐」一轮的修复项、补齐项与明确不做项。
> 来源为三路只读审计（响应 schema 违约、路由/请求覆盖、旧后端移植差异）与设置冻结核验；结论状态词沿用 `confirmed` / `unverified`。

## 1. 已修复：设置响应冻结根因

| 项 | 修复前 | 修复后 | 位置 |
|---|---|---|---|
| `/backend-api/settings/user` 的 `voice_name` | 默认 `null`，违约 webview zod `z.string().optional()`，整包解析失败 | 未设置时不输出该键；存储值非字符串不回显 | `handlers_extra4.rs::apply_settings_defaults`、`handlers.rs::user_settings_doc` |
| `3VyEPC5dTP_model_instructions_enabled` | 缺失，安全页「Reduce sensitive content」行隐藏 | 默认 `false`，`amphora_locks` 同步为 `false`（解锁） | `handlers.rs::default_settings`、`handlers_extra4.rs` |
| `record_feature_enabled` | 缺失，会议/Widgets 入口隐藏 | 默认 `false` | `handlers_extra4.rs` |
| `voice_main_language` | 缺失（有回退） | 默认 `"auto"` | `handlers_extra4.rs` |

## 2. 已修复：其它 schema 违约（zod 实测）

| 端点 | 违约/缺失 | 修复后 | 位置 |
|---|---|---|---|
| `GET /backend-api/wham/settings/code_review/{repo_id}` | 缺 `edit_blocked_reason`、`funding_authorization_required`，表单恒禁用 | 补 `edit_blocked_reason: null`、`funding_authorization_required: false` 及可空枚举键 | `handlers_extra.rs::code_review_repo` |
| `GET/PATCH /backend-api/profiles/me`、`/profiles/me/page` | `can_edit:false`、`viewer_access` 全 false、`selectable_options:["private"]`、`username:null`、缺统计与 `page_version`、`display_settings` 全 false | `can_edit:true`、`can_edit_username:true`、`selectable_options` 含 `public`/`public_searchable`、用户名由账号派生、补 `stats`/`activity_graph`/`insights`/`top_plugins*`/`page_version`，`display_settings` 五项 true | `handlers_profiles.rs` |
| `GET/PATCH /backend-api/wham/profiles/me` | 扁平 `{id,email,name,username}`，客户端读 `stats/profile/metadata` 抛 TypeError | `{stats:{daily_usage_buckets,…}, profile:{display_name,profile_picture_url,username,…}, metadata:{stats_error}}` | `handlers_profiles.rs` |
| `POST /backend-api/flora/browser/credential-operations/{id}/reconcile` | `fill_status/save_status:"not_started"` 不在枚举 | `fill_status:"unknown"`、`save_status:"not_requested"` | `handlers_extra.rs::credential_reconcile` |
| `POST /backend-api/ps/mcp` 的 `resources/read` / `tools/call` | `result:{}` 缺必填 `contents` / `content` | `{"contents":[]}` / `{"content":[]}` | `handlers_extra.rs::jsonrpc_reply` |
| `GET /backend-api/notifications/settings` | 缺 `page_slack` | 默认 `{enabled:false,connections:[],selected_link_id:null,error:null}`，PATCH 合并保留默认键 | `handlers_extra2.rs` |
| `POST /backend-api/wham/realtime/calls` | 未配置 voice 时回 200 `{}` 且无 `Location`（客户端 zod 抛错） | 与 `/realtime/v1/voice/connections` 统一走 `service_config`：未配置 503 + 可读 `detail`；已配置时 `Location` 末段 `rtc_…`、`call_id` `live_…`、`transport.type:"webrtc"` | `handlers_extra7.rs::voice_proxy_ext`、`voice_adapter.rs` |
| `GET /backend-api/wham/usage` | 缺 `ambient_usage` | 补 `ambient_usage: null`（其余可选字段形状不确定，未补） | `handlers.rs::wham_usage_doc` |

## 3. 已补齐：路由与空占位（397 → 438 条：150 static + 288 动态）

高优先：

- `GET /backend-api/wham/models` 由静态 `{"models":[]}` 改接动态 `wham_models`（与 `/backend-api/codex/wham/models` 同形）。
- `GET /api/auth/csrf` → `{"csrfToken":"codexs-local-csrf"}`（排在 `/api/auth/*` 之前）。
- `GET /backend-api/v1/entitlements` → `{account_id, refresh_after_seconds:3600, can_edit_empty_showcase:false}`。
- `auth.openai.com`：`GET /oauth/authorize`、`POST /oauth/siwc/browser-grants`、`/codex/device` 返回 501 OAuth 错误体（不实现真实登录）；
  `/deviceauth/usercode`、`/deviceauth/token`、`/deviceauth/callback` 返回最小合法结构（`unverified`：成功响应形状未在客户端确认）。
- `GET/POST /backend-api/wham/profiles/username/check`（`{available:true}`）、`POST /backend-api/wham/profiles/me/photo`（本人资料 + `asset_pointer`）。

中优先（`handlers_gap.rs`，20 个 handler）：

- `/backend-api/wham/settings/code_review/`（尾斜杠）复用 `code_review_repo`。
- `/backend-api/codex/remote/control/*`：`environments` 列表 `{items:[],cursor:null}`；`/environments/{id}` 最小环境对象；其余 404 `detail`。
- `/backend-api/codex/sites/session_bootstrap`（`{status:"issued",id_token,expires_in}`）、`/backend-api/codex/sites/access`（`{enabled:false}`）。
- `/backend-api/codex/dictation-stream-connect-info`（`websocketUrl` + `protocols`）、`/backend-api/codex/notification/subscriptions`。
- `/backend-api/flora/cca/executor`（DELETE→`0`；POST/PATCH→`{executor_id,custom_display_name}`）。
- `/backend-api/meetings/stream/v2/sessions*`（GET 列表；写响应 `unverified`）。
- `/backend-api/tbo/primary`（`{selection:null,profile:null}`）、`GET /backend-api/tbo/{tbo_id}`（404 `detail`，与 `tbo/by-thread` 同设计）。
- `/backend-api/conversation/voice/skydive/feedback/complete`（`{}`）。
- `/backend-api/wham/workspace-messages`、`/wham/security-setup`（`{"notice":null}`）、`/wham/usage/thread-estimates/query`（按 `thread_ids` 回映射，`unverified`）、
  `/wham/agent-identities/jwks`、`/agent-identities/jwks`（`{"keys":[]}`）、`/wham/shared_threads/{id}`（404 `detail`）、`/wham/life-sciences/enroll`（`{}`）、
  `/wham/accounts/send_add_credits_nudge_email`（`{"status":"sent"}`）。
- `/backend-api/conversation/{id}/stream_status`（`{"status":"COMPLETE"}`）、`/backend-api/conversations/{id}`、`/backend-api/conversations/{id}/messages`。
- `/backend-api/accounts/pending_join_requests`（`{"requests":[]}`）、`/backend-api/accounts/users/name`（`{success:true}`）。
- `/backend-api/onboarding/recommendations`、`/backend-api/stop_conversation`（`{}`）、`/backend-api/f/steer_turn`（`{}`）。
- `/backend-api/estuary/content*`（404 `detail`）、`/backend-api/sentinel/sdk.js`（最小 JS）、`/backend-api/sentinel/frame.html`（最小 HTML）。

## 4. 已修复：旧后端移植差异

- `tools/migrate_legacy.py`：静态响应提取改为按路径/方法锚定旧后端分支（行号仅提示），定位失败非零退出；默认不删响应文件，`--prune` 才清理未引用文件；默认不覆盖语义不同的现有响应（`--force` 才覆盖）；
  `client.codex_exe` 加入允许键；临时副本验证 150/150（提取 137 + 非旧后端保留 13）静态路由就绪、0 误删；新增 `tools/test_migrate_legacy.py`（16 项）。
- `config/routes.toml` 刷新 190 处旧后端行号；`docs/specs/legacy-backend-inventory-routes.md` / `-details.md` 基线更新为 2376 行 / 180 分支并补齐未收录分支。
- `pins`：GET/HEAD 只读，仅 POST 新增 / DELETE 删除落盘。
- 上游 TLS：`tls_connector` 改用 `webpki-roots` 校验证书，支持 `CODEXS_UPSTREAM_CA_BUNDLE` 追加自签根（不再 `AcceptAnyServerCert`）。
- `docs/architecture/contracts.md` 错误体描述与实现对齐。

## 5. 明确不做 / 未验证项

- 不做：`/backend-api/codex/responses`（HTTP/WS 代理）、`/backend-api/f/conversation`（WS 升级）、`codex-cloud-backend.chatgpt.com`、`api.openai.com`、`api.chatgpt.com`
  （hosts 未映射）、`/api/codex/*` 别名、`/backend-api/celsius/ws/user` 的 WS 升级（保持 `{}`，客户端退避重连并回落轮询）。
- 未验证：`meetings_stream` 写响应、`wham_thread_estimates_query` 的 `threads` 映射、`deviceauth/*` 成功响应形状、`codex_remote_control` 的 enroll/refresh 子路径、
  `auth.openai.com` 501 是否被客户端优雅处理；`wham/usage` 的 `rate_limit_warning` / `sidebar_usage_warnings` / `code_review_rate_limit` 未补（形状不确定）。
- 未在真实 Codex 桌面端逐项点击验证；以单测、真实 zod 校验、接口实测与 smoke 渲染为据。

## 6. 验证读数（2026-12-26）

- `bash scripts/cargo.sh test --workspace`：退出码 0；core 53、ctl 44、server 209、ui 132，共 438 passed / 0 failed。
- `bash scripts/cargo.sh clippy --workspace --all-targets -- -D warnings`：退出码 0；`bash scripts/cargo.sh fmt --all -- --check`：退出码 0。
- `PYTHONUTF8=1 py scripts/check-rust-structure.py --root .`：92 个 `.rs`，超限 0，绝对路径 0，unsafe 0；`VERDICT: PASS`。
- `PYTHONUTF8=1 py tools/migrate_legacy.py --check`：PASS（438 条路由；static 150，动态 288；150 个静态响应合法）；
  另有 10 条既有未被引用的响应 WARN（`aip_connectors_detail.json`、`automations.json`、`notifications_settings.json`、
  `payments_payment_method.json`、`pins.json`、`ps_plugins_installed.json`、`ps_plugins_skills.json`、`settings_voices.json`、
  `user_system_messages.json`、`wham_user_preferences.json`）与 `config/responses` 下 2 个 `.bak-*` 文件
  （`wham_predictions_config.json.bak-20261225-111922`、`wham_predictions_config.json.bak-20261226-044014`）——均保留、不清理；
  未引用响应如需清理用 `--prune`，`.bak-*` 不在 `--prune` 范围，需手工处理。
- `doc_gate.py --root .`：7 PASS / 0 FAIL；`check-doc-modularity.py --root .`：7/7 判过。

## 7. 独立复核 findings 修复（2026-12-26）

- 中-1：`docs/architecture/contracts.md` 语音 `calls`/`connections` 未配置统一 503；§6 登记 OAuth 501 与业务拒绝 `detail` 例外；§2/§3 补 `codex_exe`、`{program_files}`、`CODEXS_UPSTREAM_CA_BUNDLE`。
- 中-2：`tools/migrate_legacy.py` 的 `extract-responses` 默认保留语义不同的现有响应（`--force` 才覆盖）；`copy-data` 覆盖前备份；自测 16 项。
- 中-3：`handlers_gap.rs::object_body` 改为传播请求体解码错误（非法编码 → 400 `codexs.handler_error`，不再静默 200）。
- 中-4：`contracts.md` 与 `quickstart.md` 注明上游 HTTPS 默认校验证书，自签/企业 CA 上游需 `CODEXS_UPSTREAM_CA_BUNDLE`。
- 低-1：守护开启时 `apply(AllModelPersistent, false)` 返回 `Err` 提示先关守护；UI 守护开启时禁用该开关、`pending`/`guard_inflight` 互斥、守护错误 60 秒节流弹横幅。
- 低-2：`voice_adapter::calls_session` 只要顶层 `voice` 是字符串就移除（缺 `audio` 时写入 `audio.output.voice`）。
- 低-3：`all_model_persistent` 开启时不改写已有自定义 `model_messages`（只追加 `persistent` 档位并注明跳过数）；守护用 `persistent_done` 判定避免反复重套。
- 低-4：`migrate_legacy --check` 中 `[client] codex_exe` 可选；存在时校验占位符仅 `~` / `{system_root}` / `{program_files}`。
- 低-5：`code_review_repo` 取前缀后完整余段（percent-decode）；新增通配路由 `wham_code_review_repo_wild`（`/backend-api/wham/settings/code_review/*`）。
- 低-6/7：实验规格写区口径与 `.rs` 数量、`150/150` 静态路由计数、盘点文档基线、quickstart 页名与按钮文案、contracts 页面清单、未引用响应 WARN 说明均已同步。
