# 双模式路由规格（local / official）

> 现行结论：本页定义 Codexs 双模式（`local` 现状 / `official` 官方透传）的模式状态、双 `CODEX_HOME` profile、路由分类与拦截清单、上游连接、透传语义、错误、脱敏与审计口径。
> 状态：P0-C 设计规格（2026-12-29，exec-285）；283/284 实测结论已回填（2026-12-29，指挥）；P1/P2 实现以本页为准。
> 状态词：`confirmed` = 现行代码可复核；`unverified` = 未实测；`design` = 本规格的待实现口径（实现前不得当成现行行为）。
> 现行基线：`handle_chatgpt` 未建模即 404（`crates/codexs-server/src/router.rs:177`、`crates/codexs-server/src/router.rs:128`）；
> 响应类型全缓冲 `HttpResponse<Full<Bytes>>`（`crates/codexs-server/src/router.rs:50`、`router.rs:353`）；
> `upstream` 仅有整包 HTTP 客户端、无 CONNECT/流式（`crates/codexs-server/src/main.rs:399`、`crates/codexs-server/src/main.rs:530`）。
> 修订记录：2026-12-29 初版（P0-C，exec-285）；2026-12-29 回填 283/284 实测（指挥）：WS 透传进 P1、官方 Skydive 机制可行列 P2、
> 401 刷新端点、身份簇补 283 实测路径；284 另推翻 `docs/specs/skydive-protocol.md:115` 的「scheme ∈ {http,https}」表述（待 Skydive 规格同步）。
> 2026-12-29 回填 294/295 复核口径（exec-296）：缓存按 mtime+len、审计惰性、透传域名白名单列 P2、`mode_switch_failed` 落盘列 P2、
> `Bearer` 大小写不敏感与裸 `name=value` 头名脱敏、official 敏感键段级判定、`codex-config` 缺失模板、符号链接边缘。

## 1. 术语与范围

- `local`：现状模式。chatgpt.com / auth.openai.com / ab.chatgpt.com 由本地假后端应答，未建模走 `[unmodeled]`（`crates/codexs-core/src/config.rs:167`）。
- `official`：官方模式。默认全透传到官方上游（含 me/settings/sessions/Statsig），仅显式拦截清单内的本地增强走本地 handler。
- 模式只有 `local` / `official` 两个取值；不存在 `auto` 模式值；不按 JWT 形状自动判定或自动切换（`design`）。
- 范围：模式 marker 与锁、双 `CODEX_HOME` profile、路由分类、上游连接（HTTP CONNECT）、透传、错误、脱敏、审计、分期。
- 非范围：不改 Codex/Skydive 二进制；不改 hosts 条目集合；不重写既有本地 handler；不做 UI 视觉重做。
- 现状 `handle_unmodeled` 的 error/empty 双分支（`crates/codexs-server/src/router.rs:128`）只服务 `local`；`official` 不进入该分支，见 §4。
- 现状 `serve_https` 先按 `body_limit` 整包读请求体再分发（`crates/codexs-server/src/router.rs:366`）；`official` 透传的请求体上限与流式响应见 §6。

## 2. 模式状态机

### 2.1 marker 文件（`design`）

- 路径：`<data.dir>/mode.json`（即现行 `data/mode.json`；`data.dir` 来自 `[data]`，见 `crates/codexs-core/src/config.rs:103`）。
- 格式（UTF-8 JSON，单行或美化均可，字段固定，未知键忽略）：

```json
{
  "schema": "codexs.mode.v1",
  "mode": "local",
  "epoch": 1,
  "updated_at": "2026-12-29T00:00:00Z",
  "updated_by": "ui",
  "reason": "user_switch"
}
```

| 字段 | 类型 | 说明 |
|---|---|---|
| `schema` | 字符串 | 固定 `codexs.mode.v1`；不符视为无效 marker |
| `mode` | 字符串 | 仅 `local` / `official`；其它值视为无效 marker |
| `epoch` | 整数 | 每次成功写入 +1；用于日志对账，不参与路由判定 |
| `updated_at` | 字符串 | RFC3339 UTC 毫秒；写者填 |
| `updated_by` | 字符串 | `ui` / `cli` / `server`（仅审计） |
| `reason` | 字符串 | 自由文本（≤120 字），只入审计，不参与判定 |

### 2.2 锁与读写方

- 锁文件：`<data.dir>/.mode.lock`，`create_new` 原子占位，持有者离开作用域删除；陈旧锁阈值 60 秒、等锁上限 5 秒。
- 锁实现沿用既有跨进程锁口径（`crates/codexs-core/src/enhance_lock.rs:13` 的 `SYNC_LOCK_FILE` 同型）：Windows 删除挂起导致的「拒绝访问」按占用处理并退避重试。
- 写者：`codexs-ui`（用户确认后）与 `codexs` CLI（`codexs mode set <local|official>`），共用 core 的 `mode::set_mode`；写者持锁完成「读旧值 → 校验 → 备份 → 原子写 → 释放」。
- 读者：`codexs-server`（只读，不加锁）、`codexs-ui` 状态显示、`codexs mode show`。
- `codexs-server` 永不写 `mode.json`；每次请求开头取模式快照（按 `mtime + len` 缓存重读；`epoch` 只入审计不参与缓存判定，294-F3），请求内不变。

### 2.3 切换流程与失败语义

