# 增强设置（个性化增强与压缩续接）后端规格

> 现行结论：本页是「增强设置 · 个性化增强 / 压缩续接」的唯一规格口径，覆盖字段→指令映射、托管块格式与标记、同步触发点、状态文件、失败语义、CLI 与 admin 接口。
> 定位：`codexs-server` 作为伪后端（伪装的后端），把设置页「个性化」读写、官方由服务端套用的字段翻译成一段风格指令，
> 写入 `codex_home/AGENTS.md` 的 Codexs 托管块（Codex 每个会话/回合把全局 `AGENTS.md` 作为用户指令注入）；
> 另在 `AGENTS.md` 追加压缩续接托管块，要求上下文压缩摘要写「接续状态」并在压缩后从它继续（TASK-244）。
> 编写日期：2026-12-27（TASK-242）。代码与测试均使用临时目录，不触碰真实 `~/.codex` 与 `data/`。
> 修订记录：2026-12-27 初版（242 轮，exec-242）；2026-12-27 残余修复（reviewer-242 复验后：未知取值转义、跨进程同步锁、移除边界）；
> 2026-12-27 压缩续接（244 轮，exec-244：通用 `apply_block`、`sync_all`、`continuity_status`、开关与 admin/CLI/UI 接线）；
> 2026-12-27 压缩续接残余修复（reviewer-244 复验后：转义两对标记、`sync_all` 逆序摘除重写 + 块后用户内容原位保留、`marker_error` 指明标记对、先写状态再同步说明）。

## 1. 文件与边界

| 文件 | 作用 |
|---|---|
| `crates/codexs-core/src/enhance.rs` | 翻译（render 个性化/续接）、托管块纯函数（`build_block` / `apply_block` / `apply_managed_block` / `apply_continuity_block`）、状态与路径、同步（`sync_personalization` / `sync_all`）、开关、状态快照（`status` / `continuity_status`） |
| `crates/codexs-core/src/backup.rs` | 备份函数（原 `codexs-ctl/src/files.rs` 迁入，供 core/ctl/server 复用） |
| `crates/codexs-ctl/src/enhance.rs` | CLI 与守护：`status` / `sync` / `set_enabled` / `continuity_on` / `continuity_off` / `preview` / `guard_tick` |
| `crates/codexs-server/src/enhance_hook.rs` | 写盘后挂钩 `sync_after_change`：调 `sync_all`，成功记事件、失败记 WARN 事件，不影响 HTTP 200 |
| `crates/codexs-server/src/enhance_admin.rs` | admin 路由：`GET/POST /enhance/personalization`、`POST /enhance/personalization/sync`、`GET/POST /enhance/continuity` |
| 测试 | `crates/codexs-core/src/enhance_tests.rs`、`crates/codexs-core/src/enhance_extra_tests.rs`、`crates/codexs-core/src/enhance_continuity_tests.rs`、`crates/codexs-ctl/src/enhance_tests.rs`、`crates/codexs-server/src/enhance_tests.rs`、`crates/codexs-ui/src/pages_enhance_tests.rs` |

边界：

- 只读 `data/fake_personalization.json` 与 `data/fake_user_settings.json`；写 `data/enhance_state.json`、`codex_home/AGENTS.md`
  与同步期间的临时锁文件 `data/.enhance_sync.lock`（同步结束即删）；不发网络请求。
- 写 `AGENTS.md` 前先 `backup_file`（同目录 `<file>.bak-<YYYYMMDD-HHMMSS>`，`create_new` 原子占位不撞名），再 `write_atomic`；无变化不写不备份。
- 目标为符号链接时 `canonicalize` 跟随到真实目标文件写入，不替换链接本身；悬空链接报错。
- 不改 `data/fake_personalization.json`（由设置页 PATCH 负责）；`codexs-ui`「个性化增强」「压缩续接」两页（TASK-243/244/245/248；245 为「增强设置」页内两个子页签，248 拆成两个独立导航页，共用 `EnhanceState` 与守护）只读本规格的状态与摘要，不直接写文件。

