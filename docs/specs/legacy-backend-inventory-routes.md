# legacy-backend-inventory · 路由总表（§0–§2）

> 现行结论：本文件是路由与响应契约盘点的子篇（路由总表），收 §0 读法与口径、§1 服务全局常量与入口、§2 路由总表（逐分支）。
> 行号基准：`D:\Program\Codex\local-init\local_backend.py`（2026-12-26 读盘，共 2376 行）。

## 0. 读法与口径

- `a`：`load_account()`（123–125）读 `fake_account.json` 得到的对象。`_route()` 每次请求开头加载（1262–1266），失败置 `a=None` 并返回 500（1269–1272）。
- `静态`：代码内字面量，不读文件、不读上游、不依赖 `a`。
- `stored`：`fake_user_settings.json`，经 `load_user_settings()`（400–406）/ `save_user_settings()`（409–414）读写；
  另有 `fake_personalization.json`、`fake_cloud_prefs.json`、`fake_notifications.json`、`fake_plugins.json`（原子写）。
- `Magpie`：`http://127.0.0.1:3425`，经 `magpie_request()`（62–73）访问；`Authorization: Bearer magpie`，默认超时 120s。
- `path`：`urllib.parse.urlsplit(self.path).path`（1259–1260），不含 query；query 只在少数分支用 `parsed.query` 读取。
- `host`：`(Host 头 or '').split(':')[0].lower()`（1258）。**只有 1274/1278/1282 三个分支检查 host**；其余分支只看 path，不校验 Host。
- `method` 列：`任意` = do_GET / do_HEAD / do_POST / do_PUT / do_PATCH / do_DELETE 都进入 `_route()`（2292–2308）；`OPTIONS` 不进入 `_route()`，单独在 2310–2314 处理。
- 覆盖统计：第 1274–2272 行共 180 个顶层 `if path` 分支，另有 6 个嵌套 path 分支（1591、1595、1649、1653、1657、2261）、1 个路由前置 `if a is None`（1269–1272）与 1 个路由外终态 `_not_found`（2279）；本页逐条列出。
- 响应 helper：`_json(status, obj, extra_headers=None)`（1219–1229）输出紧凑 JSON、`Content-Type: application/json`、`Content-Length`、`Cache-Control: no-store`；`HEAD` 不发 body。

## 1. 服务全局常量与入口

| 项 | 值 | 行号 |
|---|---|---|
| 绑定地址 | `HOST_IP='127.0.0.2'`、`PORT=443`；`Server((HOST_IP, PORT), H)`，TLS `PROTOCOL_TLS_SERVER` | 54–55、2358–2361 |
| 证书 SAN | `chatgpt.com`、`*.chatgpt.com`、`auth.openai.com`、`api.openai.com`、`*.openai.com`、`chat.openai.com` | 56 |
| Magpie 上游 | `MAGPIE_HOST='127.0.0.1'`、`MAGPIE_PORT=3425` | 58–59 |
| 数据/证书/日志文件 | `fake_account.json`、`ab_initialize.json`、`fake_user_settings.json`、`fake_personalization.json`、`fake_cloud_prefs.json`、`fake_notifications.json`、`fake_plugins.json`、`fake_services.json`、`ca.key`、`ca.crt`、`backend.crt`、`backend.key`、`backend.log`（均相对脚本目录 `BASE`） | 40–53 |
| 服务类 | `Server(ThreadingHTTPServer)`：`daemon_threads=True`、`allow_reuse_address=True`；handler `protocol_version='HTTP/1.1'` | 2351–2353 |
| 启动 | `main()`：`ensure_cert()` → 建 Server → 包 TLS → `log('listening 127.0.0.2:443')` → 非 `--no-monitor` 启 `monitor_codex` 线程 → `serve_forever()` | 2356–2368 |
| 顶层异常 | `__main__` 捕获 `Exception` → `log('fatal: '+repr(e))` → `sys.exit(1)` | 2371–2376 |

## 2. 路由总表（逐分支）

### 2.1 路由前置与 auth.openai.com（1269–1286）

| 行号 | method | host 约束 | path 模式 | 状态码 | 响应形态与关键字段 | 动态字段来源 | 数据来源 |
|---|---|---|---|---|---|---|---|
| 1269 | 任意 | 无 | 前置：`a is None`（非 path 分支） | 500 | `{"error":{"message":"fake_account.json unreadable","type":"server_error","code":"local_config"}}` | 无（固定文案） | `load_account()` 失败（1262–1266） |
| 1274 | POST | auth.openai.com | `== /oauth/token` | 200 | `token_response(a)`：`id_token`、`access_token`（同值 JWT）、`refresh_token`=`fake-local-refresh-token-not-usable`、`expires_in`=2592000、`token_type`=`Bearer`、`scope`=`openid profile email offline_access` | `a.user_id`、`a.email`、`a.account_id`、`a.account_user_id`、`a.plan_type`、`a.structure`；`iat`/`exp` 取 `time.time()` | `token_response()` 159–168、`make_jwt()` 132–156、`fake_account.json` |
| 1278 | POST | auth.openai.com | `== /oauth/revoke` | 200 | `{"ok":true}` | 无 | 静态 |
| 1282 | 任意 | auth.openai.com | `== /api/accounts` | 200 | `{"accounts":[{"id":a.account_id,"structure":a.structure,"plan_type":a.plan_type}]}` | `a.account_id`、`a.structure`、`a.plan_type`（均直接索引） | `fake_account.json` |

### 2.2 账户、身份与设置（1288–1456）

