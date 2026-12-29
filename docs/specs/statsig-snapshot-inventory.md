# Statsig 快照盘点：ab_initialize.json 与 gate 改写方式

- 任务：TASK-2026-12-25-005（只读盘点）
- 盘点日期：2026-12-25
- 快照：`D:\Program\Codex\local-init\ab_initialize.json`（只读，未修改）
- 大小：`7,765,299` bytes；SHA-256：`282d43762245b4300dc9761fef96ff10504b5e70cc82c39cdc56077007ddf954`
- 编码/格式：UTF-8 无 BOM；单行紧凑 JSON（以 `{"feature_gates":{` 开头）；顶层 22 个键
- 相关代码：`D:\Program\Codex\local-init\local_backend.py`（`STATSIG_FILE`、`statsig_bootstrap`）；scratch 工作区 `work/patch_statsig_skydive.py`
- 说明：第 4 节的具名 gate 检索除上述三份输入外，还**只读**扫描了已安装 Codex `26.1218.6710.0` 的 `app.asar` / `webview.asar` 字符串字面量，按 djb2 与快照交叉命中；除本文件与对应 devlog 外未写入任何文件。

---

## 1. 顶层结构与条目数

### 1.1 顶层键

| 键 | 类型 | 条目/长度 | 说明 |
|---|---|---|---|
| `feature_gates` | object | 1444 | 布尔 gate，键为 djb2 数字 ID |
| `dynamic_configs` | object | 2955 | 动态配置，`value` 为 object |
| `layer_configs` | object | 650 | 分层配置，`value` 为 object |
| `live_entity_names` | object | 4 个键 | 各为 ID 字符串数组：`feature_gates` 40、`dynamic_configs` 15、`experiments` 3、`layer_configs` 2 |
| `param_stores` | object | 0 | 空对象 `{}` |
| `time` | int | `1798126555286` | 毫秒时间戳 |
| `has_updates` | bool | `true` | — |
| `sdkParams` | object | 0 | 空对象 `{}` |
| `evaluated_keys` | object | 1 个键 | 仅 `customIDs`，含 `source_surface_stable_id`、`stableID` 两个字符串；值已脱敏，本文不复制 |
| `generator` | string | `"scrapi-nest"` | — |
| `hash_used` | string | `"djb2"` | 与第 3 节一致 |
| `company_lcut` | int | `1798126555286` | — |
| `target_app_used` | string | 长度 22 | 标识值已脱敏 |
| `derived_fields` | object | 12 个键 | `app_version`、`ip`、`osVersion`、`browserName`、`country`、`osName`、`os_name`、`os_version`、`browser_name`、`browserVersion`、`appVersion`、`browser_version`；值含环境信息，本文不复制 |
| `hashed_sdk_key_used` | string | 长度 10 | 值已脱敏 |
| `can_record_session` | bool | `true` | — |
| `session_recording_rate` | float | `1.0` | — |
| `recording_blocked` | bool | `false` | — |
| `session_recording_privacy_settings` | object | 1 个键 | `{"privacy_mode": "min"}` |
| `sdk_flags` | object | 2 个键 | `enabled_log_event_compression: true`、`enable_log_event_compression: true` |
| `sdk_configs` | object | 1 个键 | `live_values_auto_refresh_interval_seconds: 600` |
| `full_checksum` | string | `"17552728368459457738"` | 快照校验串；改写 `value` 时不会自动更新 |

补充：`live_entity_names.experiments` 有 3 个 ID，但顶层没有 `experiments` 段。

### 1.2 三个主容器的共同结构

- `feature_gates` / `dynamic_configs` / `layer_configs` 的键都是十进制数字字符串（长度 5–10 位，均为 `isdigit()`），对应无符号 32 位 djb2 值。
- 三个容器中每条记录的 `name` 字段都等于其键（实测不一致条数均为 0）；**快照内没有任何人类可读的 gate 名**。
- 快照是紧凑单行 JSON；改写时应保持其余字节不变，避免整份 `json.dumps` 重排。

