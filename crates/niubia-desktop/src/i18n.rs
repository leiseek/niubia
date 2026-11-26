use niubia_core::ProviderKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Zh,
    En,
}

impl Lang {
    pub fn from_kv(value: Option<&str>) -> Self {
        match value {
            Some("en") => Self::En,
            _ => Self::Zh,
        }
    }

    pub fn as_kv(self) -> &'static str {
        match self {
            Self::Zh => "zh",
            Self::En => "en",
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::Zh => Self::En,
            Self::En => Self::Zh,
        }
    }

    pub fn toggle_label(self) -> &'static str {
        match self {
            Self::Zh => "EN",
            Self::En => "中文",
        }
    }

    pub fn t(self) -> Strings {
        match self {
            Self::Zh => ZH,
            Self::En => EN,
        }
    }

    pub fn pending_approval_label(self) -> &'static str {
        match self {
            Self::Zh => "待授权",
            Self::En => "Approval",
        }
    }

    pub fn phase_label(self, phase: &str) -> &'static str {
        match (self, phase) {
            (Self::Zh, "bootstrapping") => "初始化",
            (Self::Zh, "ready") => "就绪",
            (Self::Zh, "running") => "运行中",
            (Self::Zh, "completed") => "已完成",
            (Self::Zh, "restoring") => "恢复中",
            (Self::Zh, "error") => "出错",
            (Self::En, "bootstrapping") => "Starting",
            (Self::En, "ready") => "Ready",
            (Self::En, "running") => "Running",
            (Self::En, "completed") => "Done",
            (Self::En, "restoring") => "Restoring",
            (Self::En, "error") => "Error",
            (_, _) => "Idle",
        }
    }

    pub fn reason_text(self, reason: Option<&str>) -> String {
        match (self, reason.unwrap_or("")) {
            (Self::Zh, "binary_missing") => "未在 PATH 中找到该代理程序，请先安装对应 CLI。".into(),
            (Self::Zh, "git_not_a_repo") => {
                "所选目录不是 Git 仓库，请先选择一个 Git 项目目录。".into()
            }
            (Self::Zh, "empty_text") => "请输入任务内容后再发送。".into(),
            (Self::Zh, "turn_in_progress") => "当前回合正在运行，请等待完成或先点击停止。".into(),
            (Self::Zh, "missing_thread") => "目标会话不存在。".into(),
            (Self::Zh, "checkpoint_not_rollbackable") => {
                "当前会话不支持检查点回滚（ZCode 不支持文件回滚）。".into()
            }
            (Self::Zh, "missing_checkpoint") => "该检查点不存在或已失效。".into(),
            (Self::Zh, "no_pending_approval") => "当前没有待处理的授权请求。".into(),
            (Self::Zh, "") => "操作未完成。".into(),
            (Self::En, "binary_missing") => {
                "Agent binary not found on PATH. Install the CLI first.".into()
            }
            (Self::En, "git_not_a_repo") => "Selected folder is not a Git repository.".into(),
            (Self::En, "empty_text") => "Enter a prompt before sending.".into(),
            (Self::En, "turn_in_progress") => "A turn is already running on this thread.".into(),
            (Self::En, "missing_thread") => "Thread no longer exists.".into(),
            (Self::En, "checkpoint_not_rollbackable") => {
                "Current session cannot roll back checkpoints.".into()
            }
            (Self::En, "missing_checkpoint") => "Checkpoint is missing or stale.".into(),
            (Self::En, "no_pending_approval") => "No pending approval request.".into(),
            (Self::En, "") => "Command was not accepted.".into(),
            (_, other) => other.to_string(),
        }
    }

    pub fn full_access_desc(self, kind: ProviderKind) -> String {
        let flag = crate::providers::full_access_mechanism(kind);
        match self {
            Self::Zh => format!("完全授权 · {flag}"),
            Self::En => format!("Full Access · {flag}"),
        }
    }

    pub fn edited_files_summary(self, count: usize) -> String {
        match self {
            Self::Zh => format!("已修改 {count} 个文件"),
            Self::En => {
                if count == 1 {
                    "Edited 1 file".into()
                } else {
                    format!("Edited {count} files")
                }
            }
        }
    }

    pub fn files_count_label(self, count: usize) -> String {
        match self {
            Self::Zh => format!("{count} 个文件"),
            Self::En => {
                if count == 1 {
                    "1 file".into()
                } else {
                    format!("{count} files")
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
pub struct Strings {
    pub new_thread: &'static str,
    pub switch_repo: &'static str,
    pub create_empty_thread: &'static str,
    pub threads_section: &'static str,
    pub no_threads: &'static str,
    pub choose_repo: &'static str,
    pub hero_title: &'static str,
    pub welcome_steps: [&'static str; 3],
    pub tab_chat: &'static str,
    pub tab_changes: &'static str,
    pub model_placeholder: &'static str,
    pub apply_model: &'static str,
    pub standard_access: &'static str,
    pub full_access: &'static str,
    pub worktree_hint: &'static str,
    pub worktree_verified: &'static str,
    pub checkpoint_ready: &'static str,
    pub view_diff_cta: &'static str,
    pub repo_required_hint: &'static str,
    pub composer_placeholder: &'static str,
    pub welcome_composer_placeholder: &'static str,
    pub send: &'static str,
    pub stop: &'static str,
    pub restore: &'static str,
    pub restore_unavailable: &'static str,
    pub allow: &'static str,
    pub approval_title: &'static str,
    pub approval_subtitle: &'static str,
    pub you: &'static str,
    pub working_bootstrap: &'static str,
    pub working_turn: &'static str,
    pub working_restore: &'static str,
    pub thread_ready_title: &'static str,
    pub thread_ready_desc: &'static str,
    pub changes_title: &'static str,
    pub refresh_diff: &'static str,
    pub unified: &'static str,
    pub split: &'static str,
    pub clean_worktree_title: &'static str,
    pub clean_worktree_desc: &'static str,
    pub commit_placeholder: &'static str,
    pub commit: &'static str,
    pub push: &'static str,
    pub local_agents_label: &'static str,
    pub ready_short: &'static str,
    pub missing_short: &'static str,
    pub rescan_path: &'static str,
    pub zero_telemetry: &'static str,
    pub app_tagline: &'static str,
    pub theme_to_light: &'static str,
    pub theme_to_dark: &'static str,
    pub toggle_sidebar: &'static str,
    pub status_creating: &'static str,
    pub status_sent: &'static str,
    pub status_cancel_sent: &'static str,
    pub status_approval_sent: &'static str,
    pub status_model_updated: &'static str,
    pub status_switching: &'static str,
    pub status_commit_sent: &'static str,
    pub status_push_sent: &'static str,
    pub status_restore_sent: &'static str,
    pub status_path_rescanned: &'static str,
    pub status_commit_empty: &'static str,
    pub status_model_empty: &'static str,
    pub db_open_error_title: &'static str,
    pub keyboard_hint: &'static str,
    pub copy: &'static str,
}

const ZH: Strings = Strings {
    new_thread: "新建会话",
    switch_repo: "切换仓库目录",
    create_empty_thread: "空会话",
    threads_section: "最近会话",
    no_threads: "暂无会话",
    choose_repo: "选择仓库目录",
    hero_title: "从哪里开始？",
    welcome_steps: ["隔离 Worktree", "多代理协作", "隐藏检查点"],
    tab_chat: "对话",
    tab_changes: "变更",
    model_placeholder: "默认模型",
    apply_model: "应用模型",
    standard_access: "默认权限",
    full_access: "完全授权",
    worktree_hint: "独立 Git Worktree 隔离 · 自动隐藏检查点 · 零遥测",
    worktree_verified: "隔离工作树与隐藏检查点已就绪",
    checkpoint_ready: "检查点可回滚",
    view_diff_cta: "查看差异 →",
    repo_required_hint: "请先切换到一个有效的 Git 仓库目录",
    composer_placeholder: "继续对话，或让代理调整细节…",
    welcome_composer_placeholder: "想让代理在这个仓库里做什么？",
    send: "发送",
    stop: "停止",
    restore: "回滚",
    restore_unavailable: "当前会话暂无可回滚检查点",
    allow: "允许执行",
    approval_title: "代理请求操作授权",
    approval_subtitle: "允许后，代理将继续当前操作。",
    you: "你",
    working_bootstrap: "正在创建隔离 worktree 与代理会话…",
    working_turn: "代理正在思考与执行…",
    working_restore: "正在执行协议回滚并恢复检查点…",
    thread_ready_title: "会话已就绪",
    thread_ready_desc: "输入任务后代理将在独立 worktree 中工作，回合结束后自动捕获检查点。",
    changes_title: "工作树变更",
    refresh_diff: "刷新差异",
    unified: "单栏",
    split: "分栏",
    clean_worktree_title: "工作树干净",
    clean_worktree_desc: "当前还没有未提交的改动。",
    commit_placeholder: "提交说明 (git commit)…",
    commit: "提交",
    push: "推送",
    local_agents_label: "本地代理",
    ready_short: "就绪",
    missing_short: "未安装",
    rescan_path: "重新扫描本机 PATH",
    zero_telemetry: "纯本地 · 零遥测",
    app_tagline: "本地多代理编码工作台",
    theme_to_light: "切换浅色主题",
    theme_to_dark: "切换深色主题",
    toggle_sidebar: "折叠 / 展开侧栏 (Ctrl+B)",
    status_creating: "正在创建会话与隔离 worktree…",
    status_sent: "已发送，等待代理响应…",
    status_cancel_sent: "已发送停止请求",
    status_approval_sent: "已发送授权确认",
    status_model_updated: "模型已更新，下一轮生效",
    status_switching: "正在切换代理并交接上下文…",
    status_commit_sent: "正在提交工作树更改…",
    status_push_sent: "正在推送分支到远端…",
    status_restore_sent: "正在恢复检查点…",
    status_path_rescanned: "已重新扫描本机 PATH",
    status_commit_empty: "请先填写提交说明",
    status_model_empty: "模型名称不能为空",
    db_open_error_title: "状态目录打开失败",
    keyboard_hint: "Enter 发送 · Shift+Enter 换行",
    copy: "复制",
};

const EN: Strings = Strings {
    new_thread: "New Thread",
    switch_repo: "Switch repository",
    create_empty_thread: "Blank",
    threads_section: "RECENTS",
    no_threads: "No threads yet",
    choose_repo: "Choose repository",
    hero_title: "What's next?",
    welcome_steps: [
        "Isolated worktrees",
        "Multi-agent dispatch",
        "Hidden checkpoints",
    ],
    tab_chat: "Chat",
    tab_changes: "Changes",
    model_placeholder: "Default model",
    apply_model: "Apply model",
    standard_access: "Default access",
    full_access: "Full Access",
    worktree_hint: "Isolated Git worktree · Hidden checkpoints · Zero telemetry",
    worktree_verified: "Isolated worktree & hidden checkpoints ready",
    checkpoint_ready: "Checkpoint ready",
    view_diff_cta: "View diff →",
    repo_required_hint: "Choose a valid Git repository folder first",
    composer_placeholder: "Continue the conversation…",
    welcome_composer_placeholder: "Describe a task for this repository…",
    send: "Send",
    stop: "Stop",
    restore: "Restore",
    restore_unavailable: "No rollbackable checkpoint on this session",
    allow: "Allow",
    approval_title: "Agent requests permission",
    approval_subtitle: "Allow the agent to continue this operation.",
    you: "You",
    working_bootstrap: "Preparing isolated worktree and session…",
    working_turn: "Agent is working…",
    working_restore: "Rolling back session and restoring checkpoint…",
    thread_ready_title: "Thread ready",
    thread_ready_desc:
        "Send a prompt below. Changes stay isolated in a Git worktree with hidden checkpoints.",
    changes_title: "Worktree Diff",
    refresh_diff: "Refresh diff",
    unified: "Unified",
    split: "Split",
    clean_worktree_title: "Working tree is clean",
    clean_worktree_desc: "No uncommitted changes in this worktree.",
    commit_placeholder: "Commit message…",
    commit: "Commit",
    push: "Push",
    local_agents_label: "Agents",
    ready_short: "ready",
    missing_short: "missing",
    rescan_path: "Rescan local PATH",
    zero_telemetry: "Local only · Zero telemetry",
    app_tagline: "Local multi-agent coding workbench",
    theme_to_light: "Switch to Light Mode",
    theme_to_dark: "Switch to Dark Mode",
    toggle_sidebar: "Toggle sidebar (Ctrl+B)",
    status_creating: "Creating thread and worktree…",
    status_sent: "Prompt sent, awaiting agent…",
    status_cancel_sent: "Cancel requested",
    status_approval_sent: "Approval sent",
    status_model_updated: "Model updated for next turn",
    status_switching: "Switching provider with handoff…",
    status_commit_sent: "Committing worktree changes…",
    status_push_sent: "Pushing branch to remote…",
    status_restore_sent: "Restoring checkpoint…",
    status_path_rescanned: "Local PATH rescanned",
    status_commit_empty: "Enter a commit message first",
    status_model_empty: "Model name cannot be empty",
    db_open_error_title: "Failed to open state directory",
    keyboard_hint: "Enter to send · Shift+Enter for new line",
    copy: "Copy",
};
