# specs

规格与协议：格式、字段、错误码。

> 本目录新增文件后，`docs/INDEX.md` 只做到目录级路由，不必逐篇列。

- Skydive 协议（skydive-v1）与可行性、Skydive 功能页设计：`docs/specs/skydive-protocol.md`
  （命令 schema 子篇 `docs/specs/skydive-protocol-commands.md`；freefall 2026-12 子篇 `docs/specs/skydive-protocol-freefall.md`；证据在 `docs/evidence/skydive/`）。
- Skydive 原生后端（233 轮已落地）：配置、信令、WebRTC/媒体、事件会话、模型映射与未验证边界：
  `docs/specs/skydive-native-backend.md`。
- 实验性功能页（Codexs 自带增强：全模型持续模式、全档位解锁、关闭自动压缩、持续模式守护、强制显示全部思考档位）：
  `docs/specs/experimental-features.md`。
- 假后端缺口补齐清单（2026-12-26：schema 违约、路由与空占位、旧后端差异）：`docs/specs/fake-backend-gap-closure.md`。
- 增强设置（个性化增强：把设置页个性化字段翻译为指令写入 `codex_home/AGENTS.md` 托管块；字段映射、同步触发点、状态文件、CLI/admin 接口）：
  `docs/specs/enhanced-settings.md`。
- 双模式路由规格（local 现状 / official 官方透传：mode marker 与锁、双 `CODEX_HOME` profile、拦截清单与身份簇硬清单、上游 CONNECT、透传与错误、脱敏、审计、分期）：
  `docs/specs/dual-mode-routing.md`。
