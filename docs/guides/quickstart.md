# Codexs 快速上手（Rust 伪后端（伪装的后端） + 控制台）

> 现行结论：本页是 v0.1 的操作指南；配置字段见 `docs/architecture/contracts.md`，旧系统对照见 `docs/specs/` 下盘点子篇。

## 1. 构建

```bash
bash scripts/cargo.sh build --workspace
```

产物在 cargo 的 target-dir（本机全局配置为 `E:/cargo-target`）：`debug/codexs-server.exe`、`debug/codexs.exe` 与 `debug/codexs-ui.exe`。
Git Bash 下不要直接敲 `cargo`（GNU `link.exe` 会抢占 MSVC 链接器），统一走 `scripts/cargo.sh`。

## 2. 体检与状态

```bash
codexs status        # 配置、server admin /health、账号、路由数、hosts、codex_home
codexs doctor        # 8 项检查；有 FAIL 时退出码 1
```

## 3. 服务生命周期

```bash
codexs server start   # 以分离进程启动 codexs-server；pid 写 <配置目录>/run/server.pid
codexs server status
codexs server reload  # admin POST /reload：重读 account / user_settings / routes / plans / services / statsig
codexs server stop    # admin POST /shutdown；失败再按 pid taskkill
```

- 配置：`config/codexs.toml`（监听 `127.0.0.2:443`、`127.0.0.1:443`、admin `127.0.0.1:8787`）
- 数据：`data/`（`fake_account.json`、`fake_user_settings.json`、`fake_services.json`、`ab_initialize.json`、`certs/` 等）
- 自动刷新：`fake_account.json`、`fake_user_settings.json`、`ab_initialize.json`、`fake_services.json` 以及 `config/routes.toml`、`config/plans.toml`
  任一文件被外部改动（UI 保存、手工编辑）后，下一次请求会自动重载快照并记 `auto_reload` 事件（加载失败保留旧快照并记 `auto_reload_failed`，
  同一组坏文件冷却期内不重试不重复刷日志，冷却期后静默重试一次）；`config/responses/*.json` 不纳入 stamps 监视，
  `/reload` 或任意一次自动重载成功清空静态缓存后，下一次静态请求重读响应文件。
  用户设置（`fake_user_settings.json`）的读写始终以磁盘为准（进程级写锁读-改-写）。
- 路由：`config/routes.toml`（438 条；`static` 指向 `config/responses/<id>.json`，其余 288 条动态路由）
- 档位：`config/plans.toml`（Pro 三档只有周窗口；其它档位 5 小时 + 周窗口）

## 4. 从旧 Python 假后端切换

1. 停掉旧服务：`D:\Program\Codex\local-init\local_backend.py`（127.0.0.2:443）与 `ab_server.py`（127.0.0.1:443）。
2. `codexs server start`（同样监听 443；证书与数据已复制到 `data/`，同一 mitmproxy CA，系统信任不变）。
3. `codexs hosts check` 确认 hosts：`127.0.0.1 ab.chatgpt.com`、`127.0.0.2 chatgpt.com`、`127.0.0.2 auth.openai.com`。
4. `codexs doctor` 应全部 PASS（未建模请求计数为 WARN 时看第 6 节）。

## 5. 常用设置控制

```bash
codexs account show
codexs account set --plan plus          # 档位必须在 config/plans.toml 中；写前自动备份
codexs auth write                       # 按当前账号重新生成 ~/.codex/auth.json（先备份）
codexs feature search codex             # 按名字/ID 检索 Statsig gate
codexs feature get codex-app-skydive
codexs feature enable <name|id>         # 改 ab_initialize.json 的 gate value（先备份）
codexs settings list
codexs settings set training_allowed true
codexs codex-config get model_provider
codexs codex-config set features.memories true
codexs cert show
codexs cert init                         # 首次运行：生成开发 CA 与两套叶子证书
codexs cert init --force                 # 先备份旧 CA/叶子，再强制重建
codexs cert ensure                       # 校验并补齐/重签证书（CA 缺失时同样会初始化）
codexs logs -n 30
```

> 本地开发 CA 私钥 `data/certs/ca.key` 仅用于本机开发与联调，不得提交到公开仓库或分发给他人。
> 首次运行缺少 `data/certs/*.key` 时，也可在 `codexs-ui` 的「服务与诊断」页点「重新生成证书」完成初始化。

## 6. 出问题时看哪里

