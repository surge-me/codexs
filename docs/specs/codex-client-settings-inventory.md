# Codex 客户端设置面盘点（TASK-2026-12-25-004）

> 现行结论：本页是 Codex 客户端设置面（`config.toml`、`auth.json`、`.codex-global-state.json` / `.codex-global-state.sqlite`、功能开关）的唯一权威盘点，盘点日期 2026-12-25。
> 证据口径：只读实测（复现命令见 §8）；推断标「推断」，未实测标「未验证」；本页不抄录完整 JWT / token。
> 适用对象：默认实例（`CODEX_HOME=C:\Users\Administrator\.codex`）与第二实例（`D:\Program\Codex\profiles\Second`）。

## 1. 对象与文件事实

### 1.1 文件事实速查

| 对象 | 路径 | 类型 | 大小 | 说明 |
|---|---|---|---|---|
| `config.toml`（默认） | `C:\Users\Administrator\.codex\config.toml` | 普通文件 | 7,963 B | mtime 2026-12-25 04:12:28；24 个顶层键 |
| `config.toml`（Second） | `D:\Program\Codex\profiles\Second\codex-home\config.toml` | 普通文件 | 7,727 B | mtime 2026-12-25 00:43:03；24 个顶层键 |
| `auth.json`（默认） | `C:\Users\Administrator\.codex\auth.json` → `D:\Program\Codex\userdata\.codex\auth.json` | 符号链接 → 普通文件 | 2,142 B | mtime 2026-12-25 04:12:29 |
| `auth.json`（Second） | `...\Second\codex-home\auth.json` | 普通文件 | 2,142 B | mtime 2026-12-25 00:43:02 |
| `.codex-global-state.json`（默认） | `C:\Users\Administrator\.codex\.codex-global-state.json` → `D:\Program\Codex\userdata\.codex\.codex-global-state.json` | **断链** | — | 目标不存在；`.bak` 同样断链 |
| `.codex-global-state.json`（Second） | `...\Second\codex-home\.codex-global-state.json` | 普通文件 | 1,389 B | 21 个顶层键；`.bak` 同为 1,389 B |
| `.codex-global-state.sqlite`（默认） | `C:\Users\Administrator\.codex\.codex-global-state.sqlite` → `D:\Program\Codex\userdata\.codex\.codex-global-state.sqlite` | 符号链接 → 普通文件 | 7,000,064 B | `settings` 表 464 行 |
| `.codex-global-state.sqlite`（Second） | `...\Second\codex-home\.codex-global-state.sqlite` | 普通文件 | 761,856 B | `settings` 表 118 行 |
| `fake_user_settings.json` | `D:\Program\Codex\local-init\fake_user_settings.json` | 普通文件 | 196 B | 用户设置持久化 |
| `ab_initialize.json` | `D:\Program\Codex\local-init\ab_initialize.json` | 普通文件 | 7,765,299 B | Statsig 快照 |
| `fake_account.json` | `D:\Program\Codex\local-init\fake_account.json` | 普通文件 | 259 B | 假账号身份源 |
| `statsig-state.json` | `...\Second\appdata\statsig-state.json`、`C:\Users\Administrator\AppData\Roaming\Codex\web\{Codex,chatgpt-desktop}\statsig-state.json` | 普通文件 | 60 B | 仅 `statsig-stable-id` |

### 1.2 关键链路（实测 + 推断）

- 域名分流：hosts 将 `ab.chatgpt.com` 指到 `127.0.0.1`（`ab_server.py`），`chatgpt.com` / `auth.openai.com` 指到 `127.0.0.2`（`local_backend.py`）。
- 模型调用：`openai_base_url` 与 `[model_providers.magpie].base_url` 指向本机 Magpie（`127.0.0.1:3425`），不是 `local_backend.py`。
- 账号 / 设置 / Statsig：走 `local_backend.py` 与 `ab_server.py`；二者均在**每次请求时**重读对应 JSON 文件（见 §6）。

## 2. `config.toml`（默认实例）

### 2.1 顶层键（24 个）

| 键 | 当前值 / 形态 | 用途 | 关联 |
|---|---|---|---|
| `notify` | list[2]：computer-use exe 路径 + `"turn-ended"` | 回合结束通知钩子 | — |
| `model_reasoning_effort` | `"high"` | 默认推理强度（Second 为 `"ultra"`） | 与 `[desktop].enabled-reasoning-efforts` 配合 |
| `web_search` | `"live"` | 联网搜索模式 | — |
| `sandbox_mode` | `"danger-full-access"` | 沙箱策略 | — |
| `approval_policy` | `"on-request"` | 审批策略 | — |
| `model_reasoning_summary` | `"detailed"` | 推理摘要详细度 | — |
| `show_raw_agent_reasoning` | `true` | 显示原始推理 | — |
| `model_verbosity` | `"high"` | 输出详略 | — |
| `model_provider` | `"magpie"` | 选择 `[model_providers.magpie]` | **假后端 / 模型路由** |
| `model_catalog_json` | `"magpie-models.json"` | 模型目录（相对 `CODEX_HOME`）；Magpie 写，`enable_persistent.py` 就地改 | **模型目录 / 推理档位** |
| `model` | `"xiaoyiwork/DeepSeek_V4.1_Flash_1214"` | 默认模型 | **模型路由** |
| `openai_base_url` | `"http://127.0.0.1:3425/backend-api/codex"` | Responses API 指向 Magpie 本地网关 | **假后端 / 模型路由** |
| `desktop` | 表（22 标量 + 2 子表） | 桌面端 UI 偏好 | **功能开关 / UI** |
| `mcp_servers` | 表（默认 4 项） | MCP 服务器定义 | **开关 / 环境** |
| `model_providers` | 表（`magpie`） | 模型提供方定义 | **假后端 / 登录态** |
| `windows` | 表（`sandbox = "elevated"`） | Windows 沙箱模式 | — |
| `marketplaces` | 表（2 个本地源） | 本地插件市场目录 | 插件 |
| `plugins` | 表（默认 10 项，均 `enabled = true`） | 插件启停 | **功能开关** |
| `features` | 表（默认 3 项，均 `true`） | 客户端功能开关 | **功能开关** |
| `agents` | 表（`max_concurrent_threads_per_session = 128`） | 并发线程上限 | — |
| `memories` | 表（`generate_memories` / `use_memories` 均 `true`） | 记忆生成与使用 | **功能开关** |
| `shell_environment_policy` | 表（`inherit` + `set` 13 项） | 注入 shell 工具的环境变量 | **模型路由 / 工具** |
| `projects` | 表（默认 8 项） | 项目信任级别（`trust_level = "trusted"`） | — |
| `skills` | 表（`config` 为 5 项数组） | 技能启停（`path` + `enabled`） | **功能开关** |

