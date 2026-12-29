# skydive-protocol · §5.3 computer.commands 命令 schema（子篇）

> 现行结论：本文件是[主篇][main] §5.3 的命令 schema 子篇，收录 33 种 `computer.<suffix>` 命令的参数、
> 公共参数类型、Ink 子结构与命令校验错误串；主篇（协议总览、信封、`batch_seq`、results、safety 顺序）为准。
> 证据：`docs/evidence/skydive/2026-12-26-skydive-commands-safety.md`（函数地址见该篇）、
> 补证 [实现补证 233][补证233]（Update 字段/状态机、hotkey 集合）；状态词 `confirmed` / `unverified`。

[main]: skydive-protocol.md
[补证233]: ../evidence/skydive/2026-12-26-233-implementation-details.md

## 1. Command 对象与公共规则

- `Command.Keys` 表 31 项（表头 `0x140C2AC30`，条目自 `0x140C2AC48`）：
  `type, x, y, absolute, relative, button, dy, dx, key, character, name, text, ms, from, to, center, radius, points, at,`
  `origin, size, title, style, degrees, timestamp, action, drawing_id, canvas_id, start_degrees, end_degrees, task_id`。`confirmed`
- `type`（key 0）必须以 `computer.` 开头（9 字符），剥前缀后查 33 项表（`sub_1401B7EF0`，表头 `0x140C17210`）；
  查不到抛 `Unsupported Skydive command <type>`（前缀 28 @`0x140B352B0`）。`confirmed`
- 公共可选键：`drawing_id`（key 26，String，decodeIfPresent，经 `sub_140887950` 校验）、`style`（key 22，`Style`，decodeIfPresent）。
- 解码函数 `sub_140888790`；参数校验 `sub_140887950`。`confirmed`

## 2. 公共参数类型

- **坐标（x / y，仅 move）**：嵌套对象，解码器 `sub_140884470`：
  - `{"absolute": <UInt>}`（key 3，decodeIfPresent UInt）→ 绝对坐标；
  - 否则 `{"relative": <Int>}`（key 4，decode）→ 相对位移（≥0 渲染 `+N`，否则 `N`）；
  - key 1 = x，key 2 = y。`confirmed`
- **Point**：JSON 数组 `[Int, Int]`（`sub_140887780`）；多解出元素 → `Invalid Skydive point.`（22 @`0x140B35280`）。`confirmed`
- **字符串参数**：非空且不含任何空白（`Character.isWhitespace`），否则 `Invalid Skydive command argument.`（33 @`0x140B354A0`）。`confirmed`
- **button**（key 5）：String，走同一字符串校验。`confirmed`
- **Style**（key 22）：对象，键表 `0x140C2AB98`（count=5）自 `0x140C2ABA8`：`fill, stroke, color, width, text_style`；
  各字段类型/可选性 `unverified`（推测 String 可选）。
- 数值类型：`ms`/`timestamp`/`degrees`/`radius` 为 Double；`dy`/`dx`/`task_id` 为 Int；`at`（confirm）为 `[Double, Double]`。

## 3. 33 种命令参数表