- `logs/server.jsonl`：每请求一行 JSON（`ts/event/host/method/path/status/duration_ms/route_id/handler/error_code`）。
- `event = "unmodeled_route"`：请求没命中 `config/routes.toml`。默认 `[unmodeled] mode = "error"` 返回 404 + 错误体
  `{"error":{"code":"codexs.unmodeled_route",...}}`；要临时兼容旧行为可把 mode 改成 `"empty"`（200 `{}`，仍记日志与计数）。
- `codexs admin unmodeled` / `codexs admin stats` / `codexs admin requests --limit 20`：直接读 admin API。
- `codexs doctor`：配置、hosts、证书、admin /health、账号档位 vs auth.json、未建模计数、数据文件、Codex config.toml。

## 7. 桌面设置界面（codexs-ui）

```bash
bash scripts/cargo.sh build --release -p codexs-ui
/e/cargo-target/release/codexs-ui.exe --config config/codexs.toml
```

- 建议运行 **release** 版（`/e/cargo-target/release/codexs-ui.exe`）；debug 版界面计算慢约 5–10 倍，仅用于开发排查。
- 窗口 1280×820，版式对齐 Codex 桌面端「设置」页：左侧 240px 分组导航（概览；账号：账号与套餐；模型与助手：模型与接口、Skydive；
  功能开关：官方功能开关、实验性功能；增强功能：个性化增强、压缩续接；偏好与配置：账号偏好、客户端配置；本地服务：服务与诊断、运行日志），共 7 组 12 页；
  右侧居中单列「名称 + 一句话说明」的行式列表，页内再按主题加二级分类标题（如官方功能开关的「输入与对话」「会话与历史」、账号偏好的「隐私与权限」、体检的「服务与连通」等）。
- 侧栏顶部搜索框（`Ctrl+K` 聚焦，`Esc` 清空）：输入“保存账号 / 新增提供方 / 语音转写 / 自动补齐”等关键字，直接列出匹配的设置或操作，点击跳转。
- 每页主操作固定在页面标题右侧（保存账号 / 写入登录文件 / 保存设置 / 保存配置 / 保存 Skydive 配置 / 重新加载 / 保存全部改动 / 重新体检 / 刷新）；
  其余按钮只留在所属分组里（自动补齐、新增提供方、添加/移除、启动/停止/重启/重载配置）。所有控件悬停都有说明。
- 颜色、字号取自 `~/.codex/config.toml` 的 `[desktop.appearanceDarkChromeTheme]`（缺失时用缺省调色板）；界面文案为白话，原始键名/编号以灰色小字附在说明下。
- 不常用的内容收在默认折叠的「高级」区里（手动添加自定义偏好、模型目录/ChatGPT 后端地址、提供方高级选项、1410 个编号开关）。
- 官方功能开关页：34 条具名 gate（「Codex 专属功能」：33 条具名功能 + 排在最前的「输入框预测」`4290031608`，客户端判断预测的总开关；按 7 类分块）+ 具名配置开关（6 个配置 35 个布尔参数，按配置分 6 类，写 `data/ab_initialize.json` 的
  `dynamic_configs` / `layer_configs`）+ 服务端功能开关（10 个，分 2 类，写 `config/responses/*.json`，含输入框预测；保存后自动通知本地服务重载，立即生效）
  +「高级：全部开关」（其余 1410 条按编号）。
- 客户端配置页：`[desktop]` 桌面端设置开关（60 个布尔开关，相关的 13 个按 3 类排在前，含输入框预测 `composer-predictions-enabled`，其余收进折叠区；
  每行说明显示实际状态：「当前：config.toml 未设置，用默认值（开/关）」或「当前：config.toml 已设置（开/关）」）
  + `[features]` 功能开关（91 条中文名、198 个已知键，可添加 / 删除）。这些开关点击后立即只写被点的那个键并先备份，不依赖再点「保存配置」；
  同一表单里尚未保存的文本编辑不会被顺带写入。用户设置页的布尔项采用同样的点击即保存行为。
- 「模型与接口」页的「Codex 各服务的模型接口」各服务默认收起、点开编辑（已填接口地址的标题带「 · 已配置」）；每个服务块内有一行「改用其他家的接口」开关——
  关 = Codex 原生（不转发，由 Codexs 本地处理：听写转写返回空文字，其余返回 503），开 = 把这类请求交给下面填写的 OpenAI 兼容接口；各服务与主模型开关互不影响
  （例如主模型用原生、输入框预测改用其他家可以同时成立）；「默认模型」区的主模型开关名为「主模型：Codex 原生模型（默认）」，只影响主模型（对话 / 代码审查）；
  打开后保存会删除 `model_provider` / `openai_base_url` / `model_catalog_json`，模型候选为 15 个内置原生模型。
