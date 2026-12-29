# legacy-backend-inventory · 动态端点与特殊逻辑（§3–§7）

> 现行结论：本文件是路由与响应契约盘点的子篇（细节），收 §3 动态端点细节、§4 特殊逻辑、§5 数据来源汇总、§6 未建模或可疑分支清单、§7 覆盖核对。
> 行号基准：`D:\Program\Codex\local-init\local_backend.py`（2026-12-26 读盘，共 2376 行）。

## 3. 动态端点细节

### 3.1 `/oauth/token` 与 JWT（132–168、1274–1277）

- `make_jwt(a)`：header `{"alg":"RS256","typ":"JWT","kid":"fake-local"}`；
  payload `iss=https://auth.openai.com`、`aud=["https://api.openai.com/v1"]`、`sub=a.user_id`、`iat=now`、`exp=now+365d`、`email=a.email`。
- `https://api.openai.com/auth`：`chatgpt_account_id=a.account_id`、`chatgpt_user_id=a.user_id`、
  `user_id=a.user_id`、`chatgpt_account_user_id=a.account_user_id`、`chatgpt_plan_type=a.plan_type`、
  `chatgpt_account_is_fedramp=false`、`chatgpt_compute_residency='us'`、`chatgpt_account_structure=a.structure`。
- `https://api.openai.com/profile`：`{"email":a.email,"email_verified":true}`。签名段固定 `b64url(b'fake-signature-not-verified')`，不验签。
- `token_response(a)`：`id_token` 与 `access_token` 是同一个 JWT；`refresh_token='fake-local-refresh-token-not-usable'`；
  `expires_in=2592000`（30d，与 JWT `exp` 365d 不一致）；`token_type='Bearer'`；`scope='openid profile email offline_access'`。
- 仅 `POST` + `Host=auth.openai.com` 命中；其他方法或 host 落到 `_not_found` 404。

### 3.2 `/backend-api/accounts/*` 系列（171–304、1292–1307）

- v4/v5（1292）：`accounts` 是 `{account_id: entry}` 嵌套 map；`entry.entitlement` 与 `entry.subscription` 是同一对象（序列化后重复）。
  `subscription` 含 `id/subscription_id='sub-local-pro'`、`plan_type`、`status='active'`、`will_renew=true`、`is_free_plan=false`（恒 false）、
  `subscription_plan='chatgpt'+plan_type`、`billing_currency='USD'`、`expires_at='2027-12-31T00:00:00Z'`、`is_processor_stripe=false`。
  `account` 含 `account_user_role='account-owner'`、`is_zdr=false`、`is_hipaa_compliant_workspace=false`、`account_residency_region=null`、
  `workspace_backend_origin='NO_CONSTRAINT'`、`account_routing_override='NO_CONSTRAINT'`、`enable_account_switching=false`、
  `can_access_with_session=true`、`is_deactivated=false`、`sso_connection_name=null`、`profile_picture_url=null`、`name=a.name`。
- `last_active_subscription`：`subscription_id='sub-local-pro'`、`purchase_origin_platform='chatgpt_web'`、`will_renew=true`、`trial=null`。
  顶层 `default_account_id=a.account_id`、`account_ordering=[a.account_id]`、`user_created_at='2026-01-01T00:00:00Z'`、`entitlements=null`。
- wham（1300）：`accounts` 是扁平数组；`id=a.account_id`；**刻意省略** `account_residency_region`（244–245 注释：host zod schema 不可空）；不含 `is_hipaa_compliant_workspace`。
- optimized（1296）：`account_user` 全静态；`account.id/plan_type/structure` 取 `a`；`features=[]`。
- settings（1304）：`workspace_id=a.account_id`；
  `permissions=['chatgpt.workspace.feature.merged-composer.access','chatgpt.workspace.feature.desktop-app-chat.access']`；
  `beta_settings` 四个 true；路径中的账户 id 不参与响应。

### 3.3 `/backend-api/wham/usage`（310–350、1527–1530）

- `now=int(time.time())`；`plan=str(a.get('plan_type') or '').strip().lower()`。
- `PRO_WEEKLY_ONLY_PLANS=('pro','promax','prolite')`：命中 → `primary_window`=周窗口（`limit_window_seconds=604800`、`reset_after_seconds=604800`、`reset_at=now+604800`）、`secondary_window=null`；
  否则 `primary_window`=5h（`18000`、`reset_at=now+18000`）、`secondary_window`=周窗口。所有 `used_percent=0`。
- 顶层 `user_id=a.user_id`、`account_id=a.account_id`、`plan_type=a.plan_type`（原样回显，不 lower）、`show_unified_usage_in_settings=false`；
  `rate_limit.allowed=true`、`limit_reached=false`；`credits={has_credits:true,unlimited:false,balance:0}`；
  `rate_limit_reset_credits={available_count:0,applicable_available_count:0}`；`additional_rate_limits=[]`。

### 3.4 设置写入类（400–414、417–429、631–667、1326–1386）

