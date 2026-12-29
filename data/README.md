# data/ · 运行数据与证书

> 现行结论：本目录文件由 `tools/migrate_legacy.py copy-data` 从旧假后端目录只读拷贝而来；
> 除 `fake_services.json` 追加 `magpie`、`skydive`、`voice`、`cua`、`prediction`、`dictation` 块（`images` 块原文件已有、现由 `images_proxy` 读取）外，
> 其余原始文件均为字节原样拷贝；另有 4 个由 server handler 写入的状态文件与首次 PUT 后生成的 `fake_user_rules.json`。除本 README 外不要手改，重跑脚本可重建原始文件。

## 来源

- 源目录：`D:\Program\Codex\local-init\`（只读；本任务未修改其中任何文件）
- 拷贝日期：2026-12-25
- 生成命令：`python tools/migrate_legacy.py copy-data`（缺省 `--legacy-dir D:/Program/Codex/local-init`）
- 校验命令：`python tools/migrate_legacy.py --check`（状态文件存在时必须可解析为 JSON；缺失不算错）
- 配置引用：`config/codexs.toml` 的 `[data]`（`dir = "../data"`，相对 `config/` 解析到本目录）与 `[server.tls]`

## 文件清单（14 个文件，共 7,779,898 字节；不含 `.bak-*` 与可选的 `fake_user_rules.json`）

| 文件 | 源文件 | 字节 | 说明 |
|---|---|---|---|
| `fake_account.json` | `fake_account.json` | 259 | 账号档案（`account_id`/`user_id`/`account_user_id`/`email`/`plan_type`/`structure`/`name`）；原样拷贝 |
| `fake_user_settings.json` | `fake_user_settings.json` | 249 | 用户设置扁平键值（`response_presentation`、`voice_enabled`、`hive_referenced_in_internal_knowledge` 等）；原样拷贝，server 会写回 |
| `ab_initialize.json` | `ab_initialize.json` | 7,765,294 | Statsig initialize 快照（顶层含 `feature_gates` 等）；原样拷贝 |
| `fake_services.json` | `fake_services.json` | 1,721 | 自备上游配置；**改写**：追加 `magpie`、`skydive`、`voice`、`cua`、`prediction`、`dictation` 块（见下） |
| `fake_personalization.json` | 无（server 生成） | 803 | 个性化文档（22 键默认值）；`/backend-api/user_system_messages` PATCH 原子写 |
| `fake_cloud_prefs.json` | 无（server 生成） | 139 | cloud 偏好（`custom_instructions`/`communication_guide` 等 4 键）；`/wham/settings/user` PATCH 原子写 |
| `fake_notifications.json` | 无（server 生成） | 1,717 | 通知设置（6 分类）；`/notifications/settings` PATCH 原子写 |
| `fake_plugins.json` | 无（server 生成） | 69 | 写作风格插件状态（`installed`/`enabled`/`installed_at`）；插件 install/enable/uninstall 原子写 |
| `certs/ca.crt` | `ca.crt` | 1,172 | 本地 CA 证书（旧 mitmproxy CA）；原样拷贝 |
| `certs/ca.key` | `ca.key` | 2,851 | 本地 CA 私钥；原样拷贝 |
| `certs/backend.crt` | `backend.crt` | 1,014 | chatgpt/auth 叶子证书（CN=`chatgpt.com`，SAN 6 项，CRL 分发点 `http://127.0.0.1:8787/codexs/crl`）；由 CA 签发/重签 |
| `certs/backend.key` | `backend.key` | 246 | chatgpt/auth 叶子私钥（ECDSA P-256）；由 CA 签发/重签 |
| `certs/server.crt` | `server.crt` | 910 | ab.chatgpt.com 叶子证书（CN=`ab.chatgpt.com`，SAN 1 项，CRL 分发点同上）；由 CA 签发/重签 |
| `certs/server.key` | `server.key` | 246 | ab.chatgpt.com 叶子私钥（ECDSA P-256）；由 CA 签发/重签 |

- 可选文件：`fake_user_rules.json`（首次 `PUT /backend-api/wham/user-rules` 时生成，保存按 `dotId` 的 `{dotId,instructions,revision}` 规则）；
  `--check` 与 `codexs doctor` 在它存在时校验可解析为 JSON。
- 历史备份 `*.bak-*` 不属清单，保留以便回溯；`--check` 不校验。

## 被改写的文件及原因

- `fake_services.json`：在拷贝时解析原 JSON 并追加顶层块
  `"magpie": {"base_url": "http://127.0.0.1:3425", "token": "magpie"}`。
  - 原因：`docs/architecture/contracts.md` §3「上游地址」要求 Magpie 网关地址取自
    `data.services`（`fake_services.json`）的 `magpie` 块；server 的 `magpie_proxy` /
    `wham_models` / `models_catalog` 读它，缺该块时返回 500 `codexs.handler_error`（不静默）。
  - 旧 `local_backend.py` 把 Magpie 地址写死在常量 `MAGPIE_HOST='127.0.0.1'` / `MAGPIE_PORT=3425`（54–55 行）
    与 `Authorization: Bearer magpie`（61 行），旧 `fake_services.json` 没有 `magpie` 块。
  - 其余键（`_readme`、`llm`、`transcribe`、`images`、`search`）原样保留。