### 2.2 各表用途

- **`[desktop]`**（`config.toml` 第 17–62 行）：桌面端 UI 偏好。含 `followUpQueueMode`、`conversationDetailMode`、`sansFontSize`、`codeFontSize`、`ambient-suggestions-enabled`、`enabled-reasoning-efforts`（含
  `low/medium/high/xhigh/ultra/persistent/max/none`）、`localeOverride`、`projectlessWorkspaceRoot`、`show-context-window-usage`、`appearanceDarkCodeThemeId`、`avatar-overlay-pet-visible`、
  `selected-avatar-id`、`external-agent-import-sync-enabled`、`worktree-keep-count`、`git-worktree-root`、`reviewDelivery`、`git-pull-request-merge-method`、`browser-family-enabled:edge`、
  `avatar-overlay-mascot-width-px`、`usePointerCursors`、`accessibilityHighContrast`、`browser-show-full-url`；子表 `[desktop.external-agent-import-sync-item-types]`（6 个布尔：
  `SESSIONS`/`AGENTS_MD`/`CONFIG`/`SKILLS`/`PLUGINS`/`HOOKS`）与 `[desktop.appearanceDarkChromeTheme]`（`accent`/`accentSource`/`contrast`/`ink`/`opaqueWindows`/`surface` + `.fonts` +
  `.semanticColors`）。客户端运行时会写回该表（mtime 04:12:28 与启动同刻，推断）。
- **`[mcp_servers.*]`**（第 64–92、219–228 行）：`magpie`（`url = http://127.0.0.1:3425/mcp/magpie/hub/codex`）、`node_repl`（`command`/`args`/`env_vars`/`startup_timeout_sec`/`env` 18 项）、
  `harness`（`# >>> harness-mcp managed block >>>` 托管块，`command`/`args`/`enabled`）、`unreal`（`url = http://127.0.0.1:8000/mcp`）。`node_repl.env.CODEX_HOME` 直接指向当前 `CODEX_HOME`（默认
  `C:\Users\Administrator\.codex`；Second 为 `...\Second\codex-home`）。`node_repl.env` 另含 `NODE_REPL_TRUSTED_*`、`BROWSER_USE_*`、`SKY_CUA_*`、`CODEX_CLI_PATH` 等运行时路径。
- **`[model_providers.magpie]`**（第 94–102 行）：`name`、`base_url = "http://127.0.0.1:3425/v1"`、`wire_api = "responses"`、`experimental_bearer_token`（本地占位值）、`requires_openai_auth = true`；子表
  `[model_providers.magpie.http_headers]` 的 `x-openai-actor-authorization`（本地占位值）。`requires_openai_auth = true` 是登录态关键：即使 base_url 在本地，Codex 仍要求 `auth.json` 中的 ChatGPT 令牌。
- **`[windows]`**（第 104–105 行）：`sandbox = "elevated"`。
- **`[marketplaces.*]`**（第 107–113 行）：`openai-bundled`（本地源 `...\userdata\.codex\.tmp\bundled-marketplaces\openai-bundled`）、`openai-primary-runtime`（本地源
  `C:\Users\Administrator\.cache\codex-runtimes\codex-primary-runtime\plugins\openai-primary-runtime`）；Second 的 `openai-bundled` 指向 `...\Second\codex-home\.tmp\...`。
- **`[plugins.*]`**（第 115–143 行）：默认 10 项均 `enabled = true`：`codex-app-tools`、`browser`、`unified-computer-use`、`visualize`、`computer-use`（以上 `@openai-bundled`）、`documents`、`pdf`、
  `spreadsheets`、`presentations`、`template-creator`（以上 `@openai-primary-runtime`）。Second 另加 `chrome@openai-bundled`。
- **`[features]`**（第 145–148 行）：默认 `memories = true`、`multi_agent_v2 = true`、`wake_on_agent_messages = true`；Second 另加 `mcp_lazy_stdio_startup = true`。
- **`[agents]`**（第 150–151 行）：`max_concurrent_threads_per_session = 128`。
- **`[memories]`**（第 153–155 行）：`generate_memories = true`、`use_memories = true`。
- **`[shell_environment_policy]`**（第 157–173 行）：`inherit = "core"`；`set` 13 项：`CLAUDE_CODE_SUBAGENT_MODEL`、`CLAUDE_CODE_DISABLE_EXPLORE_INHERIT_CAP`、`CLAUDE_CODE_MODEL_CAPABILITIES`、
  `ENABLE_TOOL_SEARCH`、`CLAUDE_CODE_AUTO_MODE_SERVER`、`CLAUDE_CODE_MAX_OUTPUT_TOKENS`、`ANTHROPIC_DEFAULT_HAIKU_MODEL`、`ANTHROPIC_DEFAULT_SONNET_MODEL`、`ANTHROPIC_DEFAULT_OPUS_MODEL`、
  `ANTHROPIC_SMALL_FAST_MODEL`、`ANTHROPIC_AUTH_TOKEN`（本地占位值）、`ANTHROPIC_BASE_URL`（`http://127.0.0.1:3425`）、`CLAUDE_CODE_MAX_CONTEXT_TOKENS`。