- `load_user_settings()`：读 `fake_user_settings.json`，非 dict 或异常 → `{}`。`save_user_settings(d)`：`json.dump(ensure_ascii=False, indent=1)` 写回；异常被吞（413–414）。
- `user_settings_doc(a)` 默认 `settings`：`lockdown_mode_enabled=false`、`instant_answers_enabled=false`、`voice_enabled=false`、`enable_flora_network_access=false`、
  `training_allowed=false`、`amphora_locks={}`、
  `model_picker_reasoning_effort_visibility={enabled:['low','medium','high','xhigh','max','ultra','persistent'],source:'user',uses_defaults:true}`、
  `model_picker_persists_ultra_effort=true`、`response_presentation={'mode':'rich'}`；再把 `stored` 中不以 `_` 开头的键覆盖进 `settings`；
  `response_presentation` 字符串归一化为对象；返回 `{"settings":settings,"flags":{},"beta_settings":{}}`。
- `/backend-api/settings/user`（1326）：`PATCH/PUT/POST` 且 body 是 JSON dict → `st.update(patch)` 后落盘；非法 JSON 或非 dict 忽略；**DELETE 也返回 200 文档**（不删除）。
- `/backend-api/settings/account_user_setting`（1340）：query `feature`、`value` 经 `parse_setting_value`（`None`→None、`'true'`→true、`'false'`→false、`{`/`[` 开头尝试 JSON 解析失败回原串、其余原串）；
  写方法且 `feature` 非空 → `st[feature]=value` 落盘；响应顶层追加 `doc[feature]=value`。无 `feature` 时不写盘、不追加顶层键。
- `/backend-api/settings/daybreak_safety_training`（1357）：写方法时 `st['daybreak_safety_training']=bool(b.get('enabled', False))`（非 dict → False）；
  响应 `{"enabled": bool(st.get('daybreak_safety_training', False))}`。
- `/backend-api/user_granular_consent`（1369）：`consent = st.get('_granular_consent') or {analytics:false,marketing:false,personalization:false}`；
  `POST/PATCH/PUT` 且 body `granular_consent` 为 dict → 合并后存 `st['_granular_consent']`；响应 `{"granular_consent":consent,"is_consent_required":false}`。

### 3.5 模型目录与 Magpie（1024–1119、1288–1291、1531–1534、1756–1760）

- `/backend-api/codex/models`（1288）：`_proxy_magpie(path + '?' + query, body)`；转发 `Content-Type`、`Accept`；
  不转发 `Authorization`（由 `magpie_request` 固定 `Bearer magpie`）；上游状态与 body 原样返回；连接异常 → `log('magpie proxy error %r')` + 502 JSON；超时 120s。
- `wham_models_doc()`（1531）：请求 Magpie `GET /backend-api/codex/models?client_version=0.180.0`；非 200 或 JSON 解析失败 → `{"models":[]}`；
  按 slug 去重；`supported_reasoning_levels` 优先，缺则 `supported_reasoning_efforts`；effort 取 `effort`/`reasoningEffort`/`reasoning_effort`；
  每项 `{effort, description: description or ''}`；模型字段 `slug`、`display_name`（缺省回退 `displayName`/`title`/slug）、`description`、
  `visibility`（缺省 `'list'`）、`priority`（int 否则 i+1）、`default_reasoning_level`（缺省 `'high'`）。
- `models_catalog()`（1756）：同样取 Magpie 原始 models；按 slug 去重并记录 `slugs`；
  effort 经 `_CLOUD_EFFORT`（low→min、medium→standard、high→extended、xhigh→xhigh、max→max、ultra→ultra、none→zero）转云端名，
  标签 `_CLOUD_EFFORT_LABEL`（低/中/高/超高/Max/Ultra/无）；模型字段 `slug`、`title`（display_name/displayName/title/slug）、`description`、
  `is_work_mode_model=true`、`configurable_thinking_effort=true`、`model_lane='thinking'`、`default_thinking_effort`（映射缺省 `'extended'`）、
  `thinking_efforts:[{thinking_effort,full_label,short_label}]`、`max_tokens`（int 否则 128000）、`priority=i+1`、`reasoning_type='reasoning'`、`tags=[]`；
  顶层 `internal_groups=[{group:'work',model_ids:slugs}]`、`default_model_slug=slugs[0] or None`、`categories/picker_groups/versions/slider_settings=[]`。
- `/backend-api/models` 精确匹配；`/backend-api/tpp/models` 允许尾部 `/`（`rstrip('/')`）；`/backend-api/models/` 不匹配，落兜底 `{}`（UNMODELED）。`?merged=true` 不改变响应。

### 3.6 `/backend-api/wham/statsig/bootstrap`（1189–1201、1314–1317）

- 每次请求读 `ab_initialize.json`（`json.loads(bytes.decode('utf-8'))`），覆盖 `doc['user']={userID:a.user_id,customIDs:{account_id:a.account_id},custom:{account_id:a.account_id},email:a.email}`；
  返回 `{"statsigPayload": json.dumps(doc, separators=(',',':'), ensure_ascii=False)}`（二次编码字符串）。文件缺失/损坏 → 抛异常 → 路由 500。