### 1.3 `feature_gates`（1444 条）

每条固定 6 个字段，均出现 1444 次：

| 字段 | 类型 | 说明 |
|---|---|---|
| `name` | string | 数字 ID，等于键 |
| `rule_id` | string | 规则 ID；`default` 408 条、`disabled` 191 条，其余 845 条为各规则 ID（共 847 个不同取值） |
| `secondary_exposures` | array | 元素固定为 `{gate, gateValue, ruleID}`；928 条为空数组，516 条非空（共 1455 个元素） |
| `version` | int | 3–2636 |
| `id_type` | string | `userID` 1380、`workspace_id` 31、`stableID` 27、`account_id` 3、`org_id` 1、`source_surface_stable_id` 1、`biz_prof_id` 1 |
| `value` | bool | 当前 `true` 698 条、`false` 746 条（含已改写的 `codex-app-skydive`） |

本快照中**没有** `rules`、`checks` 字段；任务卡中提到的这两个字段在当前版本不存在。

### 1.4 `dynamic_configs`（2955 条）

| 字段 | 类型 | 出现次数 |
|---|---|---|
| `name` | string | 2955 |
| `rule_id` | string | 2955（`abandoned` 871、`prestart` 687、`launchedGroup` 569、`default` 255、`layerAssignment` 248、`targetingGate` 210、`inlineTargetingRules` 9、`disabled` 6 等） |
| `secondary_exposures` | array | 2955 |
| `version` | int | 2955 |
| `id_type` | string | 2955（`userID` 2540、`stableID` 284、`ads_segment_id` 81、`workspace_id` 49、`account_id` 1） |
| `value` | object | 2955（非空 2142，空对象 813；键数 0–117，平均 15.0） |
| `is_device_based` | bool | 2955（`true` 284） |
| `is_in_layer` | bool | 2498 |
| `explicit_parameters` | array | 2485 |
| `group_name` | string | 639 |
| `is_experiment_active` | bool | 2669 |
| `is_user_in_experiment` | bool | 2669 |
| `passed` | bool | 286 |

### 1.5 `layer_configs`（650 条）

| 字段 | 类型 | 出现次数 |
|---|---|---|
| `name` | string | 650 |
| `rule_id` | string | 650 |
| `secondary_exposures` | array | 650 |
| `version` | int | 650 |
| `value` | object | 650（非空 644，空对象 6；键数 0–117，平均 4.2） |
| `id_type` | string | 650（`userID` 583、`workspace_id` 37、`stableID` 27、`ads_segment_id` 3） |
| `is_device_based` | bool | 650（`true` 27） |
| `explicit_parameters` | array | 650 |
| `undelegated_secondary_exposures` | array | 650 |
| `is_experiment_active` | bool | 106 |
| `is_user_in_experiment` | bool | 106 |
| `allocated_experiment_name` | string | 106 |
| `parameter_rule_ids` | object | 36 |
| `group_name` | string | 49 |

### 1.6 `param_stores`

空对象 `{}`（0 条）。

---

## 2. 单条 gate 字段（脱敏示例）

`feature_gates` 单条只有 `name`、`rule_id`、`secondary_exposures`、`version`、`id_type`、`value` 六个字段。以下以当前值为 `true` 的 `1240807495`（`codex-app-skydive`）为例，次级曝光 ID 用占位符脱敏：

```json
{
  "name": "1240807495",
  "rule_id": "default",
  "secondary_exposures": [
    {"gate": "<gate-id-1>", "gateValue": "false", "ruleID": "default"},
    {"gate": "<gate-id-2>", "gateValue": "false", "ruleID": "default"},
    {"gate": "<gate-id-3>", "gateValue": "false", "ruleID": "default"}
  ],
  "version": 68,
  "id_type": "userID",
  "value": true
}
```

要点：

- `name` 是数字 ID 字符串，不是人类可读名。
- `secondary_exposures` 内层键是 `ruleID`（大写 D），外层是 `rule_id`（小写下划线）；`gateValue` 是字符串 `"true"` / `"false"`，不是布尔。
- `value` 在 `feature_gates` 中全部是布尔；`dynamic_configs` / `layer_configs` 的 `value` 是对象。
- 没有 `rules`、`checks` 字段。