- **`[projects.*]`**（第 175–197 行）：默认 8 个受信任目录（Second 7 个），均为 `trust_level = "trusted"`。
- **`[[skills.config]]`**（第 199–217 行）：默认 5 项 `enabled = false`（`humanizer-zh`、`harness-commander`/`executor`/`reviewer`/`worker`）；Second 仅 1 项
  `enabled = true`（`...\Second\codex-home\skills\harness\SKILL.md`）。
- **`[mcp_servers.harness]` 托管块**（第 219–224 行）：`# >>> harness-mcp managed block >>>` 到 `# <<< harness-mcp managed block <<<`，由 harness-mcp 管理；当前 `enabled = true`（备份
  `config-default.bak-20261225` 中为 `false`）。

### 2.3 与假后端 / 登录态 / 功能开关相关的键（汇总）

- **假后端 / 模型路由**：`model_provider`、`openai_base_url`、`model`、`model_catalog_json`、`[model_providers.magpie].base_url`、`wire_api`、`requires_openai_auth`、`experimental_bearer_token`、
  `[model_providers.magpie.http_headers].x-openai-actor-authorization`、`[mcp_servers.magpie].url`、`[mcp_servers.node_repl.env].CODEX_HOME`、`[shell_environment_policy.set].ANTHROPIC_BASE_URL`
  及同表 `ANTHROPIC_*` / `CLAUDE_CODE_*` 模型键。
- **登录态**：`[model_providers.magpie].requires_openai_auth = true`（依赖 `auth.json`）；`auth.json` 的令牌由 `local_backend.py` 的 `/oauth/token` 生成，身份源是 `fake_account.json`。
- **功能开关**：`[features].*`、`[plugins.*].enabled`、`[desktop].ambient-suggestions-enabled` / `external-agent-import-sync-enabled` / `external-agent-import-sync-item-types.*` /
  `browser-family-enabled:edge` / `enabled-reasoning-efforts` / `show-context-window-usage`、`[memories].*`、`[skills.config].enabled`、`[mcp_servers.*].enabled`（`harness`）。

## 3. `auth.json`

### 3.1 顶层字段（默认实例，2,142 B）

| 字段 | 类型 | 值 / 说明 |
|---|---|---|
| `auth_mode` | string | `"chatgpt"` |
| `OPENAI_API_KEY` | null | `null` |
| `tokens` | object | 键：`id_token`、`access_token`、`refresh_token`、`account_id` |
| `last_refresh` | string | 默认 `2026-12-24T20:12:29.750598900Z`（带小数秒）；Second `2026-12-24T16:43:02.177905200Z` |

`tokens.*`：`id_token == access_token`（**true**，同一 JWT）；`refresh_token` 为固定占位串（35 字符，不可用）；`account_id` 为 36 字符 UUID `8f6c2b1a-4d3e-4f5a-9b7c-1e2d3c4b5a69`。**本页不抄录任何完整令牌。**

### 3.2 JWT 头与载荷字段（`id_token` 与 `access_token` 相同）

- Header：`alg = "RS256"`、`typ = "JWT"`、`kid = "fake-local"`；签名段为 36 字符占位（非真实签名）。
- Payload 顶层键（8 个）：`iss`、`aud`、`sub`、`iat`、`exp`、`email`、`https://api.openai.com/auth`、`https://api.openai.com/profile`。

| 载荷字段 | 默认实例值 |
|---|---|
| `iss` | `https://auth.openai.com` |
| `aud` | `["https://api.openai.com/v1"]` |
| `sub` | `user-LocalPro7f3k2m9q4x1z` |
| `iat` | `1798143149`（2026-12-24T20:12:29Z） |
| `exp` | `1829679149`（2027-12-24T20:12:29Z；`iat + 365 天`） |
| `email` | `local.pro@codex.local` |
| `https://api.openai.com/auth` | 8 键：`chatgpt_account_id`、`chatgpt_user_id`、`user_id`、`chatgpt_account_user_id`、`chatgpt_plan_type`、`chatgpt_account_is_fedramp`（false）、`chatgpt_compute_residency`（`us`）、`chatgpt_account_structure`（`personal`） |
| `https://api.openai.com/profile` | `email`、`email_verified = true` |

### 3.3 与 `fake_account.json` 一致性（默认实例，布尔判断）

| 判断 | 结果 |
|---|---|
| `tokens.account_id == fake_account.account_id` | **true** |
| `jwt.payload.sub == fake_account.user_id` | **true** |
| `jwt.auth.chatgpt_user_id == fake_account.user_id` | **true** |
| `jwt.auth.chatgpt_account_id == fake_account.account_id` | **true** |
| `jwt.payload.email == fake_account.email` | **true** |
| `jwt.auth.chatgpt_plan_type == fake_account.plan_type` | **true** |
| `jwt.auth.chatgpt_account_structure == fake_account.structure` | **true** |
| `jwt.auth.chatgpt_account_user_id == fake_account.account_user_id` | **true** |

`fake_account.json` 另有 `name = "Local Pro"`，不出现在 JWT 中（供 `/backend-api/me`、`/wham/settings/user` 等使用）。

### 3.4 生成与写回（实测 + 推断）