### 3.7 sentinel 与 `f/conversation/prepare`（2175–2196）

- `sentinel/chat-requirements/prepare`：`{"token":"local-sentinel-chat-requirements-token","force_login":false,"proofofwork":{"required":false},"turnstile":{"required":false}}`。
- `sentinel/chat-requirements/finalize`：`{"token":"local-sentinel-chat-requirements-token"}`。
- `sentinel/heartbeat`：`{}`。
- `f/conversation/prepare`：`{"conduit_token":"local-conduit-token"}`。以上均不校验入参，任意方法、任意 body 返回同一静态值。
- **`/backend-api/f/conversation` 本体（发送/流式）未建模**：文件内无分支，落 2266 兜底 200 `{}`；文件内无 SSE/`text/event-stream` 实现（见 §4.4）。

### 3.8 `/backend-api/checkout_pricing_config/configs/{cc}`（356–397、1738–1742）

- `cc = (末段 or '').strip().upper() or 'US'`（不做 URL unquote）。
- `cc in PRICING_CURRENCY_EXPONENTS`（42 种货币码）→ `symbol_code=cc`；`cc in PRICING_EU_COUNTRIES` 或 `cc=='EU'` → `'EUR'`；`cc=='GB'`→`'GBP'`；`cc=='CH'`→`'CHF'`；否则 `'USD'`。
- `minor_unit_exponent = PRICING_CURRENCY_EXPONENTS.get(currency, 2)`（CLP/JPY/VND/KRW 为 0，其余 2）；`amount_per_credit=0.01`；`pricing_rollout_gate=null`；响应回显 `country_code=cc`。

### 3.9 `/backend-api/ps/mcp` 与 `/backend-api/wham/apps`（1122–1147、1502–1511）

- 仅 `POST` 命中；body `json.loads(body.decode('utf-8') or '{}')`；非法 JSON/非 dict/无 `id` 键 → `(204, None)`，响应 204 空体。
- `method` 缺省 `''`；`params` 非 dict 时视为 `{}`。
- `initialize` → `{protocolVersion: params.protocolVersion or '2025-06-18', capabilities:{tools:{}}, serverInfo:{name:'local-fake-mcp',version:'0.1.0'}}`；
  `tools/list`→`{tools:[]}`；`resources/list`→`{resources:[]}`；`prompts/list`→`{prompts:[]}`；其他方法→`{}`（不是 JSON-RPC error）。
- 200 响应体 `{"jsonrpc":"2.0","id":<原 id>,"result":<上述>}`；`id` 为 null 也按请求处理。

### 3.10 `/backend-api/transcribe`（1150–1186、1695–1698）

- 仅 `POST` 命中。读 `fake_services.json` 的 `transcribe.{base_url,api_key}`；三者（base、key、body）均非空才转发。
- 目标 `{base_url}/audio/transcriptions`；scheme 为 https 用 `HTTPSConnection`（默认证书校验），否则 `HTTPConnection`；超时 120s；
  头 `Authorization: Bearer <api_key>`、`Content-Type` 取请求头或 `application/octet-stream`、`Content-Length`。
- 上游 200 且 JSON 为 dict 且 `text` 为 str → `{"text": text}`；其他情况（非 200、解析失败、异常、未配置、空 body）→ `{"text": ""}`；非 200 记日志 `transcribe upstream status %s`，异常记 `transcribe forward error %r`。

### 3.11 `/api/auth/session` 与 `/api/auth/*`（2258–2265）

- 2258 `startswith /api/auth/`：任意方法 200；2261 子分支 `/api/auth/session` → `{"sessionToken":"local-session","user":{"id":a.user_id,"email":a.get('email'),"name":a.get('name')}}`；
  其余（如 `/api/auth/link-session`）→ `{}`。不检查 Host、Cookie、Authorization。

### 3.12 `/backend-api/aura/identity`（2250–2257）

- 返回 `{"object":"user","id":a.user_id,"email":a.get('email'),"name":a.get('name'),"siwc_partner_origins":[]}`；无论 query 是否带 `include_siwc_partner_origins=true` 都返回数组 `[]`；`id` 直接索引 `a.user_id`。

## 4. 特殊逻辑

### 4.1 请求生命周期、Host、路径与 body

- `_route()`（1257–2290）：取 `host`（1258）→ `urlsplit(self.path)` 取 `path`（1259–1260）→ 仅 POST/PUT/PATCH/DELETE 调 `_read_body()`（1261）→
  `load_account()`（1262–1266）→ `status=404`（1267）→ `try`（1268）→ `a is None` 返回 500（1269–1272）→ 顺序匹配分支 → 兜底 → `except` → `finally` 日志。