---

## 3. gate 名 → 数字 ID 的 djb2 映射

### 3.1 算法

快照顶层 `"hash_used": "djb2"`。但实际能复现快照 ID 的**不是**经典 djb2（seed 5381、乘 33），而是 Statsig JS SDK 的变体：**seed 0、乘 31、加字符码、无符号 32 位**，对 ASCII 名等价于 JavaScript `charCodeAt` 逐字符计算：

```python
def djb2(s: str) -> int:
    h = 0
    for ch in s:
        h = (h * 31 + ord(ch)) & 0xFFFFFFFF
    return h
```

`feature_gates` / `dynamic_configs` / `layer_configs` 的键是该结果的十进制字符串。`patch_statsig_skydive.py` 第 1、4 行给出的查找关系是：

```text
feature_gates[name] ?? feature_gates[djb2(name)]
```

### 3.2 验证 `1240807495 = djb2("codex-app-skydive")`

```text
djb2("codex-app-skydive") = 1240807495
```

- 快照 `feature_gates["1240807495"]` 存在，当前 `value = true`（`rule_id = "default"`，`version = 68`，`id_type = "userID"`）。
- 对照：经典 djb2（seed 5381、乘 33、加法）得 `3852874802`；xor 变体得 `1955536686`；均不等于 `1240807495`。只有 seed 0、乘 31、加法、无符号 32 位得到 `1240807495`。
- 同一算法在多个具名 gate 上均与快照命中，排除偶然：

| gate 名 | djb2 结果 | 快照位置/值 |
|---|---|---|
| `codex-app-skydive` | `1240807495` | `feature_gates` = true |
| `codex_rollout_multi_agent_mode` | `1186680773` | `feature_gates` = true |
| `codex-app-daybreak-access` | `2334492480` | `feature_gates` = true |
| `codex-app-thread-timeline-history` | `1079089693` | `feature_gates` = false |
| `codex-app-permission-refresh` | `4226282475` | `feature_gates` = false |
| `codex_unified_projects` | `2880010779` | `feature_gates` = false |
| `codex_rollout_desktop_global_state_sqlite` | `3852262993` | `feature_gates` = true（大于 2^31，仍按无符号十进制存） |
| `codex-app-turn-metadata` | `1603932849` | 快照缺失（SDK 默认 false） |
| `codex-app-project-tools` | `3672665` | 快照缺失 |
| `codex_browser_bookmarks` | `2457057938` | 快照缺失 |

### 3.3 映射方向与限制

- 快照只有 ID → 记录，没有 ID → 名称的反向表；按名字查改必须由调用方提供名字（或名字目录），再正向计算 djb2。
- 宿主机代码（`app.asar`）主要用名字调用 `checkGate` / `getFeatureGate`，由 Statsig SDK 内部做上述哈希；webview 代码大量直接使用数字 ID 字面量（例如 `dv6G.Z = "1240807495"`）。
- 对 ASCII 名已验证；非 ASCII / UTF-16 代理对的名称未在本快照出现，未单独验证。

---

## 4. Codex 相关 gate 检索结果

### 4.1 方法与口径

1. **快照自身**：`feature_gates` / `dynamic_configs` / `layer_configs` 的键和 `name` 字段均为纯数字，关键词检索命中 0 条（见 4.4）。因此“按名字检索”必须借助代码里的名字。
2. **具名 gate 检索**：只读扫描 `app.asar` 与 `webview.asar` 中含 `codex|skydive|browser|computer|usage|billing`（不区分大小写）的字符串字面量，共 `18,026` 个不同字符串；对每个字符串计算 djb2，命中快照三个容器。
3. 结果：共 `42` 个不同名称命中快照，其中 `feature_gates` `26` 个、`dynamic_configs` `11` 个、`layer_configs` `5` 个。随机碰撞期望约 0.02 个，命中不是偶然。
4. 按关键词统计（同一名称可能含多个关键词，按所在关键词分别计数）：