| 步骤 | 执行方 | 动作 | 失败语义 |
|---|---|---|---|
| 1 | UI / CLI | 校验 hosts 3 条齐全（只读 check，不写） | 缺条目则中止切换，提示先跑 `codexs hosts ensure`（写前备份） |
| 2 | UI / CLI | 校验目标 profile 目录存在（不存在则创建，见 §3） | 创建失败中止，错误可见 |
| 3 | UI / CLI | 持 `.mode.lock`：备份旧 `mode.json` → 写新 `mode.json`（`epoch+1`） | 写失败中止，原模式不变 |
| 4 | 仅 UI（用户确认后） | 结束 Codex 与 Skydive 进程（按映像名匹配，不杀 `codexs-server`/UI） | 中止并尽力回滚 marker 到旧值，报 `mode_switch_failed` |
| 5 | 仅 UI（用户确认后） | 清 DNS 缓存（Windows `ipconfig /flushdns`），失败可见但不回滚 | 记录失败详情，继续下一步 |
| 6 | 仅 UI（用户确认后） | 用目标 profile 的 `CODEX_HOME` 启动 Codex | 启动失败报错，提供显式「回滚到旧模式」按钮，不自动二次切换 |

- CLI `codexs mode set` 只做步骤 1–3 并打印「请退出并重启 Codex（UI 可代做进程重启与清 DNS）」；不启停任何进程（`design`）。
- 服务端观察：marker 变化只影响新请求；在飞请求/在飞 SSE 流保持旧模式快照，不中断、不迁移（`design`）。
- 无效 marker 语义：文件缺失 → `local`（向后兼容）；JSON 非法 / `schema` 不符 / `mode` 非法 → 保留内存中最近一次有效模式并记 `mode_invalid`；
  启动时无最近有效值 → 回落 `local` 并记 `mode_invalid`；同一文件版本只记一次；UI 显示红色横幅（路径 + 原因）。
- 自动建议：仅在官方登录成功后由 UI 显示「建议切换到官方模式」提示；不写 marker，切换仍需用户显式点击确认（`design`）。
- 服务端审计惰性：`mode_invalid`、`official_routes_invalid`、`official_intercept_rejected` 在首个请求取快照时落日志，不在启动/`/reload` 时主动扫描（294-F2）。
- `mode_switch_failed` 当前由 UI 结果卡/横幅显示（`stage=<1-6>` + `error=<redacted>`）；落 `logs/server.jsonl` 列 P2（295-F3）。

## 3. 双 `CODEX_HOME` profile

### 3.1 目录布局

| profile | 目录 | 说明 |
|---|---|---|
| `local` | `<client.codex_home>`（现行 `~/.codex`，`config/codexs.toml:52`） | 原地保留，零迁移；现有 ctl/ui 默认操作面 |
| `official` | `<client.official_codex_home>`；缺省为空时取 `<codex_home>-official`（`~/.codex-official`） | 新配置键，`#[serde(default)]`，路径解析同 `codex_home` |

- 每个 profile 独立持有：`config.toml`、`auth.json`、模型目录文件（如 `model_catalog_json` 指向的文件）、`AGENTS.md`、`sessions/`、`archived_sessions/`、`state_5.sqlite`、`plugins/`、`skills/`。
- 新增配置键在 `[client]`（`crates/codexs-core/src/config.rs:191`）：`official_codex_home = ""`（空串或缺省 = 派生默认路径）。
- `CodexsConfig` 为 `deny_unknown_fields`（`crates/codexs-core/src/config.rs:102`）：P1 加字段必须同步改结构体与 `config/codexs.toml`，旧配置缺键可加载。

### 3.2 创建、迁移与备份

- `local` 不迁移：现有 `~/.codex` 全部内容即 `local` profile，文件位置与路径不变。
- `official` 首次创建（首次切 official、`codexs profile ensure official` 或 `codex-config set --profile official` 遇 `config.toml` 缺失）：仅当目录不存在时 `mkdir`；`config.toml` 缺省时写入最小模板
  （`model_provider = "openai"`，不含 `openai_base_url`、不含 `[model_providers.*]`、不引用 Magpie 模型目录）；已存在文件不覆盖。
- 不自动复制：`local` 的 `auth.json`、`model_providers`、模型目录、会话历史（`sessions/`、`state_5.sqlite`）都不复制到 `official`；P1 不做历史迁移。
- 官方登录：用户在 `official` profile 内完成（`CODEX_HOME=<official>` 启动登录，或 UI 带该环境变量拉起登录）；登录凭据由 Codex 写入 `official/auth.json`。
- 备份规则：所有覆盖已有文件的写入先备份（`crates/codexs-core/src/backup.rs:75` 的 `write_with_backup`，同目录 `<file>.bak-<YYYYMMDD-HHMMSS>`，同秒递增后缀）；
  备份失败则不写入；覆盖面包括 `mode.json`、`config.toml`、`auth.json`、`data/official_routes.json`、hosts（仅 `hosts ensure`）。
- 新建文件无需备份；`official` 目录创建失败或写入失败必须非零退出/红色横幅，不吞错。

### 3.3 启动方式与 hosts