- `write_fake_auth.py` 读 `local_backend.load_account()`，用 `make_jwt()` 生成 `auth.json`（`auth_mode = "chatgpt"`、`OPENAI_API_KEY = null`、`tokens.*`、`last_refresh`）。
- 当前默认 `auth.json` 的 mtime 为 04:12:29，与 `backend.log` 的 `POST auth.openai.com /oauth/token -> 200`（04:12:28）相邻；`last_refresh` 带 9 位小数秒，而 `write_fake_auth.py` 只写到秒级 → **推断**当前文件由客户端刷新流程写回（非
  `write_fake_auth.py` 直接写入），未实测。
- Second `auth.json` 与默认同账号、同字段；仅 `last_refresh` 与 JWT `iat`/`exp` 不同（Second：`iat = 1798130582` / `exp = 1829666582`，即 2026-12-24T16:43:02Z）。

## 4. `.codex-global-state.json` 与 SQLite 状态

### 4.1 默认实例

- `C:\Users\Administrator\.codex\.codex-global-state.json` 是指向 `D:\Program\Codex\userdata\.codex\.codex-global-state.json` 的**断链**（目标不存在）；`.codex-global-state.json.bak` 同样断链。
- 现役状态在 `C:\Users\Administrator\.codex\.codex-global-state.sqlite` → `D:\Program\Codex\userdata\.codex\.codex-global-state.sqlite`（7,000,064 B）。
- 表结构：`settings(scope TEXT, key TEXT, value TEXT, PRIMARY KEY(scope, key)) WITHOUT ROWID`，共 464 行；scope 分布：`atom` 13、`electron-owner-atoms:<owner-hash>` 63、`electron-owner-atoms:signed-out`
  335、`global` 53。
- `global` scope 的 53 个键名（只列键名，不抄值）：
  `app-server-project-id-by-legacy-project-id-by-host`, `client-session-checkpoint`, `client-session-enabled`, `codex-managed-remote-connections`,
`computer-use-bundled-plugin-auto-install-disabled`, `desktop-first-seen-at-ms`, `electron-account-remote-preference:remote-connection-auto-connect-by-host-id:<owner-hash>`,
`electron-account-remote-preference:remote-project-connection-backfill-completed:<owner-hash>`, `electron-account-remote-preference:remote-project-connection-backfill-completed:signed-out`,
`electron-account-remote-preference:selected-remote-host-id:<owner-hash>`, `electron-avatar-overlay-bounds`, `electron-avatar-overlay-open`, `electron-completed-local-data-migration-ids`,
`electron-desktop-otraces-sample-rate`, `electron-direct-app-tools-mcp-enabled`, `electron-harness-statsig-enabled`, `electron-initial-follow-up-queue-mode`,
`electron-internal-update-cdn-enabled`, `electron-local-remote-control-installation-id`, `electron-main-window-bounds`, `electron-owner-atoms:<owner-hash>`,
`electron-owner-atoms:signed-out`, `electron-owner-value:app-server-migrated-pinned-thread-ids-by-host:signed-out`, `electron-owner-value:app-server-projects-migration-by-host:<owner-hash>`,
`electron-owner-value:app-server-projects-migration-by-host:signed-out`, `electron-owner-value:open-in-target-preferences:signed-out`, `electron-owner-value:selected-project:signed-out`,
`electron-owner-value:thread-projectless-output-directories:<owner-hash>`, `electron-owner-value:thread-projectless-output-directories:signed-out`,
`electron-owner-value:thread-workspace-root-hints:<owner-hash>`, `electron-owner-value:thread-workspace-root-hints:signed-out`, `electron-owner-value:thread-writable-roots:signed-out`,
`electron-persisted-atom-state`, `electron-prefer-mxc-enabled`, `electron-remote-control-catalog-ready`, `electron-remote-control-config-migration-completed`,
`electron-remote-hosted-pip-task-visibility-state`, `electron-renderer-content-owner`, `electron-thread-read-state-v1`, `electron-windows-core-runtime-frameworks-enabled`,
`electron-windows-primary-runtime-frameworks-enabled`, `local-projects`, `local-work-originator-cutoff-at-ms`, `pinned-thread-ids`, `primary-runtime-update-jitter-ms`, `project-appearances`,
`project-order`, `projectless-thread-ids`, `queued-follow-ups`, `remote-connection-analytics-id-by-host-id`, `sidebar-project-thread-orders`, `thread-project-assignments`,
`thread-project-membership-host-ids`。

### 4.2 Second 实例的 `.codex-global-state.json`（1,389 B，21 个顶层键）

| 顶层键 | 类型 |
|---|---|
| `desktop-first-seen-at-ms` | int |
| `electron-persisted-atom-state` | dict（空） |
| `local-work-originator-cutoff-at-ms` | int |
| `electron-completed-local-data-migration-ids` | list（6 项） |
| `local-projects` | dict（空） |
| `electron-initial-follow-up-queue-mode` | str |
| `electron-local-remote-control-installation-id` | str |
| `electron-renderer-content-owner` | str |
| `electron-account-remote-preference:remote-project-connection-backfill-completed:signed-out` | bool |
| `electron-remote-control-catalog-ready` | bool |
| `electron-remote-control-config-migration-completed` | bool |
| `electron-desktop-otraces-sample-rate` | int |
| `electron-owner-atoms:signed-out` | dict（2 键：`desktop-link-default-destination`、`plugin-oauth-install-reconciliation-by-state-v1`） |
| `electron-direct-app-tools-mcp-enabled` | bool |
| `electron-prefer-mxc-enabled` | bool |
| `electron-harness-statsig-enabled` | bool |
| `primary-runtime-update-jitter-ms` | int |
| `client-session-enabled` | bool |
| `computer-use-bundled-plugin-auto-install-disabled` | bool |
| `electron-windows-core-runtime-frameworks-enabled` | bool |
| `electron-windows-primary-runtime-frameworks-enabled` | bool |

