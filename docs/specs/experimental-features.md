# 实验性功能页后端规格（Codexs 自带、非官方）

> 现行结论：本页是 `codexs-ctl` 实验性功能模块（`crates/codexs-ctl/src/experimental.rs`）的唯一规格口径，覆盖 5 项功能的稳定键、读写目标、状态文件、`codex.exe` 模板提取、对外 API 与失败语义。
> 定位：Codexs 本地控制面的实验能力，全部只改本机文件、不发起业务网络请求（仅可选 POST admin `/reload`）。
> 编写日期：2026-12-26。代码与测试均使用临时目录，不触碰真实 `data/` 与 `~/.codex`。

## 1. 文件与边界

| 文件 | 作用 |
|---|---|
| `crates/codexs-ctl/src/experimental.rs` | 实验模块实现（≤800 行；对外 API、状态文件、5 项功能与守护） |
| `crates/codexs-ctl/src/experimental_exe.rs` | `codex.exe` 定位与模板提取（`#[path = "experimental_exe.rs"]` 子模块，从主文件拆出以满足 ≤800 行） |
| `crates/codexs-ctl/src/experimental_levels.rs` | 思考档位官方顺序重排与全档位解锁（`#[path = "experimental_levels.rs"]` 子模块，TASK-254 从主文件拆出：`EFFORT_ORDER`、`canonical_levels`、`levels_models`、`all_levels_done`） |
| `crates/codexs-ctl/src/experimental_tests.rs` | 单测（`#[cfg(test)] #[path = "experimental_tests.rs"]` 挂载） |
| `crates/codexs-ctl/src/experimental_levels_tests.rs` | 档位顺序与全档位解锁单测（`#[path = "experimental_levels_tests.rs"]` 挂在测试文件末尾，TASK-254） |
| `crates/codexs-ctl/src/experimental_guard_tests.rs` | 守护与设置记忆单测（`#[path = "experimental_guard_tests.rs"]` 挂在测试文件末尾） |
| `crates/codexs-ctl/src/lib.rs` | 仅新增 `pub mod experimental;` |
| `crates/codexs-core/src/config.rs` | `ClientConfig` 新增 `#[serde(default)] codex_exe: PathBuf`，加载时按相对路径规则解析 |
| `crates/codexs-core/src/paths.rs` | `paths::expand` 新增 `{program_files}` 占位符（读 `ProgramFiles` 环境变量） |
| `config/codexs.toml` | `[client] codex_exe = "{program_files}/WindowsApps/OpenAI.Codex_*__2p2nqsd0c76g0/app/resources/codex.exe"` |

边界：

- 实际改动范围（2026-12-26 落地事实口径）：改动 `crates/codexs-core`（`[client] codex_exe`、`{program_files}`）、
  `crates/codexs-ctl`（实验模块）、`crates/codexs-ui`（「官方功能开关」改名 + 新增「实验性功能」页）、
  `crates/codexs-server`（假后端缺口补齐）与 `config/codexs.toml`；运行期写入 `data/experimental_state.json`，
  并重启本地服务验证；未提交 git。
- 所有写文件（模型目录 JSON、`fake_user_settings.json`、状态文件）必须先经 `codexs_ctl::files::write_with_backup`（同目录 `.bak-<YYYYMMDD-HHMMSS>` 备份 + 原子替换）。
- 旧 TOML 不含 `codex_exe` 时仍可解析（`serde(default)` → 空路径）；实验模块定位时报「未配置 `client.codex_exe`」。
- 产品代码不写死机器绝对路径、账号或大段 JSON 字面量；`gpt-6.3-astra` 模板运行时从 `codex.exe` 提取，代码只保留小常量与稳定键。

## 2. 对外 API 契约（UI 按此调用，名称/字段不可改）

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LabFeature {
    AllModelPersistent,
    AllReasoningLevels,
    DisableAutoCompact,
    PersistentGuard,
    ForceEffortVisibility,
}

