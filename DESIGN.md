# Niubia：本地编码代理控制面

| 项 | 值 |
| --- | --- |
| 作者 | placeholder |
| 日期 | 2026-11-25 |
| 状态 | Draft |
| 仓库 | `D:\opensource\niubia`（空目录；本文不在其中落文件） |
| 行为来源 | `D:\opensource\t3code`（保留行为，不逐行移植） |
| 许可证 | 应用代码 MIT，自有品牌。GPUI Kit 为 Apache-2.0。不使用 T3 Code 的名称、字标或图标 |

## Overview

Niubia 是一个从零编写的 Rust 桌面程序，在一台 Windows 机器上为单个用户调度少量编码代理。它替换用户现在的 T3 Code 桌面（Electron + React）以及随包启动的 Node/Effect 服务。UI 和服务器逻辑都在 Rust 进程里。没有 Node，没有 Chromium，也没有常驻的 V8。

v1 把 GPUI 放在主线程，把 SQLite、子进程和 PTY 放在后台 Tokio 上。一个 orchestrator 任务串行决定命令。决定不做 I/O。一次 SQLite 事务提交领域事件、投影、命令回执和 outbox 行；副作用在提交之后跑。用户看到的线程 id 属于我们的数据库。Codex、Grok、Kiro、Antigravity、智谱 ZCode 的原生会话只是后端。桌面进程内调用 core，不监听套接字。

## Background & Motivation

T3 Code 把执行留在拥有工作区的环境里，客户端经认证 RPC 控制它（`docs/internals/01_architecture.md`）。桌面应用打包了这台服务器，但渲染进程走同一条边界：Electron 主进程、Chromium 渲染器、Node 服务各占一份运行时。用户拒绝 Electron，是因为内存占用和始终在线的 V8，而不是因为拒绝「服务器拥有工作区」这条边界。Niubia 保留这条边界，删掉多余的进程。

当前痛点，按源码和文档核实：

- 编排不变量值得留下。`apps/server/src/orchestration-v2/Orchestrator.ts` 串行处理命令并在不做 I/O 的情况下决定事件。`EventSink.write` / `writeWithEffects` 在一个事务里写事件、投影、命令回执和 outbox。`EffectWorker` 在提交之后跑副作用，再把结果送回成命令。命令回执表示意图已提交，不表示 provider、检查点或后续工作已经结束。
- 事件日志只保留有界重放窗口，投影不能从日志重建（`docs/internals/01_architecture.md`）。因此不读取 T3 的 SQLite，也不移植 `apps/server/src/persistence/Migrations` 下从 `001_OrchestrationEvents.ts` 到 `118_WorkflowPools.ts` 的迁移。
- T3 的状态目录是 `~/.t3`（开发文档里的 `~/.t3/userdata`、`T3CODE_HOME`）。Niubia 使用自己的目录，避免两个程序写同一个库。
- 产品遥测（`docs/user/telemetry.md`）把使用事件发到 `ingest.t3.codes` 并转发 PostHog；中继诊断进 Axiom；可选 OpenTelemetry 导出；移动端崩溃上报。这些全部删除。本地结构化日志留在数据目录。
- T3 Connect（`docs/internals/06_t3-connect.md`）依赖 Clerk、relay Worker、DPoP bootstrap、托管隧道和访客链接。v1 不实现远程，这些整段删除。
- Provider 面过宽。v1 只保留五个后端，并丢掉 Cursor、OpenCode、Pi、Muse、fx、Claude 和通用 ACP registry。

## Goals & Non-Goals

### Goals

- Windows 上 `cargo build` 出单一桌面进程。同一份代码可以在 macOS 和 Linux 上编译，但二者不是 v1 验收平台。不把服务器放进 WSL。
- Crate `niubia-core` 不依赖 GPUI。Crate `niubia-desktop` 嵌入它。core 的命令和事件是普通的、可序列化的消息，以便以后用套接字原样搬运。v1 只做进程内调用。
- 五个 provider：Codex app-server、Grok ACP、Kiro CLI ACP、Antigravity ACP、智谱 ZCode 的私有 NDJSON。用户自行把二进制装进 `PATH` 并在该 CLI 里登录。应用只检测登录状态，不下载、不更新运行时，不用 webview 登录。
- 同一线程可以换模型、换 provider，并让五个代理中的另一个接管当前对话。线程 id 稳定。
- 每个线程一个完全授权开关，打开的是该厂商自己的机制。应用不加第二次确认。默认是该厂商自己的默认权限，而不是 T3 的 Full access 出厂默认（`docs/user/permission-modes.md` 写明 T3 新线程的初始默认是 Full access）。
- 保留每线程 git worktree 和检查点。检查点在 provider 回合结束之后作为 outbox 效果写入隐藏 git ref。协议回滚成功之前不改工作树。ZCode 不能回滚文件，直接拒绝。ACP 用替换会话，会话就绪后才改工作树。Codex `thread/revert` 失败则工作树哈希不变。
- 保留终端。UI 使用 GPUI Kit 0.11 已有控件。界面语言为中文和英文。主题只用 Kit 内置主题。
- 容量按单用户、单机设计：数十个线程，每个线程最多一个进行中的 provider 回合，少量空闲 provider 进程。不是多租户。

### Non-Goals

- 不兼容现有 T3 Code SQLite，不做导入器，不移植那 118 个迁移。
- 不实现 WebSocket、配对、Tailscale、SSH 环境、无头二进制、移动客户端。core 不依赖窗口，是为了以后能加远程监听，不是为了 v1 交付无头程序。
- 永不做 Web 客户端。GPUI Kit 的 WebAssembly 只用于组件展示（https://gpui-kit.com/docs/webassembly ，标签为 Showcase only），不是交付路径。
- 不使用 GPUI Kit 的实验性 Wry webview（https://gpui-kit.com/docs/webview ，crate `gpui-webview`）。不在应用内做浏览器，不用 CDP，不导入 cookie，不做录制。
- 不做 HTML 可视化回复（链接交给系统浏览器）、语音、SnapShot、定时任务、workflow、issue tracker、多仓库项目、密钥管理器集成、VS Code 主题导入、自动更新、向代理注入 T3 MCP 工具服务器。
- 不做 GitHub / GitLab / Bitbucket 的 pull request 评审。git 只做本地 diff、commit、push。
- 不做产品分析、PostHog、relay trace、崩溃上传、OpenTelemetry 导出、T3 Connect、Clerk、relay Worker、访客链接、移动推送。
- v1 不做 Claude。Anthropic 没有官方 Rust Agent SDK（官方是 npm `@anthropic-ai/claude-agent-sdk` 和 Python `claude-agent-sdk`）。社区 crate（例如 claude-agent-rust-sdk 0.3.0）非官方且滞后，不得成为 core 依赖。Messages API crate 不能驱动 Claude Code。以后若加入，只 spawn `claude` 二进制并说它的 NDJSON，见 Future。
- 不实现通用 ACP registry，不为非五个目标的代理做专用分支。

## Future

下列事项已经决定方向，但 v1 不实现，也不再作为待定产品问题：

- 第一个绑定套接字的版本必须在接受任何命令之前完成认证。v1 没有套接字，本地 UI 视为可信。
- 未来的移动客户端说同一套远程消息。现在不设计、不实现该客户端。UI 状态永远不是事实来源。
- 未来的 Claude 集成 spawn `claude`，说官方 CLI 的 NDJSON，不引入社区 SDK。
- 未来的无头入口只是给 `niubia-core` 加一个监听器，不把 GPUI 链进 core。

## Proposed Design

### 进程与线程

```mermaid
flowchart LR
  subgraph desktop ["niubia-desktop · GPUI 主线程"]
    UI["Sidebar / MessageScroller / Editor / Diff / 自绘终端"]
  end
  subgraph core ["niubia-core"]
    API["CoreApi 进程内通道"]
    ORCH["orchestrator 单任务\nrusqlite 单连接"]
    DEC["decider 纯函数"]
    DB[("state.sqlite")]
    FX["effect worker\n每线程一条 FIFO"]
  end
  subgraph io ["Tokio 后台"]
    PROC["provider 子进程"]
    PTY["ConPTY"]
    VT["libghostty-vt\n每终端一个所有者线程"]
  end
  UI -->|"Command / Query"| API
  API --> ORCH
  ORCH --> DEC
  DEC --> ORCH
  ORCH -->|"一个事务"| DB
  ORCH -->|"提交后"| FX
  FX --> PROC
  FX --> PTY
  PTY --> VT
  VT -->|"帧快照"| UI
  FX -->|"EffectReport"| ORCH
  ORCH -->|"Snapshot"| UI
```

GPUI 拥有主线程。`gpui_kit::application().run` 不得在回调里做 SQLite、等待子进程或读 PTY。后台是一个多线程 Tokio runtime，拥有子进程、PTY 读循环和 effect worker。orchestrator 是占据阻塞线程池中一个线程的长期任务（`tokio::task::spawn_blocking` 里的循环，或等价的专用线程），它独占一个 `rusqlite::Connection`。循环只在事务之外等待命令通道。事务内部没有 `.await`，也没有外部 I/O。不要在 decider 前面放连接池。第二个连接会破坏「单写者串行决定」的不变量。

UI 通过 `CoreApi` 提交 `Command` 或 `Query`。`Command` 产生回执。`Query` 只读投影，不写回执，仍然排在同一个任务上，避免读到半截事务。effect 完成后把 `EffectReport` 送回同一通道。远程版本以后只允许套接字提交 `Command` 和 `Query`，不允许提交 `EffectReport`。这个类型分割现在就做。

本地 UI 可信，但 core 仍不信任 UI 里的派生状态。线程是否在跑、检查点是否待写、完全授权是否打开，都以提交后的投影为准。

### Crate 与模块

工作区 `D:\opensource\niubia`：

```text
Cargo.toml                  # workspace
crates/niubia-core/
  Cargo.toml                # 无 gpui-kit、无 gpui-webview
  src/lib.rs
  src/ids.rs
  src/command.rs            # Command, Query, EffectReport
  src/event.rs              # DomainEvent
  src/model.rs              # 投影结构，和表一行对应
  src/decide.rs             # decide(input, view) -> Decision
  src/store.rs              # rusqlite 事务
  src/orchestrator.rs
  src/api.rs                # CoreApi
  src/handoff.rs            # 有界转录：近期逐字，更早压缩
  src/outbox.rs
  src/provider/mod.rs       # ProviderKind, ProviderHandle trait
  src/provider/process.rs   # 无 shell 的 CreateProcess
  src/provider/acp.rs       # Grok、Kiro、Antigravity 共用
  src/provider/codex.rs
  src/provider/zcode.rs
  src/provider/probe.rs     # 被动登录检测
  src/git/worktree.rs
  src/git/checkpoint.rs
  src/git/ops.rs            # diff, commit, push
  src/terminal/mod.rs       # PTY trait
  src/terminal/conpty.rs    # Windows
  src/terminal/ghostty.rs   # C ABI 绑定
crates/niubia-desktop/
  Cargo.toml                # gpui-kit = "0.11"
  src/main.rs
  src/shell.rs
  src/transcript.rs
  src/composer.rs
  src/diff_panel.rs
  src/terminal_view.rs
  src/settings.rs
  src/i18n.rs
```