Second 的 `.codex-global-state.json.bak` 同为 1,389 B；其 `.codex-global-state.sqlite` 为 761,856 B、118 行（scope：`atom` 3、`electron-owner-atoms:<owner-hash>` 17、`electron-owner-atoms:signed-out`
61、`global` 37）。

### 4.3 与账号 / 功能开关 / 引导状态相关的键名（只列键名）

- **账号相关**：scope `electron-owner-atoms:<owner-hash>` 与 `electron-owner-atoms:signed-out`；`electron-account-remote-preference:*`（global）；`account-section-import-owner:<account_id>`、
  `chatgpt-work-models-v1/<user_id>/<account_id>`（owner scope）；`sidebar-mcp-destination-discovery-by-account-id-v1`；`new-task-execution-by-account-project`；`electron-owner-atoms:<owner-hash>`
  / `electron-owner-atoms:signed-out`（global 内的聚合键）。owner-hash 实测为 `915e45180d785ed7f2f608eae678693ca369e4cdc6dd191111757a6d09693732`（其推导来源未反推）。
- **功能开关（客户端侧）**：`electron-harness-statsig-enabled`、`electron-direct-app-tools-mcp-enabled`、`electron-prefer-mxc-enabled`、`client-session-enabled`、
  `computer-use-bundled-plugin-auto-install-disabled`、`electron-windows-core-runtime-frameworks-enabled`、`electron-windows-primary-runtime-frameworks-enabled`、
  `electron-internal-update-cdn-enabled`（默认实例 global scope 有）。
- **引导状态**：`atom` scope 的 `electron:onboarding-projectless-completed`、`last_completed_onboarding`；signed-out scope 的 `electron:onboarding-hide-first-new-thread-promos`、
  `electron:onboarding-primary-runtime-install-ready`、`electron:onboarding-welcome-v2-role-state`；Second 另有 `electron:conversational-onboarding-conversation-ids`、
  `electron:conversational-onboarding-workflow`。

### 4.4 真源判定

- **推断**：当前真源是 `.codex-global-state.sqlite`，`.codex-global-state.json` 是旧镜像/遗留。依据：默认实例 JSON 已断链不存在而 SQLite 持续更新；Second 的 JSON mtime 为 2026-12-16，SQLite 更新至 2026-12-25；Second 的 JSON 只有 21 键，
  而 SQLite `global` scope 有 37 键（JSON 缺 `electron-main-window-bounds` 等）。**未验证**客户端是否仍读取 JSON；写设置时不应把 JSON 当真源。

## 5. `profiles\Second`、`launch-codex-second.ps1` 与第二套目录

### 5.1 目录结构