- Host 校验只存在于 1274/1278/1282：`host == 'auth.openai.com'`（去端口、小写）。其余全部按 path 匹配，Host 可为任意值（含缺失、`api.openai.com`、`chatgpt.com`、IP 等）。
- `_read_body()`（1210–1217）：`Content-Length` 解析失败或 `<=0` → `b''`；否则读 `min(n, 4*1024*1024)`；不支持 chunked；超过 4 MiB 的剩余字节不读（keep-alive 下可能污染下一请求）；GET/HEAD 不读 body（1261）。
- 无任何鉴权/签名/Cookie 校验；JWT 签名是假串；不读 `Authorization`（仅 Magpie 与 transcribe 上游使用）。

### 4.2 响应辅助与 HEAD

- `_json(status, obj, extra_headers)`（1219–1229）：紧凑 JSON UTF-8、`Content-Type: application/json`、`Content-Length`、`Cache-Control: no-store`、可选 extra headers；`HEAD` 时只发头不发 body。
- `_not_found(host, path)`（1231–1232）：404 + `{"error":{"message":"local fake backend: no route for "+path,"type":"invalid_request_error","code":"not_found"}}`。
- 204 分支（1502–1511/1512–1517/2272–2278）与 `do_OPTIONS`（2310–2314）手写响应：只发 `Content-Length: 0`，无 `Content-Type`、无 `Cache-Control`。
- `HEAD` 走 `do_HEAD` → `_route()`，匹配逻辑同 GET（`self.command=='HEAD'` 不算写方法），`_json` 与 `_proxy_magpie` 均跳过 body。

### 4.3 `magpie_request` 与 `_proxy_magpie`

- `magpie_request(method, path, headers=None, body=None, timeout=120)`（62–73）：`http.client.HTTPConnection('127.0.0.1', 3425, timeout=120)`（明文 HTTP，非 HTTPS）；
  固定 `Authorization: Bearer magpie`，再用传入 headers 覆盖；返回 `(status, dict(headers), data)`；`finally: conn.close()`。
- `_proxy_magpie(path_with_query, body=b'')`（1234–1255）：仅转发请求头 `Content-Type`、`Accept`；body 非空才传；
  回写上游 status、`Content-Type`（缺省 `application/json`）、`Content-Length`；不写 `Cache-Control`；异常 → `log('magpie proxy error %r')` + 502 JSON；返回 status。
- 调用点：1288（`/backend-api/codex/models`，透传 query 与 body）；1028（`wham_models_doc`）；1073（`models_catalog`）。后两处固定 `GET /backend-api/codex/models?client_version=0.180.0`。

### 4.4 SSE

- **未实现**：全文件无 `text/event-stream`、无流式写入、无 `Transfer-Encoding: chunked`、无 SSE 事件格式（只读检索 `event-stream`/`SSE` 命中 0）。
- 聊天发送链只在 2172–2174 注释与 2191 出现 `f/conversation/prepare`；`/backend-api/f/conversation` 无分支，落 2266 兜底 200 `{}`。Rust 重写需决定是否实现流式或显式 404。

### 4.5 `/backend-api/*` 兜底与 `UNMODELED`

- 2266–2271：任何未被前面分支命中的 `/backend-api/...` 一律 HTTP 200 + `{}`；`status` 变量设为字符串 `'200 UNMODELED'`，`finally` 日志输出 `-> 200 UNMODELED`；可用 `grep UNMODELED backend.log` 发现未建模请求。
- 设计不变量（1488–1492 注释）：`/backend-api/*` 一律 200 或语义 204，绝不 404/401；数组型 schema 必须显式给 `[]` 或完整结构（注释 1491–1492、1535、1761）。
- 例外：`/backend-api/codex/models` 代理透传 Magpie 上游状态（可为 4xx/5xx）；`/backend-api/` 之外的路径走 404。

### 4.6 `/ces/*`

- 2272–2278：`startswith /ces/` 任意方法 → 204 空体；注释用途为 Statsig 遥测（`/ces/v1/rgstr`、`/ces/statsc/flush`）。
  无 `Content-Type`、无 body、无日志标记。注意 `load_account()` 在路由前执行（1262–1266），账户文件不可读时 `/ces/*` 也返回 500（1269–1272）。

### 4.7 OPTIONS

- `do_OPTIONS`（2310–2314）：先 `_read_body()`，再 204 + `Content-Length: 0`；不进入 `_route()`、不校验 Host/path、不写日志、不发任何 `Access-Control-*` 或 `Allow` 头。即使未知路径也 204。

### 4.8 日志格式、轮转与 status 取值

- `log(msg)`（76–83）：文件 `backend.log`（UTF-8 追加）；行格式 `YYYY-MM-DD HH:MM:SS <msg>\n`；写前若现有文件 `> 2*1024*1024` 字节（2 MiB）则 `os.replace(LOG, LOG + '.1')`（只保留 1 个备份，覆盖旧 `.1`）；任何异常静默 `pass`；无锁（多线程下轮转/写入有竞争）。
- `log_message`（1207–1208）被覆写为 `pass`，标准库访问日志关闭。
- `finally` 访问日志（2286–2290）：`'%s %s%s -> %s' % (self.command, (host + ' ') if host else '', self.path[:300], status)`，例如 `POST chatgpt.com /backend-api/... -> 200`；path 截断 300 字符。
- `status` 取值：初始 404；分支通常先 `status=200` 再 `_json`；204 分支 `status=204`；兜底 `'200 UNMODELED'`；代理成功为上游 status、失败 502；`a is None` 为 500；404 保持 404。
  异常分支只 `log('handler error %r')` 并尝试回 500，**若异常发生在 `status=200` 之后（如 `_json(200, fn(a))` 的 `fn` 抛错），日志仍记 `-> 200` 而实际响应为 500**。