| 关键词 | 命中名称数 | 其中 feature_gates | dynamic_configs | layer_configs |
|---|---:|---:|---:|---:|
| `codex` | 41 | 26 | 11 | 4 |
| `skydive` | 2 | 1 | 0 | 1 |
| `browser` | 0 | 0 | 0 | 0 |
| `computer` | 0 | 0 | 0 | 0 |
| `usage` | 0 | 0 | 0 | 0 |
| `billing` | 0 | 0 | 0 | 0 |

`browser` 另有一个代码中出现的具名 gate `codex_browser_bookmarks`（djb2 = `2457057938`），但快照中不存在；`computer` / `usage` / `billing` 未发现命中快照的具名 gate。

### 4.2 feature_gates 命中示例（26 条，全部列出）

| # | gate 名 | djb2 ID | 当前 value | 来源与上下文 |
|---:|---|---:|---|---|
| 1 | `codex-app-background-paginated-rollout-migration` | `218512289` | true | app.asar 映射表 `Cs` |
| 2 | `codex-app-bounded-cloud-history` | `1153277950` | false | app.asar `checkGate` |
| 3 | `codex-app-cross-host-handoff` | `2256010998` | true | app.asar 映射表 `k3` |
| 4 | `codex-app-cumberbatch-interrupt-on-cancel` | `1044080105` | true | app.asar `checkGate` |
| 5 | `codex-app-daybreak-access` | `2334492480` | true | app.asar `checkGate` |
| 6 | `codex-app-daybreak-from-model-catalog` | `512083054` | true | app.asar `checkGate` |
| 7 | `codex-app-defer-thread-images` | `1604316978` | false | app.asar `checkGate`；webview 509236 也有同名引用 |
| 8 | `codex-app-local-thread-store-compression` | `1538937767` | true | app.asar 映射表 `Cs` |
| 9 | `codex-app-openai-curated-remote-marketplace` | `4218407052` | true | app.asar 映射表 `Cs` |
| 10 | `codex-app-permission-refresh` | `4226282475` | false | app.asar 映射表 `Cs` |
| 11 | `codex-app-server-queued-follow-ups` | `2120612410` | true | app.asar `checkGate` / 映射 |
| 12 | `codex-app-skydive` | `1240807495` | true | app.asar 常量 `eBJ`（宿主 Skydive） |
| 13 | `codex-app-thread-timeline-history` | `1079089693` | false | app.asar 映射表 `Cs` |
| 14 | `codex-app-work-thread-skills` | `3387022007` | false | webview 509236 模块导出常量 `u`（未见直接调用点，中等置信） |
| 15 | `codex-auto-top-up` | `3227700559` | true | webview 165042 仅见 DOM `id`（低置信，可能是同名或碰撞） |
| 16 | `codex-share-thread` | `4157559322` | true | app.asar 映射表 `k3` |
| 17 | `codex-unified-custom-instructions` | `2826489636` | false | app.asar `checkGate` |
| 18 | `codex_aeon_executors_testing_allowlist` | `2965314513` | false | webview 114903 常量（未见直接调用点，中等置信） |
| 19 | `codex_app_daily_mac_push_registration` | `1738510326` | true | app.asar `checkGate` |
| 20 | `codex_app_enable_new_app_lifecycle` | `403472035` | true | app.asar 映射表 `k3` |
| 21 | `codex_desktop_cloud_previews` | `2706507148` | false | app.asar `checkGate` |
| 22 | `codex_desktop_quic_ssh` | `2557480670` | false | app.asar `checkGate` |
| 23 | `codex_rollout_api_key_model_discovery` | `3599582195` | false | app.asar `checkGate` / 映射表 `Cs` |
| 24 | `codex_rollout_desktop_global_state_sqlite` | `3852262993` | true | app.asar `getFeatureGate` |
| 25 | `codex_rollout_multi_agent_mode` | `1186680773` | true | app.asar 映射表 `k3` |
| 26 | `codex_unified_projects` | `2880010779` | false | app.asar `checkGate` |