`niubia-core` 对桌面导出 `CoreApi`、消息类型和快照类型。它不导出 GPUI 类型，也不读取 UI 焦点。

依赖方向：`niubia-desktop` → `niubia-core`。provider 子模块之间不互相调用。ACP 会话更新的解析只在 `provider/acp.rs`。Codex 与 zcode 不复用 ACP 帧解析。

建议的直接依赖（实现时锁定版本，本文不假装已经选了次版本号）：

| Crate | 用途 |
| --- | --- |
| `gpui-kit` 0.11 | 仅 desktop。Apache-2.0。跟踪 0.11.x，接受 1.0 之前的破坏性变更 |
| `rusqlite`，feature `bundled` | orchestrator 上的同步 SQLite，不依赖系统里的 sqlite3.dll |
| `tokio` | 进程、PTY、定时器 |
| `serde` / `serde_json` | 消息与出站协议帧 |
| `tracing` + 本地 writer | 结构化日志，不接 OTLP |

Windows 工具链按 GPUI Kit 0.11 安装说明：Windows 10 或更高、MSVC（不是 GNU）、Windows SDK、`PATH` 上的 CMake、Rust 1.92 或更高。调试构建给 `gpui-pre`、`gpui-component`、`gpui-kit` 设置 `opt-level = 3` 的 profile override，否则主线程帧预算会被调试版布局打满。不启用 `gpui-fast`，除非 0.11.x 的默认后端在 Windows 验收机上无法开窗；启用与否是构建开关，不改变消息和表。

### 状态目录

环境变量 `NIUBIA_HOME`。未设置时，Windows 使用 `%LOCALAPPDATA%\niubia`。不读取 `~/.t3`、`%USERPROFILE%\.t3`、`T3CODE_HOME`，也不把开发种子库指到 T3 的 `statev2.sqlite`。

```text
%LOCALAPPDATA%\niubia\
  state.sqlite
  logs\niubia.jsonl
  worktrees\<thread-id>\
  profiles\antigravity\          # agy 的 --gemini-dir
  diffs\<command-id>.patch
```

目录 ACL 保持当前用户。不把上传或转录写进用户仓库来绕过代理的沙箱。

### 命令、查询与效果报告

消息是 serde 枚举，`tag = "type"`，`rename_all = "snake_case"`。字段用普通字符串和整数，便于以后原样放进 JSON 行。路径在线上是 UTF-8 字符串。二进制终端输入用 base64。

```rust
pub struct CommandId(pub Uuid);
pub struct ThreadId(pub Uuid);
pub struct TurnId(pub Uuid);
pub struct TerminalId(pub Uuid);
pub struct CheckpointId(pub Uuid);

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    CreateThread {
        command_id: CommandId,
        workspace_path: String,
        provider: ProviderKind,
        model: Option<String>,
        full_access: bool,
    },
    SendTurn {
        command_id: CommandId,
        thread_id: ThreadId,
        text: String,
    },
    CancelTurn {
        command_id: CommandId,
        thread_id: ThreadId,
    },
    SetModel {
        command_id: CommandId,
        thread_id: ThreadId,
        model: String,
    },
    SwitchProvider {
        command_id: CommandId,
        thread_id: ThreadId,
        provider: ProviderKind,
        model: Option<String>,
    },
    SetFullAccess {
        command_id: CommandId,
        thread_id: ThreadId,
        enabled: bool,
    },
    RestoreCheckpoint {
        command_id: CommandId,
        thread_id: ThreadId,
        checkpoint_id: CheckpointId,
    },
    TerminalOpen {
        command_id: CommandId,
        thread_id: Option<ThreadId>,
        cwd: String,
        cols: u16,
        rows: u16,
    },
    TerminalWrite {
        command_id: CommandId,
        terminal_id: TerminalId,
        bytes_base64: String,
    },
    TerminalResize {
        command_id: CommandId,
        terminal_id: TerminalId,
        cols: u16,
        rows: u16,
    },
    TerminalClose {
        command_id: CommandId,
        terminal_id: TerminalId,
    },
    GitDiff { command_id: CommandId, thread_id: ThreadId },
    GitCommit {
        command_id: CommandId,
        thread_id: ThreadId,
        message: String,
    },
    GitPush { command_id: CommandId, thread_id: ThreadId },
    /// 回答 provider 发来的批准。`provider_request_id` 是对方请求的 `id`，`option_id` 是对方选项里的 `optionId`。应用不得编造这两个值。
    AnswerApproval {
        command_id: CommandId,
        thread_id: ThreadId,
        provider_request_id: String,
        option_id: String,
    },
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    Codex,
    Grok,
    Kiro,
    Antigravity,
    Zcode,
}
```

`EffectReport` 不出现在远程命令白名单里。它是 effect worker 对已提交意图的回报，例如 `WorktreeReady`、`ProviderExited`、`TurnSettled`、`CheckpointCaptured`、`ConversationRollbackFinished`、`GitDiffReady`。

同一 `command_id` 再提交一次时，返回已经存在的回执，不再决定一次。回执的 `accepted` 表示事务已提交。`completed` 只出现在随后的投影里，不出现在回执上。

v1 不实现 T3 的 steer 队列。一个线程已有 `running` 或 `cancel_requested` 回合时，`SendTurn` 拒绝，原因 `turn_in_progress`。回合已经结束但检查点仍是 `pending` 时，决定把新回合记为 `queued`，并在该线程的 effect 车道上排在检查点之后。这保留了架构文档里的顺序：回合结束即 `completed`，检查点尚未提交时，决定仍把这一轮看成在等待，后续发送和恢复排在捕获之后。

`TerminalWrite` 的形状存在，本地实现不把按键字节写进 SQLite。回执表示字节已交给该终端的所有者线程。把每次按键做成事务会在每秒数十次击键时撑爆单写者。`TerminalOpen`、`TerminalResize`、`TerminalClose` 是持久命令。

流式 token 与按键同一条约束。`agent_message_chunk`、`item/agentMessage/delta`、ZCode `text_delta` 先写进会话所有者的内存尾部，按 250 ms 或 4 KiB 合并一次，再作为一条 `messages` 投影提交。未结算的尾部在进程崩溃后丢掉。回合结束时把已合并的正文一次写入。禁止每个 token 各开一个 SQLite 事务。必须进事务的 `EffectReport` 只有：`WorktreeReady`、`SessionReady`、`TurnSettled`、`ApprovalRequested`、`CheckpointCaptured`、`ConversationRollbackFinished`、`ProviderExited`、`GitDiffReady`。`MessageDelta` 不在此列。

`AnswerApproval` 把 `provider_request_id` 与 `option_id` 原样放进 outbox。effect worker 提交之后才把该 `option_id` 写进对应该请求 `id` 的响应。监督模式下 Codex 的 `item/commandExecution/requestApproval`、`item/fileChange/requestApproval`、`item/permissions/requestApproval` 同样停在这条命令上，回答字段是对方请求的 `id` 加上用户选中的 `optionId`。没有挂起等 UI 的 effect。ZCode `interaction/requestUserInput` 不在 v1：收到则把该回合标为 `failed`，原因 `unsupported_elicitation`，不挂起。

### Decider

```rust
pub struct Decision {
    pub receipt: Receipt,
    pub events: Vec<DomainEvent>,
    pub projection: ProjectionPatch,
    pub outbox: Vec<OutboxRow>,
}

pub fn decide(input: Input, view: &ThreadView) -> Decision;
```

`decide` 没有 `Connection`、没有 `std::process`、没有时钟注入以外的 I/O。时间由调用者传入。拒绝路径的 `events` 和 `outbox` 为空，回执 `accepted = false`，并带 `RejectReason`。

典型拒绝：

| 原因 | 条件 |
| --- | --- |
| `duplicate_command` | 回执已存在。由 store 在调用 decider 之前短路，不进决定 |
| `turn_in_progress` | 该线程已有未结束回合 |
| `binary_missing` | 投影里的 provider 状态是 `missing` |
| `not_signed_in` | 投影里的 provider 状态是 `signed_out` |
| `checkpoint_not_rollbackable` | 当前会话没有恢复能力。ZCode 恒为不能恢复。ACP 在替换会话尚未就绪时拒绝。Codex 在 `can_rollback = 0` 或检查点的 `native_session_id` 不是当前会话时拒绝 |
| `empty_text` | `SendTurn.text` 修剪后为空 |
| `git_not_a_repo` | 创建线程时投影已知该路径不是 git 仓库 |

`RestoreCheckpoint` 在协议回滚成功之前不改工作树。ZCode 的 `can_rollback` 保持 0：decider 直接拒绝，不写 outbox，工作树字节不变。这是协议事实（社区文档 `workspaceMode: "preserve"`），不是和 ACP 混在一起的结论。Codex 的 outbox 种类是 `rollback_then_restore`：worker 先 `thread/revert`，失败则不再调用 git，工作树哈希保持不变；成功后才 `git read-tree`。ACP 的 `can_rollback` 表示可以走替换会话，不是 T3 的 `canRollbackThread` 的反义，也不是「ACP 不能回滚」。ACP 的 outbox 是 `replace_session_then_restore`：worker 先打开新会话并注入有界转录，会话就绪之后才改工作树；`session/new` 失败则 git 不动。禁止用交接转录在 decider 拒绝之后偷偷完成一次被拒绝的 `RestoreCheckpoint`。

### 提交与 effect 车道

一次事务包含：

1. 插入 `events` 行（有界日志，不是重建源）。
2. 应用投影补丁（`threads`、`turns`、`messages` 等）。
3. 插入 `command_receipts`。
4. 插入 `outbox` 行，状态 `pending`。

提交成功之后，orchestrator 才把 `Snapshot` 推给 UI，并唤醒该线程的 effect 车道。车道是每线程 FIFO。不同线程可以并行。丢失的 provider 进程所绑定的 outbox 行标记 `retired`，不重放。这与 T3 `EffectWorker` 的恢复规则一致：绑在已经消失的进程上的效果退役，而不是重试。

效果失败写成 `EffectReport`，再由 decider 把回合或检查点标成失败。worker 不直接改投影。

设计容量下，单行事务的本地提交目标是 SSD 上 p99 低于 50 ms。这是回执延迟，不是模型首 token 延迟。

### Provider 进程表