- 其他日志点：`account load error: %r`（1265）、`cert generated`（120）、`listening 127.0.0.2:443`（2362）、`transcribe upstream status %s`（1183）、
  `transcribe forward error %r`（1185）、`magpie proxy error %r`（1250）、`codex not detected within 180s, shutting down`（2334）、
  `codex detected, monitoring`（2337）、`codex closed, shutting down`（2346）、`fatal: <repr>`（2375）。

### 4.9 `monitor_codex`

- 启动条件（2363–2364）：`'--no-monitor' not in sys.argv` 时以 daemon 线程启动 `monitor_codex(httpd)`。
- `is_codex_running()`（2317–2322）：`subprocess.check_output(['tasklist','/FI','IMAGENAME eq ChatGPT.exe'], creationflags=0x08000000)`，
  `decode('gbk', errors='ignore')`，判断 `'ChatGPT.exe' in out`；任何异常 → `False`。
- 首段（2326–2336）：最多等 180s，每 2s 探测；超时未见到 → 记日志并 `httpd.shutdown()`。
- 次段（2337–2348）：见到后每 3s 探测；连续 3 次未见（`gone>=3`，约 9s）→ 记日志并 `httpd.shutdown()`；见到一次即清零。
- Windows 专属（`tasklist` / `creationflags`）；非 Windows 上恒 `False`，180s 后自动退出。

### 4.10 `ensure_cert`

- `ensure_cert()`（86–120）：若 `backend.crt` 与 `backend.key` 均存在且证书可解析、SAN 包含 56 行全部名称 → 直接返回（不校验有效期/CN/签发者）。
- 否则用 `ca.key`/`ca.crt` 签发新证书：RSA 2048、CN=`chatgpt.com`、随机 serial、有效期 `now-1d` 至 `now+3650d`、SAN 列表、EKU `SERVER_AUTH`、SHA256 签名；私钥写 PEM（`TraditionalOpenSSL`，无加密），证书写 PEM；记 `cert generated`。
- 证书解析/读取异常被吞后走重新签发；CA 文件缺失则异常冒泡到 `__main__`，记 `fatal` 并 `sys.exit(1)`。

### 4.11 Server、TLS 与异常

- `Server(ThreadingHTTPServer)`（2351–2353）：`daemon_threads=True`、`allow_reuse_address=True`。
- `main()`（2356–2368）：`ensure_cert()` → `Server(('127.0.0.2', 443), H)` → `SSLContext(PROTOCOL_TLS_SERVER)` 加载 `backend.crt`/`backend.key` →
  `wrap_socket(server_side=True)` → 日志 → 可选 monitor → `serve_forever()`；`KeyboardInterrupt` 吞掉正常退出。
- 路由异常（2280–2285）：记 `handler error %r`，尝试 `_json(500, ...)`，二次异常吞掉。
- 账户加载异常（1262–1266）：记 `account load error: %r`，`a=None`，随后统一 500 `local_config`。

### 4.12 账户加载与持久化

- `load_account()`（123–125）无缓存，每请求重读 `fake_account.json`；直接索引键 `user_id`、`account_id`、`account_user_id`、`plan_type`、`structure`、`email`、`name`（各路由按需）；缺失键会抛 `KeyError` → 500。
- 会被写入的数据文件：`fake_user_settings.json`（`/backend-api/settings/user`、`account_user_setting`、`daybreak_safety_training`、`user_granular_consent`）、
  `fake_personalization.json`、`fake_cloud_prefs.json`、`fake_notifications.json`、`fake_plugins.json`（后四者经 `atomic_write_json` 原子写）；
  `fake_user_settings.json` 写入仍非原子、无锁、异常静默；后四者经 `atomic_write_json`（临时文件+fsync+os.replace，失败记日志）写入；`_` 前缀键不返回在 `settings` 中（但 `_granular_consent` 依赖此约定）。

## 5. 数据来源汇总