- `D:\Program\Codex\profiles\Second\`
  -   - `codex-home\`：第二实例的 `CODEX_HOME`。含 `config.toml`（7,727 B）、`auth.json`（2,142 B）、`.codex-global-state.json`（1,389 B）+ `.codex-global-state.sqlite`（761,856 B）、`AGENTS.md`、
    `magpie-models.json`（353,362 B）、`sessions\` / `archived_sessions\`、`plugins\`、`skills\`、`skill-modules\`、`sqlite\` 与各 `*.sqlite`（`logs_2`、`state_5`、`thread_history_1`、`turn_metadata_1` 等）。
  - `appdata\`：第二实例的 Electron 用户数据（`--user-data-dir`）。含 Chromium 配置（`Local State`、`Default\`、`codex-browser-app\`、`Crashpad\`、各缓存目录）与 `statsig-state.json`（60 B，仅 `statsig-stable-id`）。
  - `codex2.ico`（31,140 B）。

### 5.2 `launch-codex-second.ps1` 启动链（第 1–38 行）

1. 计算 `$profileRoot = D:\Program\Codex\profiles\Second`、`$codexHome = ...\codex-home`、`$appData = ...\appdata`、`$config = ...\codex-home\config.toml`。
2. 确保 `$codexHome`、`$appData` 存在。
3. 运行 `enable_persistent.py --config $config`（`E:\Python\python.exe -I`）：按 `model_catalog_json` 解析目标文件（Second 为 `codex-home\magpie-models.json`）并就地打补丁（追加 `persistent` 档位与 `model_messages`）。
4. 若 `127.0.0.1:443` 未监听，启动 `ab_server.py`（最多等 20×250 ms）。
5. 设 `$env:CODEX_HOME = $codexHome`、`$env:CODEX_ELECTRON_USER_DATA_PATH = $appData`。
6. 若 `127.0.0.2:443` 未监听，启动 `local_backend.py`（最多等 20×250 ms）。
7. 启动 `%LOCALAPPDATA%\Microsoft\WindowsApps\chatgpt-desktop.exe --user-data-dir=$appData`。

### 5.3 与默认实例的对比

| 维度 | 默认实例（`launch-codex.ps1`） | Second（`launch-codex-second.ps1`） |
|---|---|---|
| `CODEX_HOME` | 未显式设置 → `C:\Users\Administrator\.codex` | 显式 `D:\Program\Codex\profiles\Second\codex-home` |
| Electron 用户数据 | 默认（实测见 `C:\Users\Administrator\AppData\Roaming\Codex\web\{Codex,chatgpt-desktop}`） | 显式 `...\Second\appdata`（`--user-data-dir`） |
| 启动方式 | `Start-Process shell:AppsFolder\OpenAI.Codex_2p2nqsd0c76g0!App` | `chatgpt-desktop.exe --user-data-dir=...` |
| 假后端 | 同左：按需启动 `ab_server.py`（127.0.0.1:443）与 `local_backend.py`（127.0.0.2:443） | 同左 |
| 持久化补丁 | `enable_persistent.py --config C:\Users\Administrator\.codex\config.toml` | `--config ...\Second\codex-home\config.toml` |
| 配置差异 | `model_reasoning_effort="high"`、`ambient-suggestions-enabled=true`、`browser-show-full-url=true`、features 3 项、plugins 10 项、mcp 4 项、projects 8 项、skills 5 项（均禁用）、无 `sculta` | `model_reasoning_effort="ultra"`、`ambient-suggestions-enabled=false`、features 4 项（+`mcp_lazy_stdio_startup`）、plugins 11 项（+`chrome`）、mcp 5 项（+`sculta`）、projects 7 项、skills 1 项（`harness` 启用）、`harness.omit_tools_from = ["direct","code_mode"]` |
| 账号身份 | 同左：两套 `auth.json` 均来自同一 `fake_account.json`（同 `account_id`/`user_id`/`email`） | 同左 |

## 6. 功能开关来源与生效路径

| # | 来源 | 存储 / 端点 | 谁读 | 改哪个文件生效 | 生效时机 | 证据 |
|---|---|---|---|---|---|---|
| 1 | `[features]` 表 | `config.toml` | Codex 客户端 / CLI（推断；未在二进制内验证消费点） | 对应 `CODEX_HOME\config.toml` | 重启客户端 / 重新加载配置（**未验证**热加载） | `config.toml` 145–148 行 |
| 2 | `[plugins.*].enabled` | `config.toml` | 客户端插件加载器（推断） | `config.toml` | 重启客户端（**未验证**） | `config.toml` 115–143 行 |
| 3 | `[desktop].*` | `config.toml` | 桌面端 Electron UI（推断；客户端运行时会写回该表） | `config.toml` | 重启 / UI 重载（**未验证**） | `config.toml` 17–62 行；mtime 04:12:28 |
| 4 | Statsig 初始化 | `https://ab.chatgpt.com/v1/initialize`（hosts → 127.0.0.1:443 → `ab_server.py`） | Electron 客户端启动期（推断；`ab_server.py` 不记请求日志，无法从日志确认频次） | `D:\Program\Codex\local-init\ab_initialize.json` | **下次请求即生效**（`ab_server.py` 每次请求 `open(BODY)` 重读，第 63–67 行） | `ab_server.py` 20、63–67 行 |
| 5 | Statsig 登录后 bootstrap | `POST /backend-api/wham/statsig/bootstrap`（`local_backend.py`） | Electron 客户端登录后（`backend.log` 实测 POST 229 次、GET 1 次且 GET 为 `200 UNMODELED`） | `ab_initialize.json`（gate）+ `fake_account.json`（注入 `user`） | **下次 POST 即生效**（`statsig_bootstrap()` 每次 `open(STATSIG_FILE)`；账号每请求 `load_account()`） | `local_backend.py` 616–628、739–742、690 行；`backend.log` |
| 6 | 用户设置（webview） | `GET/PATCH/PUT/POST /backend-api/settings/user` | Electron webview（`backend.log` 实测 GET 188 次） | `D:\Program\Codex\local-init\fake_user_settings.json`；未落盘的默认值在 `user_settings_doc()` 中（含 `model_picker_reasoning_effort_visibility` 等） | **下次请求即生效**（每次 `load_user_settings()`） | `local_backend.py` 396–448、747–760 行 |
| 7 | 账号级开关 PATCH | `PATCH /backend-api/settings/account_user_setting?feature=<k>&value=<v>` | Electron webview（实测 PATCH：`enable_flora_network_access`、`training_allowed`、`voice_enabled`、`default_password_manager`、`hive_referenced_in_internal_knowledge`） | `fake_user_settings.json` | **下次请求即生效**（路由内 `load` → `save`） | `local_backend.py` 761–777 行；`backend.log` |
| 8 | 安全训练 / 粒度同意 | `/backend-api/settings/daybreak_safety_training`、`/backend-api/user_granular_consent` | Electron webview（推断） | `fake_user_settings.json`（`daybreak_safety_training`、`_granular_consent`） | 下次请求即生效 | `local_backend.py` 778–807 行 |
| 9 | wham 用户设置 | `GET /backend-api/wham/settings/user` | Electron webview（实测 GET 135 次） | 无文件开关；返回 `{'settings': {}, 'user': {id,email,name}}`（来自 `fake_account.json`） | — | `local_backend.py` 743–746 行 |
| 10 | user-preferences | `GET /backend-api/wham/settings/configs/user-preferences` | **未观测到调用**（`backend.log` 0 次） | 无文件来源；当前硬编码 `{'configs': {}}` | 改文件不生效；需改 `local_backend.py` | `local_backend.py` 866–869 行；`backend.log` |
| 11 | 客户端全局开关 | `.codex-global-state.sqlite` 的 `global` scope（如 `electron-harness-statsig-enabled`、`client-session-enabled` 等） | Electron 客户端 | `.codex-global-state.sqlite`（Second 的旧 JSON 为遗留） | 重启客户端（**未验证**；不建议直接改 SQLite） | §4；`settings` 表 |
| 12 | Statsig 客户端状态 | `statsig-state.json` | Electron 客户端 | 无 gate 数据，仅 `statsig-stable-id` | — | 文件 60 B |

**关键判定**：

- Statsig 的两条路径（`ab.chatgpt.com/v1/initialize` 与 `POST /backend-api/wham/statsig/bootstrap`）都直接读 `ab_initialize.json`；改该文件对两者都生效，且**后端无需重启**（每次请求重读）。`ab_initialize.json` 顶层实测：
  `feature_gates` 1,444、`dynamic_configs` 2,955、`layer_configs` 650、`param_stores` 0（详见 TASK-2026-12-25-005）。