impl LabFeature {
    pub const ALL: [LabFeature; 5];
    pub fn key(self) -> &'static str;
    pub fn label(self) -> &'static str;
}

#[derive(Debug, Clone, Default)]
pub struct LabStatus {
    pub catalog_path: Option<String>,
    pub catalog_error: Option<String>,
    pub model_count: usize,
    pub persistent_count: usize,
    pub all_levels_count: usize,
    pub auto_compact_count: usize,
    pub codex_exe: Option<String>,
    pub codex_exe_error: Option<String>,
    pub persistent_guard: bool,
    pub all_model_persistent_on: bool,
    pub all_levels_on: bool,
    pub auto_compact_on: bool,
    pub effort_visibility: bool,
    pub effort_visibility_applied: bool,
}

pub fn status(cfg: &CodexsConfig) -> Result<LabStatus, String>;
pub fn apply(cfg: &CodexsConfig, feature: LabFeature, enabled: bool) -> Result<String, String>;
pub fn guard_tick(cfg: &CodexsConfig) -> Result<Option<String>, String>;
```

### 2.1 功能键与中文名（`ALL` 按此顺序）

| 顺序 | 枚举 | `key()` | `label()` |
|---|---|---|---|
| 1 | `AllModelPersistent` | `all_model_persistent` | 全模型持续模式 |
| 2 | `AllReasoningLevels` | `all_reasoning_levels` | 全档位解锁 |
| 3 | `DisableAutoCompact` | `disable_auto_compact` | 关闭自动压缩 |
| 4 | `PersistentGuard` | `persistent_guard` | 持续模式守护 |
| 5 | `ForceEffortVisibility` | `force_effort_visibility` | 强制显示全部思考档位 |

### 2.2 `status` 口径

- `catalog_path` / `catalog_error`：解析 `codex_home/config.toml` 的 `model_catalog_json`（相对 `codex_home` 解析）；路径可解析时 `catalog_path` 有值，读/解析/形状错误写入 `catalog_error`，此时计数为 0。
- 计数（模型目录 `models` 为非空数组时）：
  - `model_count`：模型总数。
  - `persistent_count`：`supported_reasoning_levels` 含 `persistent` **且** `model_messages` 为注入形态的模型数。
  - `all_levels_count`：`supported_reasoning_levels` 六档 `low, medium, high, xhigh, max, ultra` 齐全，且已知档位
    （`none, minimal, low, medium, high, xhigh, max, ultra, persistent`）按该官方顺序出现、不重复的模型数（乱序或重复判未完成，TASK-254）。
  - `auto_compact_count`：`auto_compact_token_limit == 10000000` 的模型数。
- `codex_exe` / `codex_exe_error`：只做**定位**（不读取 exe 内容，避免每次刷新读数百 MB）；定位规则见 §4。
- `persistent_guard`：状态文件 `persistent_guard`（缺失按 `false`）。
- 开关意图（`all_model_persistent_on` / `all_levels_on` / `auto_compact_on` / `effort_visibility`）：读状态文件的显式意图字段（§3.2）；字段缺失（旧版状态）时按旧口径推断：
  `all_levels_on = all_levels_originals 非空`、`auto_compact_on = auto_compact_originals 非空`、`all_model_persistent_on = persistent_guard || 目录全部 persistent_done`、
  `effort_visibility = 用户设置当前已全开`。开关态**不**随目录被重写而归零（计数只说明当前实际生效了几个模型）。
- `effort_visibility_applied`：`cfg.data.user_settings` 中 `model_picker_reasoning_effort_visibility.enabled` 覆盖全部 7 档（`low, medium, high, xhigh, max, ultra, persistent`）；用户设置文件缺失按 `false`。
- 状态文件存在但 JSON 非法、或用户设置文件存在但不可解析时，`status` 返回 `Err(String)`（不吞错）。

## 3. 模型目录与状态文件

### 3.1 模型目录定位

1. `codex_home` = `cfg.client.codex_home`（经 `files::expand_client_path` 展开 `~` 等）。
2. 读取 `codex_home/config.toml`（TOML 解析），取字符串键 `model_catalog_json`。
3. 绝对路径原样使用；相对路径相对 `codex_home` 解析。
4. 文件读取兼容 UTF-8 BOM；JSON 解析为 `serde_json::Value`，`models` 必须是非空数组。
5. 写回使用 `serde_json::to_string_pretty` + 换行，经 `write_with_backup` 原子替换；无实际变化时不写文件、不产生备份。

### 3.2 状态文件 `data/experimental_state.json`

路径：`cfg.data.dir.join("experimental_state.json")`。缺失时按默认值；存在但非法 JSON 返回错误。写前备份（`write_with_backup`）。

```json
{
  "persistent_guard": false,
  "all_model_persistent_enabled": null,
  "all_levels_enabled": null,
  "auto_compact_enabled": null,
  "effort_visibility_enabled": null,
  "all_levels_originals": {},
  "auto_compact_originals": {},
  "effort_visibility_original": null
}
```

| 字段 | 类型 | 含义 |
|---|---|---|
| `persistent_guard` | `bool` | 持续模式守护开关 |
| `all_model_persistent_enabled` | `bool \| null` | 全模型持续模式开关意图（用户显式开/关的记忆） |
| `all_levels_enabled` | `bool \| null` | 全档位解锁开关意图 |
| `auto_compact_enabled` | `bool \| null` | 关闭自动压缩开关意图 |
| `effort_visibility_enabled` | `bool \| null` | 强制显示全部思考档位开关意图 |
| `all_levels_originals` | `{slug: [effort, ...]}` | 全档位解锁开启前的原档位列表 |
| `auto_compact_originals` | `{slug: null \| number}` | 关闭自动压缩开启前的原值；`null` 表示原来没有该键 |
| `effort_visibility_original` | `<任意 JSON 值> \| null` | 强制显示开启前 `model_picker_reasoning_effort_visibility` 的原值；`null` 表示原来没有该键 |

所有字段均 `#[serde(default)]`；缺失字段取默认值，未知字段忽略。实现内部类型名为 `LabState`。
`*_enabled` 为 `null`/缺失表示旧版状态未记录意图，按 §2.2 的旧口径推断；`guard_tick` 首次运行会把推断值落盘（一次性迁移），之后即为显式记忆。

