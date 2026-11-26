<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./assets/niubia-wordmark-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="./assets/niubia-wordmark-light.svg" />
    <img alt="Niubia" src="./assets/niubia-wordmark-dark.svg" height="44" />
  </picture>
</p>

<p align="center">
  <strong>纯本地、零遥测的 Rust + GPUI 多编码代理桌面工作台</strong><br />
  A native Rust &amp; GPUI desktop workbench for local coding agents — zero Electron, zero Node, zero telemetry.
</p>

<p align="center">
  <a href="https://niubia.bond"><strong>官网 / Website (niubia.bond)</strong></a>
  &nbsp;·&nbsp;
  <a href="https://github.com/leiseek/niubia/releases"><strong>下载 Releases</strong></a>
  &nbsp;·&nbsp;
  <a href="./DESIGN.md">设计文档</a>
</p>

---

## 官网与预览 / Website

- 产品官网：**https://niubia.bond**（支持深/浅色双主题实机界面切换与中英双语说明）
- 最新版本下载：[GitHub Releases](https://github.com/leiseek/niubia/releases)

## 核心特性 / Highlights

- **原生单进程桌面端**：基于 Rust + `gpui-kit` 渲染，无 Electron、无 Chromium、无常驻 Node 进程。
- **多本地编码代理协同**：统一调度 5 个本机 CLI 代理，支持同一会话内切换模型与跨代理交接：
  - **Codex** (`codex`)
  - **Grok** (`grok`)
  - **Kiro** (`kiro-cli`)
  - **Antigravity** (`agy`)
  - **ZCode** (`zcode`)
- **隔离 Git Worktree 与隐藏检查点**：每个会话独占独立 `niubia/<id>` worktree 分支；回合结束自动写入隐藏检查点引用（`refs/niubia/*`），支持协议前置校验与安全回滚。
- **内置代码变更与提交**：实时单栏/分栏 Diff 审阅、多行提交说明、一键 Commit / Push。
- **Obsidian Minimal Workbench 视觉体系**：深色/浅色双主题切换、0px 锐利几何边界、中英双语界面、纯本地 SQLite 状态存储（`%LOCALAPPDATA%\niubia` 或 `NIUBIA_HOME`）。

## 下载安装 / Download

前往 [niubia.bond/#download](https://niubia.bond/#download) 或 [GitHub Releases](https://github.com/leiseek/niubia/releases) 下载对应平台的预编译产物（Windows x86_64 提供绿色免安装 `.zip` 压缩包与单文件 `.exe`）。

> 本机只需在 `PATH` 中安装并登录你希望使用的代理 CLI（例如 `codex`、`grok`、`kiro-cli`、`agy`、`zcode`）即可使用。

## 从源码构建 / Build from Source

需要 Rust 工具链（Edition 2021，推荐 1.85+）：

```bash
# 运行开发版
cargo run -p niubia-desktop

# 运行全部单元测试与集成测试
cargo test --workspace

# 构建 Release 产物
cargo build --release -p niubia-desktop --bin niubia
```

## 仓库结构 / Workspace Layout

- [`crates/niubia-core`](crates/niubia-core)：无 UI 依赖的核心编排引擎、SQLite 事件/投影存储、Git Worktree 与检查点管理、5 个代理驱动及测试桩 `niubia-fake`。
- [`crates/niubia-desktop`](crates/niubia-desktop)：基于 `gpui-kit` 的桌面客户端、双主题设计系统、中英文 i18n 与自定义几何品牌图标。
- [`docs`](docs)：产品官网静态站点源码（GitHub Pages 发布至 [niubia.bond](https://niubia.bond)）。
- [`assets`](assets)：Niubia SVG 图标与深/浅色字标素材。
- [`DESIGN.md`](DESIGN.md)：架构与编排设计说明。

## 许可证 / License

本项目应用代码基于 [MIT License](LICENSE) 开源；依赖的 GPUI Kit 遵循其上游 Apache-2.0 许可证。