| 来源 | 读/写方 | 关键键/用途 | 行号 |
|---|---|---|---|
| `fake_account.json` | `load_account()`；全部使用 `a` 的端点 | 必读键：`user_id`、`account_id`、`account_user_id`、`plan_type`、`structure`、`email`、`name`；`/me`、`/profiles/me`、`billing_info`、`aura/identity`、`/api/auth/session` 对 `email`/`name` 用 `.get` | 45、123–125、1262–1266 |
| `ab_initialize.json` | `statsig_bootstrap()` | Statsig initialize 快照，注入 `user` 后二次编码进 `statsigPayload` | 46、1189–1201 |
| `fake_user_settings.json` | `load_user_settings()` / `save_user_settings()` | 设置持久化；`_` 前缀键隐藏（`_granular_consent` 例外用途） | 47、400–414 |
| `fake_services.json` | `fake_services()` → `transcribe_reply()` | 可选 `transcribe.{base_url,api_key}`，缺省返回 `{"text":""}` | 48、1150–1186 |
| `fake_personalization.json` | `load_personalization()` / `save_personalization()` | `user_system_messages` 文档持久化；缺省/损坏回落默认；`patch_user_system_messages` 写回 | 48、511–546、577–628 |
| `fake_cloud_prefs.json` | `load_cloud_prefs()` / `patch_cloud_prefs()` | `/backend-api/wham/settings/user` 扁平偏好（custom_instructions、communication_guide 等） | 49、700–735 |
| `fake_notifications.json` | `load_notifications()` / `patch_notifications()` | `/backend-api/notifications/settings` 分类/选项与 page_slack | 50、769–841 |
| `fake_plugins.json` | `load_plugins_state()` / `save_plugins_state()` | 写作风格插件 installed/enabled/installed_at 状态 | 51、891–911 |
| `ca.key` / `ca.crt` | `ensure_cert()` | 签发 `backend.crt`/`backend.key` 的本地 CA | 41–44、97–120 |
| `backend.crt` / `backend.key` | `ensure_cert()`、`main()` | TLS 服务端证书/私钥；SAN 校验复用 | 43–44、87–120、2360 |
| `backend.log` | `log()` | 访问日志与事件日志；2 MiB 轮转到 `.1` | 53、76–83 |
| Magpie `127.0.0.1:3425` | `_proxy_magpie()`、`models_catalog()`、`wham_models_doc()` | `/backend-api/codex/models`（代理透传；目录拉取带 `client_version=0.180.0`） | 58–59、62–73、1028、1073、1234–1255 |
| `fake_services.json.transcribe` 上游 | `transcribe_reply()` | `POST {base_url}/audio/transcriptions` | 1161–1186 |
| 请求本身 | 各分支 | `Host`、`path`、query（`feature`/`value`/`balance_unit`）、body（设置类 PATCH、conversations PATCH、JSON-RPC、transcribe）、`Content-Type` | 1258–1261 等 |

## 6. 未建模（unmodeled）或可疑分支清单