| 行号 | method | host 约束 | path 模式 | 状态码 | 响应形态与关键字段 | 动态字段来源 | 数据来源 |
|---|---|---|---|---|---|---|---|
| 1288 | 任意（原样转发 `self.command`） | 无 | `== /backend-api/codex/models` | Magpie 上游状态；异常 502 | 透传 Magpie 响应体；默认 `Content-Type: application/json`，优先上游 `Content-Type`；无 `Cache-Control`；query 原样透传 | 上游；请求 `Content-Type`/`Accept` 透传 | `_proxy_magpie()` 1234–1255 → `magpie_request()` → `127.0.0.1:3425` |
| 1292 | 任意 | 无 | `== /backend-api/accounts/check/v4-2023-04-27` 或 `== /backend-api/accounts/check/v5` | 200 | `accounts_check_v4(a)`：`accounts.{account_id}.{account,can_access_with_session,features:[],subscription,entitlement,last_active_subscription,sso_connection_name}`、`default_account_id`、`account_ordering`、`user_created_at`=`2026-01-01T00:00:00Z`、`entitlements:null` | `account_id`/`account_user_id`/`structure`/`plan_type`/`name` 取 `a`；`subscription_plan`=`'chatgpt'+plan_type`；其余静态（`sub-local-pro`、`2027-12-31T00:00:00Z`） | `accounts_check_v4()` 171–232、`fake_account.json` |
| 1296 | 任意 | 无 | `== /backend-api/accounts/optimized/check` | 200 | `account_user:{is_trial:false,seat_type:'default',trial_state:null,trial_expires_at:null,pending_seat_upgrade_request:false}`、`features:[]`、`account:{id,plan_type,structure}` | `account.id/plan_type/structure` 取 `a` | `accounts_optimized_check()` 286–304 |
| 1300 | 任意 | 无 | `== /backend-api/wham/accounts/check` 或 `== /backend-api/api/codex/accounts/check` | 200 | `accounts_check_wham(a)`：`accounts:[{id,account_user_id,account_user_role:'account-owner',structure,plan_type,is_zdr,is_openai_internal,can_access_with_session,enable_account_switching,is_deactivated,is_fedramp_compliant_workspace,workspace_backend_origin,account_routing_override,sso_connection_name,name,profile_picture_url}]`、`default_account_id`、`account_ordering` | `account_id`/`account_user_id`/`structure`/`plan_type`/`name` 取 `a`；**不输出** `account_residency_region`（240–241 注释） | `accounts_check_wham()` 235–260 |
| 1304 | 任意 | 无 | `startswith /backend-api/accounts/` 且 `endswith /settings` | 200 | `workspace_settings(a)`：`workspace_id`、`permissions`（2 项）、`beta_settings`（4 个 true）、`admin_work_mode_enabled`、`admin_work_local_enabled`、`desktop_app_beta_policy:'optional_default_on'`、`allow_third_party_gpts:'allow_all'`、`member_profiles_enabled:false`、`member_profiles_sharing:null`、`usage_limit_increase_request:null` | `workspace_id`=`a.account_id`；路径里的 `{id}` 被忽略 | `workspace_settings()` 263–283 |
| 1308 | 任意 | 无 | `== /backend-api/ps/plugins/installed` | 200 | `{"plugins":[plugin_raw(st)]（仅 installed=true）,"pagination":{"next_page_token":null}}` | `st=load_plugins_state()`（`fake_plugins.json` 的 installed/enabled/installed_at）；`plugin_raw()` 在已安装时追加 `enabled`/`installed_at` | `fake_plugins.json`、`plugin_raw()` 895–956 |
| 1314 | POST | 无 | `== /backend-api/wham/statsig/bootstrap` | 200 | `{"statsigPayload":"<紧凑 JSON 字符串>"}`；字符串解析后是 `ab_initialize.json` 全文且顶层 `user:{userID,customIDs:{account_id},custom:{account_id},email}` | `userID`=`a.user_id`、`email`=`a.email`、`account_id`=`a.account_id` | `statsig_bootstrap()` 1189–1201、`ab_initialize.json` |
| 1318 | 任意 | 无 | `== /backend-api/wham/settings/user` | 200 | GET `cloud_prefs_doc(a)`：`custom_instructions`、`communication_guide`、`communication_guide_enabled`、`commit_attribution_enabled`、`user:{id,email,name}`；PATCH/PUT/POST `patch_cloud_prefs` 合并已知键并原子写盘后回同一文档 | `user` 取 `a.user_id`/`a.email`/`a.name`；写方法解析 `_json_body`（UTF-8 失败回退 GBK） | `cloud_prefs_doc()` 714–717、`patch_cloud_prefs()` 720–735、`fake_cloud_prefs.json` |
| 1326 | 任意（PATCH/PUT/POST 写盘） | 无 | `== /backend-api/settings/user` | 200 | `user_settings_doc(a)`：`settings`（默认 9 项，含 `model_picker_reasoning_effort_visibility` 7 档 + `uses_defaults:true`、`response_presentation:{mode:'rich'}`，再合并 `stored` 中非 `_` 前缀键；`response_presentation` 字符串/对象归一化）、`flags:{}`、`beta_settings:{}` | `stored`（行 655–657）；写入：body JSON dict `update` 后落盘（1328–1336），非 dict/非法 JSON 忽略 | `user_settings_doc()` 631–667、`fake_user_settings.json` |
| 1340 | 任意（PATCH/PUT/POST 且带 `feature` 写盘） | 无 | `== /backend-api/settings/account_user_setting` | 200 | `user_settings_doc(a)`；query `feature` 存在时顶层追加 `doc[feature]=value` | query `feature`、`value`（`parse_setting_value`：`'true'`→true、`'false'`→false、其余原串、缺省 null）；`stored[feature]=value` | `parse_setting_value()` 417–429、`fake_user_settings.json` |
| 1357 | 任意（PATCH/PUT/POST 写盘） | 无 | `== /backend-api/settings/daybreak_safety_training` | 200 | `{"enabled": bool(stored.daybreak_safety_training, default false)}` | body `enabled` 经 `bool()`（非 dict → false；字符串 `"false"` 也为 true） | `fake_user_settings.json` |
| 1369 | 任意（POST/PATCH/PUT 写盘） | 无 | `== /backend-api/user_granular_consent` | 200 | `{"granular_consent":{analytics,marketing,personalization},"is_consent_required":false}` | `stored['_granular_consent']`（默认全 false）；body `granular_consent` dict 合并落盘 | `fake_user_settings.json` |
| 1387 | POST | 无 | `== /backend-api/accounts/data_export` | 200 | `{"status":"queued"}` | 无 | 静态 |
| 1391 | 任意 | 无 | `== /backend-api/accounts/verified_access` | 200 | `{"programs":[]}` | 无 | 静态 |
| 1395 | 任意 | 无 | `== /backend-api/settings/is_adult` | 200 | `{"age_status":"over_18","has_verified_age_or_dob":true}` | 无 | 静态 |
| 1399 | 任意（PATCH 分支读 body） | 无 | `== /backend-api/conversations` | 200 | 非 PATCH：`{"items":[],"total":0,"limit":100,"offset":0}`；PATCH：body `delete_confirmation=='prepare'` → `{"delete_confirmation":"fake-local-confirm"}`，否则 `{"success":true}` | 仅 PATCH 分支读 body `delete_confirmation`；不落盘 | 静态 + 请求体 |
| 1419 | 任意 | 无 | `== /backend-api/gizmos/snorlax/sidebar` | 200 | `{"cursor":null,"items":[]}` | 无 | 静态 |
| 1424 | 任意 | 无 | `== /backend-api/shared_conversations` | 200 | `{"items":[],"cursor":null}` | 无 | 静态 |
| 1428 | 任意 | 无 | `== /backend-api/shared_textdocs` | 200 | `{"shared_textdocs":[]}` | 无 | 静态 |
| 1432 | 任意 | 无 | `== /backend-api/share/posts/mine` | 200 | `{"items":[],"cursor":null}` | 无 | 静态 |
| 1436 | 任意 | 无 | `== /backend-api/share/all` 或 `startswith /backend-api/share/` 或 `startswith /backend-api/textdoc/shared/` | 200 | `{"success":true}` | 无 | 静态 |
| 1441 | 任意 | 无 | `== /backend-api/pets` | 200 | `{"pets":[],"cursor":null}` | 无 | 静态 |
| 1445 | 任意 | 无 | `== /backend-api/wham/settings/configs/user-preferences` | 200 | `{"configs":{}}` | 无 | 静态 |
| 1449 | 任意 | 无 | `== /backend-api/wham/profiles/me` | 200 | `{"id":a.user_id,"email":a.email,"name":a.name,"username":"localpro"}` | 3 字段直接索引 `a` | `fake_account.json` |
| 1453 | 任意 | 无 | `== /backend-api/me` | 200 | `{"id":a.user_id,"name":a.get('name'),"email":a.get('email'),"username":"localpro"}` | `user_id` 直接索引；`name`/`email` 用 `.get` | `fake_account.json` |

