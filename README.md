<div align="center">

# Codexs

### 不登录，也能把 Codex 桌面端跑起来。登录了，还能比原来更强。

[![Windows x64](https://img.shields.io/badge/Windows-x64-0078D6?logo=windows11&logoColor=white)](#下载)
[![Rust 2024](https://img.shields.io/badge/Rust-2024-DEA584?logo=rust&logoColor=black)](Cargo.toml)
[![Version](https://img.shields.io/badge/version-0.1.0-blue)](#项目状态)
[![License: MIT](https://img.shields.io/badge/license-MIT-green.svg)](LICENSE)

[下载 Windows 版](#下载) · [30 秒看它能做什么](#30-秒看它能做什么) · [为什么会有这个项目](#为什么会有这个项目) · [工作原理](#工作原理) · [安全边界](#安全与边界) · [English](README.en.md)

<br>

<img src="assets/overview.png" width="920" alt="Codexs 控制台概览页：本地服务运行状态、已识别接口数量、当前账号与服务操作。">

</div>

---

## 30 秒看它能做什么

> 没有 Codex 账号，也想使用 Codex？
> 有账号，但被灰度挡在门外，想要那些看不见的开关、全部思考档位、持续模式？
> 想让 Skydive 这类“特殊 AI 服务”换上你自己的模型？

Codexs 是 Codex 桌面端的**本地控制面**：它在本机接管桌面端的账号、设置、功能开关与各类模型接口，并提供一个桌面控制台和一套命令行工具。你不需要登录官方账号就能把桌面端完整跑起来；有账号的人也能在本地模式与官方模式之间一键切换，把增强能力叠加到自己的工作流里。

### ① 没有账号，照样打开就能用

本地模式由本机应答桌面端的账号、套餐、设置与开关请求，**不向官方发送任何连接**。生成一个本地账号、写入登录文件、把对话模型指向你自己的 OpenAI 兼容接口（本机网关、第三方服务都行）——Codex 桌面端就按你给的身份跑起来了。

> [!NOTE]
> Codexs 不提供模型算力。本地模式下，对话模型由你配置的 OpenAI 兼容接口提供；没有接口时，可切换到官方模式使用真实账号。

### ② 被灰度藏起来的开关，全部摆到台面上

桌面端里有一千四百多个功能开关和大量“看不见”的设置，平时只能靠灰度决定你能不能用。Codexs 把它们全部可视化：

- **1400+ 官方功能开关**：34 条具名功能带中文说明一键切换，其余编号开关可搜索；
- **全部思考档位**：low / medium / high / xhigh / max / ultra / persistent 七档全部显示，不再被账号或灰度隐藏；
- **全模型持续模式**：为模型目录里的每个模型注入持续档位与指令模板，长任务不再中途“停下问你”；
- **关闭自动压缩**：长对话不频繁压缩，配合「压缩续接」使用；
- **持续模式守护**：设置被上游重写时每 10 秒自动补回，关闭开关时按原值精确还原。

### ③ Skydive 换个大脑，也能给你用

Skydive 是 Codex 的电脑操控助手，但默认只能用它指定的服务。Codexs 的原生后端直接在本机接住 Skydive 的实时通道：**用任意 OpenAI 兼容模型**当它的“大脑”和“眼睛”，支持语音输入、屏幕文字回复、两层 Planner 规划和 Guardian 动作审查。没有官方 Skydive 权限的人，用本地模式加自己的模型也能跑起来；有账号的人可以直接给自己的 Skydive 换模型。

### ④ 不只 Skydive：每一类 AI 服务都能换成你的接口

输入框预测、图像生成与编辑、语音转写、实时语音、流式听写、模型列表——每一项都可以单独指向你自己的 OpenAI 兼容接口，也可以单独切回 Codex 原生。主模型用官方、预测用第三方、画图用另一家，随意混搭。

### ⑤ 有账号的人：本地与官方一键切换

本地模式与官方模式各用独立的 `CODEX_HOME`、登录文件和会话目录，真实令牌永不复制、不写日志、不发给任何上游。想用官方时就切回去，想用增强时就切过来；官方模式下也可以按拦截清单选择性保留本地增强。

### ⑥ 让模型记得你，压缩后也不失忆

**个性化增强**把设置页里的性格、语气、称呼、背景和自定义指令翻译成风格指令，写进全局 `AGENTS.md`，每个会话自动生效。**压缩续接**要求压缩摘要记录「接续状态」，压缩后直接从断点继续，不再重做已完成的事、不再重复回复旧消息。

---

## 为什么会有这个项目

Codex 桌面端很多能力被藏在灰度开关、实验性配置和固定后端后面：没有账号的人进不来，有账号的人也只能用到“被分配到”的那一部分。想把其中任何一项改成本地行为，过去要同时维护几份脚本、JSON、证书、hosts 和模型目录。

Codexs 把这些环节收进同一个本地控制面：同一个配置模型、同一个服务生命周期、同一个桌面界面、同一套写前备份。

---

## 界面

<p align="center">
  <img src="assets/models.png" width="920" alt="Codexs 模型与接口页：默认模型、模型提供方，以及语音、听写、预测、图像等各类服务的接口配置。">
  <br>
  <sub><strong>模型与接口</strong> —— 主模型、提供方和每一类 AI 服务的接口都在同一页。</sub>
</p>

<table>
  <tr>
    <td width="50%">
      <img src="assets/diagnostics.png" alt="Codexs 服务与诊断页：九项体检逐项显示结果。">
      <br>
      <sub><strong>服务与诊断</strong> —— 九项体检，异常项一键修复。</sub>
    </td>
    <td width="50%">
      <img src="assets/overview.png" alt="Codexs 概览页：本地服务、路由数量、账号与管理地址。">
      <br>
      <sub><strong>本地概览</strong> —— 服务状态、路由、账号一眼可见。</sub>
    </td>
  </tr>
</table>

更多页面：运行模式 · Skydive · 官方功能开关 · 实验性功能 · 个性化增强 · 压缩续接 · 账号偏好 · 客户端配置 · 运行日志。侧栏 `Ctrl+K` 可直接搜索任何设置或操作。

---

## 工作原理

```mermaid
flowchart LR
    A[Codex Desktop] -->|HTTPS / WebSocket| B[codexs-server<br/>本地模式]
    A -.->|官方模式| O[OpenAI]
    B -->|OpenAI 兼容 API| C[你自己的模型服务]
    B -->|Skydive 原生后端| C
    D[codexs-ui<br/>桌面控制台] -->|Admin API| B
    E[codexs CLI] -->|Admin API| B
    B --> F[(config / data / logs)]
```

| 组件 | 作用 |
|---|---|
| `codexs-server` | 本地 HTTPS 后端：路由、静态与动态响应、管理 API、结构化日志、各类模型接口适配 |
| `codexs-ui` | 桌面控制台：服务管理、账号与模式切换、开关与接口配置、体检修复、托盘与小窗 |
| `codexs` | 命令行：服务生命周期、账号、证书、hosts、开关、配置档案、旧线程迁移 |
| `codexs-core` | 公共库：配置、路由、证书、数据模型、备份与脱敏 |

配置与接口契约见 [`docs/architecture/contracts.md`](docs/architecture/contracts.md)，操作指南见 [`docs/guides/quickstart.md`](docs/guides/quickstart.md)。

---

## 下载

前往 [Releases](https://github.com/surge-me/codexs/releases/latest) 下载 **Windows x64 便携包** `codexs-<version>-windows-x64.zip`，解压即用，内含：

- `codexs-ui.exe` · `codexs.exe` · `codexs-server.exe`
- 默认配置与示例数据
- `SHA256SUMS`

首次运行不需要自己准备证书：在解压目录执行 `codexs cert init`，或在控制台「服务与诊断」页点「重新生成证书」，即可生成仅用于本机开发的 CA 与两套服务证书。

> [!WARNING]
> Codexs 会按你的操作修改 hosts、TLS 信任、`auth.json`、Codex `config.toml` 等本机配置。所有写入前自动备份、原子写入、失败可见，但请先在开发或测试环境确认变更。
>
> 本地 CA 私钥只用于本机开发，不要提交或分发。

### 从源码构建

环境：Windows 10/11 x64 · Rust stable · Visual Studio Build Tools · Git Bash

```bash
bash scripts/cargo.sh build --release --workspace
```

产物位于 Cargo 的 `target/release/`：`codexs.exe`、`codexs-server.exe`、`codexs-ui.exe`。在 Git Bash 下请统一通过 `scripts/cargo.sh` 运行 cargo。

---

## 快速开始

### 方式一：桌面控制台

1. 下载并解压便携包，校验 `SHA256SUMS`；
2. 运行 `codexs-ui.exe`；
3. 「服务与诊断」页点「重新生成证书」，再点「启动服务」；
4. 「账号与套餐」页创建本地账号，「模型与接口」页填入你的 OpenAI 兼容接口；
5. 打开 Codex 桌面端。

### 方式二：命令行

```powershell
codexs cert init
codexs auth write
codexs server start
codexs doctor
```

更多命令与说明见 [`docs/guides/quickstart.md`](docs/guides/quickstart.md)。

---

## 安全与边界

- **不提供算力与账号**：Codexs 不附带模型账号、API Key 或云端算力。
- **与 OpenAI 无关联**：本项目是独立项目，未获得 OpenAI 的认可或赞助；Codex、OpenAI、Skydive 等名称与商标归其各自权利人所有。
- **修改前先备份**：覆盖 `auth.json`、`config.toml`、hosts、证书与状态文件前一律备份；日志对 Authorization、Cookie、Token、API Key 统一脱敏。
- **未识别请求不静默**：未建模路由默认 404 并记录，不会悄悄返回空成功。
- **提示词级增强有边界**：个性化与压缩续接依赖模型遵循 `AGENTS.md`，不能保证 100% 生效。
- **实验性功能请谨慎**：1400+ 开关中部分含义未知，不确定时保持默认；关闭开关会按记录的原值还原。

## 项目状态

`v0.1.0`，早期开发阶段。当前面向 Windows x64；配置格式、接口与命令行行为可能继续调整。

## 许可证

[MIT](LICENSE)