- 启动 Codex 时以环境变量 `CODEX_HOME=<profile 目录>` 指定 profile；不依赖 Codex 自带 `--profile` 参数（那是 Codex 内部配置档，不是本规格的 profile）。
- UI 启动序列仍走既有生命周期（`crates/codexs-ui/src/lifecycle.rs:38` 启动、`crates/codexs-ui/src/lifecycle.rs:100` 动作），切模式额外按 §2.3 步骤 4–6 执行。
- hosts 两态都是同一组 3 条（`crates/codexs-ctl/src/files.rs:54` 的 `REQUIRED_HOSTS`：`127.0.0.1 ab.chatgpt.com`、`127.0.0.2 chatgpt.com`、`127.0.0.2 auth.openai.com`）。
- 切模式只做 hosts 校验（`crates/codexs-ctl/src/commands.rs:467` `cmd_hosts`、`crates/codexs-ui/src/actions.rs:349` `load_hosts_status`）。
- 缺条目时提示 `codexs hosts ensure`（`crates/codexs-ui/src/actions.rs:377`），由 `ensure` 备份后再写。
- `official` 下 `chatgpt.com` 仍指向 `127.0.0.2`（Codexs 本地监听），由 Codexs 经用户配置代理 CONNECT 到真实官方（§5）；这是「两态同 hosts」成立的前提。

### 3.4 凭据隔离（红线）

- `local/auth.json`：假令牌，由 `codexs auth write`（`crates/codexs-ctl/src/commands.rs:274`）或 UI（`crates/codexs-ui/src/actions.rs:76`）生成；`local` 模式永不发往任何上游。
- `official/auth.json`：真实令牌，只由 Codex 登录写入；Codexs 不复制到 `local`、不写入日志、不发给 Magpie 或 `data/fake_services.json` 任何上游块。
- `codexs auth write` 与 UI「写 auth.json」只允许写 `local` profile；目标解析到 `official` 目录（含 `--codex-home` 显式指向）时拒绝并非零退出，不写文件。
- `codex-config`（`crates/codexs-ctl/src/commands.rs:675`）默认操作 `local`；显式 `--profile official` 可改非敏感配置（先备份），但 `auth.json` 永不通过该通道写。
- `official` 透传只原样转发客户端自带的 `Authorization` 等头，不注入/替换为本地假令牌；`local` 模式不发起任何官方上游连接。
- P1 的增强同步（`AGENTS.md` 托管块）只作用于 `local` profile；`official` 不写入增强块。
- `codex-config --profile official` 敏感键按点分段整段判定（连字符归一为下划线）：`auth`、`tokens`、`token`、`api_key`、`openai_api_key`、
  `secret`、`password`、`credential`、`bearer`、`client_secret`、`refresh_token`、`access_token`、`id_token`、`code_verifier` 等段命中即拒；
  放行 `requires_openai_auth`、`model_auto_compact_token_limit` 等非凭据键（295-F4）。
- 已知边缘：目标叶子不存在且父级为符号链接/联接时，official 归属判定只走词法比较（不回退规范化最近存在祖先，295-F8）。

## 4. 路由分类与判定顺序

### 4.1 判定顺序（`official` 模式，单请求）

1. 规范化：`host` 去端口转小写，`path` 原样（不含 query 参与匹配）；`query` 原样随请求转发。
2. 身份簇硬清单命中 → 直接透传（绕过拦截清单与未建模分支），审计 `identity=1`。
3. 拦截清单命中：`master=true` 且该 `route_id` 开关为 `true` 且路由命中 → 走本地 handler（沿用 `handlers::dispatch`）；handler 失败显式报错，绝不回落透传。
4. 命中已建模路由（`match_route` 命中，见 `crates/codexs-core/src/routes.rs`）→ 透传（`route_id` 记命中 id，`handler="official_passthrough"`）。
5. 未建模路由：`unmodeled_passthrough=true` → 透传 + 审计 `official_unmodeled_passthrough`；为 `false` → 404 `codexs.unmodeled_route` + `official_unmodeled_blocked`。

- `local` 模式判定顺序不变：`OPTIONS` 固定 204 → `match_route` → handler → 未建模按 `[unmodeled]` 分支（`crates/codexs-server/src/router.rs:177`）。
- `official` 模式不短路 `OPTIONS`：按上面 1–5 判定（通常落到透传）；`ab` 监听器在 `official` 下所有路径透传到 `ab.chatgpt.com`，不进拦截/未建模分支。
- 透传目标 host 取自请求 `Host` 头（去端口转小写）；域名白名单（限定 `chatgpt.com`/`auth.openai.com`/`ab.chatgpt.com`）列 P2 加固项（294-F4）。
- 拦截开关文件：`<data.dir>/official_routes.json`（`design`，按 `mtime + len` 缓存重读，不入 `refresh.rs` stamps、不产生 `auto_reload`，294-F1/F3）；文件缺失 = 默认值（`master=false`、`unmodeled_passthrough=true`、各拦截全 `false`）。

```json
{
  "schema": "codexs.official_routes.v1",
  "master": false,
  "unmodeled_passthrough": true,
  "intercepts": {
    "skydive_realtime": false,
    "dictation_stream": false
  }
}
```

- `master` 为总闸：`false` 时所有 `intercepts[*]` 一律视为 `false`（一键关闭全部拦截，回到纯透传）；`unmodeled_passthrough=false` 为未建模透传的一键关闭。
- 未知顶层键忽略；非白名单拦截 id 忽略并记 `official_routes_invalid`（reason `intercepts.<id>: unknown_id`）；类型错误按该键默认值处理并记同一事件；JSON 非法保留最近有效快照并记同一事件。

### 4.2 身份簇硬清单（不可拦截）