### 2.3 资料、wham 核心与结构敏感端点（1457–1761）

| 行号 | method | host 约束 | path 模式 | 状态码 | 响应形态与关键字段 | 动态字段来源 | 数据来源 |
|---|---|---|---|---|---|---|---|
| 1457 | 任意 | 无 | `== /backend-api/profiles/me` 或 `== /backend-api/profiles/me/page` | 200 | `is_self:true`、`can_edit:false`、`has_public_personal_profile:false`、`profile_details:{username:null,display_name,profile_picture_url:null,profile_url:null,photo_frame_style:null}`、`viewer_access:{can_edit:false,can_edit_username:false,is_self:true}`、`page:{workspace_id:null,workspace_name:null,visibility:{value:'private',can_edit:false,selectable_options:['private']},display_settings:{5 项 false},workspace_display_settings:{},pins:{items:[]}}` | `display_name`=`a.get('name')` | 静态 + `fake_account.json` |
| 1493 | 任意 | 无 | `startswith /backend-api/wham/analytics/` | 200 | `{"data":[]}` | 无 | 静态 |
| 1498 | 任意 | 无 | `in (/backend-api/connectors/directory/list, /backend-api/connectors/directory/list_workspace)` | 200 | `{"data":[],"next_token":null}` | 无 | 静态 |
| 1502 | POST | 无 | `in (/backend-api/ps/mcp, /backend-api/wham/apps)` | 204 或 200 | 通知（无 `id`/非 dict/非法 JSON）→ 204 空体；请求 → 200 `{"jsonrpc":"2.0","id":<原 id>,"result":...}`；`initialize` 给 `protocolVersion/capabilities.tools/serverInfo`，`tools/list`→`{tools:[]}`，`resources/list`→`{resources:[]}`，`prompts/list`→`{prompts:[]}`，其他→`{}` | body `id`、`method`、`params.protocolVersion`（缺省 `2025-06-18`） | `jsonrpc_mcp_reply()` 1122–1147 |
| 1512 | 任意 | 无 | `in (/backend-api/codex/analytics-events/events, /backend-api/codex/analytics-events)` | 204 | 空体，`Content-Length: 0`，无 `Content-Type` | 无 | 静态 |
| 1518 | 任意 | 无 | `startswith /backend-api/wham/remote/control` | 200 | path 以 `/refresh` 结尾 → `{}`；否则 `{"clients":[]}` | path 后缀 | 静态 |
| 1522 | 任意 | 无 | `== /backend-api/wham/onboarding/context` | 200 | `{"desktop_onboarding_completed_at":"2026-01-01T00:00:00.000Z"}` | 无 | 静态 |
| 1527 | 任意 | 无 | `== /backend-api/wham/usage` | 200 | `wham_usage_doc(a)`：`user_id,account_id,plan_type,show_unified_usage_in_settings:false,rate_limit:{allowed:true,limit_reached:false,primary_window,secondary_window},credits:{has_credits:true,unlimited:false,balance:0},rate_limit_reset_credits:{available_count:0,applicable_available_count:0},additional_rate_limits:[]` | `user_id/account_id/plan_type` 直接索引 `a`；窗口按 plan 分（Pro 三档仅周窗口，其余 5h+周）；`reset_at=now+窗口秒数` | `wham_usage_doc()` 313–350、`PRO_WEEKLY_ONLY_PLANS` 310 |
| 1531 | 任意 | 无 | `== /backend-api/codex/wham/models` | 200 | `wham_models_doc()`：`{"models":[{slug,display_name,description,visibility,priority,default_reasoning_level,supported_reasoning_levels:[{effort,description}]}]}`；Magpie 非 200/解析失败 → `{"models":[]}` | Magpie `GET /backend-api/codex/models?client_version=0.180.0`；slug 去重 | `wham_models_doc()` 1024–1057 → `magpie_request()` |
| 1536 | 任意 | 无 | `== /backend-api/personality_types` | 200 | `[]` | 无 | 静态 |
| 1540 | 任意 | 无 | `== /backend-api/personality_trait_types` | 200 | `{"trait_types":[]}` | 无 | 静态 |
| 1544 | 任意 | 无 | `== /backend-api/plugins/featured` | 200 | `[]` | 无 | 静态 |
| 1548 | 任意 | 无 | `== /backend-api/pins` | 200 | `[]` | 无 | 静态 |
| 1552 | 任意 | 无 | `== /backend-api/automations` | 200 | `{"items":[],"cursor":null}` | 无 | 静态 |
| 1556 | 任意 | 无 | `== /backend-api/notifications/settings` | 200 | GET `notifications_doc(a)`：`settings:[{category,name,description,options:[{channel,name,enabled}]}]`（responses/library/tasks/marketing/recommendations/projects）、`account_user_id`、`workspace_disabled_channels`、可选 `page_slack`；PATCH/PUT/POST `patch_notifications(body,a)` 合并 `updates`/`page_slack` 并原子写盘后回同一文档 | `account_user_id=a.user_id`；写方法解析 `_json_body` | `notifications_doc()` 807–811、`patch_notifications()` 814–841、`fake_notifications.json` |
| 1563 | 任意 | 无 | `== /backend-api/trusted_contact/enabled` | 200 | `{"enabled":false}` | 无 | 静态 |
| 1568 | 任意 | 无 | `== /backend-api/trusted_contact` | 200 | POST/PUT/PATCH → `trusted_contact_obj(body)`：`{trusted_contact_id:'tc_local_1',status:'pending',name,email,phone_number,relationship}`；其余 → `{"contacts":[]}` | body 经 `_json_body`；`tc_id` 缺省 `tc_local_1` | `trusted_contact_obj()` 1007–1021 |
| 1575 | 任意 | 无 | `startswith /backend-api/trusted_contact/` | 200 | DELETE → `{"success":true}`；POST/PUT/PATCH → `trusted_contact_obj(body, unquote(首段))`；其余 → `{"contacts":[]}` | 路径 `rest` 首段 unquote 作 `trusted_contact_id` | `trusted_contact_obj()` 1007–1021 |
| 1585 | 任意 | 无 | `== /backend-api/memories` | 200 | `memories_doc()`：`{"memories":[],"memory_entries":[],"memory_max_tokens":0,"memory_num_tokens":0}` | 无 | 静态（`memories_doc()` 965–967） |
| 1589 | 任意 | 无 | `startswith /backend-api/memories/about_you/summary` | 200 | 见嵌套分支：`checksum` → `{"cachedGeneratedAtIso":null,"cachedSourceChecksum":null,"isStale":false,"sourceChecksum":null}`；`cache/delete` → `{}`；其余 → `memory_summary_doc()`（`sections:[]`、`sectionChanges/section_changes:[]`、`debugConversationId/debug_conversation_id:null`、`emptyStateMessage/empty_state_message:""`、`generatedAtIso/generated_at_iso:""`、`sourceChecksum/source_checksum:null`） | 无 | `memory_summary_doc()` 970–984 |
| 1591 | 任意 | 无 | `== /backend-api/memories/about_you/summary/checksum`（1589 子分支） | 200 | `{"cachedGeneratedAtIso":null,"cachedSourceChecksum":null,"isStale":false,"sourceChecksum":null}` | 无 | 静态 |
| 1595 | 任意 | 无 | `== /backend-api/memories/about_you/summary/cache/delete`（1589 子分支） | 200 | `{}` | 无 | 静态 |
| 1600 | 任意 | 无 | `== /backend-api/memories/about_you/selection_correction_actions` | 200 | `{"schemaVersion":1,"actions":[]}` | 无 | 静态 |
| 1604 | 任意 | 无 | `== /backend-api/memories/about_you/correction` | 200 | `{"ok":true,"assistant_response":"","section_changes":[],"updated_sections":[]}` | 无 | 静态 |
| 1608 | 任意 | 无 | `startswith /backend-api/memories/` | 200 | `len(parts)==1`：DELETE → `{"success":true}`，否则 `{"id":mid,"content":"","status":"saved","created_at":"","updated_at":""}`；`len(parts)==2` 且 `parts[1]=='status'` → `{"success":true}`；其余 → `{}` | `mid=unquote(parts[0])`；`parts=path` 去掉前缀后按 `/` 切分 | path |
| 1623 | 任意 | 无 | `== /backend-api/ps/plugins/search` | 200 | `{"plugins":[],"pagination":{"next_page_token":null},"auth_capability_connector_ids":[]}` | 无 | 静态 |
| 1628 | 任意 | 无 | `== /backend-api/ps/plugins/workspace/shared` | 200 | `{"plugins":[],"pagination":{"next_page_token":null}}` | 无 | 静态 |
| 1632 | 任意 | 无 | `== /backend-api/ps/plugins/workspace/template-instances` | 200 | `{"instances":[],"pagination":{"next_page_token":null}}` | 无 | 静态 |
| 1636 | 任意 | 无 | `== /backend-api/ps/apps/batch` | 200 | `{"apps":[]}` | 无 | 静态 |
| 1640 | 任意 | 无 | `startswith /backend-api/ps/v2/connectors/` 且 `endswith /auth_methods` | 200 | `{"auth_methods":[]}` | 无 | 静态 |
| 1644 | 任意 | 无 | `== /backend-api/aip/connectors/links/list_accessible` | 200 | `{"links":[]}` | 无 | 静态 |
| 1648 | 任意 | 无 | `startswith /backend-api/aip/connectors/` 且 `path.count('/')==5` | 200 | 仅 `endswith /link` → `{"link":null}`、`endswith /tos` → `{}`、`startswith /backend-api/aip/connectors/links/` → PATCH/POST/DELETE `{"success":true}` 否则 `{"link":null}`；其余 5 段路径不返回，继续下坠 | 末段判断；`/link`、`/tos`、`/links/` | 静态 |
| 1649 | 任意 | 无 | `endswith /link`（1648 子分支） | 200 | `{"link":null}` | 无 | 静态 |
| 1653 | 任意 | 无 | `endswith /tos`（1648 子分支） | 200 | `{}` | 无 | 静态 |
| 1657 | 任意 | 无 | `startswith /backend-api/aip/connectors/links/`（1648 子分支） | 200 | PATCH/POST/DELETE → `{"success":true}`；其余 → `{"link":null}` | 仅 method | 静态 |
| 1661 | 任意 | 无 | `startswith /backend-api/aip/connectors/` 且 `path.count('/')==4` | 200 | `cid=unquote(最后一段)`；`cid!='links'` → `aip_connector_doc(cid)`：`{id:cid,name:cid,description:"",connector_type:"SERVICE",service:"",status:"ACTIVE",base_url:null,logo_url:null,owners:[],actions:[],supported_auth:[],mcp_events:[],is_enabled:true,visibility:"LISTED"}`；`cid=='links'` 不返回，继续下坠 | `cid=unquote(path.rsplit('/',1)[-1])` | `aip_connector_doc()` 987–1004 |
| 1667 | 任意 | 无 | `== /backend-api/wham/rate-limit-reset-credits` | 200 | `{"credits":[],"available_count":0,"history_enabled":false}` | 无 | 静态 |
| 1671 | 任意 | 无 | `== /backend-api/wham/rate-limit-reset-credits/history` | 200 | `{"events":[],"next_cursor":null}` | 无 | 静态 |
| 1675 | 任意 | 无 | `== /backend-api/subscriptions` | 200 | `{"is_delinquent":false,"will_renew":false}` | 无 | 静态 |
| 1679 | 任意 | 无 | `== /backend-api/wham/work/settings` | 200 | `{"settings":{},"revision":0}` | 无 | 静态 |
| 1683 | 任意 | 无 | `== /backend-api/settings/voices` | 200 | `voices_doc(spoken_language, voice_mode)`：`voices:[{voice,name,description,accent,preview_url:null}]`（`zh*`→`zh-CN` 否则 `en`；`voice_mode=wingman` 只留 arbor/sol/spruce/cove）、`selected`、`spoken_language`、`voice_mode` | query `spoken_language`（缺省空）、`voice_mode`（缺省 `advanced`）；`selected` 取 `stored.voice_name` 不在列表则 `arbor` | `voices_doc()` 846–881、`VOICE_CATALOG`、`fake_user_settings.json` |
| 1690 | 任意 | 无 | `== /backend-api/aura/site_status` | 200 | `{"feature_status":{"agent":true,"page_content":true}}` | 无 | 静态 |
| 1695 | POST | 无 | `== /backend-api/transcribe` | 200 | `transcribe_reply()`：配置 `fake_services.json.transcribe.{base_url,api_key}` 且 body 非空 → 转发 `POST {base_url}/audio/transcriptions`；上游 200 且 `text` 为 str → `{"text":text}`；否则 `{"text":""}` | body、请求 `Content-Type`、`fake_services.json` | `transcribe_reply()` 1161–1186、`fake_services()` 1150–1158 |
| 1699 | 任意 | 无 | `== /backend-api/system_hints` | 200 | `{"system_hints":[]}` | 无 | 静态 |
| 1703 | 任意 | 无 | `== /backend-api/beacons_v2` | 200 | `{"surfaces":{}}` | 无 | 静态 |
| 1707 | 任意 | 无 | `== /backend-api/aip/first-party/eligibility` | 200 | `{"finances":false}` | 无 | 静态 |
| 1711 | 任意 | 无 | `== /backend-api/college-plan/availability` | 200 | `{"available":false}` | 无 | 静态 |
| 1715 | 任意 | 无 | `== /backend-api/user_system_messages` | 200 | GET `user_system_messages_doc()`：`fake_personalization.json` 文档（enabled、name/role/other/traits_model_message、personality_type_selection、personality_traits、disabled_tools、responsePresentation、13 个 feature 布尔）并用 `stored` 中 14 个映射 feature 覆盖；PATCH/PUT/POST `patch_user_system_messages(body)` 合并已知键/`personality_traits`，原子写 personalization 并同步映射 feature 到 `fake_user_settings.json` | `_json_body`（UTF-8→GBK 回退）；`_as_bool` 只认 bool 与 `"true"`/`"false"` | `user_system_messages_doc()` 577–593、`patch_user_system_messages()` 596–628、`fake_personalization.json` |
| 1722 | 任意 | 无 | `== /backend-api/referrals/invite/eligibility` | 200 | `{"should_show":false}` | 无 | 静态 |
| 1726 | 任意 | 无 | `== /backend-api/gift-credits/senders/eligibility` | 200 | `{"eligible":false}` | 无 | 静态 |
| 1730 | 任意 | 无 | `== /backend-api/amphora/notifications` | 200 | `{"items":[],"cursor":null}` | 无 | 静态 |
| 1734 | 任意 | 无 | `== /backend-api/ps/plugins/home` | 200 | `{"sections":[]}` | 无 | 静态 |
| 1738 | 任意 | 无 | `startswith /backend-api/checkout_pricing_config/configs/` | 200 | `pricing_country_config(cc)`：`{country_code,currency_config:{symbol_code,minor_unit_exponent,amount_per_credit:0.01,pricing_rollout_gate:null}}` | 路径末段 `cc`（upper，空则 `US`）；货币/国家表决定 `symbol_code`，`minor_unit_exponent` 取表默认 2 | `pricing_country_config()` 370–397、常量表 356–367 |
| 1743 | 任意 | 无 | `== /backend-api/conversation/init` | 200 | `{}` | 无 | 静态 |
| 1747 | 任意 | 无 | `startswith /backend-api/ps/plugins/suggested` | 200 | `{"plugins":[],"pagination":{"next_page_token":null}}` | 无 | 静态 |
| 1751 | 任意 | 无 | `== /backend-api/ps/plugins/list` | 200 | `{"plugins":[],"pagination":{"next_page_token":null}}` | 无 | 静态 |
| 1756 | 任意 | 无 | `== /backend-api/models` 或 `path.rstrip('/')=='/backend-api/tpp/models'` | 200 | `models_catalog()`：`models:[{slug,title,description,is_work_mode_model:true,configurable_thinking_effort:true,model_lane:'thinking',default_thinking_effort,thinking_efforts:[{thinking_effort,full_label,short_label}],max_tokens,priority,reasoning_type:'reasoning',tags:[]}]`、`internal_groups:[{group:'work',model_ids:[slug...]}]`、`default_model_slug`、`categories/picker_groups/versions/slider_settings:[]` | Magpie `GET /backend-api/codex/models?client_version=0.180.0`；档位映射 `_CLOUD_EFFORT` 1062；`max_tokens` 缺省 128000；`priority`=i+1；`default_model_slug`=首 slug 或 null | `models_catalog()` 1066–1119、`magpie_request()` |