来源文件：app.asar 为 `.vite/build/early-bootstrap-601-de498517eab2da3a.js`；webview 为 `webview/assets/async/509236.0fcf2baf94.js`、`165042.0ce7de89ba.js`、`114903.ca4569d248.js`。

### 4.3 dynamic_configs / layer_configs 命中（非 gate，共 16 条）

- 数量：`dynamic_configs` 11 条、`layer_configs` 5 条；它们不是 `feature_gates`。
- 代表示例（4 条）：`codex-app-auto-archive`（DC，`4224867378`）、`codex-app-disable-implicit-context`（DC，`2806118042`）、`codex_apps_instruction_overrides`（LC，`1574672957`）、`skydive_holiday_promo`（LC，
  `4192087614`）。
- 按“最多 30 条示例”的口径，4.2 的 26 条 gate 加此处 4 条共 30 条；其余 12 条 DC/LC 名称可由同样的“关键词字符串 → djb2 → 快照命中”方法复现，本文不逐一展开。

### 4.4 快照文本内的关键词分布（非 gate 名）

- 原始文本出现次数：`codex` 13,387；`skydive` 2；`browser` 507；`computer` 166；`usage` 136；`billing` 1,025。
- 三个容器的键与 `name` 字段命中关键词：0。
- `dynamic_configs` / `layer_configs` 的 `value` 内共有 106 个不同参数键含关键词；常见例子：`codex_cms_slug`、`codex_dream_memory`、`codex_dictation_transcript_polishing_enabled`、
  `is_codex_landing_above_the_fold_redesign_enabled`、`try_in_app_browser`、`skip_computer_setup`、`usage_scaling_multiplier`、`billing_address_prefill_enabled`。
- `skydive` 的 2 处文本命中都在 `subtitle` 字符串：`dynamic_configs` `10417173` 与 `layer_configs` `4192087614`（“From now through January 2, you can try Skydive for free…”）。

---

## 5. `statsig_bootstrap(a)` 返回与快照的关系

位置：`D:\Program\Codex\local-init\local_backend.py`

- 第 46 行：`STATSIG_FILE = os.path.join(BASE, 'ab_initialize.json')`。
- 第 616–628 行：`statsig_bootstrap(a)`：
  1. 以二进制读取 `STATSIG_FILE`，按 UTF-8 解码后 `json.loads`。
  2. 给内存中的文档写入/覆盖顶层 `user` 对象：
     - `userID` = `a['user_id']`
     - `customIDs` = `{'account_id': a['account_id']}`
     - `custom` = `{'account_id': a['account_id']}`
     - `email` = `a['email']`
  3. 返回 `{'statsigPayload': json.dumps(doc, separators=(',', ':'), ensure_ascii=False)}`。
- `a` 来自 `load_account()`（第 119–121 行，读取同目录 `fake_account.json`；第 690 行在 `_route` 中加载）。本文不复制账户值。
- 路由：第 739–742 行，`POST /backend-api/wham/statsig/bootstrap` → `self._json(200, statsig_bootstrap(a))`。
- `_json`（第 646–656 行）会对返回对象再做一次 `json.dumps(obj, separators=(',', ':'))`，因此客户端实际收到的是**双层编码**：

```json
{"statsigPayload":"{\"feature_gates\":{...},\"dynamic_configs\":{...},\"layer_configs\":{...},\"user\":{...}}"}
```

外层未传 `ensure_ascii=False`，非 ASCII 字符在外层会以 `\uXXXX` 转义；内层字符串解析后仍是完整快照。响应头为 `Content-Type: application/json`、`Cache-Control: no-store`。

关系与影响：

- `ab_initialize.json` 是唯一快照源；`statsig_bootstrap` 只读文件、不改文件，`user` 是运行时注入的顶层键（当前快照本身没有 `user` 键）。
- 函数每次请求都重新读盘，所以改写 `ab_initialize.json` 后下一次 bootstrap 即返回新值，**不需要重启后端**；但 Codex 客户端可能缓存已拿到的 Statsig payload，界面生效可能仍需重启客户端（既有报告对 Skydive 的结论也是如此）。
- 函数不校验 `full_checksum`、`version` 或 `time`；若快照 JSON 解析失败，异常会落到 `_route` 的 `except`（第 1523–1528 行），记录 `handler error` 并返回 500 通用错误体。