解析 `PATH` 上的可执行文件。Windows 上 `CreateProcess` 按 `PATHEXT` 查找 `codex.exe`、`grok.exe`、`kiro-cli.exe`、`agy.exe`、`zcode.exe`。参数用 argv 数组，不经过 `cmd.exe`。不设置 `GROK_OAUTH2_REFERRER=t3code`。Codex 的 `clientInfo.name` 是 `Niubia`。

| Provider | 默认 argv | 完全授权 argv 或协议字段 | 进程是否因开关重启 |
| --- | --- | --- | --- |
| Codex | `codex app-server` | 见下文。不是进程参数 | 否 |
| Grok | `grok --permission-mode default agent stdio` | `grok agent --always-approve stdio` | 是 |
| Kiro | `kiro-cli acp --agent-engine=v3 --auth-method=cli` | 同一 argv。会话配置 `autopilot=on` | 否 |
| Antigravity | `agy acp --gemini-dir <profile> --app-data-dir antigravity-acp` | `agy --dangerously-skip-permissions acp --gemini-dir <profile> --app-data-dir antigravity-acp` | 是 |
| ZCode | `zcode app-server --stdio` | 打开时 `session/create` 或 `session/setMode` 的 `mode` 为 `"yolo"`。关闭时重启进程，新的 `session/create` 省略 `mode` | 仅在关闭时重启 |

Grok、Kiro、Codex 的默认参数来自已核对的 T3 源码。Antigravity 的四段 `acp --gemini-dir --app-data-dir` 来自 `buildAntigravityAcpSpawnInput` 与 `AntigravityDriver.test.ts`。`--dangerously-skip-permissions` 是 Niubia 的产品增量，不是该函数的参数。即使加上这个 flag，仍然不要发送会话模式 `yolo` 或 `auto_edit`。

- Grok：`packages/provider-grok/src/server/acpSupport.ts` 的 `grokAcpSpawnArgs`。`full-access` 返回 `["agent", "--always-approve", "stdio"]`。其他显式运行模式走 `["--permission-mode", "default", "agent", "stdio"]`。未传 `runtimeMode` 时该函数返回 `["agent", "stdio"]`；v1 不使用这条，默认显式带 `--permission-mode default`，避免继承用户配置里的 always-approve。注释写明 argv 覆盖 Grok 配置。完全授权的 flag 在 `agent` 与 `stdio` 之间，不要把 `--always-approve` 放到 `agent` 前面。
- Kiro：`packages/provider-kiro/src/server/acpSupport.ts` 的 `KIRO_ACP_ARGS`。V3 是因为默认引擎是该驱动不说的 v2 服务器。`--auth-method=cli` 把访问令牌留在 Kiro 里。`KIRO_AUTOPILOT_CONFIG_ID` 是 `"autopilot"`。`kiroAutopilotValue` 只在 `runtimeMode == full-access` 且没有额外的 approval/sandbox 覆盖时返回 `"on"`，否则 `"off"`。会话默认从 `"on"` 开始，所以 Supervised 必须显式写成 `"off"`。`KIRO_AGENT_CONFIG_ID` 是 `"mode"`，那是代理人格（内置代理和 `~/.kiro/agents`），不是权限。`KIRO_MODEL_CONFIG_ID` 是 `"model"`。
- Antigravity：`buildAntigravityAcpSpawnInput`（`apps/server/src/provider/antigravityAuthSupport.ts`）的参数是 `acp --gemini-dir <geminiHome> --app-data-dir antigravity-acp`。`--app-data-dir` 即使传入绝对路径也会被 CLI 接到 gemini-dir 下面，所以值保持相对的 `antigravity-acp`。`AntigravityDriver.test.ts` 断言启动参数就是这四项。`<profile>` 用 `%LOCALAPPDATA%\niubia\profiles\antigravity`，不复用用户默认 GEMINI_HOME，也不复用 T3 的 profile。`antigravitySessionMode` 把 `yolo` 和 `auto_edit` 改写成 `"default"`，因为 agy CLI 拒绝这两个会话模式。测试在 `full-access` 下仍然期望 `session/set_config_option` 的 `configId === "mode"` 值为 `"default"`。Niubia 不发送会话模式 `yolo`。YOLO 只是进程 argv `--dangerously-skip-permissions`，放在子命令 `acp` 之前。
- Codex：`codexAppServerArgs`（`apps/server/src/provider/codexLaunchArgs.ts`）在 `app-server` 后面追加 `-c thread_unload_delay_secs=0` 和 T3 的 marketplace 覆盖。那是 T3 卸载线程的策略。v1 的 argv 只有 `app-server`。不读取 `T3CODE_CODEX_LAUNCH_ARGS`。
- ZCode：T3 仓库没有 `provider-zcode`。不 spawn npm 包 `zcode-acp` 或 `zcode-acp-server`。直接 spawn `zcode app-server --stdio`。

Codex 完全授权的线上字段，按 `packages/effect-codex-app-server` 的生成 schema，两种拼写都要按方法使用：

- `thread/start` 与 `thread/resume` 的 `sandbox` 是字符串。`ClientRequest__SandboxMode` 与 `V2ThreadStartParams__SandboxMode` 都是 `"read-only" | "workspace-write" | "danger-full-access"`。完全授权发送 `approvalPolicy: "never"` 和 `sandbox: "danger-full-access"`。
- `turn/start` 在 T3 的 `CodexAdapterV2.buildCodexTurnStartParams` 里使用对象 `sandboxPolicy: { type: "dangerFullAccess" }`。`schema.test.ts` 里线程响应的 `sandbox` 也是 `{ type: "dangerFullAccess" }`。完全授权的 `turn/start` 发送 `approvalPolicy: "never"` 和 `sandboxPolicy: { "type": "dangerFullAccess" }`。不要把字符串 `"danger-full-access"` 塞进 `turn/start`，也不要把对象塞进 `thread/start`。
- 默认权限省略 `approvalPolicy` 和 `sandbox` / `sandboxPolicy`，让已安装的 Codex 用它自己的配置。不要照搬 `codexRuntimeModeTurnDefaults` 里 Supervised 的 `approvalPolicy: "untrusted"` 加 `sandboxPolicy: { type: "readOnly" }`。那个函数对 `full-access` 使用细粒度策略而不是 `"never"`，注释写明 `"never"` 会在客户端看见之前拒绝 browser 和 app 的批准请求。Niubia 没有这些工具，产品决定就是 `"never"` 加 danger-full-access。

Codex 线上没有 `jsonrpc` 成员。`packages/effect-codex-app-server/src/protocol.test.ts` 断言 `initialized` 编码为 `{"method":"initialized"}\n`，请求是 `{ id, method, params }`。实现必须沿用这个形状。ACP 则有 `"jsonrpc":"2.0"`（`packages/effect-acp/src/protocol.test.ts` 对 `session/cancel` 的断言）。

ZCode 也没有 `jsonrpc` 字段，但是另一套私有协议。社区桥接文档 `acp-extension-zcode` 的 `docs/PROTOCOL.md`（不是 T3 源码，也不是要依赖的 npm 包）记录的形状是：有 `id` 无 `method` 为响应，有 `id` 有 `method` 为请求，有 `method` 无 `id` 为通知。v1 使用的方法：

| 方法 | 用途 |
| --- | --- |
| `session/create` | `params.workspace.workspacePath`、`workspaceKey`，完全授权时加 `mode: "yolo"` |
| `session/resume` | 同一工作区上恢复 `sessionId` |
| `session/send` | `sessionId` + `content`。响应 `accepted: true` 只表示接受 |
| `session/stop` | 无 `id` 的通知，停止当前回合 |
| `session/subscribe` | `deliveryKind: "desktop-continuous"`，之后收 `session/event` |
| `session/setMode` | 只用于把 `mode` 设为 `"yolo"`。关闭完全授权不调用它，也不从读回值发明一个 off |
| `session/read` | 读 `settings.mode.current` 和 `settings.model.current.modelId` |
| `interaction/requestPermission` | 服务端发来的批准请求。开关关闭时交给用户；打开时用对方给出的 `allow_once` 选项回答，不发明选项 id |

该文档没有进程内切换模型的方法。v1 对 ZCode 换模型视为不能原地更新配置：停回合、停进程、新的 `session/create`，并注入有界转录。若以后的夹具证明存在原地方法，再改这一行，不改线程 id。`session/edit_user_message` 和 `session/retry_turn` 只覆盖最近一轮，且文档写明工作区文件不被动（`workspaceMode: "preserve"`）。它们不能当作检查点恢复，`can_rollback` 保持 0。

CLI 文档里 `zcode --prompt` 的缺省模式可能是 `yolo`。打开完全授权时 `mode` 为 `"yolo"`。关闭完全授权时重启进程，并在新的 `session/create` 上省略 `mode`。不把读回的 `"yolo"` 改写成一个不存在的 off，也不用 `"build"` 假装那就是监督模式。`session/list` 带 `workspace`。`deliveryKind: "desktop-continuous"` 来自桥接文档；本机 `app-server` 若不接受该字段，订阅改为不带 `deliveryKind`，不把桥的字段当成已经录音证实的合同。`interaction/requestUserInput` 收到即失败回合。

### 进程生命周期

一个 Codex `app-server` 进程服务本机所有 Codex 线程。完全授权写在每个线程的 `thread/start` 和 `turn/start` 上，不写在 argv 上。客户端请求 id 在这条 stdio 上唯一。服务端请求按其 `id` 回配对。通知按 `threadId` 路由。未归属帧只进日志。

Grok、Kiro、Antigravity 都是一线程一进程。姿态只决定 argv 或 `autopilot`，不把两个 `session/prompt` 交错到同一条 stdio。不要把关着完全授权的线程接到带 `--always-approve` 或 `--dangerously-skip-permissions` 的进程上。

空闲策略：回合结束并且检查点 outbox 已入队之后，进程最多再留 5 分钟。同时活着的空闲 provider 进程不超过 4 个，超出则按最近使用淘汰。Codex 共享进程不计入这 4 个，它跟随应用生命周期；应用退出时关闭它。淘汰时发送协议关闭（ACP `session/close`；Codex 不因单个线程空闲而退出），然后在 Windows 上执行 `taskkill /T /F /PID <pid>`。不使用 POSIX `kill(-pid)` 作为默认。下一次 `SendTurn` 若原会话还能 `session/resume`（ACP）或 `thread/resume`（Codex）或 `session/resume`（ZCode），就沿用 `native_session_id`。resume 失败则新开会话并注入有界转录，线程 id 不变。`session/resume` 属于 ACP 客户端（PR 7）。`thread/resume` 属于 Codex 客户端（PR 11）。

二进制不在 `PATH`：probe 把 `provider_status.status` 写成 `missing`，不下载。`SendTurn` 被拒绝。进程非零退出或管道断开：该会话上未结束的工具调用标为 `failed`，回合标为 `failed`，绑定该 pid 的 outbox 行 `retired`。不自动重跑刚刚失败的回合。下一次用户发送再决定 resume 还是新会话。