### 2.4 账户安全、amphora、配置、插件与凭据（1763–2000）

| 行号 | method | host 约束 | path 模式 | 状态码 | 响应形态与关键字段 | 动态字段来源 | 数据来源 |
|---|---|---|---|---|---|---|---|
| 1763 | 任意 | 无 | `== /backend-api/accounts/restrictions` | 200 | `{"active":false,"cases":[]}` | 无 | 静态 |
| 1767 | 任意 | 无 | `== /backend-api/accounts/policy_status` | 200 | `{"standing":"none","actions":[],"active":false,"cases":[]}` | 无 | 静态 |
| 1772 | 任意 | 无 | `startswith /backend-api/accounts/policy_status/` 且 `endswith /appeal_link` | 200 | `{"url":"https://openai.com/form/appeal?t=fake"}` | 无 | 静态 |
| 1776 | 任意 | 无 | `in (change_email/eligibility, add_password/eligibility, change_password/eligibility)`（均在 `/backend-api/accounts/` 下） | 200 | `{"eligible":false}` | 无 | 静态 |
| 1780 | 任意 | 无 | `== /backend-api/accounts/mfa_info` | 200 | `{"mfa_enabled_v2":false,"show_sms":false,"factors":{"sms":[],"totp":[],"passkey":[]}}` | 无 | 静态 |
| 1784 | 任意 | 无 | `in (/backend-api/accounts/sessions, /backend-api/client_applications)` | 200 | `{"data":[],"has_more":false}` | 无 | 静态 |
| 1788 | 任意 | 无 | `== /backend-api/accounts/security/recommendations` | 200 | `{"recommendations":[]}` | 无 | 静态 |
| 1792 | 任意 | 无 | `startswith /backend-api/accounts/` 且 `endswith /workspace_banner` | 200 | `{"workspace_banner_available":false,"beta_settings":{"workspace_fedramp_banner":false}}` | 无 | 静态 |
| 1797 | 任意 | 无 | `== /backend-api/amphora` | 200 | `{"id":"fam_local","role":"owner"}` | 无 | 静态 |
| 1801 | 任意 | 无 | `== /backend-api/amphora/settings_layout` | 200 | `{"root_page_id":"root","pages":[{"id":"root","sections":[]}]}` | 无 | 静态 |
| 1805 | 任意 | 无 | `== /backend-api/amphora/u18_graduation_unlink_setting_notices` | 200 | `{"notices":[]}` | 无 | 静态 |
| 1809 | 任意 | 无 | `startswith /backend-api/amphora/` 且含 `/members/` 且 `endswith /settings` | 200 | `{"permissions":[],"settings":{}}` | 无 | 静态 |
| 1813 | 任意 | 无 | `startswith /backend-api/amphora/` 且 `endswith /members` | 200 | `{"items":[],"total":0,"cursor":null}` | 无 | 静态 |
| 1818 | 任意 | 无 | `== /backend-api/wham/models` | 200 | `{"models":[]}` | 无 | 静态 |
| 1822 | 任意 | 无 | `== /backend-api/finserv-email/settings` | 200 | `{"status":"not_set_up","workspace_id":null}` | 无 | 静态 |
| 1826 | 任意 | 无 | `== /backend-api/pages/creation-capabilities` | 200 | `{"enabled_artifact_document_types":[]}` | 无 | 静态 |
| 1830 | 任意 | 无 | `== /backend-api/wham/predictions/config` | 200 | `{"is_enabled":false}` | 无 | 静态 |
| 1834 | 任意 | 无 | `== /backend-api/wham/config/bundle` | 200 | `{"requirements_toml":""}` | 无 | 静态 |
| 1838 | 任意 | 无 | `== /backend-api/wham/config/agent-bundle` | 200 | `{"managed_layers":{"system_overlay":[],"baseline":[]},"enterprise_managed":[]}` | 无 | 静态 |
| 1843 | 任意 | 无 | `== /backend-api/wham/browser/settings` | 200 | `preferences`（7 个开关，`webmcp_enabled:true`，其余 false/`always_ask`）、`rules:{}`、`revision`（PATCH/PUT/POST→2，其余 1） | 仅 method；不落盘 | 静态 |
| 1851 | 任意 | 无 | `== /backend-api/flora/browser/config` | 200 | `{"approval_mode":"always_ask","disable_auto_review":false,"email_otp_enabled":false,"email_otp_approval_mode":"always_ask","webauthn_enabled":false,"origins":[]}` | 无 | 静态 |
| 1856 | 任意 | 无 | `== /backend-api/flora/browser/cookies` | 200 | `{"target":{"workspace_id":"local","primary_generation":1},"hosts":[]}` | 无 | 静态 |
| 1860 | 任意 | 无 | `== /backend-api/flora/browser/passkeys` | 200 | `{"passkeys":[]}` | 无 | 静态 |
| 1864 | 任意 | 无 | `in (/backend-api/flora/browser/credential-availability, /backend-api/flora/browser/credential-candidates)` | 200 | `{"available":false,"save_enabled":false,"reuse_enabled":false,"manual_save_supported":false,"manual_fill_recovery_supported":false,"manual_save_fields":null,"manual_save_fixed_account_fields":null,"items":[],"next_cursor":null}` | 无 | 静态 |
| 1870 | 任意 | 无 | `== /backend-api/flora/browser/auth/prepare` | 200 | `{"browser_available":false,"default_password_manager":null,"access_request":null,"manual_fill_recovery_supported":false,"operation_id":null,"operation":null,"password_managers":[]}` | 无 | 静态 |
| 1875 | 任意 | 无 | `startswith /backend-api/flora/browser/credential-operations/` 且 `endswith /reconcile` | 200 | `{"operation_id":opid,"fill_status":"not_started","save_status":"not_started"}` | `opid=path.split('/')[-2]`（**未 unquote**） | path |
| 1881 | 任意 | 无 | `== /backend-api/wham/settings/code_review` | 200 | `{"repo_review_settings":[],"next_token":null}` | 无 | 静态 |
| 1885 | 任意 | 无 | `== /backend-api/wham/settings/code_review_search` | 200 | `{"repo_review_settings":[]}` | 无 | 静态 |
| 1889 | 任意 | 无 | `startswith /backend-api/wham/settings/code_review/` | 200 | `repository:{id,repository_full_name:'local/repo',archived:false}`、`global_review_preference:'review_if_enabled'`、`review_preference:'team'`、`funding_generation:0`、`security_review:{preference:'repo_default',trigger_policy:'repo_default',severity_threshold:'high'}` | `repo_id=unquote(最后一段)`；空则 id 回退 `github-local/repo` | path |
| 1897 | 任意 | 无 | `== /backend-api/saved-credentials` | 200 | `{"items":[],"next_cursor":null}` | 无 | 静态 |
| 1901 | 任意 | 无 | `startswith /backend-api/saved-credentials/` | 200 | DELETE → `{"status":"deleted"}`；其余 → `{}` | 仅 method | 静态 |
| 1905 | 任意 | 无 | `== /backend-api/password-managers/1password` | 200 | GET/HEAD → `{"available":false,"state":"disconnected"}`；其余 → `{}` | 仅 method | 静态 |
| 1910 | 任意 | 无 | `in (/backend-api/ps/plugins/workspace/created)` | 200 | `{"plugins":[],"pagination":{"next_page_token":null}}` | 无 | 静态 |
| 1914 | POST | 无 | `== /backend-api/ps/plugins/batch` | 200 | `{"results":[]}` | 无 | 静态 |
| 1918 | 任意 | 无 | `startswith /backend-api/ps/plugin-categories/` 且 `endswith /plugins` | 200 | `{"plugins":[],"pagination":{"next_page_token":null}}` | 无 | 静态 |
| 1922 | 任意 | 无 | `startswith /backend-api/ps/plugins/canonical-app/` | 200 | `app_id==PLUGIN_APP` → `{"plugin_id":PLUGIN_ID,"plugin":plugin_raw(load_plugins_state())}`；否则 `{"plugin":{id:'plugin_local',canonical_app_id,status:'ENABLED',enabled:true,disabled_reason:null,installation_policy:'INSTALLED_BY_DEFAULT',connector_id:null,release:{display_name:'Local Plugin',requires_local_executor:false}}}` | `app_id=unquote(最后一段)`；`PLUGIN_APP`/`PLUGIN_ID` 885–886 | path、`fake_plugins.json`、`plugin_raw()` 895–956 |
| 1932 | 任意 | 无 | `startswith /backend-api/ps/plugins/` 且 `endswith /shares` | 200 | `{"shares":[],"can_refresh_from_source":false}` | 无 | 静态 |
| 1936 | 任意 | 无 | `startswith /backend-api/ps/plugins/` 且含 `/skills/` | 200 | `{}` | 无 | 静态 |
| 1940 | 任意 | 无 | `startswith /backend-api/ps/plugins/` 且 `path.count('/')==5` | 200 | `parts` 取 `pid=unquote(parts[4])`、`action=parts[5]`；仅 `pid==PLUGIN_ID` 且 `action in (enable,install,uninstall)`：enable 写方法置 `enabled=true` 回 `{}`；install 写方法置 `installed=true,enabled=true,installed_at=ISO` 回 `{"app_ids_needing_auth":[]}`；uninstall 写方法置 `installed=false,enabled=false,installed_at=null` 回 `{}`；其余（含 disable/ensure/archive 或其他 pid）不返回，继续下坠 | `PLUGIN_ID` 886；写方法 POST/PUT/PATCH；状态落 `fake_plugins.json`（`atomic_write_json`） | `load_plugins_state()` 895–907、`save_plugins_state()` 910–911、`fake_plugins.json` |
| 1972 | 任意 | 无 | `startswith /backend-api/ps/plugins/` 且 `path.count('/')==4`（单段 plugin_id） | 200 | `pid==PLUGIN_ID` → 顶层 `plugin_raw(load_plugins_state())`（非包裹）；否则 `plugin:{id,canonical_app_id:null,status:'ENABLED',enabled:true,disabled_reason:null,installation_policy:'INSTALLED_BY_DEFAULT',disabled_skill_names:[],release:{display_name:'Local Plugin',keywords:[],interface:{display_name,short_description,developer_name,category:null,capabilities:[]},skills:[],requires_local_executor:false,app_templates:[]}}` | `pid=unquote(最后一段)`，空则 `plugin_local` | path、`fake_plugins.json`、`plugin_raw()` 895–956 |
| 1987 | POST | 无 | `== /backend-api/conversations/batch` | 200 | `[]` | 无 | 静态 |
| 1991 | 任意 | 无 | `== /backend-api/conversations/search` | 200 | `{"items":[],"cursor":null}` | 无 | 静态 |
| 1995 | 任意 | 无 | `startswith /backend-api/conversation/` 且 `path.count('/')==3` | 200 | `{"mapping":{},"current_node":null,"title":"","conversation_id":cid,"create_time":0,"update_time":0,"is_archived":true}` | `cid=unquote(最后一段)` | path |

