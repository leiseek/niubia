<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./assets/niubia-wordmark-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="./assets/niubia-wordmark-light.svg" />
    <img alt="Niubia" src="./assets/niubia-wordmark-dark.svg" height="44" />
  </picture>
</p>

<p align="center">
  <strong>纯本地、零遥测的 Rust + GPUI 多编码代理桌面工作台</strong><br />
  无 Electron · 无常驻 Node · 零遥测 · 单进程原生调度 6 大本地编码代理
</p>

<p align="center">
  <a href="./README.md">English</a>
  &nbsp;·&nbsp;
  <strong>简体中文</strong>
</p>

<p align="center">
  <a href="https://niubia.bond/?lang=zh"><strong>官网 (niubia.bond)</strong></a>
  &nbsp;·&nbsp;
  <a href="https://github.com/leiseek/niubia/releases"><strong>下载 Releases</strong></a>
  &nbsp;·&nbsp;
  <a href="./DESIGN.md">设计文档</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./docs/images/chat-diff-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="./docs/images/chat-diff-light.png" />
    <img alt="Niubia 桌面工作台 — 会话与实时 Diff 审阅" src="./docs/images/chat-diff-dark.png" width="100%" />
  </picture>
</p>

---

## 简介

**Niubia** 用单个原生 **Rust + GPUI** 桌面进程替代 Electron 与常驻 Node。它直接驱动你本机已安装并登录的各厂商官方编码代理 CLI——不劫持密钥、不内置登录 WebView、无需云端账号——同时为每个任务自动隔离 Git Worktree 与隐藏检查点。