- `[features]` 与 `[plugins]` 是本地 `config.toml` 开关，与 Statsig gate 相互独立；是否叠加控制同一功能**未验证**。
- `fake_user_settings.json` 是 webview 用户设置的持久化文件；直接改文件或走 PATCH 端点均可生效。`user-preferences` 端点目前无文件来源、无调用痕迹，不能靠改文件控制。
- `statsig-state.json` 只有稳定 ID，不是 gate 来源；gate 真源在 `ab_initialize.json`。

## 7. `codexs` 客户端可安全读写的设置面与备份建议

### 7.1 可读写清单

| 对象 | 读写级别 | 可操作范围 | 写前备份 | 写入方式与校验 | 注意 |
|---|---|---|---|---|---|
| `C:\Users\Administrator\.codex\config.toml` | 读 / 写（白名单） | `model*`、`openai_base_url`、`[features].*`、`[plugins.*].enabled`、`[desktop].*` UI 键、`[projects.*].trust_level`、`[[skills.config]].enabled`、`[mcp_servers.*]`（不含 harness 托管块） | 必须：`config.toml.bak-<YYYYMMDD-HHMMSS>`（同目录）+ 大小/SHA-256 核对 | 解析 TOML → 只改目标键 → 同目录临时文件 + 原子替换 → 重新解析校验；失败恢复备份并显式报错 | 客户端运行时会写回该文件（mtime 04:12:28）；保留注释与格式，不整文件重排；避开 `# >>> harness-mcp managed block >>>` |
| `D:\Program\Codex\profiles\Second\codex-home\config.toml` | 读 / 写（白名单） | 同上 | 必须：同目录 `.bak-<时间戳>` + 校验 | 同上 | 先确认目标 `CODEX_HOME`；Second 文件均为普通文件（非符号链接） |
| `C:\Users\Administrator\.codex\auth.json`（真实目标 `D:\Program\Codex\userdata\.codex\auth.json`） | 读：安全；写：默认只读，仅显式登录/重登流程可写 | `auth_mode`、`tokens.*`、`last_refresh` | 必须：真实目标目录下 `auth.json.bak-<时间戳>` + 校验 | 先 `realpath` 解析符号链接，再临时文件 + 原子替换；校验 JSON 与 JWT 字段；失败恢复并报错 | **符号链接**：直接替换链接路径会把 symlink 变成普通文件；客户端也会刷新写（mtime 04:12:29）；严禁把令牌写入日志/报告 |
| `D:\Program\Codex\profiles\Second\codex-home\auth.json` | 同默认 `auth.json` | 同上 | 必须：同目录 `.bak-<时间戳>` + 校验 | 同上 | 与默认同账号；改一个不影响另一个 |
| `D:\Program\Codex\local-init\fake_user_settings.json` | 读 / 写 | 非 `_` 前缀设置键 + `_granular_consent`（当前 5 键：`enable_flora_network_access`、`training_allowed`、`voice_enabled`、`default_password_manager`、`hive_referenced_in_internal_knowledge`） | 必须：`fake_user_settings.json.bak-<时间戳>` + 校验 | 优先走 `PATCH /backend-api/settings/account_user_setting`；直接写时校验 JSON、保留 `_` 内部键、原子写 | 后端 `save_user_settings()` 直接覆盖写、无备份；并发时以后端写入为准 |
| `D:\Program\Codex\local-init\ab_initialize.json` | 读 / 写（仅目标 gate 的 `value`；细节见 TASK-005） | `feature_gates` / `dynamic_configs` / `layer_configs` 中目标项 | 必须：`ab_initialize.json.bak-<时间戳>`（7.7 MB，注意磁盘与保留数量） | 只改目标 gate 的 `value`，保持其余结构与键序；JSON 校验；原子写 | 后端每次请求重读；不要整文件重排；已有多个 `.bak-*` 备份 |
| `D:\Program\Codex\local-init\fake_account.json` | 读：安全；写：谨慎（身份源） | `account_id`、`user_id`、`account_user_id`、`email`、`plan_type`、`structure`、`name` | 必须：`fake_account.json.bak-<时间戳>` + 校验 | 校验 JSON；改后需重新生成 `auth.json`（`write_fake_auth.py`）并评估 global-state 的 owner scope | 运行中热改会立即影响 `/me`、`/accounts/check`、Statsig `user` 与下一次 `/oauth/token`；旧 `auth.json` 会与新账号不一致 |
| `D:\Program\Codex\userdata\.codex\.codex-global-state.sqlite`（及 Second 同名文件） | 读：安全；写：不建议（仅停客户端 + 备份后） | 特定开关键（如 `electron-harness-statsig-enabled`、`client-session-enabled`） | 停进程后备份 `.sqlite` + `-wal` + `-shm` | 用 SQLite 事务写，写后校验；失败恢复 | 客户端持有 WAL/锁，并发写有损坏风险；优先走客户端 UI |
| `C:\Users\Administrator\.codex\.codex-global-state.json`（及 `.bak`） | 读：失败（断链）；写：禁止 | — | 不适用 | — | 默认实例目标文件不存在；Second 的 JSON 为旧镜像（推断）；不要把 JSON 当真源 |
| `statsig-state.json`（默认 `AppData\Roaming\Codex\web\*\` 与 `Second\appdata\`） | 读 / 写：不必要 | 仅 `statsig-stable-id` | 若写先备份 | — | 不是 gate 来源，不需要 `codexs` 维护 |
| `magpie-models.json`（默认 `~\.codex\magpie-models.json`；Second `codex-home\magpie-models.json`） | 读：安全；写：由 Magpie / `enable_persistent.py` 管理 | `models[].supported_reasoning_levels`、`model_messages` | 写前 `magpie-models.json.bak-<时间戳>` + 校验 | 保留 JSON 结构；原子写 | 启动脚本每次运行 `enable_persistent.py` 都会就地改它；避免与 Magpie 并发写 |
| `C:\Windows\System32\drivers\etc\hosts` | 运维面（不是设置面）；写需管理员 | `ab.chatgpt.com`、`chatgpt.com`、`auth.openai.com` 映射 | 必须：`hosts.bak-<时间戳>` | 原子写 + 回读校验 | AGENTS.md 要求写前备份；由 TASK-2026-12-25-003 盘点 |

### 7.2 备份与写入通用规则

1. **命名**：`<文件名>.bak-<YYYYMMDD-HHMMSS>`（与现有 `config.toml.bak-20261206-143949`、`ab_initialize.json.bak-skydive-20261225`、`hosts.bak-20261225` 一致），放同目录，不覆盖既有备份。
2. **先解析真实路径**：`auth.json`、`.codex-global-state.sqlite` 在 `~/.codex` 下是符号链接；原子替换前必须 `realpath` 到目标文件，避免把 symlink 换成普通文件。
3. **备份校验**：复制后核对源/备份的大小与 SHA-256；不一致不得继续写。
4. **原子写**：同目录临时文件 → 写完关闭 → 替换；写后重新解析（TOML/JSON）或回读校验；任何一步失败都恢复备份并显式报错（不吞错）。
5. **并发**：客户端运行时会写 `config.toml` / `auth.json`；写前记录 mtime，写前若被改动则重新读取合并，避免覆盖客户端刚写入的键。
6. **只读优先**：能通过后端端点（`PATCH /backend-api/settings/account_user_setting`）或客户端 UI 完成的，不直接改文件；SQLite 状态默认只读。
7. **令牌安全**：读取 `auth.json` 只解析字段与 JWT 载荷，不输出完整 `id_token` / `access_token` / `refresh_token`。

## 8. 复现命令与关键读数

以下均在 `E:\Surge\Codexs` 下执行；`python` 使用 `C:/Users/Administrator/AppData/Local/Programs/Python/Python312/python.exe`（PATH 上的 `python` 在本机不可用），设 `PYTHONIOENCODING=utf-8`，加 `-I`。

| 检查 | 命令要点 | 关键读数 |
|---|---|---|
| `config.toml` 结构 | `tomllib.loads` 解析默认与 Second 两份文件，列出顶层键与表 | 默认 7,963 B / 24 顶层键 / features 3 / plugins 10 / mcp_servers 4 / projects 8 / skills.config 5；Second 7,727 B / 24 顶层键 / features 4 / plugins 11 / mcp_servers 5 / projects 7 / skills.config 1 |
| `auth.json` 字段与 JWT | `json.loads` 读 `D:\Program\Codex\userdata\.codex\auth.json`；`urlsafe_b64decode` 解 JWT 头/载荷；与 `fake_account.json` 逐项比对 | 2,142 B / 4 顶层键 / `id_token == access_token` = True / 8 项一致性判断全 True；`iat=1798143149`、`exp=1829679149`（365 天） |
| global-state 符号链接 | `os.path.exists` / `os.path.islink` / `os.readlink` / `os.path.getsize` 检查 `~/.codex/.codex-global-state.*` 与目标 | `.json`、`.json.bak`：`exists=False`（断链）；`.sqlite`：7,000,064 B |
| global-state SQLite | `sqlite3.connect('file:...?mode=ro', uri=True)` 查 `sqlite_master` 与 `settings` 的 scope/键名（只取 `scope, key`） | 表 `settings(scope,key,value)`；464 行；scope：13 / 63 / 335 / 53 |
| Second global-state | 读 `Second\codex-home\.codex-global-state.json` 顶层键与类型；查 Second SQLite scope 计数 | JSON 1,389 B / 21 顶层键；SQLite 761,856 B / 118 行（3 / 17 / 61 / 37） |
| Statsig 快照 | `json.loads` 读 `ab_initialize.json` 顶层键与计数 | 7,765,299 B；`feature_gates` 1,444、`dynamic_configs` 2,955、`layer_configs` 650、`param_stores` 0 |
| 后端调用痕迹 | `grep -c` 统计 `backend.log` 中设置/Statsig 端点 | `POST .../wham/statsig/bootstrap` 229；`GET .../wham/statsig/bootstrap` 1（UNMODELED）；`GET .../settings/user` 188；`GET .../wham/settings/user` 135；`PATCH .../settings` 16；`user-preferences` 0；`POST auth.openai.com /oauth/token` 27 |

## 9. 未验证项与边界

- 未启动/重启 Codex 客户端验证改 `config.toml`、`[features]`、`[plugins]`、global-state SQLite 后的运行时效果。
- 未在客户端二进制内验证 `[features]` 各键（`memories`、`multi_agent_v2`、`wake_on_agent_messages`、`mcp_lazy_stdio_startup`）的具体消费者。
- 未抓到 `ab.chatgpt.com/v1/initialize` 的请求日志（`ab_server.py` 不记请求）；其「谁读」依据为端点实现与客户端行为推断。
- `/backend-api/wham/settings/configs/user-preferences` 的调用方未确认（`backend.log` 0 次），当前为硬编码空配置。
- 未验证 `.codex-global-state.json` 与 `.codex-global-state.sqlite` 的迁移边界（推断 JSON 为遗留）；未验证客户端是否仍读 JSON。
- 未验证 `fake_account.json` 热改后的全部下游影响（仅从代码确认 `/me`、`/accounts/check`、`statsig_bootstrap`、`/oauth/token` 等读取点）。
- 未修改任何只读输入；未写本页与 devlog 之外的文件；未运行 `--record`（只读任务）。