取消要等回合已经开始的信号，避免 T3 provider 文档里的 Early Stop：在 provider 登记 prompt 之前发出的取消会被忽略或把会话挂起。`CancelTurn` 若发生在 `turn.started` / `session` 活动之前，投影记 `cancel_requested`，等开始信号到达再发取消；若进程在开始前就退出，回合直接 `cancelled`。

| Provider | 取消 |
| --- | --- |
| Codex | 请求 `turn/interrupt` |
| ACP | 通知 `session/cancel`，无响应。Grok 额外带 T3 已使用的 `cancelTrigger: ctrl_c`（`GROK_ACP_CANCEL_META`），因为 Grok 会挡住过期的后台唤醒 |
| ZCode | 通知 `session/stop` |

### ACP 会话更新如何变成线程消息

Grok、Kiro、Antigravity 共用一个 ACP 客户端。协议版本用 `packages/effect-acp` 的 `PROTOCOL_VERSION = 2`。客户端发出的方法限于：`initialize`、`session/new`、`session/prompt`、`session/cancel`、`session/set_config_option`、`session/resume`、`session/close`。ACP v2 删除了 `session/set_mode`；`effect-acp` 的测试期望 v2 对 `session/set_mode` 返回 method not found（`-32601`）。不要用它表达权限。

`session/update` 的 `sessionUpdate` 映射：

| `sessionUpdate` | 投影 |
| --- | --- |
| `agent_message_chunk`、`agent_message` | 追加或补全 `role=assistant`、`kind=text`。流式阶段 `status=streaming` |
| `agent_thought_chunk`、`agent_thought` | `kind=thought`。UI 折叠，不算回复正文 |
| `tool_call`、`tool_call_update`、`tool_call_content_chunk` | `role=tool`，以 `tool_call_id` 合并。状态取对方的 status |
| `plan_update`、`plan_removed` | `kind=plan` |
| `usage_update` | 写到 `turns.input_tokens` / `output_tokens`，不另开一条聊天气泡 |
| `state_update` 且空闲、停止原因为回合结束 | 回合 `completed`，然后入队检查点。不把 thought 或 tool 的迟到更新算成新回合 |
| 其他或未知 | 保留原始 JSON 到调试日志的方法名和 kind，不进消息表 |

`session/request_permission`：开关关闭时插入 `kind=approval_request`，记下对方请求 `id` 与每个 `optionId`。用户通过 `AnswerApproval` 把 `provider_request_id` 与 `option_id` 原样送回。开关打开时，若选项里有 `allow_once`，effect 直接以该 `optionId` 回答，不再向用户要第二次确认。没有 `allow_once` 时仍然问用户。禁止用 `allow_always` 自动回答。Grok 的 `initialize` 带 `_meta.clientType = "extension"`，与 `GROK_ACP_INITIALIZE_META` 一致。

Kiro 在 `session/new` 之后、第一轮 `session/prompt` 之前写配置：`autopilot` 为 `on` 或 `off`，`model` 为所选模型。用户若另选了代理人格，再写 `mode`。人格和完全授权是两个字段。Grok、Kiro、Antigravity 换模型都发 `session/set_config_option`，不发送 `session/set_model`。`configId` 用会话广告的 model option id；Kiro 与 Antigravity 的 id 是 `"model"`，Grok 用广告 id，缺省才是 `"model"`。ACP v2 上 `session/set_model` 返回 `-32601`。不写会话模式 `yolo` 或 `auto_edit`。

ACP `initialize` 的客户端能力不要广告我们不实现的 fs 写和终端托管。三个 ACP 代理的工具在它们自己的进程里跑。我们的终端面板是用户的 shell，不是 ACP `terminal` capability。

### Codex 与 ZCode 和 ACP 的差别

| | ACP | Codex app-server | ZCode |
| --- | --- | --- | --- |
| 帧 | JSON-RPC 2.0，含 `jsonrpc` | JSON-RPC 形状，无 `jsonrpc` 字段 | 私有 NDJSON，无 `jsonrpc` 字段 |
| 新会话 | `session/new` | `thread/start` | `session/create` |
| 恢复 | `session/resume` | `thread/resume` | `session/resume` |
| 用户输入 | `session/prompt` | `turn/start` | `session/send` |
| 流 | `session/update` | `item/agentMessage/delta`、`item/started`、`item/completed`、`turn/completed` | `session/event`：`model.streaming`、`tool.updated`、`turn.completed`、`turn.failed` |
| 取消 | `session/cancel` | `turn/interrupt` | `session/stop` |
| 完全授权 | Grok/Antigravity 在 argv；Kiro 在 `autopilot` | `approvalPolicy` + sandbox 字段 | `mode: "yolo"` |
| 对话回滚 | 共享客户端不实现 | `thread/revert`，参数 `{ threadId, beforeTurnId }` | 不能用于检查点 |

Codex 文本增量来自通知 `item/agentMessage/delta`。回合边界是 `turn/started` 和 `turn/completed`。工具与命令批准是服务端请求 `item/commandExecution/requestApproval`、`item/fileChange/requestApproval`、`item/permissions/requestApproval`。开关打开且策略是 `never` 时，这些请求不应再出现；若仍然出现，回答拒绝并记一条错误，而不是静默允许。静默允许会把「协议没有执行完全授权」掩盖成应用自己的第二套策略。

ZCode 的 `model.streaming` 且 `kind=text_delta` 映射为 assistant 文本；`reasoning_delta` 映射为 thought；`tool_call` 与 `tool.updated` 映射为工具行。`turn.completed` 结束回合。`turn.failed` 失败。`seq` 只用于订阅续传，不暴露给 UI。

登录检测是被动的，不开会话，不启动 MCP，不打开登录流（`docs/internals/03_providers.md`）：

| Provider | 探测 | 未登录时 UI 只提示，不代劳 |
| --- | --- | --- |
| Codex | `codex app-server`，`initialize`，然后 `account/read` 或 `getAuthStatus`。不调用 `thread/start` | 让用户在终端里运行 `codex login` |
| Kiro | `kiro-cli whoami --format json`。T3 `packages/provider-kiro/src/server/status.ts` 把 `{"account":null}` 且退出码 1 视为未登录 | 文案沿用「Run `kiro-cli login`」，不代填 API key |
| Grok | 短命进程只做 ACP `initialize`，不 `session/new` | 让用户自己运行 Grok CLI 的登录 |
| Antigravity | 短命 `agy acp` 只 `initialize`。若 stdout/stderr 出现 Google 登录 URL，杀掉进程，记 `signed_out` | 不调用 `agy acp --login`，不内嵌页面。用户可在本应用终端里自己运行该命令 |
| ZCode | 短命 `zcode app-server --stdio`，发 `session/list`。认证错误则 `signed_out` | 不读取、不记录 `~/.zcode/v2/config.json` 的内容 |

模型目录：Kiro 用 `kiro-cli chat --list-models --format json`（T3 `status.ts` 已用它读账户模型）。Codex 在已经为了探测而 `initialize` 的进程上调用 `model/list`，然后退出，不保留这个探测进程。ACP 代理常常在 `session/new` 之后才广告模型（provider 文档里的 lazy config advertisement）。目录为空时，选择器允许保留上次成功会话写进 `provider_catalog` 的列表；没有列表时允许用户输入模型 id，第一次会话打开后再用广告结果刷新。不发送字面量 `"Default"` 作为模型 id。

### 交接与换模型

用户可见的 `threads.id` 不变。`provider_sessions` 追加一行，旧行标 `replaced`。不能把一个厂商的会话文件交给另一个厂商。

跨 provider 的 `SwitchProvider`：

1. 若有进行中的回合，决定先产生 `cancel_requested` 和取消 outbox。取消完成或 5 秒超时（超时则终止进程）之后，effect 报告 `TurnSettled`。
2. 下一次决定写入新的 `provider`、清空 `can_rollback`、插入 `kind=handoff` 的消息，并入队 `spawn_and_inject`。
3. worker 启动目标进程，打开新的原生会话，把有界转录放进第一轮用户内容。用户这次要发送的新文本如果还没有，就只注入转录，不编造请求。下一次 `SendTurn` 的正文原样附在转录后面，绝不被截短。

同一 provider 换模型：

| Provider | 行为 |
| --- | --- |
| Codex | 保持 `app-server` 进程和原生 thread。下一轮 `turn/start` 带新的 `model`。T3 的 `buildCodexTurnStartParams` 已经把 `model` 放在每一轮上 |
| Grok | 保持 ACP 会话，`session/set_config_option`，`configId` 为广告的 model id，缺省 `"model"`。不发送 `session/set_model` |
| Kiro | `session/set_config_option`，`configId` 为 `"model"` |
| Antigravity | `session/set_config_option`，`configId` 为 `"model"`。不写 `mode=yolo` |
| ZCode | 不能证明可以原地更新。重启进程，新会话，注入转录 |

原地更新失败时，按 ZCode 的路径降级：重启该 provider 进程，线程 id 不变，注入转录。

有界转录跟 T3 的便携交接不是同一算法。`docs/user/portable-handoffs.md` 写明 T3 的交接是预算内的选择，不是代理写的摘要，并且可以靠 T3 的读线程工具取回省略的原文。v1 不注入 MCP，所以没有这条退路。`ContextHandoffService.summarizeDeltaItem` 和 `selectHistory`（`packages/provider-core/src/server/handoffBudget.ts`，`DEFAULT_HANDOFF_TOKEN_CAP = 16_000`，夹在 1 024 到 64 000）只作为预算和压缩行的先例。

`niubia-core` 的 `handoff::bound_transcript`：

- 计费：每个 UTF-8 字节算 1 个 token。T3 的默认是 16 000 token，字节帽 64 000。v1 用字节，默认预算 16 000 字节，可配置下限 4 096，上限 64 000。保留额是 `min(预算/4, 预算)`。不调用模型来写摘要。
- 从最新回合往回取，逐字放入，直到 8 个回合或 12 000 字节，取先到者。逐字部分保留用户和助手正文。工具只保留名字、一行输入，以及最多 2 KiB 的输出。失败和取消的回合如果用户看得见，也保留。不复制厂商推理原文和附件字节。
- 更早的回合压成摘要：每条一行，空白折叠，240 个字符后截断，前缀 `- User:`、`- Assistant:`、`- Command:`、`- File change:`。这是 `summarizeDeltaItem` 的形状。头部写明覆盖的回合序号和「更早的原文没有保留」。
- 产物是一段文本，放进新会话的第一条用户内容，用固定分隔符和真正的用户请求分开。分隔符告诉模型这段是历史上下文，不是新的指令优先级。

### 回合序列

