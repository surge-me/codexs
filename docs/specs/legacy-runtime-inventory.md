# 旧假后端运行时与运维盘点（legacy runtime inventory）

> 现行结论：本文是 `D:\Program\Codex\` 旧启动链（`local-init`、`persistent-mode`、系统 hosts）的只读盘点，供 Rust 版 `codexs-server` / `codexs-ctl` 替代时对照。只记录盘上与运行态事实；盘点日期 2026-12-25，状态以该时点为准。

- 只读输入：`D:\Program\Codex\local-init\` 下 `ab_server.py`、`run_backend_supervisor.py`、`launch-codex.ps1`、`launch-codex-second.ps1`、`write_fake_auth.py`、`hosts.bak-20261225`、`ca.crt` /
  `backend.crt` / `server.crt`；`D:\Program\Codex\persistent-mode\enable_persistent.py`；`C:\Windows\System32\drivers\etc\hosts`（只读）；`local_backend.py` 中 `fake_services` / `magpie` 使用点
- 说明：行号均指盘点时盘上文件；「运行态」来自只读的 `netstat` / `Get-Process` / `certutil -store Root` 查询。

## 0. 启动链总览

```text
hosts: ab.chatgpt.com            -> 127.0.0.1  -> ab_server.py      :443 (server.crt/server.key, 签发者 mitmproxy CA)
hosts: chatgpt.com/auth.openai.com -> 127.0.0.2 -> local_backend.py   :443 (backend.crt/backend.key, 签发者 mitmproxy CA)
local_backend.py --(/backend-api/codex/models 反向代理)--> magpie 127.0.0.1:3425
Codex config.toml: model_provider="magpie" / openai_base_url="http://127.0.0.1:3425/backend-api/codex"
enable_persistent.py --就地修改--> <CODEX_HOME>/magpie-models.json（Magpie 生成的模型目录）
run_backend_supervisor.py --(独立手工运行)--> local_backend.py --no-monitor（异常退出 1s 后重启）
```

盘点时运行态（2026-12-25）：

| 监听 | PID | 进程 | 对应脚本 |
|---|---|---|---|
| `127.0.0.1:443` LISTENING | 20496 | `E:\Python\python.exe` | `ab_server.py`（`server.log` 末条 03:41:46 `listening 127.0.0.1:443`） |
| `127.0.0.2:443` LISTENING | 15112 | `E:\Python\python.exe` | `local_backend.py`（与 `backend_supervisor.log` 末条 `started pid=15112` 一致） |
| `127.0.0.1:3425` LISTENING | 10344 | `E:\Program Files\magpie\magpie.exe` | Magpie（外部安装，启动脚本不负责拉起） |

`ChatGPT.exe` 进程在盘（盘点时 3 个实例）；系统 Root 存储含 serial 与 `ca.crt` 相同的 mitmproxy CA（`certutil -store Root` 只读核对）。

## 1. `ab_server.py`

文件：`D:\Program\Codex\local-init\ab_server.py`（146 行）。用途：监听 `127.0.0.1:443` 的 HTTPS 假 `ab.chatgpt.com`，对 `/v1/initialize` 返回 Statsig 初始化快照 `ab_initialize.json`，其余请求回 204。

### 1.1 监听与常量

- 常量（L15-21）：`CA_KEY=ca.key`、`CA_CERT=ca.crt`、`OUT_CERT=server.crt`、`OUT_KEY=server.key`、`BODY=ab_initialize.json`、`LOG=server.log`，均位于脚本同目录。
- 监听（L132）：`http.server.ThreadingHTTPServer(('127.0.0.1', 443), H)`；TLS 为 `ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)` + `load_cert_chain(server.crt, server.key)`（L133-135）。
- 日志（L24-26）：追加写 `server.log`，每行 `YYYY-MM-DD HH:MM:SS ` + 消息；无大小轮转（`local_backend.py` 在 >2MB 时会轮转 `.1`，此处没有）。`main()` 异常写 `fatal: <repr>` 后 `sys.exit(1)`（L141-146）。

### 1.2 TLS 证书生成（`ensure_cert()`，L29-59）

- 复用条件：`server.crt` 与 `server.key` 同时存在即直接返回，**不校验 SAN、有效期或签发者**（与 `local_backend.py` 会校验 SAN 子集不同）。
- 生成逻辑：
  - 加载 `ca.key`（无口令 PEM）与 `ca.crt`；
  - 新生成 RSA 2048（`public_exponent=65537`）密钥；
  - subject 仅 `CN=ab.chatgpt.com`；issuer 取 `ca_cert.subject`；随机 serial；
  - 有效期 `not_valid_before = now - 1d`，`not_valid_after = now + 3650d`（10 年）；
  - 扩展只有 `SubjectAlternativeName([DNSName('ab.chatgpt.com')], critical=False)`；无 EKU、无 BasicConstraints、无 KeyUsage；
  - 用 `ca_key` + SHA-256 签名；
  - 私钥以 PEM `TraditionalOpenSSL` 无加密写 `server.key`，证书 PEM 写 `server.crt`，写日志 `cert generated`。

### 1.3 路由（`class H`，L62-90）

- `do_GET` / `do_POST` 都调用 `_send()`；`log_message` 置空，访问日志不落盘。
- `self.path.startswith('/v1/initialize')` → 200，`Content-Type: application/json`，`Content-Length` 为文件字节数，原样返回 `ab_initialize.json` 全部字节（盘点时 7,765,299 bytes；JSON 顶层键含 `feature_gates`、
  `dynamic_configs`、`layer_configs` 等）。不校验 Host、HTTP 方法或 query。
- 其它任意路径/方法 → 204，`Content-Length: 0`。
- `do_POST` 先按 `Content-Length` 读完并丢弃请求体，读取异常被 `except: pass` 吞掉。

### 1.4 monitor 逻辑（L93-127）

- `is_codex_running()`：调 `tasklist /FI "IMAGENAME eq ChatGPT.exe"`（`creationflags=0x08000000` 不弹窗，gbk 解码），输出含 `ChatGPT.exe` 即视为运行；异常返回 `False`。
- `monitor_codex(httpd)` 在 daemon 线程启动（L137）：
  1. 最多 180s、每 2s 轮询；未见 Codex → 写 `codex not detected within 180s, shutting down` 并 `httpd.shutdown()`；
  2. 见到 → 写 `codex detected, monitoring`；之后每 3s 检查，连续 3 次（约 9s）不在 → 写 `codex closed, shutting down` 并 `httpd.shutdown()`。
- `ab_server.py` 没有 `--no-monitor` 选项，monitor 始终启用。

## 2. `run_backend_supervisor.py`

文件：`D:\Program\Codex\local-init\run_backend_supervisor.py`（44 行）。用途（docstring）：让 `local_backend.py` 持续存活，退出即重启；手工运行方式 `python -I run_backend_supervisor.py`。

- 启动参数（L26-31）：`py = sys.executable`；子进程为 `[py, '-I', local_backend.py, '--no-monitor']`；`cwd=BASE`；`stdout=subprocess.DEVNULL`；`stderr=backend_stderr.log`（每次循环以 `'ab'` 重新 `open`，句柄未显式关闭）。
- 重启策略（L28-39）：
  - 外层 `while True` 无退出条件、无最大重启次数、无退避；
  - 子进程退出（任意返回码）→ 写 `exited rc=<rc>, restarting in 1s` → `time.sleep(1)` → 重启；
  - 启动/等待抛异常 → 写 `supervisor error <repr>, retry in 2s` → `time.sleep(2)` → continue；
  - 无 pid 文件或单实例锁；重复启动会产生两个 supervisor 争抢 `127.0.0.2:443`。
- 日志落点：
  - supervisor 自身：`backend_supervisor.log`（`YYYY-MM-DD HH:MM:SS started pid=<pid>` / `exited rc=...`）；
  - 子进程 stderr：`backend_stderr.log`（追加）；
  - 子进程自身业务日志：`backend.log`（由 `local_backend.py` 写，>2MB 轮转 `.1`）。
- 实测日志：`backend_supervisor.log` 共 18 行；2026-12-25 03:00:09 起多次 `started pid=`，03:35–04:04 多次 `exited rc=1, restarting in 1s`，末条 `2026-12-25 04:04:31 started pid=15112`；`netstat` 显示
  `127.0.0.2:443` LISTENING PID 15112，与日志一致。
- 与启动链关系：两个 launch 脚本都不调用 supervisor，而是直接 `Start-Process local_backend.py`（带 monitor）；supervisor 是独立的、带 `--no-monitor` 的手工运行路径。

## 3. `launch-codex.ps1` 与 `launch-codex-second.ps1`

两个脚本共同点：首行 `$ErrorActionPreference = 'SilentlyContinue'`（错误全部静默）；`$python = 'E:\Python\python.exe'`（盘上存在）；启动前先跑 `enable_persistent.py --config <config>`；都用
`Get-NetTCPConnection -LocalAddress 127.0.0.1 -LocalPort 443 -State Listen` 探测 `ab_server`，不在则 `Start-Process -FilePath $python -ArgumentList $server -WindowStyle Hidden`，最多 20 × 250ms（5s）
轮询；再探测 `127.0.0.2:443`，不在则同样拉起 `local_backend.py`；都不启动 magpie，都不调用 `write_fake_auth.py`，都不调用 `run_backend_supervisor.py`。

### 3.1 `launch-codex.ps1`（默认 profile，30 行）

- 配置：`C:\Users\Administrator\.codex\config.toml`（L10）。
- 启动顺序：`enable_persistent.py`（L10）→ 探测/启动 `ab_server.py`（L12-19）→ 探测/启动 `local_backend.py`（L21-28）→ `Start-Process $appId`（L30）。
- 启动的 AppID：`shell:AppsFolder\OpenAI.Codex_2p2nqsd0c76g0!App`（L6）。
- 环境变量：未设置 `CODEX_HOME` / `CODEX_ELECTRON_USER_DATA_PATH`，走 Codex 默认目录。

### 3.2 `launch-codex-second.ps1`（第二 profile，37 行）

- profile 根：`D:\Program\Codex\profiles\Second`（L3）；`codexHome = <root>\codex-home`，`appData = <root>\appdata`，`config = codex-home\config.toml`（L4-6）；先 `New-Item -ItemType Directory -Force`
  建两个目录（L13）。
- 启动顺序：`enable_persistent.py --config $config`（L15）→ 探测/启动 `ab_server.py`（L17-24）→ 设置 `$env:CODEX_HOME = $codexHome`、`$env:CODEX_ELECTRON_USER_DATA_PATH = $appData`（L26-27，在 `local_backend`
  启动前写入当前 PowerShell 进程环境）→ 探测/启动 `local_backend.py`（L28-35）→ 启动 `%LOCALAPPDATA%\Microsoft\WindowsApps\chatgpt-desktop.exe --user-data-dir=$appData`（L11、L37）。
- 与默认脚本的差异：不通过 `shell:AppsFolder\...!App`，而是用 WindowsApps 别名 `chatgpt-desktop.exe`；盘点时该别名是符号链接，指向 `C:\Program Files\WindowsApps\OpenAI.Codex_26.1218.6710.0_x64__2p2nqsd0c76g0\app\ChatGPT.exe`。
- 与 `profiles\Second` 的关系：Second profile 有自己的 `codex-home\config.toml`（同样含 `model_provider = "magpie"`、`openai_base_url = "http://127.0.0.1:3425/backend-api/codex"`、
  `model_catalog_json = "magpie-models.json"`）与 `codex-home\magpie-models.json`（盘点时 353,362 bytes，5 个模型均含 `persistent`）。两个 profile 共用同一套全局单例服务（`127.0.0.1:443`、`127.0.0.2:443`、magpie `3425`），
  端口探测用于防止重复拉起。

### 3.3 与 `.bak-20261225` 的差异

- 两个脚本都新增 `$backend = 'D:\Program\Codex\local-init\local_backend.py'` 以及 `127.0.0.2:443` 探测/启动 `local_backend` 的代码块。
- `127.0.0.1:443` 探测从 `-LocalPort 443`（任意本地地址）收窄为 `-LocalAddress 127.0.0.1`，避免被 `127.0.0.2:443` 误命中。

## 4. `write_fake_auth.py`

文件：`D:\Program\Codex\local-init\write_fake_auth.py`（40 行）。用途：向给定 `CODEX_HOME` 目录写合成 ChatGPT OAuth `auth.json`；用法 `python write_fake_auth.py <codex_home_dir> [<codex_home_dir> ...]`。

- 依赖：`sys.path.insert(0, HERE)` 后 `import local_backend as lb`（L11-13），复用 `lb.load_account()` 与 `lb.make_jwt(acct)`；身份来自同目录 `fake_account.json`（字段：`account_id`、`user_id`、`account_user_id`、
  `email`、`plan_type`、`structure`、`name`）。
- 写出的 `auth.json` 字段（L20-30）：
  - `auth_mode`: `"chatgpt"`
  - `OPENAI_API_KEY`: `null`
  - `tokens`: `{id_token, access_token, refresh_token: "fake-local-refresh-token-not-usable", account_id}`
  - `last_refresh`: UTC 时间，格式 `%Y-%m-%dT%H:%M:%SZ`
  - `id_token` 与 `access_token` 是同一个 JWT；文件以 `indent=2` 写出，并打印路径、字节数、`account_id`、`plan_type`。
- JWT 生成（`local_backend.py` `make_jwt`，L128-152）：
  - header：`{"alg":"RS256","typ":"JWT","kid":"fake-local"}`；
  -   - payload：`iss = "https://auth.openai.com"`、`aud = ["https://api.openai.com/v1"]`、`sub = user_id`、`iat = now`、`exp = now + 365*24*3600`、`email`；`https://api.openai.com/auth` 含
    `chatgpt_account_id`、`chatgpt_user_id`、`user_id`、`chatgpt_account_user_id`、`chatgpt_plan_type`、`chatgpt_account_is_fedramp: false`、`chatgpt_compute_residency: "us"`、
    `chatgpt_account_structure`；`https://api.openai.com/profile` 含 `email`、`email_verified: true`；
  - 签名段固定为 `base64url(b"fake-signature-not-verified")`，并非真实 RSA 签名（`alg: RS256` 只是声明）。
  - `/oauth/token` 的 `token_response`（L155-164）复用同一 JWT：`id_token`、`access_token`、`refresh_token` 同上，`expires_in = 30*24*3600`、`token_type = "Bearer"`、`scope = "openid profile email offline_access"`。