| 类别 | host | 路径（精确；`*` 表示任意方法） | 说明 |
|---|---|---|---|
| auth | `auth.openai.com` | 全部路径、任意方法 | OAuth 登录/刷新/撤销、设备授权、`/api/accounts` |
| me | `chatgpt.com` | `/backend-api/me`、`/backend-api/codex/profiles/me`、`/backend-api/codex/accounts/check` | 身份（精确匹配；后两条为 283 实测官方客户端路径） |
| models | `chatgpt.com` | `/backend-api/models`、`/backend-api/models/`、`/backend-api/tpp/models`、`/backend-api/tpp/models/`、`/backend-api/codex/models`、`/backend-api/wham/models`、`/backend-api/codex/wham/models` | 模型目录（含现行 `codex_models_proxy` 路由，official 下也不可拦截） |
| responses | `chatgpt.com` | `/backend-api/codex/responses`（含 Upgrade: websocket） | 对话主链路 |

- 283 实测官方客户端还使用 `/api/codex/*`、`/wham/*` 前缀（与 `/backend-api/codex/*` 同构，含 `profiles/me`、`accounts/check`、`config/bundle`、`settings/user`、`statsig/bootstrap` 等）；
  这些路径在 `official` 下按 §4.1 第 4/5 步默认透传，不在拦截清单内（拦截清单只含 §4.3 的 12 个 id）。
- 硬清单优先级高于拦截清单与开关文件：任何配置命中硬清单的拦截 id 一律拒绝并记 `official_intercept_rejected`（按文件/清单版本各记一次；惰性在首个请求取快照时落日志，294-F2），不返回 5xx。
- 硬清单是原子集合：同一请求不会只透传一半或改走本地；不做 token 校验或改写。

### 4.3 official 拦截清单（本地增强，默认全关）

| id（= route_id） | 匹配（host / method / path） | handler | 默认值 | 开关 | 审计事件 |
|---|---|---|---|---|---|
| `skydive_realtime` | chatgpt.com / `*` / `/realtime/sd` | `skydive_proxy` | off | `intercepts.skydive_realtime` | `official_intercept` |
| `voice_realtime_connections` | chatgpt.com / `*` / `/realtime/v1/voice/connections` | `voice_proxy` | off | `intercepts.voice_realtime_connections` | `official_intercept` |
| `voice_realtime_calls` | chatgpt.com / `*` / `/backend-api/wham/realtime/calls` | `voice_proxy` | off | `intercepts.voice_realtime_calls` | `official_intercept` |
| `cua_realtime` | chatgpt.com / `*` / `/realtime/cua` | `cua_proxy` | off | `intercepts.cua_realtime` | `official_intercept` |
| `prediction` | chatgpt.com / `*` / `/backend-api/codex-app-server/prediction` | `prediction_proxy` | off | `intercepts.prediction` | `official_intercept` |
| `dictation_stream` | chatgpt.com / `*` / `/backend-api/dictation/stream` | `dictation_proxy` | off | `intercepts.dictation_stream` | `official_intercept` |
| `dictation_stream_v2` | chatgpt.com / `*` / `/backend-api/dictation/v2/stream` | `dictation_proxy` | off | `intercepts.dictation_stream_v2` | `official_intercept` |
| `images_generations` | chatgpt.com / `*` / `/backend-api/codex/images/generations` | `images_proxy` | off | `intercepts.images_generations` | `official_intercept` |
| `images_edits` | chatgpt.com / `*` / `/backend-api/codex/images/edits` | `images_proxy` | off | `intercepts.images_edits` | `official_intercept` |
| `transcribe` | `*` / POST / `/backend-api/transcribe` | `transcribe` | off | `intercepts.transcribe` | `official_intercept` |
| `dictation_stream_connect_info` | `*` / `*` / `/backend-api/codex/dictation-stream-connect-info` | `dictation_stream_connect_info` | off | `intercepts.dictation_stream_connect_info` | `official_intercept` |
| `skydive_feedback_complete` | `*` / POST / `/backend-api/conversation/voice/skydive/feedback/complete` | `static` | off | `intercepts.skydive_feedback_complete` | `official_intercept` |

- 拦截清单只含 Codexs 本地模型转发增强；其余已建模路由（settings、sessions、wham、plugins、memories、Statsig 等）在 `official` 下默认透传，不列入拦截表。
- 每个拦截请求同时记一行 `request`（现有形状，`crates/codexs-server/src/state.rs:117`）与一行 `official_intercept` 审计（字段见 §9）。
- 拦截启用后其 handler 依赖的服务未配置或上游失败 → 返回该 handler 既有错误（`codexs.handler_error` 500/502/503），不回落透传（`design`）。
- WebSocket 升级请求的分类同 4.1；拦截命中走既有 `try_upgrade_proxy`；未命中走官方 WS 透传（283 实测：桌面端直连 responses 仅 WS、`codex.exe` SSE/WS 双栈默认未证实 → WS 透传进 P1，见 §10.1）；
  WS 透传未实现前返回 501 `codexs.ws_passthrough_unsupported`，不回落本地。

## 5. 上游连接（`official`）

### 5.1 配置键（`[upstream]`，`design`，`deny_unknown_fields`）

| 键 | 类型 | 默认 | 说明 |
|---|---|---|---|
| `proxy_url` | 字符串 | `""` | 用户配置代理；P1 仅支持 `http://[user:pass@]host:port`（HTTP CONNECT）；空 = 未配置 |
| `connect_timeout_ms` | 整数 | `10000` | 连接代理与 CONNECT 等待上限 |
| `tls_timeout_ms` | 整数 | `10000` | 隧道内 TLS 握手超时 |
| `response_header_timeout_ms` | 整数 | `60000` | 发出请求到收到上游响应头超时 |
| `stream_idle_timeout_ms` | 整数 | `300000` | 流式响应两次数据之间的空闲上限 |
| `max_request_body_bytes` | 整数 | `33554432` | 官方透传请求体上限（32 MiB）；超出 413 |
| `use_system_ca` | 布尔 | `true` | 用系统 CA 存储校验上游证书；不提供关闭校验的键 |
| `ca_bundle` | 字符串 | `""` | 可选额外 PEM 根证书路径（企业自签）；空 = 仅系统 CA |
| `doh_enabled` / `doh_url` | 布尔 / 字符串 | `false` / `""` | DoH 实验开关（P2，默认关） |
| `oauth_client_id` | 字符串 | `""` | 空 = 不代刷新（401 原样透传）；非空 = 401 单飞刷新（§5.5） |