| command_type | 参数 | 语义 / 校验 |
|---|---|---|
| `computer.move` | x, y（坐标对象，key 1/2） | 移动光标（绝对或相对） |
| `computer.click` | button（key 5，String，非空无空白） | 鼠标点击（无坐标参数） |
| `computer.drag` | button（key 5） | 鼠标拖拽（无坐标参数，由前后 move 定位；`unverified`） |
| `computer.scroll` | dy(Int,key 6), dx(Int,key 7) | 滚动 |
| `computer.press` | key?(String,key 8,decodeIfPresent) 或 character(String,key 9) | 按下键/字符（有 key 用 key，否则 character） |
| `computer.hold` | key? 或 character（同上） | 按住键/字符 |
| `computer.hotkey` | name(String,key 10) | 符号快捷键；须在 decoder userInfo 的 `Skydive.acceptedShortcuts` 集合（客户端 bootstrap `acceptedShortcuts`，无静态表，取值 `unverified`）中，否则 `Unsupported Skydive hotkey.`（0x140B35370，补证 §5） |
| `computer.text` | text(String,key 11) | 输入文本 |
| `computer.sleep` | ms(Double,key 12) | 等待毫秒 |
| `computer.wait` | timestamp(Double,key 24) | 等到指定时间戳；须有限数，否则 `Invalid Skydive wait timestamp.`（0x140B35350） |
| `computer.stop` | 无 | 停止任务 |
| `computer.hangup` | 无 | 挂断 |
| `computer.release` | 无 | 释放按键/按钮 |
| `computer.inspect` | 无（仅 `type`；否则 `inspect takes no arguments.` 0x140B35330） | 请求一次屏幕检查 |
| `computer.box` | from(Point,key 13), to(Point,key 14), radius?(Double,key 16) | 画框 |
| `computer.fill` | from, to, radius? | 填充区域 |
| `computer.rect` | from, to, radius? | 矩形 |
| `computer.line` | from, to, radius? | 线段 |
| `computer.platter` | from, to, radius? | 盘状图形（语义 `unverified`） |
| `computer.circle` | center(Point,key 15), radius(Double,key 16) | 圆 |
| `computer.arc` | center(key 15), radius(key 16), start_degrees(Double,key 28), end_degrees(Double,key 29) | 圆弧 |
| `computer.polyline` | points([Point],key 17) | 折线；点数须 2..64，否则 `Invalid Skydive polyline.`（0x140B352D0） |
| `computer.label` | at(Point,key 18), text(String,key 11) | 文本标注；text 不得含 LF/CR，否则 `Invalid line break in a Skydive command.`（0x140B34980） |
| `computer.canvas` | canvas_id(String,key 27,经 `sub_140887950`), title?(String,key 21), origin(Point,key 19), size(Point,key 20) | 新建画布 |
| `computer.ink` | Ink 字段与 `type` 同层（`sub_140888790` case 24 把同一 Decoder 交给 `sub_140888320`，见 §4） | 手绘/墨迹 |
| `computer.angle` | degrees(Double,key 23) | 角度标注 |
| `computer.confirm` | at([Double,Double],key 18), ms(Double,key 12), action(String,key 25) | 人工确认：at 恰 2 元且每维 0..32768；ms∈(0,10000]；action 长 1..32 且不含 LF/CR，否则 `Invalid Skydive review target or duration.`（0x140B35390） |
| `computer.confirm.cancel` | 无 | 取消确认 |
| `computer.canvas.list` | 无 | 列出画布 |
| `computer.annotations.clear` | 无（解码为 `[String:String]`，count==1 即仅 type；否则 `clear takes no arguments.` 0x140B35310） | 清除标注 |
| `computer.task.activate` | task_id(Int,key 30) | 激活任务；≤0 → `Invalid Skydive task ID.`（0x140B352F0） |
| `computer.task.dismiss` | task_id(Int,key 30) | 关闭任务；≤0 同上 |
| `computer.task.finish` | task_id(Int,key 30) | 结束任务；≤0 同上 |

- 各命令成功后都会拼人类可读描述串（如 `move +10,+20`、`scroll 0,120`、`text …`、`wait …`、`confirm 1.0 2.0,3.0 …`），
  用于日志/模型回显。`confirmed`
- `sub_140888790` 的 switch 分组（行 466-520）：1/2 → LABEL_30；3 → LABEL_46；4/5 → LABEL_28；6 → LABEL_55；7 → LABEL_44；
  8 → LABEL_58；9 → LABEL_36；10/11/12 → LABEL_25；13 → LABEL_48；14-18 → LABEL_23；19 → LABEL_63；20 → LABEL_50；
  21 → LABEL_53；22 → LABEL_61；23 → LABEL_65；24 → LABEL_40；25 → LABEL_39；26 → LABEL_72；27 → LABEL_35；28 → LABEL_67；
  29 → LABEL_70；30-32 → LABEL_26。`confirmed`
- 行 1302/1425/1536 的 40 字节长度字面量 = `Invalid line break in a Skydive command.`（0x140B34980），用于 label/confirm 的
  action 文本（`sub_140228680` 检查字符 10/13）。
- 语义补充（freefall 2026-12 实测，见 [freefall 子篇](skydive-protocol-freefall.md)）：
  - `computer.drag` 是按住 `button` + `move` + 释放的拖拽（`colonelpanic8/freefall docs/protocol.md#L176`）；
  - `computer.scroll` 负 `dy` 向下滚（`colonelpanic8/freefall docs/protocol.md#L176`）；
  - `computer.hold` 的 `character` 跨命令保持物理键（Windows/Linux），如 `hold character:"w"`；真机与本服务端
    `computer.release` 无参数、释放全部按住键（freefall 客户端另支持 `release character`，见
    `colonelpanic8/freefall docs/protocol.md#L178-179`）；
  - Windows 无 named hotkey，优先用 `hold`/`press`/`release` 组合键（`colonelpanic8/freefall docs/protocol.md#L178-179`）。

## 4. Ink 子结构（键位/键名/线格式 confirmed）

- **同层解码**：`sub_140888790` 的 `computer.ink` 分支（case 24 → LABEL_40）先用 `sub_140032A90` 复制 Command 的同一个
  Decoder，再交 `sub_140888320`（Ink 解码器）；`Ink.CodingKeys`（metadata `0x7ff6490f6c98`，stringValue getter `0x1408841D0`）
  按顶层键取值，**不嵌套**在 key 24（`timestamp`）下。`confirmed`（2026-12-28 真机：顶层字段可解码并执行，嵌套抛
  `Swift.DecodingError.keyNotFound` → 客户端回 `Invalid Skydive command.`）。