```mermaid
sequenceDiagram
  participant UI as Desktop
  participant O as Orchestrator
  participant D as Decider
  participant DB as SQLite
  participant W as EffectWorker
  participant P as Provider
  UI->>O: SendTurn
  O->>D: decide
  D-->>O: receipt + TurnAccepted + outbox start_turn
  O->>DB: 一个事务
  DB-->>O: commit
  O-->>UI: 回执 accepted
  O->>W: 车道出队
  W->>P: spawn 或 resume，然后 prompt
  P-->>W: 流式 token
  Note over W: 内存尾部合并，不按 token 写库
  P-->>W: 回合结束
  W->>O: TurnSettled
  O->>DB: 一次写入合并后的正文 + outbox capture_checkpoint
  O-->>UI: 回合结束，检查点 pending
  W->>W: git commit-tree + update-ref
  W->>O: CheckpointCaptured
  O->>DB: checkpoint captured
```

UI 在回执时把发送按钮从「发送中」放开，但回合徽章仍是运行。徽章以 `turns.status` 为准，不以本地计时器为准。检查点未捕获时，线程结算状态是 `checkpoint_pending`。晚到的捕获不得把回合重新标成运行，也不得延长记录下来的 provider 耗时。这是架构文档里「回合结束」和「后续工作结束」两个里程碑。

### 跨 provider 交接序列

```mermaid
sequenceDiagram
  participant UI as Desktop
  participant O as Orchestrator
  participant D as Decider
  participant DB as SQLite
  participant W as EffectWorker
  participant P as 当前进程
  participant Q as 目标进程
  UI->>O: SwitchProvider
  O->>D: decide
  D-->>O: receipt + outbox cancel_then_spawn
  O->>DB: 一个事务
  DB-->>O: commit
  O-->>UI: 回执 accepted，同一 thread id
  O->>W: 车道出队
  W->>P: cancel 或 interrupt，超时则 taskkill /T /F
  W->>Q: 按目标 argv spawn
  Q-->>W: 新 native session id
  W->>Q: 第一条用户内容 = bound_transcript
  W->>O: EffectReport SessionReady
  O->>DB: 提交新会话
```

交接提交之后，旧检查点的 `native_session_id` 与当前会话不同，`RestoreCheckpoint` 被拒绝。工作树和线程 id 不动。

### 中途打开 Antigravity 或 Grok 的完全授权

```mermaid
sequenceDiagram
  participant UI as Desktop
  participant O as Orchestrator
  participant D as Decider
  participant DB as SQLite
  participant W as EffectWorker
  participant Old as 旧进程
  participant New as 新进程
  UI->>O: SetFullAccess enabled=true
  O->>D: decide
  D-->>O: receipt + outbox replace_process
  O->>DB: 一个事务
  DB-->>O: commit
  O-->>UI: 回执 accepted
  O->>W: 车道出队
  W->>Old: taskkill /T /F
  Note over New: Grok argv 是 grok agent --always-approve stdio<br/>Antigravity argv 是 agy --dangerously-skip-permissions acp
  W->>New: 以完整 argv spawn
  New-->>W: 新 ACP session
  W->>New: 注入 bound_transcript
  W->>O: EffectReport SessionReady
```

Kiro 不走这张图。`SetFullAccess` 对 Kiro 入队 `session/set_config_option`，`configId=autopilot`，值为 `on` 或 `off`，进程和 argv 保持 `kiro-cli acp --agent-engine=v3 --auth-method=cli`。Codex 不重启，下一轮 `turn/start` 带上或去掉 `approvalPolicy: "never"` 与 `sandboxPolicy.type = dangerFullAccess`。ZCode 打开时重启进程，新的 `session/create` 带 `mode: "yolo"`。ZCode 关闭时重启进程，新的 `session/create` 省略 `mode`，不发明 `"off"`，也不把 `session/setMode` `"build"` 当作关闭。只有 Grok 的 `grok agent --always-approve stdio` 和 Antigravity 的 `agy --dangerously-skip-permissions acp` 在中途翻转时重启进程并重接线程。

关掉 Grok 或 Antigravity 是同一条路径：提交之后由 effect worker 用默认 argv 重新 spawn，再注入转录。不尝试在一个已经带 `--always-approve` 的进程里收回授权。

### 检查点与 worktree

创建线程的 outbox 在用户选定的 git 仓库上执行 `git worktree add -b niubia/<短 id> %LOCALAPPDATA%\niubia\worktrees\<thread-id> HEAD`。分支和目录都在我们的状态目录里，不在用户当前检出里堆工作树。失败则线程进入 `error`，不启动 provider。

捕获发生在回合结束之后，使用单独的 `GIT_INDEX_FILE`，避免碰到用户的 index：

1. 把工作树里已跟踪的改动和未忽略的未跟踪文件写入临时 index。
2. `git write-tree`，再 `git commit-tree`。这个提交不在任何分支上。
3. `git update-ref refs/niubia/checkpoints/<thread-id>/<ordinal> <tree-commit>`。

ref 前缀不用 T3 的 `refs/t3/orchestration-v2/checkpoints`（`CheckpointService.ts` 里的 `CHECKPOINT_REFS_PREFIX`）。恢复前先把当前树写到 `refs/niubia/pre-restore/<id>`，以便恢复本身失败时可以放回去。捕获失败把检查点标为 `missing` 并留下错误类别，不阻塞用户读已完成的回合。下一次发送仍然可以在车道上排在失败记录之后。

恢复：

- decider 看到 `can_rollback = 0` 立即拒绝，工作树字节不变。
- Codex 的 `can_rollback = 1` 仅当当前 `native_session_id` 就是产生该检查点的会话。worker 按 `CodexThreadRevert.revertCodexThread` 的做法分页 `thread/turns/list`，然后请求 `thread/revert`，参数是 `ClientRequest__ThreadRevertParams`：`{ threadId, beforeTurnId }`。schema 说明此调用只替换持久化的对话历史，不回滚本地文件。协议调用成功之后，才把隐藏 ref checkout 到工作树。协议失败则 git 不动。
- ACP 三个代理可以恢复，但不是原地截断对话。worker 打开替换会话，注入有界转录，会话就绪之后才 `git read-tree`。这是相对 T3 `rollbackThread` / `ensureRollback` 的同一条替换会话路径，不是「ACP 不能回滚」。
- ZCode 的 `can_rollback` 为 0。检查点仍然捕获，供只读 diff 使用。恢复被拒绝，工作树不动。

### 终端

`native/libghostty-vt` 是终端仿真 C ABI，不是 PTY。树里只有头文件、`LICENSE`（MIT，Copyright 2024 Mitchell Hashimoto 与 Ghostty 贡献者）和 `VERSION`（`3ff6d08fad56f2d6b81420a27bdc56ee707b453e`），没有现成的 `.lib`。`vt.h` 写明 API 未完成、还会变。`ghostty_terminal_new`、`ghostty_terminal_free`、`ghostty_terminal_vt_write` 负责屏幕、回滚和转义序列。`ghostty_terminal_vt_write` 同步调用效果回调，回调不得重入 `ghostty_terminal_vt_write`，也不得长时间阻塞。

因此：

- Windows PTY 用 ConPTY（`CreatePseudoConsole`）。`portable-pty` 只作为非 Windows 编译目标的 PTY 后端备选，不替换仿真器。v1 不验收 macOS 和 Linux，但 `terminal::Pty` trait 把 ConPTY 关在 `cfg(windows)` 后面，core 的其余部分不调用 Win32。
- 每个终端一个所有者线程，持有 `GhosttyTerminal`。PTY 输出在这个线程上写入 `ghostty_terminal_vt_write`。回调只把损坏区域拷进无锁双缓冲，然后通知 GPUI 重画。GPUI 主线程只读最新帧。
- 按键经 `ghostty/vt/key/encoder.h` 编码后写入 PTY 输入。
- GPUI Kit 没有 PTY 终端控件。`terminal_view` 是自绘元素，按仿真器的单元格上色。不启用 Kitty 图形的图片路径作为 v1 要求。

### Git diff、commit、push

三者都作用在该线程的 worktree 上，不作用在用户原来的检出上。

- `GitDiff`：worker 运行 `git status --porcelain=v1 -z` 和 `git diff`，以及 `git diff --cached`。补丁超过 256 KiB 时截断并记 `truncated=true`。正文写入 `diffs/<command-id>.patch`，库里只存路径。UI 用只读 `Diff` 显示。
- `GitCommit`：`git add -A` 之后 `git commit -m`。不带 `--no-verify`。钩子失败就把 git 的退出码和截断到 2 000 字符的尾部放进错误，不把钩子输出写进 info 日志。
- `GitPush`：`git push` 当前分支。没有 upstream 时拒绝并显示 git 的说明，不猜测远程。凭据留给用户已经配置的 Git Credential Manager 或 ssh-agent。应用不存储令牌，不解析 `https://user:password@`。

没有创建 pull request 的命令。

### UI shell

桌面启动调用 `gpui_kit::init`，窗口包在 `Root` 里，以便主题、对话框和 `TextView` 的选择菜单可用。布局：

| 区域 | 控件 |
| --- | --- |
| 线程列表 | `Sidebar`，行用虚拟 `List`。标题、provider 徽章、`Badge` 显示 `running` / `checkpoint_pending` / `error` |
| 转录 | `MessageScroller`（尾随）。每行 `Message` + `Bubble`。正文 `TextView::markdown`，助手流式开 `stream_fade(true)`。thought 用 `Marker` 折叠 |
| 链接 | `TextView` 的 `on_link_click` 调用 `cx.open_url`。不安装 webview |
| 输入 | `Editor` 作为 composer。发送是 `Button`。空文本不提交 |
| 模型与 provider | `Select`。Kiro 的代理人格是第二个 `Select`，绑定 `mode` 配置，不绑定权限 |
| 完全授权 | `Checkbox`。0.11 组件目录没有单独列出 Switch；若 0.11.x 导出 `Switch`，desktop 改用它，命令不变。标签写厂商机制，例如「Grok --always-approve」 |
| Diff | `Dock` 里的只读 `Diff` |
| 终端 | `Dock` 里的自绘面板 |
| 设置 | Kit 的 `Settings` 页：语言、内置 `Theme`、五个二进制的探测状态 |
| 命令面板 | `Command`：新线程、取消、焦点到终端、打开设置 |

主题只用内置主题（文档中的 Default、Catppuccin、Tokyo Night 等一类），可跟随系统。不导入 VS Code 主题 JSON，不读 `~/.t3/userdata/themes`。

字符串在 `niubia-desktop` 的 `i18n` 表里，键固定，语言只有 `en` 和 `zh`。不把 GPUI 的组件文案当作产品翻译。窗口标题是 `Niubia`。关于页写 MIT，并写明本程序不是 T3 Code，不隶属 T3 Tools, Inc.（`TRADEMARK.md` 禁止把 T3 Code、T3 Connect、T3 Tools、字标、`assets/` 图标和 `t3.codes` 用作自己的品牌）。

文件选择用操作系统目录对话框。若 GPUI 0.11 没有稳定的目录 API，`rfd` 只放在 `niubia-desktop`。core 接收已经选好的路径。