---

## 6. 现有 `patch_statsig_skydive.py` 的改写方式

路径：`C:\Users\Administrator\AppData\Local\Claude-3p\scratch-workspaces\0d23c9de-9cfd-4ec6-82cf-71dde339a218\00000000-0000-4000-8000-000000000001\scratch-2026-12-24-47fd95\work\patch_statsig_skydive.py`

用法：`python patch_statsig_skydive.py <ab_initialize.json> [--write]`；默认 dry-run，只有显式 `--write` 才写盘。

步骤：

1. 读整份文件字节，按 UTF-8 解码为字符串 `s`。
2. `find_gate_span(s, GID)`：
   - 先找 `"feature_gates":{`；
   - 再找 `"<GID>":{`；
   - 从该 `{` 开始做花括号深度扫描，处理 JSON 字符串与反斜杠转义，返回该 gate 对象的 `[start, end)` 文本区间。
3. `json.loads(seg)` 读取原对象：
   - `value` 已为 `True` → 打印 `already true` 并返回；
   - `value` 不是 `False` → 报错退出（只支持布尔 gate）。
4. `new_seg = seg.replace('"value":false', '"value":true')`（文本替换，不是整份重序列化）；再 `json.loads(new_seg)`，逐键比较除 `value` 外的所有字段，若有变化则报错；断言新 `value is True`。
5. `out = s[:start] + new_seg + s[end:]`；未带 `--write` 时打印 `dry-run ok; not writing` 并返回。
6. 带 `--write` 时：`doc = json.loads(out)`，断言 `doc['feature_gates'][GID]['value'] is True`，然后 `open(path, 'wb').write(out.encode('utf-8'))`。

保持结构与备份策略：

- **结构保持**：只替换目标 gate 对象内的 `value` 文本，其余字节原样拼接。实测当前 `ab_initialize.json` 与 `ab_initialize.json.bak-skydive-20261225`：前缀、后缀逐字节相同；`dynamic_configs`、`layer_configs` 完全相等；`feature_gates` 只有
  `1240807495` 的 `value` 由 `false` 变 `true`（`version`、`rule_id`、`secondary_exposures` 未变）。
- **备份**：脚本本身**不创建备份**。目录中的 `ab_initialize.json.bak-skydive-20261225`、`ab_initialize.json.bak-pre-gates-20261225`、`ab_initialize.json.bak-fresh-20261225`、
  `ab_initialize.json.bak-20261224-2345` 是外部手工/流程备份。脚本没有自动备份、没有写前校验、没有回滚。
- **写盘**：直接 `open(path, 'wb').write(...)`，非原子写（先截断再写）；无临时文件、无 `fsync`、无文件锁、无并发检测。中断或并发写入时有留下半截文件的风险。
- **假设与限制**：依赖紧凑格式 `"feature_gates":{` 与 `"value":false`（无空格）；若快照被美化或字段顺序变化会报错（可见失败，不会静默写错）。只处理 `feature_gates` 的布尔 `value`；不更新 `version`、`rule_id`、`full_checksum`、`time`。
- **当前状态**：dry-run 输出 `gate 1240807495 already true`（退出码 0）。同目录另有 `patch_statsig_gates.py`，同一模式处理 `1186680773` 与 `536305374` 两个 gate。

---

## 7. `codexs feature list/search/enable/disable` 安全改写建议

### 7.1 命令语义

- `feature list [--section feature_gates|dynamic_configs|layer_configs] [--json]`：只读解析一次快照，输出 ID、`value`、`rule_id`、`version`、`id_type`；不打印 `evaluated_keys`、`derived_fields`、
  `target_app_used`、`hashed_sdk_key_used` 等敏感/环境字段。