| 编号 | 行号 | 类型 | 现象与影响 | Rust 迁移关注点 |
|---|---|---|---|---|
| U1 | 2172–2174、2266 | unmodeled | `/backend-api/f/conversation`（聊天发送/流式）无分支，落兜底 200 `{}`；全文件无 SSE | 决定是否实现流式；按项目 AGENTS 未建模默认 404 + `unmodeled_route`，不要静默 200 `{}`；Rust 现状：仍无 `/backend-api/f/conversation` 分支，走 `[unmodeled]`（默认 404 + `unmodeled_route`） |
| U2 | 2266–2271 | 差异 | 兜底 200 `{}` + 日志 `200 UNMODELED`，与项目“未建模默认 404 + 显式错误体 + `unmodeled_route` 日志”相反 | 用 `config/codexs.toml` 的 `[unmodeled]` 开关兼容；数组型 schema 不能给 `{}`；Rust 已解决：`[unmodeled]` 支持 `error`（默认 404 + `codexs.unmodeled_route`）与 `empty`（200 `{}` + `x-codexs-unmodeled:1`），均记 `unmodeled_route`（`router.rs::handle_unmodeled`） |
| U3 | 1258、1274–1286 | 可疑 | 除 3 个 auth 分支外完全不校验 Host；SAN 却含 `api.openai.com`、`*.openai.com`、`*.chatgpt.com`、`chat.openai.com` | 明确 host 白名单策略（chatgpt.com / auth.openai.com）与缺失 Host 行为；Rust 已按 `RouteDef.host` 匹配（auth 路由显式 `host=auth.openai.com`，其余缺省任意） |
| U4 | 1288–1291、1234–1255 | 可疑 | `/backend-api/codex/models` 透传上游状态（可 4xx/5xx），打破“backend-api 一律 200/204”；无 `Cache-Control`；任意 method 与 body 透传 | 定义上游失败映射（502/503）、超时、头过滤与缓存头；Rust 现状：`magpie_proxy` 仍透传上游状态/体，连接异常 502 `codexs.handler_error`、缺 `magpie` 块 500 |
| U5 | 1028–1034、1073–1079、1531–1534、1756–1760 | 可疑 | Magpie 非 200/解析失败静默退化为空 models；连接异常未捕获，`wham_models_doc`/`models_catalog` 抛错 → 500（但日志记 200） | 显式降级/错误可见；区分“上游不可达”与“空目录”；Rust 已改：`magpie_config`/`fetch_magpie_models` 对缺块/空地址/非 200/解析失败显式 500/502 `codexs.handler_error`，不再静默空目录 |
| U6 | 1274–1276、1314–1316、1527–1529、1531–1533、1756–1759、2250–2256 等 | 可疑 | 多数分支先 `status=200` 再调用可能抛错的 payload 函数，异常时响应 500 但日志记 `-> 200` | 日志状态以实际发送状态为准；先构建 payload 再定 status；Rust 已解决：`router.rs` 按 handler 实际返回 status 记 `request`/`handler_error` |
| U7 | 1189–1201、1314–1317 | 可疑 | `ab_initialize.json` 缺失/损坏无 try，500；响应是二次编码字符串 | 启动期校验快照；明确 500 错误体与日志；Rust 已解决：启动/`/reload` 由 `RuntimeData::load` 校验 statsig JSON，缺失/损坏启动失败，重载失败保留旧快照并记 `auto_reload_failed`；仍二次编码 `statsigPayload` |
| U8 | 1210–1217、1261 | 可疑 | `_read_body` 4 MiB 上限不排空剩余字节（keep-alive 错位）；GET/HEAD 不读 body；不支持 chunked | 统一限制并消费/关闭连接；明确 413；Rust 已解决：`serve_https` 用 `Limited::new(body, MAX_BODY_BYTES=4MiB)`（hyper 支持 chunked），超限 413 `codexs.handler_error` |
| U9 | 1328–1336、1359–1365、1373–1383、1400–1414、417–429 | 可疑 | 非法 JSON 静默当 `{}`；`daybreak` 的 `bool("false")` 为 true、非 dict 写方法会覆盖为 false；`parse_setting_value` 只认小写精确 `true`/`false` | 明确 400 或严格解析；避免静默破坏已有设置；Rust 已改：请求体 UTF-8 失败回退 GBK，均失败 400 `codexs.handler_error`；非法 JSON 仍按空补丁 |
| U10 | 409–414、655–657、1326–1386 | 可疑 | 任意键（含 `_` 前缀）可写入；`_` 前缀对 GET 隐藏；写失败被吞；无锁导致并发丢更新；写入非原子 | 原子写、错误可见、键白名单/校验、并发串行化；Rust 已解决：`handlers_personalization::update` 进程级 `SETTINGS_WRITE_LOCK` + `CodexsError::write_atomic`，其余状态文件同样原子写并串行；写失败 500 |
| U11 | 1304、1792、2098、2102、2112、2165 | 可疑 | 路径中的账户 id / 资源 id 多被忽略（`workspace_id` 恒为 `a.account_id`；`pets/adopt` 忽略 id） | 明确是单账户模拟还是按 id 校验 |
| U12 | 1304、1436、1518、1889、1972、1995、2030、2112、2137 | 可疑 | 匹配顺序与宽泛 startswith/substring/count 导致重叠：非 POST `/ps/plugins/batch` 命中 1972 通用插件；`/accounts/*/settings` 吞掉更具体路径；`/share/*` 任意方法 200；`remote/control*` 前缀过宽 | 路由按最长/最具体优先或精确表；迁移前逐条对照 |
| U13 | 1756 | 可疑 | `/backend-api/models` 精确匹配而 `/backend-api/models/` 落兜底 `{}`；`tpp/models/` 却允许尾斜杠 | 统一尾斜杠归一化 |
| U14 | 1738、1875 | 可疑 | pricing `cc` 与 reconcile `opid` 未 unquote（其它 path 参数多 unquote）；空 cc 回退 `US` | 统一 URL 解码与空段处理 |
| U15 | 2175–2196 | 可疑 | sentinel/prepare 返回固定 token，不校验 body/头；finalize 与 prepare 同 token；heartbeat `{}` | 明确是否仅需形状，token 是否需随机/校验 |
| U16 | 1161–1186、1695–1698 | 可疑 | transcribe 上游 HTTPS 默认校验证书；失败/非 200/解析错均静默返回 `{"text":""}`；仅日志区分 | 显式错误或降级标志；证书策略；Rust 现状：`transcribe` 未配置/空 body → 200 `{"text":""}`，上游失败/非 200/解析/缺 text → 502 `codexs.handler_error`；上游 TLS 由 `crates/codexs-server/src/main.rs` 的 `tls_connector`（L668–717）用 rustls + webpki 根 + 可选 `CODEXS_UPSTREAM_CA_BUNDLE` 校验证书，已不再用 `AcceptAnyServerCert` 关闭校验（另一子代理完成） |
| U17 | 313–350、1527–1529 | 可疑 | `wham/usage` 的 `reset_at` 基于当前时间；`plan_type` 原样回显但比较时 lower；`is_free_plan=false` 恒 false；`has_credits=true` 且 `balance=0` | 决定是否保留静态/时间相关字段；档位映射表 |
| U18 | 1122–1147、1502–1511 | 可疑 | 非法 JSON/无 id 一律 204（静默丢弃）；未知 method 返回 200 `result:{}` 而非 `-32601`；`id:null` 仍回 200 | 按 JSON-RPC 2.0 返回错误码或保持兼容 |
| U19 | 1340–1356 | 可疑 | `account_user_setting` 任意 `feature` 可写；`_` 前缀键落盘但 GET 隐藏；`value` 缺失存 null；非写方法也回显顶层键 | 键白名单与类型约束；确认顶层回显是否必需 |
| U20 | 1282、1274、1278 | 可疑 | `auth.openai.com /api/accounts` 无 method 约束；`/oauth/token`、`/oauth/revoke` 非 POST 落 404 | 明确 method 矩阵 |
| U21 | 2272–2278、1269–1272 | 可疑 | `/ces/*` 任意方法 204；但账户文件不可读时先 500，遥测端点也受影响 | 遥测/健康端点是否应免账户加载 |
| U22 | 2258–2265 | 可疑 | `/api/auth/*` 任意子路径 200 `{}`；无鉴权；sessionToken 固定 | 确认宿主 webview 只校验可解析/ok |
| U23 | 1219–1229、1234–1255、2310–2314 | 差异 | `_proxy_magpie`、204、OPTIONS 不带 `Cache-Control: no-store`；OPTIONS 无 CORS/Allow 头 | 统一响应头策略；确认 webview 是否跨源 |
| U24 | 2310–2314 | 可疑 | OPTIONS 不进路由、不写日志、读 body 后固定 204 | 日志覆盖与预检策略；Rust 已解决：`handle_chatgpt` 先处理 OPTIONS，回 204 空体并记 `event=request`（status 204、route_id null） |
| U25 | 2317–2348 | 平台相关 | `monitor_codex` 依赖 Windows `tasklist`；异常 → False；180s 未见或连续 3 次消失即 `httpd.shutdown()` | 非 Windows 等价实现或配置开关；退出条件显式化；Rust 已改变：不启动 `monitor_codex`，生命周期由 Ctrl-C 或 admin `/shutdown`（`codexs server stop`）显式控制；`tasklist` 仅 `codexs-ctl` 用于按 pid 检查/终止 |
| U26 | 86–120 | 可疑 | `ensure_cert` 只校验 SAN 超集，不校验有效期/CN/签发者；私钥无加密；CN 恒 `chatgpt.com` | 证书校验项与密钥保护；过期轮换 |
| U27 | 76–83、2286–2290 | 可疑 | `log()` 静默吞异常；无锁轮转；单备份 `.1`；异常后状态可能记错；path 截断 300 | 结构化日志、原子轮转、错误可见；Rust 已改：`LogSink` 写 JSONL + 控制台人类行，`Mutex<File>` 串行写、失败 `eprintln` 可见；无 2MiB 自动轮转（需外部清理） |
| U28 | 1262–1266、1269–1272 | 可疑 | 每请求重读账户文件；缺失任一直接索引键 → 500；账户问题导致所有路径（含 `/ces/*`、`/api/auth/*`）不可用 | 启动期加载/校验，或按路由声明所需键；Rust 已解决：`RuntimeData::load` 启动/重载时一次性加载并校验 account，失败启动失败或保留旧快照；不再每请求重读 |
| U29 | 171–232 | 可疑 | v4 响应硬编码日期 `2027-12-31`、`2026-01-01` 与 `sub-local-pro`；`is_free_plan=false` 恒定；`entitlement` 与 `subscription` 重复 | 数据外置到 `data/`/`config/`；明确是否需要重复字段；Rust 现状：`handlers.rs::accounts_check_v4` 仍硬编码 `sub-local-pro`/`2027-12-31`/`2026-01-01` |
| U30 | 1905、1901、1556、1843、2197–2206 | 可疑 | 多个端点按 method 返回不同形状（如 GET/HEAD vs 其它、DELETE vs 其它、GET vs 非 GET）；未列出方法易被误实现 | 在路由表中逐 method 显式建模，不按“任意”处理；Rust 已按 `routes.toml` 拆 method（如 `composer_items_get`/`composer_items_other`） |