## 2. 字段 → 指令映射（`render_personalization_instruction`）

输入：`fake_personalization.json` 文档 + `response_presentation_mode(doc, settings)`（见 §2.1）。
`doc["enabled"] == false` 时不注入（返回 `None`）；全默认也返回 `None`。
否则按固定顺序生成：`## 个性化增强（Codexs）` + 说明行 + `- ` 列表：

| 顺序 | 来源字段 | 条件 | 输出行 |
|---|---|---|---|
| ① | `personality_type_selection` | 非空且非 `default` | `风格与语气：<中文名>——<性格描述>`；未知非默认值写 `风格与语气：<key>`（同样转义两对托管块标记） |
| ② | `personality_traits.warm` | `less`/`more`（`default`/缺失/其它跳过） | `温暖：更少/更多——…`（语义逐字取自 `config/responses/personality_trait_types.json`） |
| ② | `personality_traits.enthusiastic` | 同上 | `热情：更少/更多——…` |
| ② | `personality_traits.emoji` | 同上 | `表情符号：更少/更多——…` |
| ② | `personality_traits.scannable` | 同上 | `条理清晰：更少/更多——…` |
| ③ | `response_mode` | 仅 `standard` | `可视化回答：标准——回答以纯文本为主，不使用富媒体或交互式可视化内容`（`rich`/`None` 不写行） |
| ④ | `name_user_message` | trim 后非空 | `称呼：用户希望被称为「…」` |
| ④ | `role_user_message` | trim 后非空 | `用户背景：…` |
| ④ | `other_user_message` | trim 后非空 | `其它需要知道的：…` |
| ④ | `traits_model_message` | trim 后非空 | `自定义指令：…` |

- 4 个性格中文名与描述：`cynic` 愤世嫉俗（带一点冷幽默和怀疑精神的犀利口吻。）、`robot` 机器人（简洁直接、不带情绪的机械式回答。）、
  `listener` 倾听者（耐心体贴，先理解你的处境再给出回应。）、`nerd` 书呆子（乐于深入细节，喜欢补充知识背景和原理解释。）。
- 自定义文本与未知性格取值里若出现两对托管块标记原串，替换为方括号形式
  （`[codexs:enhance:personalization:begin]`、`[codexs:enhance:continuity:begin]` 等），避免破坏块边界。

### 2.1 `response_presentation_mode(doc, settings)`

`settings["response_presentation"]`（对象取 `.mode`，或字符串）优先；其次 `doc["responsePresentation"]` 字符串；缺省 `"rich"`
（与 `handlers_personalization` 的覆盖规则一致）。

## 3. 托管块格式与标记

- 个性化标记：`BLOCK_BEGIN = "<!-- codexs:enhance:personalization:begin -->"`、`BLOCK_END = "<!-- codexs:enhance:personalization:end -->"`。
- 压缩续接标记：`CONTINUITY_BLOCK_BEGIN = "<!-- codexs:enhance:continuity:begin -->"`、`CONTINUITY_BLOCK_END = "<!-- codexs:enhance:continuity:end -->"`。
- 块文本（`build_block`）：`BLOCK_BEGIN + eol + body（正文内 \n 换成 eol）+ eol + BLOCK_END`。
- 通用纯函数 `apply_block(original, begin, end, block_body)`（TASK-244 从 `apply_managed_block` 抽出；`apply_managed_block` 与
  `apply_continuity_block` 只是固定标记封装，规则与 242 完全一致）：
  - `eol`：原文含 `\r\n` 则 `\r\n`，否则 `\n`（CRLF 保持）；
  - 标记出现次数必须为 0，或 begin=1、end=1 且 begin 在 end 之前，否则 `Err("AGENTS.md 中 Codexs 托管块标记异常…")` 且不改内容；
  - `Some(body)`：已有块原样替换 begin..end 区间；无块且原文为空写 `block + eol`；无块且原文非空写 `原文 + eol + eol + block + eol`（固定两个换行分隔）；
  - `None`：无块原样返回；有块删 begin..end，若 begin 前以 `eol+eol` 结尾去掉这两个换行；end 后紧跟的一个 `eol`
    若后面没有其它内容则一并去掉（append→remove 精确还原原文：空文件、`\n`、`\n\n`、无结尾换行、CRLF 均成立），
    若后面还有用户追加的内容则保留一个分隔 `eol`，避免前后两段粘连；
  - 重复应用同一块幂等；两个块互不覆盖，`has_block(content, begin, end)` 按标记对各自判定。