- 「Codex 各服务的模型接口」的接口地址填**标准 OpenAI 兼容地址**：根地址（如 `https://api.openai.com`、`http://127.0.0.1:3425`）、带 `/v1` 的地址或完整端点地址都行，
  Codexs 自动补全路径并把 Codex 私有协议转换成标准 OpenAI 协议；每个服务块下方有一行「将请求」显示最终请求的 URL（如 `POST http://127.0.0.1:3425/v1/chat/completions`）。
  输入框预测块里有三行可直接切换的开关：桌面端「输入框预测」（`composer-predictions-enabled`，写 Codex 配置，重启 Codex 生效）、服务端开关「输入框预测」
  （`wham_predictions_config.json`）、功能开关「输入框预测」（Statsig gate `4290031608`），每行显示当前值；另有「全部打开（3 项）」按钮一次只开缺的几项（先备份，完成后通知本地服务重载）
  和「去客户端配置」「去官方功能开关」跳转按钮。电脑操控实时通道（cua）是 OpenAI 专有通道（原样转发），界面标注建议留空；Skydive 已移至独立「Skydive」页。
- 「Skydive」页（电脑操控助手）：配置 `data/fake_services.json` 的 `skydive` 块。运行模式二选一：
  「Codexs 自己处理（用下面填的模型接口）」（native）——日常用第三方模型（如 Magpie、任意 OpenAI 兼容接口）就选它，Codexs 在本机接住
  `/realtime/sd` 再用下面填的主控模型 / ASR 接口干活；或「转发给外部 Skydive 服务（需另有服务端）」（proxy）——把请求原样转给另一个实现了
  Skydive 协议的外部服务端（普通模型网关如 Magpie 不算，会 404）。主控模型填接口地址 / 密钥 / 模型，并可开「支持图像输入」（vision）、
  选音频处理方式（先语音识别 ASR / 直接送模型 / 忽略音频）、抽帧间隔（200–10000 毫秒）与每轮最多帧数（1–32）；
  「语音识别（ASR）」在「Codexs 自己处理」+ asr 时必填接口地址与模型；「安全审查 Guardian」可选复用主控（main）或独立模型（separate，填独立端点）；
  「默认思考强度」9 档（none…max）、「默认速度」3 档（deliberate / balanced / fast）。页面顶部横幅提示问题数，字段下方「校验提示」
  逐条列出 `problems()` 结果（有提示仍可保存，但会标为需修正）；右上角「保存 Skydive 配置」先自动备份原文件再写盘，并通知本地服务重载；保留块内未知键与文件其它块。
  页面底部「能力说明（只读）」列出无 TTS、不执行 tool.call、Guardian 顺序强校验、「Codexs 自己处理」模式只支持标准 OpenAI 兼容接口。
- 诊断页异常/注意项直接带修复按钮（同步登录文件 / 启动服务 / 自动补齐 / 重新生成证书 / 查看未识别请求），修复后自动重新体检。
- 后台线程执行体检、开关保存、各类保存与初始加载，界面不阻塞；`/health` 每 1 秒在后台线程轮询（窗口聚焦或可见时，同一时刻至多一个在飞请求），后端不在也不卡界面；
  所有写操作与 `codexs` CLI 同路径（`write_with_backup` 先备份再原子写），结果以 4 秒横幅显示（横幅文字过长时单行截断，悬停可看全文）。
- 「模型与接口」页管理 Codex 的 `[model_providers.*]`、`model` / `review_model` / `model_provider` / `model_catalog_json` / `openai_base_url`，
  以及 Codexs 本地服务转发的模型接口（`data/fake_services.json` 的 transcribe / images / voice / cua / prediction / dictation / magpie；`skydive` 块改在「Skydive」页配置；`llm` / `search` 是保留字段，界面不露出）；
  「Codex 各服务的模型接口」逐项填接口地址 / 密钥 / 模型（OpenAI 兼容地址，见上条）：听写转写（→ `/v1/audio/transcriptions`）、实时语音（→ WebRTC `/v1/realtime/calls`）、
  电脑操控实时通道（cua，OpenAI 专有通道，原样转发）、输入框预测（→ `/v1/chat/completions`，用本地会话记录当上下文）、
  听写流式（→ WebSocket `/v1/realtime?intent=transcription`，上游不支持实时转写时自动改用 `/v1/audio/transcriptions` 整段转写）、
  图像生成 / 编辑（→ `/v1/images/generations`、`/v1/images/edits`）、模型列表上游；接口地址留空的服务返回 503 并提示来此填写。