- 使用点：盘点范围内未发现任何脚本或配置调用它（两个 launch 脚本也不调用），需手工执行。

## 5. hosts 现状与 `hosts.bak-20261225` 差异

- 现状：`C:\Windows\System32\drivers\etc\hosts`（34 行，md5 `18c592f38aaf6f7ce355466ba030bdf4`）。
- 备份：`D:\Program\Codex\local-init\hosts.bak-20261225`（30 行，md5 `dcc817984016be7ca8c30ea219de720b`，mtime 2026-12-25 00:15:19）。
- 共同条目：

| 行（现状） | 映射 | 注释/用途 |
|---|---|---|
| L24 | `127.0.0.1 agsapi.intel.com` | Intel AGS metadata endpoint（local catalog injection test） |
| L28 | `127.0.0.1 ab.chatgpt.com` | `# codex local init`，指向 `ab_server.py` |

- 现状比备份多 4 行（`diff -u` 退出码 1）：

```text
# codex local fake account backend (local_backend.py)
127.0.0.2 chatgpt.com
127.0.0.2 auth.openai.com
```

（外加一个空行；位于现状 L31-34。）这两条映射指向 `local_backend.py` 的监听地址 `127.0.0.2:443`。
- 未在 hosts 中的相关域名：`api.openai.com`、`chat.openai.com`、`*.chatgpt.com` 等（`backend.crt` 的 SAN 覆盖它们，但域名解析仍走系统 DNS）；备份文件缺少两条 `127.0.0.2` 映射，仅用于回滚。