## 4. `codex.exe` 定位与模板提取

### 4.1 定位

1. 环境变量 `CODEX_BIN` 指向**存在的文件**时优先返回它；指向非文件则忽略。
2. 否则取 `cfg.client.codex_exe`：
   - 空路径 → 错误「未配置 `client.codex_exe`」。
   - 经 `codexs_core::paths::expand` 展开 `{program_files}`（读取 `ProgramFiles` 环境变量；缺失或为空报配置错误）。
   - 无 `*`：必须是文件，否则报「codex.exe 不存在」。
   - 路径某一段含 `*`：枚举该段父目录下匹配该段通配的**目录**，拼上后续路径段得到候选 `codex.exe`；取最终文件 **mtime 最新者**（mtime 相同按路径字典序较大者）。未命中报错。
3. `{program_files}` 在 `CodexsConfig::load` 的路径解析阶段即展开；实验模块再次调用 `paths::expand` 为幂等兜底。

### 4.2 提取算法（只读，失败不写文件）

1. 读入 exe 全部字节。
2. 查找 `"slug" <空白>* : <空白>* "gpt-6.3-astra"` 的首次出现（允许冒号两侧空白，字符串引号感知）；找不到报错。
3. 以 `"slug"` 起始偏移为基准向前 20,000 字节窗口内，向前找字面量 `"models"`，再在 `"models"` 之前找最近的 `{` 作为模型目录起始。
4. 从 `{` 起做**字符串感知**花括号配对（正确处理 `\"` 与 `\\` 转义），上限 6,000,000 字节，得到 JSON 对象区间；未闭合或超限报错。
5. 用最小反序列化结构解析内嵌目录（忽略其余字段），取 `slug == "gpt-6.3-astra"` 的模型：
   - `model_messages` 必须是 JSON 对象，且必须同时含 `persistent_instructions` 与 `persistent_turn_budget`，否则报错。
   - `supported_reasoning_levels` 提取 `effort → description` 映射（缺 `description` 取空串）。