- `proxy_url` 为空时 `official` 请求一律 503 `codexs.upstream_not_configured`；禁止直连官方（hosts 把域名指向 127.0.0.2，直连会回环）。
- P1 遇到 `socks5://` 等非 `http://` 代理 → 503 `codexs.upstream_proxy_unsupported`；SOCKS5 列 P2。

### 5.2 HTTP CONNECT 流程（P1）

1. 解析 `proxy_url`，TCP 连接代理主机端口（代理主机走系统 DNS，不走 hosts）。
2. 发 `CONNECT <target_host>:443 HTTP/1.1` + `Host: <target_host>:443`；`proxy_url` 含 userinfo 时加 `Proxy-Authorization: Basic <base64>`（值永不入日志）。
3. 期望 2xx（任意 2xx）；非 2xx → 502 `codexs.upstream_proxy_error`；超时 → 504 `codexs.upstream_timeout`。
4. 隧道内 TLS：SNI 与证书校验名 = 目标 host（`chatgpt.com` / `auth.openai.com` / `ab.chatgpt.com`），ALPN 仅 `http/1.1`（P1）。
5. 证书校验：`use_system_ca=true` 用系统根证书，`ca_bundle` 非空时追加；校验失败 → 502 `codexs.upstream_tls_error`；不提供跳过校验的开关。
6. 发 HTTP/1.1 请求：方法、path、query 原样；`Host` = 目标 host；每请求一条上游连接（`Connection: close`；WS 升级请求除外）。

- 真实 DNS 由代理端解析（CONNECT 里给域名，不在本机解析目标域名）；这是本机 hosts 不干扰官方上游的关键。
- 现行 `upstream::tls_connector` 用 `webpki-roots` + `CODEXS_UPSTREAM_CA_BUNDLE`（`crates/codexs-server/src/main.rs:678`），只服务既有本地服务转发；`official` 走独立连接器（系统 CA），不复用该根集合。

### 5.3 同会话固定出口（`design`）

- 出口亲和键：客户端连接 id + 请求头 `session_id`（存在时）；同一键的所有请求使用同一代理配置/同一上游出口。
- P1 只有一个 `proxy_url`，亲和天然成立；代理配置变更只作用于新会话，在飞 SSE/WS 流不迁移、不断开。
- 未来多代理候选时按亲和键哈希固定选择；P1 不做多代理。

### 5.4 上游失败码（汇总）

| 条件 | 状态 | 错误体 code | 日志事件 |
|---|---|---|---|
| 代理未配置 | 503 | `codexs.upstream_not_configured` | `official_upstream_error` |
| 代理 scheme 不支持（P1 的 socks5 等） | 503 | `codexs.upstream_proxy_unsupported` | `official_upstream_error` |
| 连接代理失败 / CONNECT 非 2xx / 隧道写失败 | 502 | `codexs.upstream_proxy_error` | `official_upstream_error` |
| TLS 握手或证书校验失败 | 502 | `codexs.upstream_tls_error` | `official_upstream_error` |
| 连接/响应头超时 | 504 | `codexs.upstream_timeout` | `official_upstream_error` |
| 上游在响应头前断开/读写失败 | 502 | `codexs.upstream_error` | `official_upstream_error` |
| 请求体超上限 | 413 | `codexs.upstream_body_too_large` | `official_body_rejected` |
| 响应头已发后上游中断 | 已发状态 | 不改写 | `official_stream_aborted` |
| WS 透传未实现（P1 实现前） | 501 | `codexs.ws_passthrough_unsupported` | `official_upstream_error` |

### 5.5 401 单飞刷新（`design`）

- 触发：非 `auth.openai.com` 的透传请求收到上游 401，且 `oauth_client_id` 非空、`official/auth.json` 有 `refresh_token`。
- 单飞：每个 profile 同一时刻至多一个刷新在飞；并发 401 等待同一结果；成功后更新 `official/auth.json`（备份 + 原子写），原请求最多重试 1 次。
- 刷新请求经同一代理 CONNECT 发往 `https://auth.openai.com/oauth/token`（283 证实端点；`/oauth/revoke` 为撤销端点、`CODEX_REFRESH_TOKEN_URL_OVERRIDE` 可覆盖）；
  请求体字段 283 未证实（`unverified`），P1 按标准 OAuth2 `refresh_token` grant 发送，`oauth_client_id` 为空即不代刷新。
- `oauth_client_id` 为空、刷新失败、重试仍 401 → 原样透传原始 401；绝不循环重试；`auth.openai.com` 自身的 401 不触发刷新。
- 审计 `official_token_refresh` 只记结果与原因，不记任何 token 片段。

## 6. 透传语义

### 6.1 请求