## 6. 证书文件（只读解析）

解析方式：Python 3.12 `cryptography` 只读加载 PEM（`x509.load_pem_x509_certificate` / `serialization.load_pem_private_key`）。

| 文件 | Subject | Issuer | SAN | EKU | 有效期（UTC） | 公钥 | 签名算法 |
|---|---|---|---|---|---|---|---|
| `ca.crt` | `O=mitmproxy, CN=mitmproxy` | 同 subject（自签） | 无 | `serverAuth` | 2026-11-19T00:38:51Z → 2036-11-16T00:38:51Z | RSA 2048 | sha256WithRSAEncryption |
| `backend.crt` | `CN=chatgpt.com` | `O=mitmproxy, CN=mitmproxy` | `chatgpt.com`、`*.chatgpt.com`、`auth.openai.com`、`api.openai.com`、`*.openai.com`、`chat.openai.com` | `serverAuth` | 2026-12-23T16:14:58Z → 2036-12-21T16:14:58Z | RSA 2048 | sha256WithRSAEncryption |
| `server.crt` | `CN=ab.chatgpt.com` | `O=mitmproxy, CN=mitmproxy` | 仅 `ab.chatgpt.com` | 无 | 2026-12-04T09:37:07Z → 2036-12-02T09:37:07Z | RSA 2048 | sha256WithRSAEncryption |