### 2.5 计费、用量、GitHub 与宠物（2001–2171）

| 行号 | method | host 约束 | path 模式 | 状态码 | 响应形态与关键字段 | 动态字段来源 | 数据来源 |
|---|---|---|---|---|---|---|---|
| 2001 | 任意 | 无 | `== /backend-api/user_information/grants` | 200 | `{"grants":[]}` | 无 | 静态 |
| 2005 | 任意 | 无 | `== /backend-api/images/image-tags` | 200 | `{"items":[]}` | 无 | 静态 |
| 2009 | 任意 | 无 | `== /backend-api/calpico/chatgpt/profile_files` | 200 | `{"asset_pointer":"file-service://file-local"}` | 无 | 静态 |
| 2014 | 任意 | 无 | `== /backend-api/payments/payment_methods` | 200 | `{"payment_methods":[]}` | 无 | 静态 |
| 2019 | 任意 | 无 | `== /backend-api/payments/transaction-history` | 200 | `{"transactions":[],"next_cursor":null}` | 无 | 静态 |
| 2024 | 任意 | 无 | `== /backend-api/payments/billing_info` | 200 | `{"email":a.get('email'),"name":a.get('name'),"address":null,"tax_ids":[]}` | `email`/`name` 用 `.get` | `fake_account.json` |
| 2030 | 任意 | 无 | `== /backend-api/subscriptions/auto_top_up/settings` 或 `startswith /backend-api/subscriptions/auto_top_up/` | 200 | `{"is_enabled":false,"payment_method":null,"recharge_threshold":null,"recharge_target":null,"recharge_monthly_limit":null,"auto_reload_credit_discount_policy":null}` | 无 | 静态 |
| 2035 | 任意 | 无 | `== /backend-api/subscriptions/credits/discount-offer` | 200 | `{"offer":null}` | 无 | 静态 |
| 2039 | 任意 | 无 | `== /backend-api/subscriptions/credits/preview` | 200 | `{"amount_due":{"amount":0},"currency":"USD"}` | 无 | 静态 |
| 2043 | 任意 | 无 | `== /backend-api/wham/usage/plan_limit_history` | 200 | `{"data_as_of":null,"coverage_start":null,"coverage_complete":false,"approximate":true,"boundary_tolerance_seconds":null,"periods":[]}` | 无 | 静态 |
| 2048 | 任意 | 无 | `== /backend-api/wham/usage/plan_limit_balance_history` | 200 | `{"points":[],"data_as_of":null,"next_cursor":null}` | 无 | 静态 |
| 2052 | 任意 | 无 | `== /backend-api/wham/usage/daily-token-usage-breakdown` | 200 | `{"data":[],"units":"credits"}` | 无 | 静态 |
| 2056 | 任意 | 无 | `== /backend-api/wham/usage/credit-usage-events` | 200 | `{"data":[]}` | 无 | 静态 |
| 2060 | POST | 无 | `== /backend-api/wham/usage/thread_usage/query_v2` | 200 | `{"threads":[],"data_as_of":null}` | 无 | 静态 |
| 2064 | POST | 无 | `== /backend-api/wham/usage/thread_usage/query` | 200 | `{"threads":[]}` | 无 | 静态 |
| 2068 | 任意 | 无 | `== /backend-api/wham/usage/chatpass/apps` | 200 | `{"items":[]}` | 无 | 静态 |
| 2072 | 任意 | 无 | `== /backend-api/wham/usage/daily-workspace-user-credit-usage` | 200 | `{"data":[],"unit":<balance_unit>}` | query `balance_unit`（缺省/空 → `credit`） | 请求 query |
| 2078 | 任意 | 无 | `== /backend-api/wham/usage/daily-workspace-user-token-usage-breakdown` | 200 | `{"data":[]}` | 无 | 静态 |
| 2082 | 任意 | 无 | `== /backend-api/wham/usage/credits/estimate` | 200 | `{"estimated_usage_usd_micros":null}` | 无 | 静态 |
| 2086 | 任意 | 无 | `== /backend-api/wham/rate-limit-reset-credits/consume` | 200 | `{"code":"rejected"}` | 无 | 静态 |
| 2090 | 任意 | 无 | `== /backend-api/payments/customer_portal` | 200 | `{"url":"https://chatgpt.com/#settings/Billing"}` | 无 | 静态 |
| 2094 | 任意 | 无 | `== /backend-api/pageConfigs/billing` | 200 | `{"credits":{"eligible":false,"credit_policy":null}}` | 无 | 静态 |
| 2098 | 任意 | 无 | `startswith /backend-api/accounts/` 且 `endswith /remaining_balance` | 200 | `{"balance":null}` | 无 | 静态 |
| 2102 | 任意 | 无 | `startswith /backend-api/accounts/` 且含 `/workspace_admin_requests` | 200 | `{"items":[],"cursor":null}` | 无 | 静态 |
| 2107 | 任意 | 无 | `== /backend-api/subscriptions/update/preview` | 200 | `{"currency":"USD","renewal_date":null,"schedule_replacement_type":null,"default_payment_method":null}` | 无 | 静态 |
| 2112 | 任意 | 无 | `== /backend-api/subscriptions/update` 或 `startswith /backend-api/subscriptions/update/` | 200 | `{}` | 无 | 静态 |
| 2117 | 任意 | 无 | `== /backend-api/subscriptions/complete_payment/recovery_assignment` | 200 | `{}` | 无 | 静态 |
| 2121 | 任意 | 无 | `== /backend-api/pageConfigs/usage_limits` | 200 | `{}` | 无 | 静态 |
| 2125 | 任意 | 无 | `== /backend-api/students/refresh_enrollment_status` | 200 | `{}` | 无 | 静态 |
| 2129 | 任意 | 无 | `== /backend-api/payments/payment_method` | 200 | `{}` | 无 | 静态 |
| 2133 | 任意 | 无 | `== /backend-api/accounts/send_add_credits_nudge_email` | 200 | `{}` | 无 | 静态 |
| 2137 | 任意 | 无 | `startswith /backend-api/accounts/` 且含 `/spend-controls/current-user/monthly-usage` | 200 | `{}` | 无 | 静态 |
| 2141 | 任意 | 无 | `== /backend-api/wham/usage/chatpass/limits` | 200 | `{"items":[]}` | 无 | 静态 |
| 2145 | 任意 | 无 | `== /backend-api/wham/github/connections` | 200 | `[]`（数组，非对象） | 无 | 静态 |
| 2151 | 任意 | 无 | `== /backend-api/wham/github/operations/initial-detail` | 200 | `{"metadata":{"status":"unavailable"},"body":null,"summary":null}` | 无 | 静态 |
| 2156 | 任意 | 无 | `== /backend-api/wham/github/operations/account` | 200 | `{"currentUser":{"status":"unavailable","account":null}}` | 无 | 静态 |
| 2161 | 任意 | 无 | `== /backend-api/wham/github/operations/read-media` | 200 | `{"mimeType":"application/octet-stream","contentsBase64":""}` | 无 | 静态 |
| 2165 | 任意 | 无 | `startswith /backend-api/pets/share/` 且 `endswith /adopt` | 200 | `{"pet":{"id":"pet_local","name":"Buddy","species":"pet","level":1,"xp":0,"stage":"egg","hatched_at":null,"accessories":[],"created_at":"2026-01-01T00:00:00.000Z","updated_at":"2026-01-01T00:00:00.000Z"}}` | 无（路径 id 被忽略） | 静态 |