6. 任一失败均返回带 exe 路径与原因的中文错误，且**不写模型目录/状态文件**。

### 4.3 定位与提取的注入点（单测）

- `locate_exe(cfg, bin_override)`、`extract_template(exe)`、`status_env/apply_env/tick_env(..., bin)` 为内部可注入版本。
- 对外 `status/apply/guard_tick` 从进程环境读取 `CODEX_BIN` 后委托给上述内部函数；单测直接传 `None` 避免改进程环境（Rust 2024 下 `set_var` 需 `unsafe`，项目门禁禁止）。

## 5. 5 项功能语义

### 5.1 `all_model_persistent`（全模型持续模式）

- 开启：
  1. 定位并提取 `gpt-6.3-astra` 模板。
  2. 对每个模型：若 `supported_reasoning_levels` 缺 `persistent`，追加 `{"effort":"persistent","description":<astra 的 persistent 描述>}`
     （已有 `persistent` 档位不覆盖其描述）；`supported_reasoning_levels` 缺失/非数组时初始化为空数组后再追加。
  3. 对 `model_messages` 缺失或已是**注入形态**的模型：设为 astra 模板的克隆，并强制 `instructions_template = ""`、`instructions_variables = null`；
     其余字段（含 `persistent_instructions`、`persistent_turn_budget`）原样保留。对已有**非注入形态**（自定义）`model_messages` 的模型：
     保留原 `model_messages` 不改写，只按需追加 `persistent` 档位，并在返回文案里注明跳过数量（`custom_messages` / `persistent_done`）。
  4. 写状态文件 `all_model_persistent_enabled = true`（意图先于目录落盘；值未变则不写）；若无任何模型变化，返回「无需修改」且不写模型目录；否则备份并写回模型目录。
- 关闭：
  - 仅对 `model_messages` 为**注入形态**的模型操作。注入形态定义：`model_messages` 为对象，`instructions_template` 缺失 / `null` / 空字符串，且含键 `persistent_instructions`。
  - 移除其 `supported_reasoning_levels` 中 `effort == "persistent"` 的项，并删除 `model_messages` 键。
  - 非注入形态模型（例如自定义模板非空）保持不变。
  - 写状态文件 `all_model_persistent_enabled = false`（目录有变化时先写目录，再写状态）。
- 参考脚本：`D:\Program\Codex\persistent-mode\enable_persistent.py`（行为对齐，但实现为 Rust 且写前备份）。

### 5.2 `all_reasoning_levels`（全档位解锁）

官方档位顺序（TASK-254，verified）：`none, minimal, low, medium, high, xhigh, max, ultra, persistent`（`codex.exe` 内嵌 `gpt-6.3-astra` 目录为其中 `low..persistent` 七档；
桌面端 `app.asar` 档位枚举为前八档 + `persistent`）。桌面端滑块按 `supported_reasoning_levels` 数组顺序渲染，因此开启时按官方顺序重建整个数组，不再把缺档追加到末尾。

- 开启：
  1. 定位并提取 astra 模板（用于档位描述）。
  2. 对每个带非空 `slug` 的模型按 `canonical_levels` 重建 `supported_reasoning_levels`：已知档位按官方顺序排列，已有条目原样保留（描述与附加字段不动），
     同档位重复只留第一条（已知档位去重；未知档位条目不去重）；缺的六档（`low, medium, high, xhigh, max, ultra`）补 `{"effort", "description"}`（描述取 astra 对应档位描述，缺模板或描述为空串）；
     `none` / `minimal` / `persistent` 不补、原本有就排到对应位置；未知档位与缺字符串 `effort` 的条目按原相对顺序排末尾；`supported_reasoning_levels` 缺失/非数组时按空数组处理。
  3. 重建结果与当前数组相同则跳过；确有变化时，若 `all_levels_originals[slug]` 尚无记录则把开启前的 `efforts` 列表记入（已存在记录不覆盖）。
  4. 写状态文件 `all_levels_enabled = true`（即使没有模型需要改动也写，保证意图被记住）；若有模型变化：先写状态文件，再写模型目录；若无变化：不写模型目录。
