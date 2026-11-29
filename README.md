<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./assets/niubia-wordmark-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="./assets/niubia-wordmark-light.svg" />
    <img alt="Niubia" src="./assets/niubia-wordmark-dark.svg" height="44" />
  </picture>
</p>

<p align="center">
  <strong>The native Rust + GPUI desktop workbench for local coding agents.</strong><br />
  Zero Electron · Zero Node · Zero telemetry · 6 local agent CLIs in one binary.
</p>

<p align="center">
  <strong>English</strong>
  &nbsp;·&nbsp;
  <a href="./README.zh-CN.md">简体中文</a>
</p>

<p align="center">
  <a href="https://niubia.bond/?lang=en"><strong>Website (niubia.bond)</strong></a>
  &nbsp;·&nbsp;
  <a href="https://github.com/leiseek/niubia/releases"><strong>Releases</strong></a>
  &nbsp;·&nbsp;
  <a href="./DESIGN.md">Design Doc</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./docs/images/chat-diff-en-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="./docs/images/chat-diff-en-light.png" />
    <img alt="Niubia Desktop Workbench — Thread & Live Diff" src="./docs/images/chat-diff-en-dark.png" width="100%" />
  </picture>
</p>

---

## Overview

**Niubia** replaces Electron and always-on Node runtimes with a single native **Rust + GPUI** desktop process. It drives official coding agent CLIs already installed on your machine—without credential proxying, embedded login webviews, or cloud accounts—while keeping every task isolated in its own Git worktree with hidden checkpoints.

- Interactive showcase (EN/CN & Dark/Light): **[niubia.bond/?lang=en](https://niubia.bond/?lang=en)**
- Latest binaries: **[GitHub Releases](https://github.com/leiseek/niubia/releases)**

## Local Agent Matrix

Install and authenticate any official CLI on `PATH`, and Niubia drives it within its real protocol boundary:

| Agent | CLI Binary | Protocol | Full Access Mode | Checkpoint Rollback |
| --- | --- | --- | --- | --- |
| **Codex** | `codex` | `app-server` | `danger-full-access` | `thread/revert` |
| **Claude Code** | `claude` | Bidirectional `stream-json` | `bypassPermissions` | Session swap |
| **Grok** | `grok` | ACP | `--always-approve` | Session swap |
| **Kiro** | `kiro-cli` | ACP | `Autopilot` | Session swap |
| **Antigravity** | `agy` | ACP | `skip-permissions` | Session swap |
| **ZCode** | `zcode` | NDJSON | `yolo` | Explicit refusal |

## Highlights

- **Single Native Binary**: Pure Rust + `gpui-kit` desktop app with zero Electron, zero Chromium, and zero background Node processes. Native Windows 11 DWM rounded corners, dark/light window chrome border sync, and balanced geometric styling.
- **Multi-Agent Dispatch & Model Catalogs**: 11 built-in vector brand logos, live model catalog discovery, per-model adaptive reasoning effort (`Low` / `Medium` / `High` / `XHigh` / `Max`), mid-thread model switching, and bounded-context cross-agent handoff.
- **Isolated Git Worktrees & Hidden Checkpoints**: Every thread gets its own `niubia/<id>` branch and worktree so parallel tasks never collide with your main checkout. Completed turns record hidden `refs/niubia/*` checkpoints; rollbacks verify protocol revert first so a failed revert leaves the tree hash untouched.
- **Built-in Diff Review & Commit Dock**: Review changes beside the conversation with per-file tabs, path breadcrumbs, unified or split diff views, auto-growing multiline commit messages, and one-click `git commit` / `git push`.
- **Usage, Pricing & Live Quotas**: Summarize tokens and reported/estimated cost across 6 time windows (`Today`, `Last 24h`, `Last 7d`, `Last 14d`, `Last 30d`, `All`), backed by dynamic OpenRouter / LiteLLM pricing with local overrides plus live 5-hour / weekly / credit rate-limit probes.
- **5-Section Local Settings**: Bilingual UI & typography, per-agent CLI binary overrides and default model/effort, system/custom/direct/offline proxy modes with connectivity testing, pricing cache management, one-click orphan worktree pruning, and launch diagnostics.
- **Low Overhead & Zero Telemetry**: Indexed batched SQLite queries and atomic revision-gated polling keep heavy-DB idle CPU below `2%` (tested at 150 threads). All state stays strictly in `%LOCALAPPDATA%\niubia` (overridable via `NIUBIA_HOME`).

<details>
<summary><strong>More Screenshots (Launchpad · Model Picker · Usage &amp; Quotas · Settings)</strong></summary>

<br />

**Minimal Launchpad**
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="./docs/images/welcome-en-dark.png" />
  <source media="(prefers-color-scheme: light)" srcset="./docs/images/welcome-en-light.png" />
  <img alt="Minimal Launchpad" src="./docs/images/welcome-en-dark.png" width="100%" />
</picture>

**Brand Logos &amp; Model Picker**
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="./docs/images/provider-menu-en-dark.png" />
  <source media="(prefers-color-scheme: light)" srcset="./docs/images/provider-menu-en-light.png" />
  <img alt="Brand Logos and Model Picker" src="./docs/images/provider-menu-en-dark.png" width="100%" />
</picture>

**Usage &amp; Quotas Dashboard**
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="./docs/images/usage-en-dark.png" />
  <source media="(prefers-color-scheme: light)" srcset="./docs/images/usage-en-light.png" />
  <img alt="Usage and Quotas Dashboard" src="./docs/images/usage-en-dark.png" width="100%" />
</picture>

**Local Settings**
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="./docs/images/settings-en-dark.png" />
  <source media="(prefers-color-scheme: light)" srcset="./docs/images/settings-en-light.png" />
  <img alt="Local Settings" src="./docs/images/settings-en-dark.png" width="100%" />
</picture>

</details>

## Download

Download prebuilt Windows x86_64 binaries (portable `.zip` or standalone `.exe` with `SHA256SUMS.txt`) from [niubia.bond/?lang=en#download](https://niubia.bond/?lang=en#download) or [GitHub Releases](https://github.com/leiseek/niubia/releases).

> Just make sure at least one supported CLI (`codex`, `claude`, `grok`, `kiro-cli`, `agy`, or `zcode`) is installed and authenticated on your `PATH`.

## Build from Source

Requires the Rust toolchain (Edition 2021, 1.85+ recommended):

```bash
# Run desktop app in dev mode
cargo run -p niubia-desktop

# Run unit, protocol E2E, and performance tests
cargo test --workspace

# Build optimized standalone release binary
cargo build --release -p niubia-desktop --bin niubia
```

## Workspace Layout

- [`crates/niubia-core`](crates/niubia-core): UI-agnostic orchestration engine, SQLite event/projection store, Git worktree & hidden checkpoint manager, 6 agent drivers, model catalog / pricing / quota probes, and `niubia-fake` protocol harness.
- [`crates/niubia-desktop`](crates/niubia-desktop): `gpui-kit` desktop client, dark/light design tokens, EN/CN i18n, 11 vector brand logos, usage dashboard, and local settings.
- [`docs`](docs): Static website source published to [niubia.bond](https://niubia.bond) via GitHub Pages.
- [`assets`](assets): Niubia SVG icons, Windows `.ico`, and dark/light wordmarks.
- [`DESIGN.md`](DESIGN.md): Architecture and orchestration boundary specification.

## License

Application source code is licensed under the [MIT License](LICENSE). The `gpui-kit` dependency follows its upstream Apache-2.0 license.