补充事实：

- `ca.crt` serial `5ce7e7258c95d429df1099c5981a36b499f76fa2`；BasicConstraints `ca=True`；KeyUsage `keyCertSign + crlSign`。`certutil -store Root`（只读）显示本机 Root 存储存在 serial 相同的 mitmproxy CA。
- `backend.crt` serial `7c1a18ecde542c5c8c8c48557562f71468ed6137`；无 BasicConstraints / KeyUsage。
- `server.crt` serial `6a8f4187763535defdee901f3fde00e62806cb87`；无 BasicConstraints / KeyUsage。
- 私钥：`ca.key`、`backend.key`、`server.key` 均为 RSA 2048、无加密 PEM。
- 签发关系：两张服务证书都由 `ca.key` 用 `ca.crt` 的 subject 签发；`backend.crt` 由 `local_backend.py` 的 `ensure_cert()`（L82-116）生成并在 SAN 缺项时重签；`server.crt` 由 `ab_server.py` 的 `ensure_cert()` 生成（文件存在即复用，不重校 SAN）。
- 有效期对照：两者均为 `now - 1d` 到 `now + 3650d`；盘点日 2026-12-25 均在有效期内。

## 7. `persistent-mode\enable_persistent.py` 与 magpie（127.0.0.1:3425）