- 交互式官网预览（支持中/英双语与深/浅双主题联动）：**[niubia.bond/?lang=zh](https://niubia.bond/?lang=zh)**
- 最新预编译下载：**[GitHub Releases](https://github.com/leiseek/niubia/releases)**

## 本地代理矩阵

你只需在 `PATH` 中安装并登录各厂商官方 CLI，Niubia 按真实协议边界统一调度：

| 代理 | CLI 命令 | 通信协议 | 全权限模式 | 检查点回滚 |
| --- | --- | --- | --- | --- |
| **Codex** | `codex` | `app-server` | `danger-full-access` | `thread/revert` |
| **Claude Code** | `claude` | 双向 `stream-json` | `bypassPermissions` | 替换会话 |
| **Grok** | `grok` | ACP | `--always-approve` | 替换会话 |
| **Kiro** | `kiro-cli` | ACP | `Autopilot` | 替换会话 |
| **Antigravity** | `agy` | ACP | `skip-permissions` | 替换会话 |
| **ZCode** | `zcode` | NDJSON | `yolo` | 显式拒绝 |

## 核心特性

- **原生单进程桌面端**：基于 Rust + `gpui-kit` 渲染，无 Electron、无 Chromium、无常驻 Node 进程；Windows 11 原生 DWM 圆角与暗/亮色边框同步，平衡的微圆角几何组件体系。
- **6 大本地代理与全模型目录**：内置 11 枚矢量品牌 Logo、实时模型目录探测与按模型自适应的思考强度控制（低 / 中 / 高 / 超高 / 最高），支持同一线程随时切换模型及跨代理有界上下文交接。
- **隔离 Git Worktree 与隐藏检查点**：每个会话独占独立 `niubia/<id>` 分支与工作树，互不踩踏主工作区；回合完成后自动写入 `refs/niubia/*` 隐藏检查点，回滚前先校验协议层撤回结果，失败时工作树哈希严格不变。
- **内置代码变更与提交**：在工作台右侧直接按文件标签与路径面包屑审阅变更，支持单栏/分栏 Diff、自动增高多行提交说明输入框，以及一键本地 `git commit` 与 `git push`。
- **用量、费用与账号配额看板**：按 6 档统计周期（当天 / 近 24 小时 / 近 7 天 / 近 14 天 / 近 30 天 / 全部）汇总 Token 与实报/估算费用，支持动态拉取 OpenRouter / LiteLLM 费率与本地覆写，并实时探测各家账号 5 小时/周限额与积分窗口。
- **5 分区本地设置中心**：覆盖中英双语与字号字体、各代理 CLI 路径覆写与默认模型/思考强度、系统/自定义/直连/离线代理配置与连通性测试、计价缓存管理、孤儿 Worktree 一键清理与启动诊断日志。
- **极致低开销与零遥测**：本地 SQLite 索引化批量查询 + 原子版本号门控轮询（150 会话重载下空载单核 CPU `< 2%`）。无账号体系、无遥测上报，状态仅存储在 `%LOCALAPPDATA%\niubia`（可通过 `NIUBIA_HOME` 覆盖）。

<details>
<summary><strong>更多实机截图（极简启动台 · 品牌 Logo 与模型 · 用量与配额看板 · 本地设置中心）</strong></summary>

<br />

**极简启动台**
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="./docs/images/welcome-dark.png" />
  <source media="(prefers-color-scheme: light)" srcset="./docs/images/welcome-light.png" />
  <img alt="极简启动台" src="./docs/images/welcome-dark.png" width="100%" />
</picture>

**品牌 Logo 与模型目录**
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="./docs/images/provider-menu-dark.png" />
  <source media="(prefers-color-scheme: light)" srcset="./docs/images/provider-menu-light.png" />
  <img alt="品牌 Logo 与模型目录" src="./docs/images/provider-menu-dark.png" width="100%" />
</picture>

**用量与配额看板**
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="./docs/images/usage-dark.png" />
  <source media="(prefers-color-scheme: light)" srcset="./docs/images/usage-light.png" />
  <img alt="用量与配额看板" src="./docs/images/usage-dark.png" width="100%" />
</picture>

**本地设置中心**
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="./docs/images/settings-dark.png" />
  <source media="(prefers-color-scheme: light)" srcset="./docs/images/settings-light.png" />
  <img alt="本地设置中心" src="./docs/images/settings-dark.png" width="100%" />
</picture>

</details>

## 下载安装

前往 [niubia.bond/?lang=zh#download](https://niubia.bond/?lang=zh#download) 或 [GitHub Releases](https://github.com/leiseek/niubia/releases) 下载 Windows x86_64 预编译产物（提供绿色免安装 `.zip` 压缩包、单文件 `.exe` 与 `SHA256SUMS.txt`）。

> 本机只需在 `PATH` 中安装并登录你希望使用的代理 CLI（例如 `codex`、`claude`、`grok`、`kiro-cli`、`agy`、`zcode`）即可直接调度。

## 从源码构建

需要 Rust 工具链（Edition 2021，推荐 1.85+）：

```bash
# 运行桌面端开发版
cargo run -p niubia-desktop

# 运行全部单元测试、协议 E2E 与性能测试
cargo test --workspace

# 构建优化后的 Release 单文件
cargo build --release -p niubia-desktop --bin niubia
```

## 仓库结构

- [`crates/niubia-core`](crates/niubia-core)：无 UI 依赖的核心编排引擎、SQLite 事件/投影存储、Git Worktree 与隐藏检查点管理、6 个代理驱动、模型目录/费率/配额探测及测试桩 `niubia-fake`。
- [`crates/niubia-desktop`](crates/niubia-desktop)：基于 `gpui-kit` 的桌面客户端、深/浅双主题设计系统、中英文双语 i18n、11 枚矢量品牌 Logo、用量看板与设置中心。
- [`docs`](docs)：产品官网静态站点源码（GitHub Pages 发布至 [niubia.bond](https://niubia.bond)）。
- [`assets`](assets)：Niubia SVG 图标、Windows `.ico` 与深/浅色字标素材。
- [`DESIGN.md`](DESIGN.md)：架构与编排边界设计说明。

## 许可证

本项目应用代码基于 [MIT License](LICENSE) 开源；依赖的 GPUI Kit 遵循其上游 Apache-2.0 许可证。