- 方法、path、query 原样；请求体按字节原样转发（不解析、不重排 JSON、不压缩/解压、不改字段）；`Content-Length` 按实转发。
- 请求头：除逐跳头外全部原样转发；逐跳头剥离 `Connection`、`Keep-Alive`、`Proxy-Authenticate`、`Proxy-Authorization`、`TE`、`Trailer`、`Transfer-Encoding`（WS 升级时保留 `Connection: Upgrade` 与 `Upgrade`）。
- 不改写 `Authorization`、`OpenAI-Beta`、`session_id`、`conversation_id`、`chatgpt-account-id`、`Cookie` 等端到端头；不注入本地假令牌。
- 请求体上限取 `[upstream].max_request_body_bytes`（默认 32 MiB）；超限在连上游前返回 413 `codexs.upstream_body_too_large`；`local` 模式上限不变（`crates/codexs-server/src/state.rs:35` 的 4 MiB、`/realtime/sd` 12 MiB）。
- P1 请求体先有界读完再转发（沿用 `crates/codexs-server/src/router.rs:366` 的思路，但按 `official` 上限）；请求体流式转发列 P2。

### 6.2 响应与 SSE

- 状态码与响应头原样透传，仅剥离逐跳头；不追加 `Cache-Control: no-store`（那是本地 `finalize_response` 行为，`crates/codexs-server/src/router.rs:50`），不解压 `Content-Encoding`，不改 `Content-Type`。
- 上游 4xx/5xx（含 401/403/404/429/5xx）原样透传状态与体，不包装成 Codexs 错误体，不重试（401 刷新例外见 §5.5，至多一次）。
- 响应体一律流式转发，不整包缓冲：`text/event-stream` 按到达分片转发，不解析/不重排 SSE 帧，保留原始字节（含 CRLF/LF）；首片立即写出并 flush。
- 非 SSE 的 chunked / `Content-Length` 响应同样流式转发；`Frame::trailers` 若上游提供则透传。
- 流式空闲超过 `stream_idle_timeout_ms` → 中止流并记 `official_stream_aborted`（不向已开始的响应注入 JSON）。

### 6.3 取消、背压与半关闭

- 客户端断开（取消）：立即 drop 上游任务并关闭隧道连接，释放连接；记 `official_stream_aborted`（`reason=cancelled`）；不重试。
- 背压：上游读 → 有界通道（16 帧 / 高水位 1 MiB）→ 客户端 Body；通道满则暂停读上游（不丢帧、不无限缓冲）。
- 半关闭：客户端请求体结束后仍继续读响应；上游 EOF 传播为响应 EOF；WS 关闭帧/关闭握手原样透传。
- 取消/背压/半关闭均不得触发本地 handler 或本地静态响应。

### 6.4 响应体类型扩展（`design`）

- 现状所有分发函数返回 `HttpResponse<Full<Bytes>>`（`crates/codexs-server/src/router.rs:50`、`crates/codexs-server/src/router.rs:353`）。
- P1 改为 `HttpResponse<BoxBody<Bytes, std::io::Error>>`（`http_body_util::combinators::BoxBody`）：现有 `Full<Bytes>` 经 `.map_err(|never| match never {}).boxed()` 包装，行为不变。
- 新增 `crates/codexs-server/src/passthrough.rs`：`PassthroughBody` 实现 `hyper::body::Body`，由上游读任务经 `tokio::sync::mpsc` 有界通道推 `Frame<Bytes>`，`Drop` 时取消上游任务（取消语义）。
- 上游连接/响应头解析沿用 `main.rs` 的 `upstream` 模块（`crates/codexs-server/src/main.rs:399`）的 URL 解析与 HTTP 响应解析，但新连接器支持 CONNECT + 系统 CA + 流式读；`http_request` 的整包读法（`crates/codexs-server/src/main.rs:530`）不用于透传。
- `serve_https` 的 WS 升级分支（`crates/codexs-server/src/router.rs:359`）保留；`official` 未拦截的 Upgrade 走 WS 透传分支（§4.3）。

## 7. 错误语义

- Codexs 自身生成的错误统一形状：`{"error":{"code","message","method","host","path"}}`（`crates/codexs-server/src/router.rs:82` 的 `error_body`），`Content-Type: application/json`，`Cache-Control: no-store`。
- 状态码与 code 见 §5.4；另有：未建模被关闭时 404 `codexs.unmodeled_route`（复用现有 code，`crates/codexs-server/src/state.rs:46`）；拦截 handler 失败沿用 `codexs.handler_error`。
- 错误 `message` 只写人类可读原因（含目标 host、失败阶段、超时毫秒数），不写请求/响应体、不写任何头值或凭据；`detail` 过脱敏（§8）。
- 日志：每个失败请求记 `request`（状态码 + `error_code`）并追加一条 `official_upstream_error` / `official_body_rejected` / `official_stream_aborted` 审计（字段见 §9）。
- **绝不回落本地**（红线）：`official` 模式下任何上游失败、拦截失败、配置缺失都返回显式错误，绝不调用本地 handler、本地静态响应或本地 `[unmodeled]` 兜底；
  负向测试：代理不可达时 `/backend-api/codex/responses` 必须得 502，不得出现本地 200/404 体。

## 8. 脱敏

### 8.1 覆盖的日志面

- `logs/server.jsonl`（`LogSink` 写入，含 `detail`）、stdout 人类可读行（`human_line`）、admin `/requests` 与 `/unmodeled` 环形缓冲、`codexs logs` 输出、UI 运行日志页、`codexs-ui` 错误横幅与状态输出。
- 服务端不记录任何请求体/响应体（`official` 透传与 `local` 一致，只记元数据）；路径只记 path（不含 query）；query 不落日志。
- 脱敏落点：`RequestLog` 构造/写入前统一过滤（`crates/codexs-server/src/state.rs:117`、`state.rs:417` 的 `log_request` / `state.rs:441` 的 `log_event`），`LogSink::write` 与 `human_line` 做第二道兜底；
  admin 返回前不二次拼装原始值。替换值统一为 `<redacted>`。