### 7.1 Magpie 是什么、提供什么

- 盘上事实：外部安装的本地模型网关 `E:\Program Files\magpie\magpie.exe`（PID 10344），监听 `127.0.0.1:3425`（`netstat` 显示 LISTENING 及多条 ESTABLISHED）。
- 由 `config.toml`（默认与 Second profile 相同）可见的接入面：
  - `model_provider = "magpie"`、`openai_base_url = "http://127.0.0.1:3425/backend-api/codex"`；
  - `model_catalog_json = "magpie-models.json"`（相对 `CODEX_HOME` 的模型目录，由 Magpie 生成）；
  - `[model_providers.magpie]`：`base_url = "http://127.0.0.1:3425/v1"`、`experimental_bearer_token = "magpie"`、`http_headers.x-openai-actor-authorization = "magpie"`；
  - `[mcp_servers.magpie]`：`url = "http://127.0.0.1:3425/mcp/magpie/hub/codex"`；
  - 本地调用点使用 `Authorization: Bearer magpie` 访问 `GET /backend-api/codex/models?client_version=0.180.0`（`local_backend.py` L58-69）。

### 7.2 被谁调用、与假后端的关系

- **Codex 客户端**：`model_provider="magpie"` + `openai_base_url` 让模型请求与会话直接走 `127.0.0.1:3425`，不经过 `local_backend.py`。
- **`local_backend.py`**（假后端）：
  - `magpie_request()`（L58-69）：`HTTPConnection('127.0.0.1', 3425, timeout=120)`，默认头 `Authorization: Bearer magpie`；
  -   - `wham_models_doc()`（L451-484，路由 `GET /backend-api/codex/wham/models`，L952-954）与 `models_catalog()`（L493-546，路由 `GET /backend-api/models` 及 `/backend-api/tpp/models`，L1063-1067）调用
    `magpie_request('GET', '/backend-api/codex/models?client_version=0.180.0')` 组装模型列表；
  - `_proxy_magpie()`（L661-682）：把 `chatgpt.com/backend-api/codex/models` 原样反向代理到 Magpie（路由 L715-718，盘点范围内仅此一条使用 `_proxy_magpie`）；上游失败写 `magpie proxy error <repr>` 到 `backend.log` 并返回 502 JSON；
  - `user_settings_doc()`（L423-448）把 `model_picker_reasoning_effort_visibility.enabled` 设为 `['low','medium','high','xhigh','max','ultra','persistent']`，使 webview 不滤掉 persistent 档位。
