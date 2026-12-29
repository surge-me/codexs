# legacy-backend-inventory · local_backend.py 路由与响应契约盘点（路由页）

> 现行结论：本页是拆分后的路由页；`D:\Program\Codex\local-init\local_backend.py`（2376 行 / 180 分支）的盘点正文已按主题拆成两篇子篇。
> 行号基准：`D:\Program\Codex\local-init\local_backend.py`（2026-12-26 读盘，共 2376 行 / 180 分支）。

## 子篇

| 子篇 | 内容 | 适用场景 |
|---|---|---|
| `legacy-backend-inventory-routes.md` | §0 读法与口径、§1 全局常量与入口、§2 路由总表（2.1–2.7，逐分支） | 查某个 path 的旧行为；实现 routes.toml 时逐条对照 |
| `legacy-backend-inventory-details.md` | §3 动态端点细节、§4 特殊逻辑、§5 数据来源汇总、§6 未建模或可疑分支、§7 覆盖核对 | 实现动态 handler；排查特殊逻辑 |

## 锚映射表

| 老路径 | 新路径 |
|---|---|
| `docs/specs/legacy-backend-inventory.md` §0–§2 | `docs/specs/legacy-backend-inventory-routes.md` |
| `docs/specs/legacy-backend-inventory.md` §3–§7 | `docs/specs/legacy-backend-inventory-details.md` |