- 上游 HTTPS 证书校验：伪后端（伪装的后端）上游默认用公共根证书（`webpki-roots`）校验；自签或企业根 CA 的上游需设环境变量
  `CODEXS_UPSTREAM_CA_BUNDLE=<PEM 路径>` 追加信任根，否则 502 TLS 握手失败。
- 自检截图（无需交互，退出码 0 表示成功；20 秒看门狗超时退出 1）：
  `codexs-ui.exe --config config/codexs.toml --smoke-render out.png [--smoke-page overview|account|features|settings|codex|models|skydive|diagnostics|logs|lab]`。
- 启动/停止/重启/重载按钮调用 `codexs_ctl::server::cmd_server`，与 CLI 的 `codexs server ...` 相同。
- 界面接管后端生命周期（TASK-247）：正常启动时先清理上次残留的 `codexs-server`（admin `/shutdown` → pid 文件兜底 → 按映像名清扫残留进程 → 删残留
  `run/server.pid`）再自动启动后端，完成后横幅提示；退出前（托盘「退出」，或托盘创建失败时关闭窗口退出）自动停掉后端，失败弹窗提示。
  `--smoke-render` 与 `CODEXS_UI_DIAG` 不接管后端。
- 开发排查可用 `CODEXS_UI_DIAG=1`（或 `cycle`）打印启动耗时、各页 `ui()` 均值与切页阻塞耗时。
- 双击/快捷方式启动：不带参数也可运行，配置按顺序自动发现：`CODEXS_CONFIG` → `%APPDATA%\Codexs\config-path.txt`
  指向的路径 → 当前目录 `config/codexs.toml` → exe 同级/上级 `config/codexs.toml`
  → `%APPDATA%\Codexs\config\codexs.toml` → `%LOCALAPPDATA%\Codexs\config\codexs.toml`
  → exe 同目录 `codexs.toml`。用户选过的配置指针优先，避免便携副本或快捷方式工作目录让数据根漂移；
  需要临时切换配置时使用 `CODEXS_CONFIG` 或 `--config`。尚未设置指针时，把 `codexs.toml` 放在 exe 旁边即可双击；
  已有有效指针时，无参数双击会继续使用指针指向的配置，而不是便携副本自带的配置；指针文件存在但目标失效时会要求重新选择，
  不会静默回退到另一套数据根。
- 首次启动找不到配置时弹出文件选择框（`rfd` 原生对话框）：选中 `codexs.toml` 后把路径写入 `%APPDATA%\Codexs\config-path.txt`，
  以后双击直接可用；取消会弹出提示框并退出码 2。`--config PATH` 显式指定时不弹窗、不写指针；`--smoke-render` 不弹窗。
  已写入的指针优先于 cwd/exe 旁的便携副本，避免换一个快捷方式或解压目录后切到另一套 `data/` 而看起来所有开关都回到默认。
- 托盘与关闭：启动后显示系统托盘图标（右键菜单：显示主窗口 / 小窗 / 启动后端 / 停止后端 / 重载配置 / 退出；左键单击托盘 = 显示主窗口）。
  关闭主窗口只是隐藏到托盘，只有托盘「退出」才真正退出；托盘创建失败时关闭窗口直接退出。托盘动作复用 `codexs_ctl::server::cmd_server`。
- 小窗模式：侧栏底部状态行右侧的「小窗」按钮或托盘「小窗」切换为约 380×240 的置顶小窗（显示运行/停止、PID、路由数、管理地址，
  以及启动 / 停止 / 重载 / 回到主窗口）；再点托盘「小窗」或「回到主窗口」恢复 1280×820 主窗口。
- 单实例：已有实例运行时再次启动只写 `%APPDATA%\Codexs\ui.show` 并退出 0（`ui.lock` 第二行记录 exe 映像名，Windows 下 pid 存活且映像名一致才算活锁，
  pid 被复用时回收陈旧锁）；主实例约每 500ms 轮询该信号文件，
  存在则删除并把主窗口显示/置前（从小窗唤起会恢复主窗口）。`--smoke-render` 不参与单实例锁与托盘，可随时并行自检。
- 桌面集成依赖：`tray-icon 0.29`（托盘图标与菜单，Windows 为主，非 Windows 降级为无托盘）、`rfd 0.18`（配置选择与提示框）。
