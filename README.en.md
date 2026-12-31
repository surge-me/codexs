<div align="center">

# Codexs

### Run the Codex desktop app without signing in. Signed in? Make it do more.

[![Windows x64](https://img.shields.io/badge/Windows-x64-0078D6?logo=windows11&logoColor=white)](#download)
[![Rust 2024](https://img.shields.io/badge/Rust-2024-DEA584?logo=rust&logoColor=black)](Cargo.toml)
[![Version](https://img.shields.io/badge/version-0.1.1-blue)](#project-status)
[![License: MIT](https://img.shields.io/badge/license-MIT-green.svg)](LICENSE)

[Download for Windows](#download) · [What it does in 30 seconds](#what-it-does-in-30-seconds) · [Why this exists](#why-this-exists) · [How it works](#how-it-works) · [Safety & boundaries](#safety--boundaries) · [简体中文](README.md)

<br>

<img src="assets/overview.png" width="920" alt="Codexs console overview page: local service status, recognized route count, current account and service controls.">

</div>

---

## What it does in 30 seconds

> No Codex account, but want to use the Codex desktop app?
> Have an account, but gated out of hidden switches, full reasoning levels, or persistent mode?
> Want Skydive and similar "special AI services" to run on your own model?

Codexs is a **local control plane** for the Codex desktop app. It lets your machine answer the app's account, settings, feature-switch and model-endpoint requests, and ships with a desktop console plus a CLI. You can run the desktop app end to end without signing in. If you do have an account, switch between local and official mode in one click and layer the enhancements onto your own workflow.

### ① No account? Open it and go

In local mode, your own machine answers the desktop app's account, plan, settings and feature-switch requests, and **nothing is sent to OpenAI**. Create a local account, write the sign-in file, point the chat model at any OpenAI-compatible endpoint (a local gateway or a third-party provider) — and the desktop app runs under the identity you gave it.

> [!NOTE]
> Codexs does not provide model compute. In local mode the chat model comes from the OpenAI-compatible endpoint you configure; without one, switch to official mode and use a real account.

### ② Every switch the gray release hid, laid out on the table

The desktop app carries more than fourteen hundred feature switches and a lot of settings you never get to see — the rollout decides for you. Codexs puts all of them in front of you:

- **1,400+ official feature switches**: 34 named features with plain-language descriptions and one-click toggles; every numbered switch is searchable;
- **All reasoning levels**: low / medium / high / xhigh / max / ultra / persistent are all shown, no longer hidden by account or rollout;
- **Persistent mode for every model**: injects the persistent level and its instruction template into every model in the catalog, so long tasks stop "pausing to ask";
- **Disable auto-compaction**: long conversations are not compacted every few turns — pair it with "compaction continuity";
- **Persistence guard**: if a upstream rewrite wipes the setting, it is restored every 10 seconds; turning the switch off restores the exact original value.

### ③ Give Skydive a different brain — even if you never had access

Skydive is Codex's computer-control assistant, but by default it only talks to one designated service. Codexs's native backend terminates Skydive's realtime channel on your own machine: **any OpenAI-compatible model** becomes its "brain" and "eyes", with voice input, on-screen text replies, a two-layer Planner, and Guardian action review. If you never had Skydive access, run it in local mode with your own model. If you have an account, simply swap the model behind your Skydive.

### ④ Beyond Skydive: every AI service can point at your own endpoint

Composer prediction, image generation and editing, speech transcription, realtime voice, streaming dictation, the model list — each one can point at its own OpenAI-compatible endpoint, or fall back to the Codex native path individually. Official chat model, third-party predictions, another provider for images: mix freely.

### ⑤ If you have an account: local and official, one click apart

Local and official mode keep separate `CODEX_HOME` directories, sign-in files and conversation stores. Real tokens are never copied, never logged, never sent upstream. Switch to official when you want it, switch back for the enhancements; in official mode you can selectively keep local enhancements via the intercept list.

### ⑥ A model that remembers you — and doesn't lose the thread after compaction

**Personalization enhancement** turns the settings page's personality, tone, forms of address, background and custom instructions into style directives written to the global `AGENTS.md`, effective in every session. **Compaction continuity** requires compaction summaries to record a "continuation state", so the model resumes from where it stopped instead of redoing finished work or re-answering old messages.

---

## Why this exists

Much of what the Codex desktop app can do sits behind rollout switches, experimental config and a fixed backend: people without an account cannot get in, and people with an account only get "their share". Changing any one of those behaviors used to mean juggling several scripts, JSON files, certificates, hosts entries and model catalogs.

Codexs brings all of it into one local control plane: one config model, one service lifecycle, one desktop UI, one backup-before-write policy.

---

## Interface

<p align="center">
  <img src="assets/models.png" width="920" alt="Codexs Models & endpoints page: default model, provider, and per-service endpoint settings for voice, dictation, prediction and images.">
  <br>
  <sub><strong>Models & endpoints</strong> — the main model, the provider and every AI service endpoint on one page.</sub>
</p>

<table>
  <tr>
    <td width="50%">
      <img src="assets/diagnostics.png" alt="Codexs Service & diagnostics page: nine health checks with per-item results.">
      <br>
      <sub><strong>Service & diagnostics</strong> — nine checks, one-click fixes.</sub>
    </td>
    <td width="50%">
      <img src="assets/overview.png" alt="Codexs overview page: local service, route count, account and admin address.">
      <br>
      <sub><strong>Local overview</strong> — service status, routes and account at a glance.</sub>
    </td>
  </tr>
</table>

More pages: run mode · Skydive · official switches · experimental features · personalization · compaction continuity · account preferences · client config · logs. Press `Ctrl+K` in the sidebar to search any setting or action.

---

## How it works

```mermaid
flowchart LR
    A[Codex Desktop] -->|HTTPS / WebSocket| B[codexs-server<br/>local mode]
    A -.->|official mode| O[OpenAI]
    B -->|OpenAI-compatible API| C[Your model service]
    B -->|Skydive native backend| C
    D[codexs-ui<br/>desktop console] -->|Admin API| B
    E[codexs CLI] -->|Admin API| B
    B --> F[(config / data / logs)]
```

| Component | Role |
|---|---|
| `codexs-server` | Local HTTPS backend: routing, static and dynamic responses, admin API, structured logs, model-endpoint adapters |
| `codexs-ui` | Desktop console: service control, account and mode switching, switches and endpoints, diagnostics and fixes, tray and mini window |
| `codexs` | CLI: service lifecycle, account, certificates, hosts, switches, profiles, thread migration |
| `codexs-core` | Shared library: config, routing, certificates, data models, backup and redaction |

Configuration and interface contracts live in [`docs/architecture/contracts.md`](docs/architecture/contracts.md); the operations guide is [`docs/guides/quickstart.md`](docs/guides/quickstart.md) (both in Chinese).

---

## Download

Grab the **Windows x64 portable build** `codexs-<version>-windows-x64.zip` from [Releases](https://github.com/surge-me/codexs/releases/latest). Unzip and run. It contains:

- `codexs-ui.exe` · `codexs.exe` · `codexs-server.exe`
- Default config and sample data
- `SHA256SUMS`

You do not need to prepare certificates yourself: run `codexs cert init` in the unzipped folder, or click "Regenerate certificates" on the console's Service & diagnostics page, and a development-only CA plus two service certificates are created for you.

> [!WARNING]
> Codexs modifies hosts entries, TLS trust, `auth.json` and Codex's `config.toml` as you operate it. Every write is backed up first, written atomically, and fails loudly — but confirm the changes in a development or test environment first.
>
> The local CA private key is for development on this machine only. Do not commit or redistribute it.

### Build from source

Requirements: Windows 10/11 x64 · Rust stable · Visual Studio Build Tools · Git Bash

```bash
bash scripts/cargo.sh build --release --workspace
```
```
Artifacts land in Cargo's `target/release/`: `codexs.exe`, `codexs-server.exe`, `codexs-ui.exe`. Under Git Bash always run cargo through `scripts/cargo.sh`.

---

## Quick start

### Option A: desktop console

1. Download and unzip the portable build; verify `SHA256SUMS`.
2. Run `codexs-ui.exe`.
3. On Service & diagnostics, click "Regenerate certificates", then "Start service".
4. On Account & plan, create the local account; on Models & endpoints, fill in your OpenAI-compatible endpoint.
5. Launch the Codex desktop app.

### Option B: command line

```powershell
codexs cert init
codexs auth write
codexs server start
codexs doctor
```

See [`docs/guides/quickstart.md`](docs/guides/quickstart.md) for the full command reference.

---

## Safety & boundaries

- **No compute, no accounts**: Codexs ships without model accounts, API keys or cloud compute.
- **Not affiliated with OpenAI**: this is an independent project, not endorsed or sponsored by OpenAI. Codex, OpenAI, Skydive and other names and trademarks belong to their respective owners.
- **Back up before writing**: `auth.json`, `config.toml`, hosts, certificates and state files are backed up before every overwrite; logs redact Authorization, Cookie, Token and API key values.
- **Unknown requests are never silent**: unmatched routes return 404 and are logged — never a quiet empty 200.
- **Prompt-level enhancements have limits**: personalization and compaction continuity rely on the model following `AGENTS.md`; they cannot be guaranteed 100%.
- **Handle experimental features with care**: some of the 1,400+ switches are not fully understood; keep defaults when unsure. Turning a switch off restores the recorded original value.

## Project status

`v0.1.1`, early development. Windows x64 only for now; config format, interfaces and CLI behavior may still change.

## License

[MIT](LICENSE)