- `feature search <keyword>`：按 ID、`value`、`rule_id` 等快照内字段检索。**快照没有人类可读名**；若支持按名字关键词检索，必须另带名字目录（例如内置已知 gate 名表或从客户端代码生成的名字清单），对名字计算 djb2 后再匹配，并在输出中注明名字来源；不能从 ID 反推名字。
- `feature enable <name-or-id>` / `feature disable <name-or-id>`：
  - 若入参是名字，计算 `djb2(name)` 得到 ID；若同时给了 `--id`，要求两者一致。
  - 只接受 `feature_gates` 中已存在的 ID；不存在时报错（SDK 对缺失 gate 默认 false，不应静默创建）。
  - 目标 `value` 必须是布尔；非布尔拒绝。当前值已等于目标值时按 no-op 退出 0。
  - 默认 dry-run，打印目标 ID、旧值、新值、字节区间与备份路径规划；只有 `--write` 才落盘。

### 7.2 只改目标 gate 的 value

- 采用第 6 节的“文本区间 + 局部替换”思路，而不是对 7.7 MB 文档整体 `json.dumps`：整体重序列化会改变键顺序、空白、转义和体积，且难以证明其余内容未变。
- 在目标 gate 的 `[start, end)` 区间内定位 `"value"` 键并替换其布尔字面量；同时兼容紧凑格式与可能的空白差异，不要依赖固定字符串 `"value":false` 的全局替换。
- 写前验证：解析旧段与新段，逐键比较，确保除 `value` 外所有字段不变；解析整份新文档，确认 `feature_gates[ID].value` 等于目标值。
- 不修改 `version`、`rule_id`、`id_type`、`secondary_exposures`、`full_checksum`、`time`、`has_updates`；这些字段是否随值变化由独立决策，不在 `enable/disable` 中顺手改。
- `dynamic_configs` / `layer_configs` 的改写不属于 `enable/disable`；如需要，另设命令并做结构化合并，不做整对象覆盖。

### 7.3 备份

- 写盘前把原文件复制为 `ab_initialize.json.bak-<UTC 时间戳>`（例如 `bak-20261225-041500`），用独占创建（`O_EXCL`）避免覆盖已有备份。
- 备份后校验备份大小与 SHA-256 等于写前原文件；校验失败则中止，不写目标文件。
- 输出中打印备份路径；不要自动清理备份。可另设保留策略，但不得在写盘流程中静默删除旧备份。

### 7.4 原子写与并发

- 在**同目录**创建临时文件（如 `ab_initialize.json.tmp.<pid>.<rand>`），写入完整新字节，`flush()` + `os.fsync()`，关闭。
- 重新读取临时文件并解析，验证目标值与整体 JSON 可解析；验证失败删除临时文件，保留原文件。
- 用 `os.replace(tmp, path)` 原子替换（同卷 rename）。Windows 上若因其他进程短暂占用出现 `PermissionError`，做有界重试后失败退出；**不得**退化为原地截断写入。
- 写前做乐观并发检查：比较当前文件 SHA-256 与本次读取时的 SHA-256；若已变化，说明有其他写入者，中止并提示重试。
- 多个 `codexs` 写入者可用同目录锁文件（`O_EXCL`，带陈旧锁超时）串行化；`local_backend.py` 的读者不持锁，但原子替换保证它每次读到的是完整旧文件或完整新文件。
- 任何步骤失败都要可见：退出码非零、保留原始错误、打印目标 ID/名字与备份/临时路径；解析错误带字节偏移，不用默认值兜底。

### 7.5 生效与验证

- 因为 `statsig_bootstrap` 每次请求都重新读盘，写后可直接再读文件校验，并可选请求 `POST /backend-api/wham/statsig/bootstrap` 确认返回的 `statsigPayload` 内目标值为新值。
- 客户端可能缓存 Statsig payload；`codexs` 输出中应提示“下次 bootstrap 生效；界面生效可能需重启 Codex”。
- 建议在写后打印新文件大小、SHA-256 与备份路径，便于复核。