## 4. 状态文件 `data/enhance_state.json`

- 结构：`{"personalization_enabled": true|false|null, "continuity_enabled": true|false|null}`（`EnhanceState`，字段均 `#[serde(default)]`）。
- 缺失按启用处理；读取/解析失败视为损坏：`sync_personalization` / `sync_all` 返回 `Err`；`status` / `continuity_status` 里 `enabled` 按默认 `true` 且 `state_error` 非空；
  `set_personalization_enabled` / `set_continuity_enabled` 先把损坏文件备份为 `<file>.bak-<stamp>` 并从默认状态开始，返回提示语（`notice`）。
- 两个开关函数写状态文件前先 `backup_file`（损坏时已在上面备份过，不重复备份），再 `write_atomic`，随后立即同步：
  `set_personalization_enabled` 只同步个性化块（保留 242 语义）；`set_continuity_enabled` 锁内同步两个块。
- 注意先写状态再同步：同步失败时状态已落盘且返回 `Err`（`set_personalization_enabled` / `set_continuity_enabled` 同此语义，
  错误在 `status()` / `continuity_status()` 可见）。

## 5. 同步与失败语义（`sync_personalization` / `sync_all`）

0. 先获取跨进程同步锁 `data/.enhance_sync.lock`（`create_new` 原子占位；等锁最多 5 秒，超时报错；修改时间超过 60 秒的陈旧锁清理后重试；
   Windows 下 `create_new` 返回 `AlreadyExists` 或 `PermissionDenied` 都按锁被占用处理（TASK-249，锁代码在 `crates/codexs-core/src/enhance_lock.rs`）），
   读-改-写全程串行，返回前删除锁文件。`set_personalization_enabled` / `set_continuity_enabled` 持有同一把锁（覆盖写状态文件与同步）。
1. 读 `enhance_state.json`（缺失→默认 enabled=true）→ 读 `fake_personalization.json`（缺失→空文档；解析失败/顶层非对象→`Err`）
   与 `cfg.data.user_settings`（缺失→空；解析失败→`Err`）。