- 关闭：
  1. 按 `all_levels_originals` 中的 `slug` 恢复：按原 `efforts` 顺序重建 `supported_reasoning_levels`；原 `effort` 仍在当前数组中的则克隆其对象（保留描述），否则构造 `{"effort": effort, "description": ""}`。
  2. 已匹配模型的记录从状态中移除；目录中不存在的 slug 记录保留。
  3. 写状态文件 `all_levels_enabled = false`：目录有变化时先写目录，再写状态文件；目录无变化时只写状态文件。
- 关闭不需要 `codex.exe`；开启需要。
- 完成判据 `all_levels_done`（状态计数与守护共用）：六档齐全，且已知档位按官方顺序出现、不重复；未知档位忽略。

### 5.3 `disable_auto_compact`（关闭自动压缩）

- 开启：
  1. 对每个带 `slug` 的模型：若状态中尚无该 slug 记录，记录当前 `auto_compact_token_limit` 的 JSON 数值（不存在或非数值记为 `null`）；随后写入 `auto_compact_token_limit = 10000000`。
  2. 写状态文件 `auto_compact_enabled = true`（即使没有模型需要改动也写）；有模型变化时：先写状态文件，再写模型目录；无变化不写模型目录。
- 关闭：
  1. 按 `auto_compact_originals[slug]` 恢复：数值则写回该数值；`null` 则删除该键。
  2. 已匹配模型的记录移除；目录中不存在的 slug 记录保留。
  3. 写状态文件 `auto_compact_enabled = false`：目录有变化时先写目录，再写状态；目录无变化时只写状态。
- 不需要 `codex.exe`。

### 5.4 `persistent_guard`（持续模式守护）

- 开启：
  1. 若状态 `persistent_guard` 为 `false`，先置 `true` 并写状态文件（备份）。
  2. 立即执行一次 `all_model_persistent` 开启流程（同时记下 `all_model_persistent_enabled = true`）。
  3. 成功返回「已开启持续模式守护；<持续模式结果>」；若立即应用失败，返回 `Err("守护应用失败：<原因>")`，**守护标记保持 `true`**（后续 `guard_tick` 可重试）。
- 关闭：`persistent_guard` 置 `false` 并写状态文件；不撤销已写入的模型目录，也不改 `all_model_persistent_enabled`。
- 守护开启时调用 `apply(AllModelPersistent, false)` 会被拒绝：
  `Err("持续模式守护开启中：请先关闭「持续模式守护」，再关闭「全模型持续模式」")`（UI 在守护开启时禁用该开关并提示）。
- `guard_tick(cfg)`（每 10 秒，由 `codexs-ui` 存活时调用）：
  - 读取状态与用户设置；解析目录路径失败、目录文件不存在、`models` 缺失/为空 → `Ok(None)`（不做迁移、不写文件）。
  - 目录去重（TASK-253）：先去掉 `models` 里同 `slug` 的重复条目——同 `slug` 有可见条目（`visibility != "hide"`）时保留第一条可见的，否则保留第一条；
    无 `slug`（含空串）的条目原样保留。有移除即先备份写回目录，并记入文案「模型目录去重：移除 N 条重复模型」
    （Magpie 每小时自合并会把「隐藏后端副本 + 可见插件副本」写回目录，守护 10 秒内收回）。
  - 迁移：四个 `*_enabled` 字段为 `null` 时，把按 §2.2 旧口径推断出的值落盘（一次性写状态文件）。
  - 按意图补回（各自独立判断，多条合并为 `Ok(Some("守护已自动重应用：<项>：<结果>；<项>：<结果>"))`）：
    - `all_levels_enabled == true` 且存在带 `slug` 的模型不满足 `all_levels_done`（缺档、乱序或重复）→ 执行 `all_reasoning_levels` 开启（无 `slug` 模型不参与该判断，避免空转重应用）；
    - `auto_compact_enabled == true` 且存在未关自动压缩的模型 → 执行 `disable_auto_compact` 开启；
    - `all_model_persistent_enabled == true` 且存在未满足 `persistent_done` 的模型 → 执行 `all_model_persistent` 开启（不再要求 `persistent_guard` 为真；守护开启时该意图恒为真）；
    - `effort_visibility_enabled == true` 且用户设置未全开 → 执行 `force_effort_visibility` 开启（含 POST `/reload`，失败只进文案）。
  - 全部已满足 → `Ok(None)`；目录 JSON 解析失败或应用失败返回 `Err`。