### 8.2 字段 / 头 / 模式清单

| 类别 | 清单 |
|---|---|
| 头 | `authorization`、`proxy-authorization`、`cookie`、`set-cookie`、`x-api-key`、`api-key`、`openai-api-key`、`x-openai-api-key`、`chatgpt-account-id` |
| JSON 字段 | `access_token`、`id_token`、`refresh_token`、`OPENAI_API_KEY`、`api_key`、`token`、`secret`、`password`、`client_secret`、`code_verifier`、`authorization` |
| query 参数 | `code`、`access_token`、`token`、`api_key`、`key`、`sig`、`signature`（query 不落日志；错误 message 若引用则脱敏） |
| 文本模式 | JWT `eyJ[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+`；`Bearer <非空>`（大小写不敏感，295-F6）；`sk-[A-Za-z0-9_-]{16,}`；`sk-proj-[A-Za-z0-9_-]+`；URL userinfo `://[^/@\s]+:[^/@\s]+@` |

- 脱敏规则：命中即整体替换为 `<redacted>`（不保留前后缀、不保留长度）；`detail`、`message`、`reason`、代理 URL、异常文本全部过同一套模式。
- 裸 `name=value` 形态同时覆盖敏感头名（`cookie=`、`set-cookie=`、`x-api-key=`、`api-key=`、`openai-api-key=`、`x-openai-api-key=`、`chatgpt-account-id=`、`authorization=`、`proxy-authorization=`），只替换值（295-F5）。
- 审计字段白名单：`ts`、`event`、`host`、`method`、`path`、`status`、`duration_ms`、`route_id`、`handler`、`error_code`、`detail`；除 `detail` 外均不接收自由文本。
- 官方 `auth.json` 的令牌值不进入任何日志/审计/错误体；`mode.json`、`official_routes.json` 本身不含凭据。

### 8.3 红线测试

- 哨兵值：在 `Authorization`、`Cookie`、`Proxy-Authorization`、query `code`、代理 URL userinfo、`auth.json`、SSE 响应体、错误 `detail` 各放唯一 canary。
- 断言：`logs/server.jsonl`、捕获的 stdout、admin `/requests`、admin `/unmodeled`、`codexs logs` 输出对每个 canary 命中数 = 0，且被脱敏字段含 `<redacted>`。
- 负向对照：故意绕过脱敏构造一条带 canary 的日志，断言测试能抓出（证明测试真的在扫输出，而非空绿）。
- 规则：任何真 token 入日志即测试失败，无豁免名单；脱敏实现放在 server 与 ctl/ui 共用的 core 模块，单测覆盖全部模式与字段。

## 9. 审计

| 事件 | 写入方 | 关键字段（在 `RequestLog` 形状上扩展或映射） | 触发 |
|---|---|---|---|
| `mode_switch` | server（观察 marker）/ 写者经 admin | `detail=from->to epoch=<n> actor=<ui/cli>` | marker 成功变更 |
| `mode_switch_failed` | UI / CLI | `detail=stage=<1-6> error=<redacted>` | 切换任一步失败；当前由 UI 结果卡/横幅显示，落 `logs/server.jsonl` 列 P2（295-F3） |
| `mode_invalid` | server | `detail=path=<mode.json> reason=<parse/schema/mode>` | marker 无效（每版本一次） |
| `official_passthrough` | server | `route_id=<命中 id 或空>`、`handler="official_passthrough"`、`detail="upstream=<host>"` | 每次官方透传（随 `request` 行） |
| `official_intercept` | server | `route_id=<拦截 id>`、`handler=<handler>`、`status`、`duration_ms` | 拦截命中 |
| `official_unmodeled_passthrough` | server | `host`、`method`、`path`、`status`、`detail="unmodeled=1"` | 未建模默认透传 |
| `official_unmodeled_blocked` | server | `host`、`method`、`path`、`status=404`、`error_code="codexs.unmodeled_route"` | 未建模透传被关 |
| `official_intercept_rejected` | server | `route_id=<id>`、`detail="identity_cluster"` | 配置命中硬清单 |
| `official_routes_invalid` | server | `detail=path=<official_routes.json> reason=<...>` | 开关文件非法 |
| `official_upstream_error` | server | `status`、`error_code`、`detail=<阶段/超时>` | 上游/代理/TLS/配置失败 |
| `official_body_rejected` | server | `status=413`、`detail="limit=<bytes>"` | 请求体超限 |
| `official_stream_aborted` | server | `status`、`detail="reason=<cancelled/idle/upstream> bytes=<n>"` | 流中断/取消 |
| `official_token_refresh` | server | `detail="result=<ok/fail> profile=official"` | 401 单飞刷新 |

- 所有审计行走同一脱敏链路；字段值不含 token、头值、body；`route_id` 只用本页/`routes.toml` 白名单 id。
- 审计与 `request` 行同文件（`logs/server.jsonl`），按 `ts` 追加；`codexs admin requests/unmodeled` 仍可读既有环形缓冲。

## 10. 分期与不做项

### 10.1 分期