### 错误与重启

投影里的 provider 状态：`unknown`、`missing`、`signed_out`、`ready`、`probe_failed`。设置页和 composer 都读这个状态。`probe_failed` 与 `missing` 分开，避免把「进程崩溃」说成「没安装」。

| 现象 | 行为 |
| --- | --- |
| `PATH` 上没有二进制 | `missing`。命令拒绝 `binary_missing`。设置页给出要安装的可执行文件名，不给下载 URL 的安装器 |
| 未登录 | `signed_out`。拒绝 `not_signed_in`。提示用户在自己的终端运行厂商登录命令 |
| 进程在回合中退出 | 打开的工具调用 `failed`，回合 `failed`，outbox `retired`。不自动重试 |
| 协议帧解析失败 | 丢掉该帧，对每个 `(provider, method)` 记一次 warning。Codex 客户端对无法解码的通知也是每客户端每种失败警告一次 |
| 恢复检查点但 provider 不能回滚对话 | 回执拒绝。磁盘无写入 |
| worktree 创建失败 | 线程 `error`。不 spawn 代理 |

应用退出：orchestrator 拒绝新命令，等待每条车道最多 2 秒，然后对每个子进程执行 `taskkill /T /F`。不在退出路径上等待模型回合。不使用 POSIX 进程组作为 Windows 默认。

## API / Interface Changes

这是新进程，没有旧的 T3 RPC 要兼容。进程内 API：

```rust
pub struct CoreApi {
    // 实现隐藏通道。Clone 便宜，可交给 GPUI 回调。
}

impl CoreApi {
    pub fn submit(&self, command: Command) -> impl Future<Output = Receipt>;
    pub fn query(&self, query: Query) -> impl Future<Output = QueryResult>;
    pub fn subscribe(&self) -> impl Stream<Item = Snapshot>;
}

pub struct Receipt {
    pub command_id: CommandId,
    pub accepted: bool,
    pub reason: Option<RejectReason>,
}

pub enum Query {
    ListThreads,
    GetThread { thread_id: ThreadId },
    ListMessages { thread_id: ThreadId, after_ordinal: i64 },
    ProviderStatuses,
    Settings,
}
```

`submit` 在命令被接受或拒绝后返回，不等待 provider。`Snapshot` 带 `revision`。desktop 把 revision 放进视图，忽略旧快照。

`DomainEvent` 至少包括：`ThreadCreated`、`TurnAccepted`、`TurnQueued`、`TurnCompleted`、`TurnFailed`、`TurnCancelled`、`MessageAppended`、`ProviderSessionOpened`、`ProviderSessionClosed`、`FullAccessChanged`、`ModelChanged`、`ProviderSwitched`、`CheckpointPending`、`CheckpointCaptured`、`CheckpointRestoreRejected`、`CheckpointRestored`、`TerminalOpened`、`TerminalClosed`、`GitOpAccepted`。事件是审计和调试用的有界日志。UI 渲染 `Snapshot`，不从事件自行折叠状态。

## Data Model Changes

新库，`user_version` 从 1 开始。只有 `niubia-core` 自己的迁移。下面的表是 v1 全集，不是 T3 投影的子集拷贝。

```sql
CREATE TABLE schema_migrations (
  version INTEGER PRIMARY KEY,
  applied_at TEXT NOT NULL
);

CREATE TABLE threads (
  id TEXT PRIMARY KEY,
  title TEXT NOT NULL DEFAULT '',
  workspace_path TEXT NOT NULL,
  worktree_path TEXT,
  branch TEXT,
  provider TEXT NOT NULL,
  model TEXT,
  kiro_agent TEXT,
  full_access INTEGER NOT NULL DEFAULT 0,
  status TEXT NOT NULL,
  active_turn_id TEXT,
  revision INTEGER NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE turns (
  id TEXT PRIMARY KEY,
  thread_id TEXT NOT NULL REFERENCES threads(id),
  ordinal INTEGER NOT NULL,
  provider TEXT NOT NULL,
  model TEXT,
  native_session_id TEXT,
  status TEXT NOT NULL,
  user_text TEXT NOT NULL,
  started_at TEXT,
  ended_at TEXT,
  input_tokens INTEGER,
  output_tokens INTEGER,
  error_code TEXT,
  error_message TEXT,
  UNIQUE(thread_id, ordinal)
);

CREATE TABLE messages (
  id TEXT PRIMARY KEY,
  thread_id TEXT NOT NULL REFERENCES threads(id),
  turn_id TEXT REFERENCES turns(id),
  ordinal INTEGER NOT NULL,
  role TEXT NOT NULL,
  kind TEXT NOT NULL,
  body TEXT NOT NULL,
  tool_call_id TEXT,
  tool_name TEXT,
  status TEXT,
  created_at TEXT NOT NULL,
  UNIQUE(thread_id, ordinal)
);

CREATE TABLE provider_sessions (
  id TEXT PRIMARY KEY,
  thread_id TEXT NOT NULL REFERENCES threads(id),
  provider TEXT NOT NULL,
  native_session_id TEXT,
  argv_json TEXT NOT NULL,
  pid INTEGER,
  cwd TEXT NOT NULL,
  full_access INTEGER NOT NULL,
  model TEXT,
  status TEXT NOT NULL,
  can_rollback INTEGER NOT NULL DEFAULT 0,
  started_at TEXT NOT NULL,
  exited_at TEXT,
  exit_code INTEGER
);

CREATE TABLE checkpoints (
  id TEXT PRIMARY KEY,
  thread_id TEXT NOT NULL REFERENCES threads(id),
  turn_id TEXT REFERENCES turns(id),
  ordinal INTEGER NOT NULL,
  native_session_id TEXT,
  git_ref TEXT NOT NULL,
  status TEXT NOT NULL,
  created_at TEXT NOT NULL,
  UNIQUE(thread_id, ordinal)
);

CREATE TABLE worktrees (
  thread_id TEXT PRIMARY KEY REFERENCES threads(id),
  repo_path TEXT NOT NULL,
  worktree_path TEXT NOT NULL,
  branch TEXT NOT NULL,
  base_commit TEXT
);

CREATE TABLE outbox (
  id INTEGER PRIMARY KEY,
  thread_id TEXT,
  kind TEXT NOT NULL,
  payload_json TEXT NOT NULL,
  status TEXT NOT NULL,
  attempts INTEGER NOT NULL DEFAULT 0,
  lane_order INTEGER NOT NULL,
  created_at TEXT NOT NULL
);

CREATE TABLE command_receipts (
  command_id TEXT PRIMARY KEY,
  thread_id TEXT,
  accepted INTEGER NOT NULL,
  reason TEXT,
  accepted_at TEXT NOT NULL
);

CREATE TABLE events (
  id INTEGER PRIMARY KEY,
  thread_id TEXT,
  type TEXT NOT NULL,
  payload_json TEXT NOT NULL,
  created_at TEXT NOT NULL
);

CREATE TABLE provider_status (
  provider TEXT PRIMARY KEY,
  status TEXT NOT NULL,
  binary_path TEXT,
  detail TEXT,
  checked_at TEXT NOT NULL
);

CREATE TABLE provider_catalog (
  provider TEXT NOT NULL,
  model_id TEXT NOT NULL,
  display_name TEXT NOT NULL,
  PRIMARY KEY (provider, model_id)
);

CREATE TABLE terminals (
  id TEXT PRIMARY KEY,
  thread_id TEXT REFERENCES threads(id),
  cwd TEXT NOT NULL,
  pid INTEGER,
  cols INTEGER NOT NULL,
  rows INTEGER NOT NULL,
  status TEXT NOT NULL
);

CREATE TABLE settings (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
);
```

`PRAGMA journal_mode=WAL`，`foreign_keys=ON`，`busy_timeout=5000`。`events` 每个线程只留最近 1 024 行，在同一事务末尾删除更旧的行。删除它们不影响投影。文档化的不变量：不能从 `events` 重建 `threads` 或 `messages`。这正是不导入 T3 库的原因。

`threads.status`：`creating`、`idle`、`running`、`checkpoint_pending`、`error`。`turns.status`：`queued`、`running`、`cancel_requested`、`completed`、`cancelled`、`failed`。`checkpoints.status`：`pending`、`captured`、`missing`、`restored`。`outbox.status`：`pending`、`running`、`done`、`retired`、`failed`。

不建的表：账户、配对、访客链接、workflow、issue、PR 评审、遥测出箱、密钥提供者。

## Alternatives Considered

### 继续用 Electron，只把服务改成 Rust

服务换掉之后，Chromium 和 V8 仍在。用户拒绝的是这个运行时，不是某一层的语言。桌面若仍是现有 `apps/desktop` 的 web 渲染器，就还要维持一套前端状态，和「UI 不是事实来源」相冲突。否决。

### Rust core 加 Wry webview 画 UI

GPUI Kit 的 `gpui-webview` 是实验性的，Windows 上还要关掉 DirectComposition 才能看见子视图，并且原生视图会盖住同一矩形里的 GPUI 元素。产品明确不做应用内浏览器。用 webview 承载整个 shell 会把 HTML/CSS 运行时带回来，只是从 Electron 换成 WebView2。否决。转录里的 HTML 用 `TextView`，链接用 `cx.open_url`。

### 导入 T3 的 SQLite 或重放它的事件日志

`docs/internals/01_architecture.md` 写明有界事件日志不能重建投影，schema 变化在启动时就要能解码旧历史。那是 118 个迁移文件加上 `Migrations/OrchestrationV2/` 的包袱，而且会把 T3 Connect、workflow 和遥测表的形状带进新程序。产品已经决定新 schema、无导入器。否决。

共用一个 ACP 客户端，而不是三个拷贝，是同一类取舍的反向选择：Grok、Kiro、Antigravity 的差异限制在 argv 和会话配置表里。把厂商分支写进帧解析器会重复 T3 试图在通用 ACP 适配器里避免的问题。Codex 和 ZCode 因为根本不是 ACP，才分开。

终端若只用 `portable-pty` 而不链 `libghostty-vt`，就还要自己做转义解析、回滚和重排。现有 C ABI 正好是仿真器，缺的是 PTY 和已经编译的静态库。所以保留 ABI，PTY 另做，而不是用 PTY 库替换仿真器。

## Security & Privacy Considerations

威胁模型是单用户、单机、没有监听端口。本地 GPUI 进程视为可信。不可信的是 provider 子进程、仓库里的 git 钩子，以及用户粘贴进终端的内容。