### 5.5 `force_effort_visibility`（强制显示全部思考档位）

写入值固定为：

```json
{
  "enabled": ["low", "medium", "high", "xhigh", "max", "ultra", "persistent"],
  "source": "user",
  "uses_defaults": false
}
```

- 开启：
  1. 读取 `cfg.data.user_settings`（`UserSettings`）与状态。
  2. 若意图尚非 `true`、状态 `effort_visibility_original` 为 `null` 且当前值不等于上述强制值，则把当前值（缺失即 `null`）记入状态；置 `effort_visibility_enabled = true`，状态有变化即写状态文件（备份）。
  3. 若当前值不等于强制值，则写入强制值并备份写回用户设置；否则跳过写设置。
  4. 经 `AdminClient::with_timeout(cfg.admin_addr(), 1500ms)` POST `/reload`：
     - 2xx → 文案「已通知本地服务重载」；
     - 连接失败 → 文案「本地服务未运行，下次启动生效」；
     - 非 2xx / 其它错误 → 文案「重载失败：…」。
     - 重载失败**不视为 `apply` 失败**，仅拼接进返回的 `Ok(String)` 文案。
- 关闭：
  1. 取出并清空状态中的 `effort_visibility_original`。
  2. 若记录为某 JSON 值 → 写回该值；若为 `null`（无记录）→ 删除该键。
  3. 仅当当前值与恢复目标不同才写用户设置；置 `effort_visibility_enabled = false`，状态有变化即写状态文件。
  4. 关闭不发 `/reload`。
- `status.effort_visibility` 是意图（显式字段优先，旧版状态按现有 `enabled` 是否覆盖全部 7 档推断，不看 `source`/`uses_defaults`）；`status.effort_visibility_applied` 才是用户设置当前是否已全开。

## 6. 错误、备份与原子性

- 所有写文件经 `files::write_with_backup`：已有文件先复制为同目录 `<文件名>.bak-<YYYYMMDD-HHMMSS>`（同秒冲突追加 `-1`、`-2`…），再走 `CodexsError::write_atomic`（临时文件 + rename）。
- 有状态功能的写入顺序：
  - 开启：先记原值/意图写状态，再写模型目录/用户设置（避免写目标成功但丢失恢复信息）。
  - 关闭：先恢复模型目录/用户设置，再写状态（清记录并置意图为 `false`，避免恢复失败却丢失原值）。
- 模板提取失败发生在任何写操作之前，模型目录与状态文件均不变，也不产生备份。
- 模型目录/状态/用户设置路径或 JSON 错误都带路径与原因返回 `Err(String)`；不存在默认值的场景（状态缺失、用户设置缺失）按默认/`false` 处理。

## 7. 测试口径与验证读数

- 全部单测位于 `crates/codexs-ctl/src/experimental_tests.rs`、`experimental_levels_tests.rs`（档位顺序与全档位解锁）与 `experimental_guard_tests.rs`（守护与设置记忆），使用 `std::env::temp_dir()` 下的临时目录构造 `codexs.toml`、
  `codex_home/config.toml`、模型目录 JSON、状态文件与 `fake_user_settings.json`；不读写真实 `data/` 与 `~/.codex`。