- **`enable_persistent.py`**：不联网、不起服务；只读 config.toml 指向的 Magpie 模型目录并就地补 `persistent` 档位。
- **两个 launch 脚本**：启动前调用 `enable_persistent.py`，但都不启动 Magpie。

### 7.3 `enable_persistent.py` 做什么

文件：`D:\Program\Codex\persistent-mode\enable_persistent.py`（197 行）。

- 背景（docstring）：Magpie 写 `model_catalog_json`（通常是 `magpie-models.json`）并提供 low/high/max/ultra；Codex 只有在模型条目 `supported_reasoning_levels` 列出 `persistent` 且带 persistent
  指令文本（`persistent_instructions`、`persistent_turn_budget`）时才显示 persistent 开关，Magpie 0.1.5560 不写这些。
- 流程：
  1. `catalog_path(config)`（L96-104）：读 `--config` 指定文件，正则取 `model_catalog_json = "..."`，相对路径按 config 所在目录解析；无该键返回 `None`（退出码 2）。
  2. 文件不存在 → 报 `catalog ... not found (is Codex connected to magpie?)`，退出码 2。
  3. `is_patched(path)`（L150-162）：已补丁则直接返回 0（幂等）；`--check` 只报告变更数。
  4. `find_codex_binary()`（L29-45）：优先 `CODEX_BIN`，否则在 `C:\Program Files\WindowsApps\OpenAI.Codex_*__2p2nqsd0c76g0\app\resources\codex.exe` 中取 mtime 最新。
  5. `persistent_block(binary)`（L74-93）：在 `codex.exe` 字节中定位 `"slug": "gpt-6.3-astra"`，解析其内嵌 models JSON，取该模型的 `model_messages` 与 `supported_reasoning_levels` 的 description。
  6.   6. `patch()`（L107-147）：对目录中每个模型，若 `persistent` 不在档位列表则追加 `{'effort':'persistent','description':...}`；复制整套 `model_messages`，但把 `instructions_template` 置空、`instructions_variables` 置
     `None`（避免 GPT-6 指令覆盖第三方模型身份），保留 `persistent_instructions` 与 `persistent_turn_budget` 原文；写入用 `path + '.tmp'` + `os.replace` 原子替换；不写日志文件，只 stdout/stderr。