- **P0（283/284）**：只读实测，不改代码；产出 283（官方传输面：responses 走 SSE 还是 WS、auth/chatgpt 官方面路径、客户端代理键）与 284（官方 Skydive 媒体路径可行性）。
- **P1（官方透传 MVP）**：§2 marker/锁/切换、§3 双 profile 与凭据隔离、§4 分类/硬清单/拦截表/未建模透传/一键关、§5 `[upstream]` + HTTP CONNECT + TLS SNI/系统 CA + 超时 + 出口固定 + 401 单飞刷新、
  §6 透传（SSE 流式、取消、背压、半关闭、体量上限、`BoxBody` 扩展）、§7 错误、§8 脱敏 + 红线测试、§9 审计、`ab` 监听器透传、`codexs mode show|set` 与 UI 模式卡。
- **P2**：SOCKS5 代理、DoH 实验（默认关）、登录成功后的切换建议（仅提示）、HTTP/2 上游与连接池、请求体流式转发、多代理亲和、透传目标域名白名单、`mode_switch_failed` 落盘、官方 Skydive 透传（条件见下）。
- **WS 进 P1（283 已回填）**：283 实测桌面端直连 `/backend-api/codex/responses` 仅 WebSocket（`toolFreeInference`，`OpenAI-Beta: responses_websockets=2026-02-06`），
  `codex.exe` 的 SSE（`responses_http`）与 WS（`responses_websocket`）双栈并存、默认未证实 → 官方 WS 透传（Upgrade 隧道、双向帧、取消/半关闭）进 P1。
- **官方 Skydive（284 已回填）**：机制可行——客户端无内置 STUN/TURN、不接受 answer 的 ICE 服务器，媒体由 201 answer 的 `a=candidate:` IP 直连 UDP
  （不经 hosts/DNS/Codexs），hosts 3 条不变。官方 Skydive 透传列 P2 并补规格；条件：`/realtime/sd` 原样透传（原头原体、不注入 `X-Skydive-Model`、
  201 `OpenAI-Cache-Expires-At` 原样、读取上限 12 MiB）、上游经 CONNECT、主机 UDP 可直达候选 IP、账号有 Skydive/TC 权限、失败显式不回落。
  `official` 下未启用 `skydive_realtime` 拦截时 `/realtime/sd` 走透传；启用拦截则走本地后端（`skydive_proxy`）。

### 10.2 不做项

- 不按 JWT 形状自动判定模式；不提供 `auto` 模式值；不在后台静默切换。
- 不改 hosts 条目内容（两态都是同一组 3 条）；切换不写 hosts；缺条目由 `codexs hosts ensure` 备份后显式补齐。
- 不改写请求/响应体、不注入/替换官方令牌、不解压/重压、不解析重排 SSE 帧、不合并/拆分请求。
- 任何 `official` 失败都不回落本地 handler / 静态响应 / `[unmodeled]` 兜底。
- 不把官方凭据写入日志、审计、错误体，不发给 Magpie 或 `data/fake_services.json` 其它上游。
- 不自动复制 `local` 的 `auth.json`、`model_providers`、模型目录、会话历史到 `official`。
- 服务端不启停 Codex/Skydive 进程（仅 UI 用户确认后做）；CLI `mode set` 不启停进程。
- 不提供关闭 TLS 证书校验的配置键；不使用 `local` 的 `webpki-roots` 根集合校验官方上游。
- P1 不做多代理、不做请求体流式、不做历史迁移、不做 `official` 增强块同步。

## 11. 验收判据

- 机械门禁：`doc_gate.py --root .` 7 PASS / 0 FAIL；`check-doc-modularity.py --root .` 7/7；`check-reversed-conclusions.py --root .` PASS；本规格 `wc -l` ≤ 400。
- 构建门禁（实现轮）：`bash scripts/cargo.sh test --workspace`、`clippy --workspace --all-targets -- -D warnings`、`fmt --all -- --check`、`python scripts/check-rust-structure.py --root .` 全过。
- 模式与锁单测：缺 marker → `local`；非法 marker → 保留最近有效/回落 `local` + `mode_invalid`；并发 `set_mode` 串行且 `epoch` 递增；覆盖前生成备份；写失败不改变原模式。
- hosts 单测：两态切换前后 hosts 文件字节不变（仅校验）；缺条目时切换被中止；`hosts ensure` 写前备份。
- profile 隔离单测：`auth write` 指向 `official` 被拒绝且文件未写；`official/auth.json` 值不出现在任何日志/审计；启动参数带 `CODEX_HOME=<profile>`。
- 分类单测：硬清单在拦截开启时仍透传并记 `official_intercept_rejected`；拦截开启走本地 handler、失败不回落透传；`master=false` 全部透传；未建模默认透传并审计，`unmodeled_passthrough=false` 返回 404 `codexs.unmodeled_route`。
- 上游单测（本机假 CONNECT 代理 + 自签测试 CA）：校验 CONNECT 行、目标 host、SNI、系统 CA 信任；代理 407 → 502 `codexs.upstream_proxy_error`；超时 → 504；TLS 失败 → 502；`proxy_url` 空 → 503；`socks5://` → 503。
- 透传单测：请求体与响应体字节全等；逐跳头剥离、端到端头保留；不加 `Cache-Control: no-store`；SSE 首片在流结束前到达客户端；取消关闭上游；背压有界；半关闭正常；超限 413 不连上游。
- 错误与红线单测：上游不可达时无本地兜底；canary 扫描所有日志面命中 0 且出现 `<redacted>`；负向对照能抓出未脱敏输出。
- 手工验收（实现轮，真实账号 + 代理）：`official` profile 登录、`/backend-api/codex/responses` SSE 完整、流中取消、401 刷新（配置 `oauth_client_id` 时）、切模式停/启 Codex、hosts 3 条不变。