- `Ink.CodingKeys` 索引 0..6（键名 confirmed）：
  - 0 `tool`：Ink.Tool（必填）；枚举原始值（0x140C2A8D8，11 项）：
    `pen, pen2, pen3, pen4, pen5, pen6, pen7, bg, eraser, selection, text1`。
  - 1 `gesture`：Ink.Gesture?（decodeIfPresent）；枚举原始值（0x140C2A7C0，10 项）：
    `stroke, hold, lift, move, down, on, off, copy, cut, paste`。
  - 2 `color`：String?（decodeIfPresent）；3 `size`：Double?；4 `speed`：Double?；6 `text`：String?。
  - 5 `points`：`[String]`（必填、非空）：点串 `"x,y"`；DSL 构造器 `sub_14087F6F0` 要求每个点含 `,` 且只含
    `0-9 + - . ,`（否则 `Invalid ink delta.`）；`text1` 还要求 `points` ≤ 1 个、`speed` 为 nil、`text` 非空且不含 LF/CR。
- 线格式示例（`text1`）：`{"type":"computer.ink","tool":"text1","size":10.7,"points":["281,64"],"text":"…"}`；
  `size` 取 offer `session.context` 的 `Default text1 SIZE=10.7`。`confirmed`（2026-12-28 真机执行 succeeded 且屏幕出现文字）。
- Ink 相关错误串（0x140B1E8D0 起，用途 `unverified`）：`Unknown ink tool.`、`Unexpected ink color.`、
  `Supply at least one drawing point.`、`Use one starting point per label.`、`Position bg with move before down.`。

## 5. 命令校验错误串速查（confirmed，strrange 实测）

| 地址 | 文本 | 长度 | 触发 |
|---|---|---|---|
| 0x140B35280 | `Invalid Skydive point.` | 22 | Point 数组元素数不为 2 |
| 0x140B352B0 | `Unsupported Skydive command ` | 28 | 前缀：命令后缀不在 33 项表 |
| 0x140B352D0 | `Invalid Skydive polyline.` | 25 | polyline 点数不在 2..64 |
| 0x140B352F0 | `Invalid Skydive task ID.` | 24 | task_id ≤ 0 |
| 0x140B35310 | `clear takes no arguments.` | 25 | annotations.clear 带多余参数 |
| 0x140B35330 | `inspect takes no arguments.` | 27 | inspect 带多余参数 |
| 0x140B35350 | `Invalid Skydive wait timestamp.` | 31 | wait.timestamp 非有限数 |
| 0x140B35370 | `Unsupported Skydive hotkey.`（前缀） | 42 | hotkey.name 不在 `Skydive.acceptedShortcuts`（完整文本 `unverified`） |
| 0x140B35390 | `Invalid Skydive review target or duration.` | 42 | confirm 的 at/ms/action 校验失败 |
| 0x140B354A0 | `Invalid Skydive command argument.` | 33 | 字符串参数为空或含空白 |
| 0x140B34980 | `Invalid line break in a Skydive command.` | 40 | label/confirm 文本含 LF/CR |
| 0x140ABA420 | `Invalid Skydive command.` | 24 | 日志用（`sub_1403C2BA0`/`sub_1403D4970`/`sub_1403D36A0`） |
| 0x140ABA450 | `Skipped Skydive command: stale input context.` | 45 | 日志用（`sub_1403D36A0`） |

## 6. 未确认（unverified）

- 已由补证确认（`2026-12-26-233-implementation-details.md` §2）：Update 必填 `command`/`command_id`/`input_video_capture_ntp_ms`
  （任何 op 缺 `command` 即 keyNotFound）；`begin`/`ready` 同路径（ready 多查 Guardian 槽）；`delta` 直接入队；`cancelled`
  仅在 id 匹配挂起 id 时取消；无 begin→ready 的 id 相等校验；重复 `command_id` 跳过。
- 仍 `unverified`：`ready` 的 `command` 与 `begin` 的 `command` 是否合并/差异及执行器取哪份；`preview`/`append`/`field`/
  `command_type` 精确语义；`cancelled` 是否必回 `computer.command.results`；`input_video_capture_ntp_ms` 时间新鲜度检查规则。
- `computer.drag` 是否确实由前后 `move` 定位；`computer.platter` 语义；`Style` 字段类型；Ink 键 2/3/4/6 键名与 Ink 错误串用途。
- `output` 三种形态（0/1/2/其它 canvases）对应哪些命令；`status` 的 v99∈{1,2,3} 映射条件。
- `acceptedShortcuts` 集合产出端与常见取值；`input.text.append` >8192 与 `Unsupported Skydive hotkey.` 完整错误文本。