- `fake_services.json` 续：164 起追加顶层块 `"skydive"`、`"voice"`、`"cua"`、`"prediction"`、`"dictation"`（各 `{"base_url": "", "api_key": "", "model": ""}`，键在 `search` 后、`magpie` 前）。
  - 原因：server 的 `skydive_proxy` / `voice_proxy` / `cua_proxy` / `prediction_proxy` / `dictation_proxy` 读同名块，把 `chatgpt.com/realtime/sd`（Skydive）、
    `/realtime/v1/voice/connections` 与 `/backend-api/wham/realtime/calls`（实时语音）、`/realtime/cua`（电脑操控实时通道）、`/backend-api/codex-app-server/prediction`（输入框预测）、
    `/backend-api/dictation/stream` 与 `/backend-api/dictation/v2/stream`（听写流式，WebSocket）转发到 `base_url`；`base_url` 留空时返回 503 并提示去 codexs-ui「模型与接口」页填写。
  - `images` 块为旧 `fake_services.json` 原本已有（供图像生成/编辑用），现由 `images_proxy` 读取并转发 `/backend-api/codex/images/generations`、`/backend-api/codex/images/edits`；
    `base_url` 留空同样返回 503。`tools/migrate_legacy.py` 的 `SERVICE_BLOCKS` 现校验 `images` 与 `dictation`（`copy-data` 缺块时补空块，`--check` 校验三键）。
- 其余原始数据文件与全部证书文件：按字节原样拷贝，未改写。

## 注意

- `data/fake_user_settings.json` 会被 server 的 `settings_user` / `settings_account_user_setting` /
  `daybreak_safety_training` / `user_granular_consent` handler 写回；重跑 `copy-data` 会覆盖回旧源内容。
- 4 个状态文件（`fake_personalization.json` / `fake_cloud_prefs.json` / `fake_notifications.json` / `fake_plugins.json`）
  与可选的 `fake_user_rules.json` 由 server 原子写；文件缺失时 handler 回默认，文件损坏时 `--check` 与 `codexs doctor` 报 FAIL。
- 另有 4 个首次写时生成的状态文件（TASK-205）：`fake_automations.json`（定时任务 `{automations,next_id}`）、`fake_pins.json`（固定项）、
  `fake_record.json`（录制/语音偏好）、`fake_skill_state.json`（插件技能开关）；缺失时回默认。
- TASK-208 另有 2 个首次写时生成的状态文件：`fake_browser_settings.json`（浏览器设置 `{preferences,rules,revision}`，POST `/wham/browser/settings` 落盘）、
  `fake_automation_runs.json`（定时任务运行记录，`/automation/{id}/run` 等落盘）；缺失时回默认。
- `data/certs/backend.crt` / `server.crt` 的 SAN 与 `config/codexs.toml` 的 `chatgpt_san` / `ab_san` 一致，并带 CRL 分发点 `http://<admin_listen>/codexs/crl`；
  UI 重签 / `codexs cert init` / `codexs cert ensure` 会在 CA 缺失时先生成本地开发 CA；server 启动、CLI 与 UI 均会对缺失、
  非当前 CA 签发、SAN 未覆盖、已过期、缺 CRL 分发点或 cert/key 不匹配的叶子按需重签（server 不创建 CA），重签前先备份旧 cert/key。
  `codexs cert init --force` 会先备份旧 CA 与叶子再强制重建。新生成 CA 私钥为 PKCS#8；旧 PKCS#1（`RSA PRIVATE KEY`）由
  `codexs-core::certs::load_ca_key_pair` 转 PKCS#8 后继续使用。`ca.key` 仅用于本地开发，不得提交到公开仓库或分发。
- `ab_initialize.json` 体积约 7.4 MiB，`--check` 会解析并校验顶层 `feature_gates` 对象。
- 11 个服务端状态文件（上述 4 个 + 可选 `fake_user_rules.json` + TASK-205/208 的 6 个）在损坏、不可读或含将被丢弃的未知内容时，
  server 写回前会先把原文件备份为同目录 `<file>.bak-<YYYYMMDD-HHMMSS>` 并记 `state_file_backup` 日志事件（WARN）；干净文件写入不备份（TASK-241）。
- `enhance_state.json`（TASK-242/244）：增强设置开关 `{personalization_enabled, continuity_enabled}`（缺失均按启用处理）；
  `personalization_enabled` 由 `codexs enhance on|off` 或 admin `POST /enhance/personalization` 首次写时生成，
  `continuity_enabled` 由 `codexs enhance continuity on|off`、admin `POST /enhance/continuity` 或 UI 开关首次写时生成；
  同步目标 `codex_home/AGENTS.md`（个性化与压缩续接两个托管块）不在本目录，写前备份 `.bak-*` 并跟随符号链接写到真实文件；
  同步期间本目录会出现临时锁文件 `.enhance_sync.lock`（跨进程互斥，同步结束即删；非数据文件）。