| 威胁 | 处理 |
| --- | --- |
| 完全授权没有第二次确认 | 产品决定。开关默认关。开着时 `StatusBar` 持续显示厂商机制名。Grok 与 Antigravity 的开关对应真实 argv，不是应用内自动点击批准 |
| 未来套接字被同机其他用户调用 | v1 不绑定。第一个绑定的版本必须先认证再接受 `Command`。`EffectReport` 永远不从套接字进入 |
| 子进程经 shell 注入 | argv 数组，`cmd.exe` 不参与。工作目录是该线程的 worktree |
| 日志泄露提示词或令牌 | info 只记 provider、方法名、退出码、字节长度、线程 id。不记 `session/send` 正文、批准请求的 `input`、环境变量、git remote URL。调试日志即使打开也不写 `Authorization` 头；ZCode 配置文件不读入日志 |
| 检查点恢复把文件回滚了但对话没回滚 | decider 在 `can_rollback=0` 时拒绝。worker 先协议、后 git |
| Antigravity profile 与用户或 T3 的配置混用 | 独立 `--gemini-dir`。不复制 T3 MCP 端点环境变量（T3 测试里的 `T3_ACP_MCP_*` 不设置） |
| 推送凭据被应用保存 | 不保存。push 是一次 `git push`，失败原文截断后只进该命令的错误字段 |
| 商标与仿冒 | 名称 `Niubia`。不使用 `TRADEMARK.md` 列出的名称、字标、图标、域名 |

权限开关不构成沙箱。Codex 的 `danger-full-access`、Grok 的 `--always-approve`、Kiro 的 Autopilot、Antigravity 的 `--dangerously-skip-permissions`、ZCode 的 `yolo` 都是厂商语义。应用不额外拦截它们已经允许的命令。

## Observability

`tracing` 写 JSON 行到 `%LOCALAPPDATA%\niubia\logs\niubia.jsonl`，10 MB 旋转，保留 5 个文件。字段：时间、级别、target、`thread_id`、`provider`、`command_type`、`exit_code`、`duration_ms`。没有 PostHog、没有 `ingest.t3.codes`、没有 Axiom、没有 OTLP、没有崩溃上传。不读取 `T3CODE_TELEMETRY_ENABLED` 或 `DO_NOT_TRACK`，因为没有对应的发送器。

不导出指标。进程内只保留 orchestrator 队列深度和每线程 outbox 滞留，显示在设置页的诊断区，供本机查看。队列深度超过 100 或某条 outbox 停留超过 60 秒时，把一条 warning 写入同一个日志文件。没有远程告警。

协议夹具测试失败是开发期信号，不是用户遥测。

## Rollout Plan

v1 没有安装器，也没有自动更新。开发者在 Windows 上 `cargo build --release -p niubia-desktop`。没有功能旗标服务。五个 provider 的界面可以在二进制缺失时自然隐藏动作：按钮在，点击得到 `binary_missing`。不需要远程关停开关。

回滚就是停用这个二进制并删掉 `%LOCALAPPDATA%\niubia`。它与 T3 的目录不相交，卸载不影响 T3 Code。没有数据库迁移回滚到 T3 的路径，因为从不读取那个库。

验收只在 Windows 上做：创建线程、worktree 出现在状态目录、缺二进制的拒绝、五个 CLI 至少各一条冒烟（有二进制的机器上）、Grok 与 Antigravity 打开开关后进程 argv 变化、Kiro 的 `autopilot` 配置变化且 argv 不变、Codex `turn/start` 的字段拼写、ZCode `mode:"yolo"`、检查点 ref 不在用户分支上、ACP 恢复被拒绝且工作树哈希不变、链接用系统浏览器打开、中英文字符串和两个内置主题可切换。

## Risks

| 严重性 | 风险 | 缓解 |
| --- | --- | --- |
| 高 | 完全授权没有第二次确认，argv 级开关会放过程序直到进程被换掉 | 默认关；状态栏常驻；只有 Grok 和 Antigravity 重启进程，避免半开的 stdio |
| 高 | GPUI Kit 0.11 在 1.0 前破坏 API | 依赖锁在 0.11.x；UI 全部在 `niubia-desktop`；core 测试不启动窗口 |
| 高 | `libghostty-vt` API 不稳定，且树里没有编译产物 | 按 `VERSION` 的提交构建静态库；单所有者线程；回调不重入 |
| 中 | ZCode 协议私有且会漂移；厂商缺省可能已经是 yolo | 夹具来自本机 `zcode app-server --stdio` 的录音；UI 显示 `session/read` 的模式；不猜测更安全的模式名 |
| 中 | Codex `sandbox` 字符串和 `sandboxPolicy` 对象容易送错方法 | 上文的方法表；针对两种 schema 的单元测试 |
| 中 | ACP 与 ZCode 不能恢复检查点，用户会以为功能坏了 | 捕获仍做；恢复按钮在 `can_rollback=0` 时禁用并解释 |
| 中 | 交接摘要丢掉早期细节，又没有读线程工具 | 最近 8 个回合或 12 000 字节逐字；T3 的默认是 16 000 token，字节帽 64 000；v1 用字节并且默认 16 000 字节；用户请求不截短 |
| 中 | orchestrator 上的同步 SQLite 被一次大事务堵住 | 事务里只有行写入；补丁落在文件里；按键不入库；禁止在决定里做 I/O |
| 低 | v1 不验收 macOS/Linux，ConPTY 代码意外漏进通用路径 | `Pty` trait 与 `cfg(windows)`；CI 若只有 Windows，至少 `cargo check` 核心逻辑时用一个空 PTY stub |
| 低 | 品牌被看成官方 T3 Code | `TRADEMARK.md` 的限制写进关于页；不用其图标和名称 |

## Open Questions

本文所依据的产品决定均已关闭。远程监听和移动客户端的方向在 Future，不再作为未决问题。没有新的产品问题。

## References

- `D:\opensource\t3code\docs\internals\01_architecture.md`：所有权、decider 不做 I/O、单事务提交、回执语义、检查点与对话回滚。
- `D:\opensource\t3code\docs\internals\02_effect-services.md`：T3 的 Effect 服务分层。Niubia 不移植 Effect。留下的是「传输只解码、调用、映射错误」以及错误属性不携带原始载荷。
- `D:\opensource\t3code\docs\internals\03_providers.md`：能力必须真实，不伪造权限模式，被动健康检查，回滚前不得改文件。
- `D:\opensource\t3code\docs\user\telemetry.md`：被删除的 PostHog、Axiom、OTLP、崩溃和移动活动发布。
- `D:\opensource\t3code\docs\internals\06_t3-connect.md`：被删除的 Clerk、relay Worker、DPoP 和隧道。
- `D:\opensource\t3code\docs\user\portable-handoffs.md`，以及 `apps/server/src/orchestration-v2/ContextHandoffService.ts`、`packages/provider-core/src/server/handoffBudget.ts`：交接预算与 `summarizeDeltaItem`。v1 的摘要策略是有意偏离「只做选择、不写摘要」。
- `D:\opensource\t3code\packages\provider-grok\src\server\acpSupport.ts`：`grokAcpSpawnArgs`。
- `D:\opensource\t3code\packages\provider-kiro\src\server\acpSupport.ts`：`KIRO_ACP_ARGS`、`kiroAutopilotValue`、`KIRO_AUTOPILOT_CONFIG_ID`、`KIRO_MODEL_CONFIG_ID`、`KIRO_AGENT_CONFIG_ID`。
- `D:\opensource\t3code\apps\server\src\provider\acp\AntigravityAcpSupport.ts`：`antigravitySessionMode`。`apps/server\src\provider\antigravityAuthSupport.ts`：`buildAntigravityAcpSpawnInput`。`apps/server/src/provider/Drivers/AntigravityDriver.test.ts`：`agy acp` 的四段参数。
- `D:\opensource\t3code\packages\effect-codex-app-server`：`ClientRequest__SandboxMode`、`ClientRequest__ThreadRevertParams`、`protocol.test.ts` 的无 `jsonrpc` 编码、`CodexAdapterV2.codexRuntimeModeTurnDefaults` 与 `buildCodexTurnStartParams`、`apps/server/src/provider/CodexThreadRevert.ts` 的 `revertCodexThread`。
- `D:\opensource\t3code\packages\effect-acp\src\_generated\meta.gen.ts`：`AGENT_METHODS`、`CLIENT_METHODS`、`PROTOCOL_VERSION`。
- `D:\opensource\t3code\native\libghostty-vt\include\ghostty\vt.h` 与 `vt/terminal.h`。
- `D:\opensource\t3code\TRADEMARK.md`。
- GPUI Kit 0.11：https://gpui-kit.com/docs ，https://gpui-kit.com/docs/installation ，https://gpui-kit.com/docs/webassembly ，https://gpui-kit.com/docs/webview ，https://gpui-kit.com/component/text-view ，组件索引中的 `Bubble`、`Message`、`MessageScroller`、`Diff`、`Dock`、`Command`、`Editor`、`Sidebar`、`Settings`、`Theme`。
- ZCode 私有协议的社区记录（不作为 crate 依赖）：https://github.com/Leeeon233/acp-extension-zcode/blob/HEAD/docs/PROTOCOL.md 。官方 CLI 入口形状见 zai-org/ZCode 的 `apps/zcode-cli/docs/usage/02-cli-reference.md`。

## Key Decisions

1. **两个 crate，core 不依赖 GPUI。** 远程和无头以后只能加在 core 外面。v1 桌面进程内调用，避免现在就做一套 UI 私有状态。
2. **单 orchestrator、单 rusqlite 连接、事务后效果。** 直接保留 `Orchestrator` / `EventSink` / `EffectWorker` 的不变量，不引入连接池，也不把 I/O 放进 `decide`。
3. **新库、新目录、不导入。** T3 投影不能从有界日志重建，118 个迁移不是资产。状态目录是 `%LOCALAPPDATA%\niubia` 或 `NIUBIA_HOME`。
4. **五个后端，一条 ACP 实现。** Codex 与 ZCode 分开，因为帧和权限机制都不同。不把 `yolo` 会话模式发给 agy。
5. **完全授权用厂商机制，默认用厂商缺省。** Grok 与 Antigravity 的中途翻转重启进程。Kiro 改 `autopilot`。Codex 在 `thread/start` / `thread/resume` 上用字符串 `danger-full-access`，在 `turn/start` 上用 `sandboxPolicy.type = dangerFullAccess`，两者都配 `approvalPolicy: "never"`。ZCode 用 `mode: "yolo"`。没有第二次确认。
6. **线程 id 稳定，原生会话可丢弃。** 跨 provider 必开新会话并注入有界转录。同一 provider 能原地改配置就保留会话，否则重启进程。ZCode 换模型走重启。转录是本地确定性摘要加近期逐字，不调用另一个模型，也不注入 MCP。
7. **检查点是隐藏 ref。** Codex 先 `thread/revert`，失败则工作树哈希不变，成功后才 `read-tree`。ACP 用替换会话加有界转录，会话就绪后才改工作树。ZCode 只捕获不恢复。这不是「ACP 不能回滚」。
8. **仿真器用 libghostty-vt，PTY 用 ConPTY。** Kit 没有终端控件，所以自绘。不采用 Wry。
9. **命令形状现在就按可序列化消息设计，但 v1 不监听。** `TerminalWrite` 有形状，按键字节不进 SQLite。`EffectReport` 与用户命令类型分离，为以后「先认证再接受命令」留边界。
10. **MIT 与自有品牌。** 不用 T3 Code 的名称、字标和图标。分发是开发机上的 `cargo build`。