- 调用方：`launch-codex.ps1` L10（`--config C:\Users\Administrator\.codex\config.toml`）与 `launch-codex-second.ps1` L15（`--config ...\profiles\Second\codex-home\config.toml`）；注释写明「no extra
  background service」。
- 盘点时观测：默认 `C:\Users\Administrator\.codex\magpie-models.json` 有 4 个模型、0 个含 `persistent`；`D:\Program\Codex\profiles\Second\codex-home\magpie-models.json` 有 5 个模型、5 个含 `persistent`；
  `persistent-mode\magpie-models.persistent.json`（282,621 bytes）在盘，脚本未直接引用它。

## 8. `fake_services.json` 字段与 `local_backend.py` 使用点

- 文件：`D:\Program\Codex\local-init\fake_services.json`（544 bytes，可选配置）；`local_backend.py` 常量 `SERVICES_FILE`（L48）。
- 字段与使用点：

| 字段 | 类型 | 现状值 | 使用点 |
|---|---|---|---|
| `_readme` | string | 配置说明文字 | 无代码读取（`fake_services()` 返回整份 dict，调用方不取该键） |
| `llm` | `{base_url, api_key, model}` | 三项均空 | 盘点范围内无使用点 |
| `transcribe` | `{base_url, api_key, model}` | `base_url`/`api_key` 空，`model: "whisper-1"` | `transcribe_reply()` L588-613；路由 `POST /backend-api/transcribe` L1005-1007 |
| `images` | `{base_url, api_key, model}` | 三项均空 | 盘点范围内无使用点 |
| `search` | `{base_url, api_key, model}` | 三项均空 | 盘点范围内无使用点 |

- `fake_services()`（L577-585）：读 JSON 文件；非 dict 或任何异常 → 返回 `{}`（静默，不报错）。
- `transcribe_reply(content_type, body)`（L588-613）：
  - 取 `fake_services().get('transcribe') or {}`；要求 `base_url`、`api_key` 与请求体均非空才转发；
  - 转发到 `{base_url}/audio/transcriptions`（`base_url` 去尾部 `/`；https 用 `HTTPSConnection` 443、http 用 `HTTPConnection` 80，timeout 120），带 `Authorization: Bearer <api_key>`、透传 `Content-Type`；
  - 上游 200 且响应 JSON 的 `text` 为字符串 → 返回 `{"text": text}`；
  - 未配置、上游非 200 或异常 → 返回 `{"text": ""}`；失败仅写 `backend.log`（`transcribe upstream status <st>` / `transcribe forward error <repr>`）。
- 现状（所有 `base_url`/`api_key` 为空）：`POST /backend-api/transcribe` 一律返回 `{"text": ""}`，不发起外呼；`llm`、`images`、`search` 当前是 JSON 中的保留字段，`local_backend.py` 未消费。

## 9. 盘点观察（只记事实）

- 两个 launch 脚本首行 `$ErrorActionPreference = 'SilentlyContinue'`，启动失败与探测失败不会显式报错。
- `run_backend_supervisor.py` 不在 launch 脚本链内；`launch-codex*.ps1` 直接启动带 monitor 的 `local_backend.py`。
- `ab_server.py` 的 `ensure_cert()` 只看文件是否存在，不重校 SAN/有效期；`local_backend.py` 会重校 SAN 子集。
- 两个 launch 脚本都硬编码 `E:\Python\python.exe`；均不拉起 Magpie，也不调用 `write_fake_auth.py`。
- hosts 只映射 `ab.chatgpt.com`（127.0.0.1）、`chatgpt.com` 与 `auth.openai.com`（127.0.0.2）；`api.openai.com` 等域名未映射。