2. 计算正文：`enabled && render.is_some()`；`block_applied` = 是否写入个性化块（关闭或无设置时移除块）。
3. `resolve_write_target(codex_home/AGENTS.md)`：存在则 `canonicalize`，不存在原路径，悬空链接 `Err`
   （Windows 下 `canonicalize` 结果可能带 `\\?\` 前缀，属正常现象）。
4. 读现有内容（不存在按空）→ `apply_managed_block` → 内容相同则 `changed=false` 不写不备份。
5. 不同则 `backup_file(&target)`（失败不写并 `Err`）→ `write_atomic` → 返回
   `SyncReport { target, changed, backup, enabled, block_applied, continuity_applied }`。

`sync_all(cfg)`（TASK-244）：只取一次锁、只读一次 `AGENTS.md` → 块后无尾部用户内容（去掉块尾紧跟的一个 eol 后为空）时先逆序摘除现有两块得到块外原文，
再按启用状态重写个性化块与续接块（两种关闭顺序精确还原原文）；块后有尾部用户内容（去掉一个 eol 后仍有内容，含空白行）时原位替换/追加、不搬动块位置
（每关闭一块可能多留 1 个换行，带尾部内容顺序关两块合计 +2）；块间夹层用户文本、旧 C→P 布局无尾部内容时首次同步会一次性规范化（可能多 1 换行，二次起稳定）；
任一块标记异常即 `Err` 不写；内容有变化才 `backup_file` + `write_atomic`（只备份一次）；`continuity_applied` 表示续接块是否写入（关闭时移除块）。
`sync_personalization` 保留原语义（只动个性化块，不碰续接块；若文件里已有合法续接块且块后无尾部用户内容，则按同一规范布局保留它；块后有尾部用户内容时原位只动个性化块）。

失败语义：所有错误带路径/原因返回（`Result<_, String>`），不吞错、不改原文件；标记异常与文档损坏时不备份也不写入。

## 6. 状态快照（`status` / `continuity_status`）

`EnhanceStatus { enabled, state_error, doc_error, instruction, target_path, resolved_path, block_present, in_sync, error }`：

- 不返回 `Err`，问题放在字段；`instruction` 为启用且可注入时的正文；
- `block_present` = 文件含 1 对顺序正确的个性化托管块标记；
- `in_sync` = 无任何错误且现有文件经 `apply_managed_block` 应用期望块后与现状一致（只算个性化块）。

`ContinuityStatus { enabled, block_present, in_sync, state_error, error }`（`continuity_status`，不返回 `Err`）：

- `enabled` 取 `continuity_enabled`（缺失/损坏按 `true`）；`state_error` 为状态文件读取/解析错误；
- `block_present` = 文件含 1 对顺序正确的续接托管块标记；`in_sync` = 无错误且 `apply_continuity_block` 应用期望块后与现状一致（只算续接块）；
- 两块互不覆盖、互不误判（个性化变化不会让续接块未同步，反之亦然）；
- `set_continuity_enabled` 先写状态再同步：同步失败时状态已落盘并返回 `Err`，`continuity_status().error` 可见。

## 7. 同步触发点

- 服务端写 handler 成功后调用 `enhance_hook::sync_after_change(ctx.config)`（内部调 `sync_all`）：
  `PATCH /backend-api/user_system_messages`（保存个性化文档并同步 user_settings 之后）、
  `PATCH /backend-api/settings/user`、`PATCH /backend-api/settings/account_user_setting`（含 `feature=response_presentation`）。
- 成功且 `changed` 记 `enhance_personalization_synced`（INFO，detail `target=<名> backup=<名|无>`）；
  失败记 `enhance_personalization_failed`（WARN，detail 为原样错误），**不影响 HTTP 200**（用户设置已保存，状态与错误在 admin/UI 可见）。
- CLI：`codexs enhance on|off` 写状态并同步个性化块；`codexs enhance continuity on|off` 写状态并同步两块；`codexs enhance sync` 手动同步两块；
  守护 `guard_tick`：个性化或续接任一启用且 `!in_sync` 且无错误时调 `sync_all` 补同步并返回提示，有错误返回 `Err`，否则 `Ok(None)`。

## 8. CLI 与 admin 接口

```
codexs enhance status            # 状态摘要（开关/路径/托管块/同步/注入指令/压缩续接/错误）
codexs enhance sync              # 立即同步两个托管块到 codex_home/AGENTS.md
codexs enhance on | off          # 启用/关闭个性化增强并立即同步
codexs enhance preview           # 预览将注入的正文；全默认输出「当前个性化设置为默认，无需注入」
codexs enhance continuity on|off # 启用/关闭压缩续接并立即同步两个托管块
```

- 成功退出码 0，失败 1；`status` 只读并总是 0（错误显示在输出文字里）；`preview` 只看个性化文档（不受开关状态影响）。
- admin（`admin_listen`，明文 HTTP，仅回环）：
  - `GET /enhance/personalization` → 状态 JSON（`enabled`/`in_sync`/`block_present`/`instruction`/`target_path`/`resolved_path`/`error`/`state_error`/`doc_error`）；
  - `POST /enhance/personalization` body `{"enabled": bool}` → 状态 JSON + `changed`/`backup`/`notice`；请求体非法 400 `{"error":"…"}`，同步/写状态失败 500 `{"error":"…"}`；
  - `POST /enhance/personalization/sync` → 调 `sync_all`，状态 JSON + `changed`/`backup`；失败 500 `{"error":"…"}`；
  - `GET /enhance/continuity` → 续接状态 JSON（`enabled`/`block_present`/`in_sync`/`state_error`/`error`）；
  - `POST /enhance/continuity` body `{"enabled": bool}` → 续接状态 JSON + `changed`/`backup`/`notice`；请求体非法 400，失败 500 `{"error":"…"}`。

## 9. 限制

- 全局 `AGENTS.md` 由 Codex 在**新会话/新回合**读取；已打开会话的热刷新取决于客户端文件监视与回合重载，Codexs 不主动推送。
- 只翻译设置页个性化字段；`disabled_tools` 等其它字段不进入指令。
- 仅 `response_mode == "standard"` 生成可视化回答行；其它值不写行（缺省 `rich`）。
- 用户自定义文本与未知性格取值里的两对托管块标记会被替换为方括号形式（避免破坏块边界）；多行自定义文本原样保留在列表项内。
- 同步以 `data/fake_personalization.json` 与 `data/fake_user_settings.json` 的磁盘内容为准（与设置页 GET 的覆盖规则一致）；不读取运行中内存副本。

## 10. 压缩续接（TASK-244）

### 10.1 根因

- 2026-12-27 06:52:28 本机 Codex 会话在上下文压缩后，把 06:24:13 的旧用户消息当新消息重新回应，并重做已完成事项；
  压缩摘要未记录正在进行的独立验收动作，replacement_history 只保留旧消息与摘要。
- 压缩由 Magpie 远端压缩完成（同款 compaction 提示词）；`compact_prompt` / `experimental_compact_prompt_file` 路线**不采用**，不改 `config.toml`。
- `AGENTS.md`（含 Codexs 托管块）压缩前后都在上下文里，因此续接规则写进 `AGENTS.md` 对「写摘要」与「压缩后接续」都可见。

### 10.2 托管块与文案

- 标记：`<!-- codexs:enhance:continuity:begin -->` / `<!-- codexs:enhance:continuity:end -->`；块正文由 `render_continuity_instruction()` 生成：
  - 标题 `## 上下文压缩续接（Codexs）` + 两条规则：
  - ① 生成上下文压缩摘要时必须写一节「## 接续状态」（最后一条助手消息在做什么、当前回合执行到哪一步、压缩后下一个具体动作；不写「取决于用户」这类空话）；
  - ② 压缩后直接从「接续状态」继续未完成的动作：不重新回应已回复过的旧消息、不重做摘要里已完成的事项，开头先说明「接着做什么」。

### 10.3 开关与生效范围

- 开关 `continuity_enabled` 存 `data/enhance_state.json`（缺失按 `true`）；`codexs enhance continuity on|off`、admin `POST /enhance/continuity`、
  UI「压缩续接」页的开关均调 `set_continuity_enabled`（持同一把 `.enhance_sync.lock`，写状态后锁内同步两块）。
- 服务端写后挂钩与 admin `POST /enhance/personalization/sync` 改调 `sync_all`；日志沿用 `enhance_personalization_synced` / `enhance_personalization_failed`。
- 限制：提示词级约束（依赖模型遵循 AGENTS.md），**不能保证 100%**；**新回合生效**（已打开会话的热刷新取决于客户端文件监视与回合重载）；
  不改 `config.toml` 压缩提示词，不改变 Magpie 远端压缩行为；是否遵守「接续状态」由模型决定，Codexs 只负责写入规则块与开关。