## PR Plan

下列 PR 都在新仓库 `D:\opensource\niubia`，不针对 `D:\opensource\t3code`。每个 PR 可以单独审查、单独合并，测试在该 PR 的范围内是绿的。

### PR 1 — Workspace 与纯领域类型

- 标题：`Add niubia-core message types and a GPUI-free workspace`
- 文件：根 `Cargo.toml`，`crates/niubia-core` 的 `ids`、`command`、`event`、`model`，`crates/niubia-desktop` 仅含一个能开窗的 `main.rs` 占位，`LICENSE`，关于品牌的短 `README`。
- 依赖：无。
- 说明：建立 workspace。`Command`、`EffectReport`、`ProviderKind`、`Receipt` 可 serde 往返。desktop 依赖 core，core 的 `Cargo.toml` 不出现 `gpui-kit`。窗口标题 `Niubia`。不复制 T3 图标。

### PR 2 — Decider

- 标题：`Decide thread commands without I/O`
- 文件：`crates/niubia-core/src/decide.rs` 及单元测试。
- 依赖：PR 1。
- 说明：覆盖创建、发送、占线拒绝、取消、换模型、换 provider、完全授权产生的 outbox 种类（Grok/Antigravity 替换进程、Kiro `autopilot`、Codex 下一轮字段、ZCode 打开 `setMode`、ZCode 关闭重启并省略 `mode`）、ZCode 检查点在 `can_rollback=0` 时拒绝。重复 `command_id` 不在这里测，由 store 在进 decider 之前短路，放到 PR 3。测试不打开 SQLite，不 spawn。

### PR 3 — SQLite 事务与 orchestrator

- 标题：`Commit events, projections, receipts, and outbox in one transaction`
- 文件：`store.rs`、`orchestrator.rs`、`outbox.rs`、`api.rs`，迁移 SQL。
- 依赖：PR 2。
- 说明：单连接、WAL、有界 `events`。`CoreApi::submit` 返回回执而不是等待 effect。effect worker 只把 `EffectReport` 送回。用临时目录里的 sqlite 测回滚：事务中途失败时投影和回执都不留下。

### PR 4 — 桌面壳接到 core

- 标题：`Wire the GPUI shell to in-process core snapshots`
- 文件：`niubia-desktop` 的 `shell.rs`、`transcript.rs`、`composer.rs`、`i18n.rs`。
- 依赖：PR 3。
- 说明：`Sidebar` + 虚拟 `List`，`MessageScroller` / `Message` / `Bubble` / `TextView`，`Editor`，`Command`，`Root`，`Dock` 占位。`CreateThread` 在 provider 二进制不存在时也能创建行。中英切换走本地字符串表。链接回调是 `cx.open_url`。不加入 `gpui-webview`。

### PR 5 — Worktree 与检查点

- 标题：`Add per-thread worktrees and hidden checkpoint refs`
- 文件：`git/worktree.rs`、`git/checkpoint.rs`，编排里的 `creating` 状态。
- 依赖：PR 3。与 PR 4 无代码依赖，可并行审查；合并时桌面显示 worktree 路径。
- 说明：`git worktree add` 到状态目录。回合完成后的 outbox 写 `refs/niubia/checkpoints/...`。恢复 effect 在能力位为假时不被入队。测试在临时 git 仓库里断言用户分支没有新提交。

### PR 6 — 进程监督与被动探测

- 标题：`Supervise provider processes and probe sign-in passively`
- 文件：`provider/mod.rs`、`provider/process.rs`、`provider/probe.rs`，`provider_status` 的读写。
- 依赖：PR 3。
- 说明：argv 数组 spawn，缺失二进制，非零退出，Windows 上 `taskkill /T /F` 结束进程树，outbox 退役。五个 probe 的命令表按本文实现，探测不调用 `session/new` 或 `thread/start`。设置页在 PR 4 之后显示状态。

### PR 7 — 共享 ACP 客户端

- 标题：`Parse one ACP session stream for three providers`
- 文件：`provider/acp.rs` 与 ndjson 夹具。
- 依赖：PR 6。
- 说明：实现 `initialize`、`session/new`、`session/prompt`、`session/cancel`、`session/set_config_option`、`session/resume`、`session/close`。换模型只走 `session/set_config_option`，夹具断言没有 `session/set_model`。一线程一进程。流式 chunk 进内存尾部，不按 token 写库。不含三家 argv 差异。夹具覆盖 chunk、tool、permission、未知更新。

### PR 8 — Grok

- 标题：`Spawn Grok ACP with default and always-approve argv`
- 文件：`provider/acp.rs` 的 Grok 配置表，进程测试。
- 依赖：PR 7。
- 说明：默认 `grok --permission-mode default agent stdio`。完全授权 `grok agent --always-approve stdio`。`initialize` 带 `clientType: "extension"`。取消带 `cancelTrigger`。不设置 `GROK_OAUTH2_REFERRER`。

### PR 9 — Kiro

- 标题：`Spawn Kiro CLI ACP and set Autopilot from the thread switch`
- 文件：Kiro 配置表与测试。
- 依赖：PR 7。与 PR 8 并行。
- 说明：argv 恒为 `kiro-cli acp --agent-engine=v3 --auth-method=cli`。`autopilot` 与 `model`、人格 `mode` 分成三次 `session/set_config_option`。Supervised 显式写 `off`。

### PR 10 — Antigravity

- 标题：`Spawn agy ACP with an isolated profile and argv-level YOLO`
- 文件：Antigravity 配置表与测试。
- 依赖：PR 7。与 PR 8、PR 9 并行。
- 说明：四段 `acp --gemini-dir --app-data-dir` 是 T3 现状。`--dangerously-skip-permissions` 是产品增量，位于 `acp` 之前，完整 argv 为 `agy --dangerously-skip-permissions acp --gemini-dir <profile> --app-data-dir antigravity-acp`。测试断言 argv 含该 flag，且配置值里没有 `yolo` 或 `auto_edit`。

### PR 11 — Codex

- 标题：`Speak Codex app-server JSON-RPC without a jsonrpc field`
- 文件：`provider/codex.rs` 与 schema 夹具。
- 依赖：PR 6。
- 说明：argv 只有 `app-server`。一个共享进程。请求 id 唯一，通知按 `threadId` 路由。`thread/start`、`thread/resume`、`turn/start`、`turn/interrupt`、`item/agentMessage/delta`、`thread/revert`。完全授权的两种 sandbox 拼写按方法分开测试。`thread/revert` 失败时工作树哈希不变。`can_rollback` 仅对活着的 Codex 会话置位。

### PR 12 — ZCode

- 标题：`Speak ZCode newline-delimited JSON on stdio`
- 文件：`provider/zcode.rs` 与录音夹具。
- 依赖：PR 6。
- 说明：`zcode app-server --stdio`。方法包括 `session/create`、`session/send`、`session/stop`、`session/event`、`session/setMode`、`session/list`、`session/read`、`session/subscribe`、`session/resume`、`interaction/requestPermission`。不依赖 npm 包。`can_rollback` 保持 0。打开时 `mode` 为 `yolo`。关闭时重启进程，新的 `session/create` 省略 `mode`。

### PR 13 — 交接、换模型、换 provider

- 标题：`Keep the thread id when the native session changes`
- 文件：`handoff.rs`，decider 里的 `SetModel` 与 `SwitchProvider`，effect `spawn_and_inject`。
- 依赖：PR 8–12。可以先合并已经落地的 provider，未落地的 provider 在本 PR 里返回 `binary_missing`，但交接代码按五个 `ProviderKind` 写完。
- 说明：跨 provider 停旧回合、新会话、注入转录。Codex、Grok、Kiro、Antigravity 原地换模型。ZCode 换模型重启。用户请求文本不被截短。单元测试覆盖预算和 240 字截断。

### PR 14 — 完全授权开关的运行时效果

- 标题：`Restart Grok and Antigravity when full access flips`
- 文件：decider 的 `SetFullAccess`，进程监督的替换路径，desktop 的 `Checkbox` 与状态栏。
- 依赖：PR 13。
- 说明：decider 的结果已在 PR 2 定下。本 PR 只接进程。Grok 重启后的 argv 是 `grok agent --always-approve stdio`。Antigravity 重启后的 argv 是 `agy --dangerously-skip-permissions acp`。Kiro 不改 argv。ZCode 关闭时重启并省略 `mode`。Windows 上用 `taskkill /T /F`。测试用假二进制断言完整 argv。

### PR 17 — 批准回答

- 标题：`Answer provider approval requests with the provider option id`
- 文件：`command.rs` 的 `AnswerApproval`，ACP / Codex / ZCode 的响应编码，desktop 的批准行。
- 依赖：PR 7、PR 11、PR 12。
- 说明：命令携带 `provider_request_id` 与 `option_id`。effect 在提交之后才写响应。假进程断言收到的 option id 就是对方给出的那个。`interaction/requestUserInput` 失败回合，不挂起。

### PR 18 — 恢复失败不改工作树

- 标题：`Leave the worktree unchanged when provider rollback fails`
- 文件：`git/checkpoint.rs` 与 Codex、ACP 的恢复 effect。
- 依赖：PR 5 与 PR 11，ACP 路径另依赖 PR 7。
- 说明：假 Codex 让 `thread/revert` 失败，断言工作树哈希不变。成功之后才 `read-tree`。ACP 在替换会话就绪前不改工作树。ZCode `RestoreCheckpoint` 被拒绝。

### PR 15 — 终端

- 标题：`Embed libghostty-vt on a ConPTY owner thread`
- 文件：`terminal/conpty.rs`、`terminal/ghostty.rs`、`terminal_view.rs`，构建脚本按 `VERSION` 编译静态库。
- 依赖：PR 4 的 Dock 面板，PR 3 的 `TerminalOpen`。不依赖 provider PR。
- 说明：`TerminalOpen` 持久化。`TerminalWrite` 不把字节写入 SQLite。GPUI 只画帧快照。头文件的 MIT 声明随二进制分发。

### PR 16 — 本地 git 与设置收尾

- 标题：`Add worktree diff, commit, and push, plus themes and provider settings`
- 文件：`git/ops.rs`、`diff_panel.rs`、`settings.rs`。
- 依赖：PR 5 与 PR 4。探测状态显示依赖 PR 6。
- 说明：只读 `Diff`，commit 不使用 `--no-verify`，push 不保存凭据。`Settings` 页包含语言、内置 `Theme`、五个 probe。没有自动更新、没有遥测开关，因为没有遥测。