### 2.6 聊天发送链路、auth 与兜底（2175–2285）

| 行号 | method | host 约束 | path 模式 | 状态码 | 响应形态与关键字段 | 动态字段来源 | 数据来源 |
|---|---|---|---|---|---|---|---|
| 2175 | 任意 | 无 | `== /backend-api/sentinel/chat-requirements/prepare` | 200 | `{"token":"local-sentinel-chat-requirements-token","force_login":false,"proofofwork":{"required":false},"turnstile":{"required":false}}` | 无 | 静态 |
| 2182 | 任意 | 无 | `== /backend-api/sentinel/chat-requirements/finalize` | 200 | `{"token":"local-sentinel-chat-requirements-token"}` | 无 | 静态 |
| 2187 | 任意 | 无 | `== /backend-api/sentinel/heartbeat` | 200 | `{}` | 无 | 静态 |
| 2191 | 任意 | 无 | `== /backend-api/f/conversation/prepare` | 200 | `{"conduit_token":"local-conduit-token"}` | 无 | 静态 |
| 2197 | GET | 无 | `== /backend-api/composer/items` | 200 | `{"items":[]}` | 无 | 静态 |
| 2202 | 非 GET | 无 | `== /backend-api/composer/items` | 200 | `{}` | 无 | 静态 |
| 2207 | 任意 | 无 | `== /backend-api/settings/user_last_used_model_config` | 200 | `{"success":true}` | 无 | 静态 |
| 2212 | 任意 | 无 | `== /backend-api/settings/user_tpp_last_used_model_config` | 200 | `{"success":true}` | 无 | 静态 |
| 2217 | 任意 | 无 | `== /backend-api/settings/clear_is_adult_caches` | 200 | `{}` | 无 | 静态 |
| 2222 | 任意 | 无 | `== /backend-api/settings/age_verification_enabled` | 200 | `{"enabled":false}` | 无 | 静态 |
| 2227 | 任意 | 无 | `== /backend-api/settings/announcement_viewed` | 200 | `{}` | 无 | 静态 |
| 2232 | 任意 | 无 | `== /backend-api/settings/clear_account_user_memory` | 200 | `{"success":true}` | 无 | 静态 |
| 2237 | 任意 | 无 | `== /backend-api/user_segments` | 200 | `{"segments":{}}` | 无 | 静态 |
| 2242 | 任意 | 无 | `== /backend-api/personality_settings_impression` | 200 | `{}` | 无 | 静态 |
| 2246 | 任意 | 无 | `== /backend-api/conversations/by-work-thread` | 200 | `{}` | 无 | 静态 |
| 2250 | 任意 | 无 | `== /backend-api/aura/identity` | 200 | `{"object":"user","id":a.user_id,"email":a.get('email'),"name":a.get('name'),"siwc_partner_origins":[]}` | `id` 直接索引；`email`/`name` 用 `.get` | `fake_account.json` |
| 2258 | 任意 | 无 | `startswith /api/auth/`（非 session） | 200 | `{}`（含 `/api/auth/link-session`） | 无 | 静态 |
| 2261 | 任意 | 无 | `== /api/auth/session`（2258 子分支） | 200 | `{"sessionToken":"local-session","user":{"id":a.user_id,"email":a.get('email'),"name":a.get('name')}}` | `id` 直接索引；`email`/`name` 用 `.get` | `fake_account.json` |
| 2266 | 任意 | 无 | `startswith /backend-api/`（兜底） | 200 | `{}`；日志状态记为 `200 UNMODELED` | 无 | 静态 |
| 2272 | 任意 | 无 | `startswith /ces/` | 204 | 空体，`Content-Length: 0`，无 `Content-Type` | 无 | 静态 |
| 2279 | 任意 | 无 | 路由外终态：其余全部路径 `_not_found(host, path)` | 404 | `{"error":{"message":"local fake backend: no route for <path>","type":"invalid_request_error","code":"not_found"}}` | path | `_not_found()` 1231–1232 |
| 2280–2285 | 任意 | 无 | 路由外终态：handler 异常 `except Exception` | 500 | `{"error":{"message":"local fake backend error","type":"server_error"}}`；日志 `handler error %r` | 异常 repr | 2280–2285 |

### 2.7 路由外处理（2292–2314）

| 行号 | method | host 约束 | path 模式 | 状态码 | 响应形态与关键字段 | 动态字段来源 | 数据来源 |
|---|---|---|---|---|---|---|---|
| 2292–2308 | GET/HEAD/POST/PUT/PATCH/DELETE | 无 | 全部进入 `_route()` | 见上表 | 见上表 | 见上表 | 见上表 |
| 2310–2314 | OPTIONS | 无 | 任意（含未建模路径） | 204 | 空体，`Content-Length: 0`；读 body；无 CORS 头、无路由、无日志 | 无 | 静态 |