## 7. 覆盖核对

- 覆盖范围：`D:\Program\Codex\local-init\local_backend.py` 第 1274–2272 行；顶层 `if path` 分支 180 个，
  另有 6 个嵌套 path 分支（1591、1595、1649、1653、1657、2261），前置 `if a is None`（1269–1272），
  路由外终态 `_not_found`（2279）、异常 500（2280–2285）、`do_OPTIONS`（2310–2314）。
- 提取命令（只读）：

```text
PYTHONIOENCODING=utf-8 "C:/Users/Administrator/AppData/Local/Programs/Python/Python312/python.exe" -c "import re,pathlib; ls=pathlib.Path(r'D:\Program\Codex\local-init\local_backend.py').read_text(encoding='utf-8').splitlines(); xs=[i for i,l in enumerate(ls,1) if 1274<=i<=2272 and re.match(r'^ {12}if ',l) and 'path' in l]; print(len(xs), xs[0], xs[-1])"
```
- 输出：`180 1274 2272`；与第 2 节 180 条顶层 `if path` 行号逐一对应（6 个嵌套 path 分支另见 §2.3/§2.4/§2.6）。
- 未验证项：未启动服务、未发请求、未验证 Magpie/transcribe 上游实际响应；结论全部来自静态阅读（逆向结论状态：`confirmed` 仅限源码文本，运行时行为 `unverified`）。