- `codex.exe` 提取采用**临时伪造 exe 字节**（JSON 模板夹在前后缀字节中），不依赖本机安装的 Codex；覆盖紧凑/缩进 JSON、`"slug"  :  "gpt-6.3-astra"` 空白、缺模型、缺 `persistent_instructions`、缺 exe。
- `/reload` 用回环一次性 TCP 假服务验证 POST 路径与 2xx 文案；用已释放回环端口验证连接失败不使 `apply` 失败。
- 验证命令（2026-12-26，仓库根执行）：
  - `bash scripts/cargo.sh test -p codexs-ctl -p codexs-core`：codexs-core 53 passed / 0 failed；codexs-ctl 44 passed / 0 failed（含实验模块测试）。
  - `bash scripts/cargo.sh clippy -p codexs-ctl -p codexs-core --all-targets -- -D warnings`：通过（无告警）。
  - `bash scripts/cargo.sh fmt --all -- --check`：通过（退出码 0）。
  - `PYTHONUTF8=1 py -3 scripts/check-rust-structure.py --root .`：`[读数] .rs 文件 92 个；超限 0；绝对路径 0；unsafe 0`，`VERDICT: PASS`。
- 体量（2026-12-28 254 轮）：`experimental.rs` 719 行、`experimental_exe.rs` 216 行、`experimental_levels.rs` 131 行、
  `experimental_levels_tests.rs` 290 行、`experimental_tests.rs` 710 行、`experimental_guard_tests.rs` 394 行（均 ≤800）。

## 8. 已知边界与后续注意

- 模型目录格式、`gpt-6.3-astra` 内嵌位置随 Codex 版本变化；提取失败会明确报错而非静默回退。
- `all_model_persistent` 关闭会移除所有注入形态模型的 `persistent` 档位（包括该模型原本就有的 `persistent`）；这是参考脚本口径，不做原始档位回溯（状态文件未记录该项）。
  已有自定义 `model_messages` 的模型开启时不被改写、关闭时也不触碰；守护开启时须先关守护再关 `all_model_persistent`（否则 `apply` 返回 `Err`，避免 10 秒内被守护弹回）。
- UI 侧（`crates/codexs-ui/src/pages_lab.rs`）：开关亮灭读 `LabStatus` 的意图字段（不按目录计数反推）；`lab_tick` 在 `pending` 时不派发守护；`apply_lab_feature` 在 `guard_inflight` 时不执行；`guard_tick` 的错误按 60 秒节流弹一次错误横幅。
  守护只在 `codexs-ui` 进程存活时运行；界面关闭期间目录/设置被重写不会被补回，下次打开界面后首个守护周期（10 秒内）补回；界面打开期间开关仍显示为开启态。
- `all_reasoning_levels` 只记录/恢复被实际改动过的模型；若外部再次改写模型目录，以状态记录的原档位为准。开启时的原值记录是当时数组里的 `effort` 顺序（若当时已乱序，关闭后恢复的也是那份乱序）。
- 旧版状态（`*_enabled` 缺失）只能按旧口径推断：`all_model_persistent_enabled` 在「守护关闭且目录已被重写」、`effort_visibility_enabled` 在「用户设置已被重写」时无法恢复原意图（推断为关）；首次 `guard_tick` 迁移落盘后不再有此问题。
- `force_effort_visibility` 在「原值缺失（状态为 `null`）」时重复开启依赖当前值等于强制值来避免把强制值误记为原值；意图已为 `true` 时再次开启（含守护补回）不会覆盖已记录的 `effort_visibility_original`。
- `status` 不校验 `codex.exe` 是否含 astra 模板（避免每次刷新读大文件）；该错误在 `apply` 或 `guard_tick` 实际提取时暴露。
- 本页只描述 `codexs-ctl` 实验模块；UI 页面与交互由 `crates/codexs-ui` 侧另行实现并遵循 §2 契约。
