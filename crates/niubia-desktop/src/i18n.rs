use niubia_core::{ProviderKind, UsagePeriod};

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

    pub fn component_locale(self) -> &'static str {
        match self {
            Self::Zh => "zh-CN",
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
            (Self::Zh, _) => "空闲",
            (Self::En, _) => "Idle",
        }
    }

    pub fn restore_result_text(self, result: &str) -> String {
        match (self, result.trim()) {
            (Self::Zh, "restored") => "检查点已恢复".into(),
            (Self::Zh, "rejected") => "当前代理不支持检查点回滚".into(),
            (Self::Zh, "revert_failed") => "协议回滚失败，工作树未改动".into(),
            (Self::Zh, "session_failed") => "重建会话失败，工作树未改动".into(),
            (Self::Zh, "inject_failed") => "上下文恢复失败，工作树未改动".into(),
            (Self::En, "restored") => "Checkpoint restored".into(),
            (Self::En, "rejected") => "Checkpoint rollback is not supported by this agent".into(),
            (Self::En, "revert_failed") => "Session revert failed; worktree left unchanged".into(),
            (Self::En, "session_failed") => {
                "Failed to start replacement session; worktree left unchanged".into()
            }
            (Self::En, "inject_failed") => "Context replay failed; worktree left unchanged".into(),
            (_, other) => other.to_string(),
        }
    }

    pub fn git_note_text(self, note: &str) -> String {
        let trimmed = note.trim();
        match (self, trimmed) {
            (Self::Zh, "commit ok") => "提交成功".into(),
            (Self::Zh, "push ok") => "推送成功".into(),
            (Self::En, "commit ok") => "Committed changes".into(),
            (Self::En, "push ok") => "Pushed branch to remote".into(),
            _ => {
                if let Some(err) = trimmed.strip_prefix("commit error:") {
                    let detail = err.trim();
                    return match self {
                        Self::Zh => format!("提交失败：{detail}"),
                        Self::En => format!("Commit failed: {detail}"),
                    };
                }
                if let Some(err) = trimmed.strip_prefix("push error:") {
                    let detail = err.trim();
                    return match self {
                        Self::Zh => format!("推送失败：{detail}"),
                        Self::En => format!("Push failed: {detail}"),
                    };
                }
                if let Some(err) = trimmed.strip_prefix("diff error:") {
                    let detail = err.trim();
                    return match self {
                        Self::Zh => format!("获取差异失败：{detail}"),
                        Self::En => format!("Failed to load diff: {detail}"),
                    };
                }
                trimmed.to_string()
            }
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

    pub fn usage_period_label(self, period: UsagePeriod) -> &'static str {
        match (self, period) {
            (Self::Zh, UsagePeriod::Today) => "当天",
            (Self::Zh, UsagePeriod::Last24h) => "近 24 小时",
            (Self::Zh, UsagePeriod::Last7d) => "近 7 天",
            (Self::Zh, UsagePeriod::Last14d) => "近 14 天",
            (Self::Zh, UsagePeriod::Last30d) => "近 30 天",
            (Self::Zh, UsagePeriod::All) => "全部",
            (Self::En, UsagePeriod::Today) => "Today",
            (Self::En, UsagePeriod::Last24h) => "Last 24h",
            (Self::En, UsagePeriod::Last7d) => "Last 7d",
            (Self::En, UsagePeriod::Last14d) => "Last 14d",
            (Self::En, UsagePeriod::Last30d) => "Last 30d",
            (Self::En, UsagePeriod::All) => "All",
        }
    }

    pub fn usage_live_pricing_sub(self, model_count: usize) -> String {
        match self {
            Self::Zh => format!("实报优先 · 动态价目 ({model_count} 模型)"),
            Self::En => format!("Reported first · Live rates ({model_count} models)"),
        }
    }

    pub fn effort_level_short(self, level: &str) -> String {
        match (self, level.trim().to_ascii_lowercase().as_str()) {
            (Self::Zh, "none" | "off") => "关闭".into(),
            (Self::Zh, "minimal") => "极简".into(),
            (Self::Zh, "low") => "低".into(),
            (Self::Zh, "medium") => "中".into(),
            (Self::Zh, "high") => "高".into(),
            (Self::Zh, "xhigh") => "超高".into(),
            (Self::Zh, "max") => "最大".into(),
            (Self::Zh, "ultra") => "极致".into(),
            (Self::En, "none" | "off") => "Off".into(),
            (Self::En, "minimal") => "Min".into(),
            (Self::En, "low") => "Low".into(),
            (Self::En, "medium") => "Med".into(),
            (Self::En, "high") => "High".into(),
            (Self::En, "xhigh") => "XHigh".into(),
            (Self::En, "max") => "Max".into(),
            (Self::En, "ultra") => "Ultra".into(),
            (_, other) => other.to_string(),
        }
    }

    pub fn effort_default_option(self, default_level: Option<&str>) -> String {
        match (self, default_level) {
            (Self::Zh, Some(lvl)) => format!("思考 · 默认({})", self.effort_level_short(lvl)),
            (Self::Zh, None) => "思考 · 默认".into(),
            (Self::En, Some(lvl)) => format!("Think · Auto({})", self.effort_level_short(lvl)),
            (Self::En, None) => "Think · Auto".into(),
        }
    }

    pub fn effort_option(self, level: &str) -> String {
        match self {
            Self::Zh => format!("思考 · {}", self.effort_level_short(level)),
            Self::En => format!("Think · {}", self.effort_level_short(level)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    Creating,
    Sent,
    CancelSent,
    ApprovalSent,
    ModelUpdated,
    EffortUpdated,
    Switching,
    CommitSent,
    PushSent,
    RestoreSent,
    PathRescanned,
    CommitEmpty,
    LimitsRefreshed,
    ModelsRefreshed,
    PricingRefreshed,
    OverridesReloaded(usize),
    ProxySaved,
    BinaryUpdated,
    CachesCleared,
    WorktreesPruned(usize, String),
    NoOrphanWorktrees,
    OpenPathFailed(String),
    DbOpenError,
    RepoRequired,
    RestoreUnavailable,
    Reason(Option<String>),
}

impl Notice {
    pub fn text(&self, lang: Lang) -> String {
        let t = lang.t();
        match self {
            Self::Creating => t.status_creating.into(),
            Self::Sent => t.status_sent.into(),
            Self::CancelSent => t.status_cancel_sent.into(),
            Self::ApprovalSent => t.status_approval_sent.into(),
            Self::ModelUpdated => t.status_model_updated.into(),
            Self::EffortUpdated => t.status_effort_updated.into(),
            Self::Switching => t.status_switching.into(),
            Self::CommitSent => t.status_commit_sent.into(),
            Self::PushSent => t.status_push_sent.into(),
            Self::RestoreSent => t.status_restore_sent.into(),
            Self::PathRescanned => t.status_path_rescanned.into(),
            Self::CommitEmpty => t.status_commit_empty.into(),
            Self::LimitsRefreshed => t.status_limits_refreshed.into(),
            Self::ModelsRefreshed => t.status_models_refreshed.into(),
            Self::PricingRefreshed => t.status_pricing_refreshed.into(),
            Self::OverridesReloaded(count) => match lang {
                Lang::Zh => format!("已重新加载价格覆写（{count} 个模型）并重算估算费用"),
                Lang::En => format!("Reloaded {count} price overrides and repriced estimates"),
            },
            Self::ProxySaved => t.status_proxy_saved.into(),
            Self::BinaryUpdated => t.status_binary_updated.into(),
            Self::CachesCleared => t.status_caches_cleared.into(),
            Self::WorktreesPruned(count, size) => match lang {
                Lang::Zh => format!("已清理 {count} 个孤立工作树，释放 {size}"),
                Lang::En => format!("Pruned {count} orphan worktrees ({size} freed)"),
            },
            Self::NoOrphanWorktrees => t.status_no_orphan_worktrees.into(),
            Self::OpenPathFailed(err) => match lang {
                Lang::Zh => format!("无法打开路径：{err}"),
                Lang::En => format!("Failed to open path: {err}"),
            },
            Self::DbOpenError => t.db_open_error_title.into(),
            Self::RepoRequired => t.repo_required_hint.into(),
            Self::RestoreUnavailable => t.restore_unavailable.into(),
            Self::Reason(reason) => lang.reason_text(reason.as_deref()),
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
    pub tab_usage: &'static str,
    pub model_placeholder: &'static str,
    pub model_search_placeholder: &'static str,
    pub standard_access: &'static str,
    pub full_access: &'static str,
    pub worktree_hint: &'static str,
    pub worktree_verified: &'static str,
    pub checkpoint_ready: &'static str,
    pub checkpoint_badge: &'static str,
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
    pub switch_lang_tooltip: &'static str,
    pub toggle_sidebar: &'static str,
    pub close: &'static str,
    pub status_creating: &'static str,
    pub status_sent: &'static str,
    pub status_cancel_sent: &'static str,
    pub status_approval_sent: &'static str,
    pub status_model_updated: &'static str,
    pub status_effort_updated: &'static str,
    pub status_switching: &'static str,
    pub status_commit_sent: &'static str,
    pub status_push_sent: &'static str,
    pub status_restore_sent: &'static str,
    pub status_path_rescanned: &'static str,
    pub status_commit_empty: &'static str,
    pub db_open_error_title: &'static str,
    pub keyboard_hint: &'static str,
    pub keyboard_hint_ctrl_enter: &'static str,
    pub copy: &'static str,
    pub usage_title: &'static str,
    pub usage_subtitle: &'static str,
    pub refresh_limits: &'static str,
    pub status_limits_refreshed: &'static str,
    pub status_models_refreshed: &'static str,
    pub status_pricing_refreshed: &'static str,
    pub status_proxy_saved: &'static str,
    pub status_binary_updated: &'static str,
    pub status_caches_cleared: &'static str,
    pub status_no_orphan_worktrees: &'static str,
    pub kpi_total_tokens: &'static str,
    pub kpi_total_cost: &'static str,
    pub kpi_peak_limit: &'static str,
    pub kpi_activity: &'static str,
    pub usage_agents_section: &'static str,
    pub usage_threads_section: &'static str,
    pub usage_no_threads: &'static str,
    pub usage_no_period_threads: &'static str,
    pub usage_period_live_hint: &'static str,
    pub usage_input: &'static str,
    pub usage_cached: &'static str,
    pub usage_output: &'static str,
    pub usage_reasoning: &'static str,
    pub usage_reported: &'static str,
    pub usage_estimated: &'static str,
    pub usage_cost_sub: &'static str,
    pub usage_no_quota_note: &'static str,
    pub usage_probe_codex_note: &'static str,
    pub usage_turns_unit: &'static str,
    pub usage_threads_unit: &'static str,
    pub usage_tokens_unit: &'static str,
    pub usage_context_short: &'static str,
    pub usage_resets_soon: &'static str,
    pub usage_resets_in: &'static str,
    pub usage_combined_tokens: &'static str,
    pub usage_view_tooltip: &'static str,
    // Settings page
    pub settings_title: &'static str,
    pub settings_subtitle: &'static str,
    pub settings_tooltip: &'static str,
    pub settings_nav_general: &'static str,
    pub settings_nav_agents: &'static str,
    pub settings_nav_network: &'static str,
    pub settings_nav_pricing: &'static str,
    pub settings_nav_storage: &'static str,
    pub settings_general_desc: &'static str,
    pub settings_agents_desc: &'static str,
    pub settings_network_desc: &'static str,
    pub settings_pricing_desc: &'static str,
    pub settings_storage_desc: &'static str,
    pub settings_card_appearance: &'static str,
    pub settings_card_workflow: &'static str,
    pub settings_card_new_thread: &'static str,
    pub settings_card_proxy: &'static str,
    pub settings_card_connectivity: &'static str,
    pub settings_card_dynamic_pricing: &'static str,
    pub settings_card_price_overrides: &'static str,
    pub settings_card_usage_prefs: &'static str,
    pub settings_card_data_dir: &'static str,
    pub settings_card_diagnostics: &'static str,
    pub settings_card_shortcuts: &'static str,
    pub settings_lang_label: &'static str,
    pub settings_lang_desc: &'static str,
    pub settings_theme_label: &'static str,
    pub settings_theme_desc: &'static str,
    pub settings_theme_dark: &'static str,
    pub settings_theme_light: &'static str,
    pub settings_font_size_label: &'static str,
    pub settings_font_size_desc: &'static str,
    pub settings_mono_font_label: &'static str,
    pub settings_mono_font_desc: &'static str,
    pub settings_mono_size_label: &'static str,
    pub settings_auto: &'static str,
    pub settings_send_key_label: &'static str,
    pub settings_send_key_desc: &'static str,
    pub settings_send_enter: &'static str,
    pub settings_send_ctrl_enter: &'static str,
    pub settings_diff_mode_label: &'static str,
    pub settings_diff_mode_desc: &'static str,
    pub settings_workspace_label: &'static str,
    pub settings_workspace_desc: &'static str,
    pub settings_default_agent_label: &'static str,
    pub settings_default_agent_desc: &'static str,
    pub settings_default_access_label: &'static str,
    pub settings_default_access_desc: &'static str,
    pub settings_refresh_models: &'static str,
    pub settings_cli_path_label: &'static str,
    pub settings_cli_browse: &'static str,
    pub settings_apply: &'static str,
    pub settings_reset: &'static str,
    pub settings_save: &'static str,
    pub settings_default_model_label: &'static str,
    pub settings_default_effort_label: &'static str,
    pub settings_agent_visible_label: &'static str,
    pub settings_agent_hidden_badge: &'static str,
    pub settings_models_count_unit: &'static str,
    pub settings_proxy_mode_label: &'static str,
    pub settings_proxy_auto: &'static str,
    pub settings_proxy_custom: &'static str,
    pub settings_proxy_direct: &'static str,
    pub settings_proxy_offline: &'static str,
    pub settings_proxy_auto_desc: &'static str,
    pub settings_proxy_custom_desc: &'static str,
    pub settings_proxy_direct_desc: &'static str,
    pub settings_proxy_offline_desc: &'static str,
    pub settings_proxy_url_label: &'static str,
    pub settings_proxy_url_placeholder: &'static str,
    pub settings_inject_proxy_label: &'static str,
    pub settings_inject_proxy_desc: &'static str,
    pub settings_test_connectivity: &'static str,
    pub settings_testing_connectivity: &'static str,
    pub settings_conn_ok: &'static str,
    pub settings_conn_offline: &'static str,
    pub settings_conn_fail: &'static str,
    pub settings_pricing_models: &'static str,
    pub settings_pricing_source: &'static str,
    pub settings_pricing_updated: &'static str,
    pub settings_pricing_sync_now: &'static str,
    pub settings_pricing_never: &'static str,
    pub settings_overrides_path: &'static str,
    pub settings_overrides_loaded: &'static str,
    pub settings_open_file: &'static str,
    pub settings_reload_overrides: &'static str,
    pub settings_default_period_label: &'static str,
    pub settings_default_period_desc: &'static str,
    pub settings_auto_probe_label: &'static str,
    pub settings_auto_probe_desc: &'static str,
    pub settings_open_folder: &'static str,
    pub settings_refresh_stats: &'static str,
    pub settings_stat_db: &'static str,
    pub settings_stat_worktrees: &'static str,
    pub settings_stat_orphans: &'static str,
    pub settings_stat_iolog: &'static str,
    pub settings_prune_worktrees: &'static str,
    pub settings_clear_caches: &'static str,
    pub settings_open_iolog: &'static str,
    pub settings_recent_launches: &'static str,
    pub settings_no_launches: &'static str,
    pub settings_shortcut_new_thread: &'static str,
    pub settings_shortcut_sidebar: &'static str,
    pub settings_shortcut_settings: &'static str,
    pub settings_shortcut_quit: &'static str,
    pub settings_shortcut_send: &'static str,
    pub settings_choose_binary: &'static str,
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
    tab_usage: "用量",
    model_placeholder: "默认模型",
    model_search_placeholder: "搜索模型…",
    standard_access: "默认权限",
    full_access: "完全授权",
    worktree_hint: "独立 Git Worktree 隔离 · 自动隐藏检查点 · 零遥测",
    worktree_verified: "隔离工作树与隐藏检查点已就绪",
    checkpoint_ready: "检查点可回滚",
    checkpoint_badge: "检查点",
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
    switch_lang_tooltip: "切换为英文",
    toggle_sidebar: "折叠 / 展开侧栏 (Ctrl+B)",
    close: "关闭",
    status_creating: "正在创建会话与隔离 worktree…",
    status_sent: "已发送，等待代理响应…",
    status_cancel_sent: "已发送停止请求",
    status_approval_sent: "已发送授权确认",
    status_model_updated: "模型已更新，下一轮生效",
    status_effort_updated: "思考强度已更新",
    status_switching: "正在切换代理并交接上下文…",
    status_commit_sent: "正在提交工作树更改…",
    status_push_sent: "正在推送分支到远端…",
    status_restore_sent: "正在恢复检查点…",
    status_path_rescanned: "已重新扫描本机 PATH",
    status_commit_empty: "请先填写提交说明",
    db_open_error_title: "状态目录打开失败",
    keyboard_hint: "Enter 发送 · Shift+Enter 换行",
    keyboard_hint_ctrl_enter: "Ctrl+Enter 发送 · Enter 换行",
    copy: "复制",
    usage_title: "代理用量与限额",
    usage_subtitle:
        "按本地代理汇总 Token 消耗、实报/估算费用与账号速率配额；各会话独立上下文见下方列表。",
    refresh_limits: "刷新配额",
    status_limits_refreshed: "已请求刷新代理配额与用量",
    status_models_refreshed: "已请求刷新各代理实时模型目录",
    status_pricing_refreshed: "已请求同步最新模型价目表",
    status_proxy_saved: "网络与代理设置已保存并立即生效",
    status_binary_updated: "代理 CLI 路径已更新",
    status_caches_cleared: "已清理模型目录与价目缓存",
    status_no_orphan_worktrees: "当前没有可清理的孤立工作树",
    kpi_total_tokens: "总 Token 消耗",
    kpi_total_cost: "累计费用",
    kpi_peak_limit: "最高配额占用",
    kpi_activity: "活跃会话",
    usage_agents_section: "本地代理明细",
    usage_threads_section: "会话消耗排行",
    usage_no_threads: "发起会话后，这里将按线程展示独立 Token、上下文占用与费用明细。",
    usage_no_period_threads: "所选周期内暂无会话消耗记录。",
    usage_period_live_hint: "账号配额窗口始终显示实时状态",
    usage_input: "输入",
    usage_cached: "缓存",
    usage_output: "输出",
    usage_reasoning: "推理",
    usage_reported: "实报",
    usage_estimated: "估算",
    usage_cost_sub: "实报优先 · 缺失时按模型费率估算",
    usage_no_quota_note: "暂无账号配额窗口上报",
    usage_probe_codex_note: "点击右上角「刷新配额」读取实时配额与积分窗口",
    usage_turns_unit: "回合",
    usage_threads_unit: "会话",
    usage_tokens_unit: "Token",
    usage_context_short: "上下文",
    usage_resets_soon: "即将重置",
    usage_resets_in: "后重置",
    usage_combined_tokens: "协议仅上报合并 Token 总量",
    usage_view_tooltip: "点击查看全部代理的 Token 用量、费用与限额详情",
    settings_title: "设置",
    settings_subtitle: "本地偏好、代理路径、网络与维护诊断",
    settings_tooltip: "打开设置 (Ctrl+,)",
    settings_nav_general: "通用与外观",
    settings_nav_agents: "代理与默认",
    settings_nav_network: "网络与代理",
    settings_nav_pricing: "计价与用量",
    settings_nav_storage: "数据与诊断",
    settings_general_desc: "界面语言、主题字号、输入快捷键与默认 Git 仓库配置。",
    settings_agents_desc: "新建会话默认偏好、各代理 CLI 路径覆写、常用模型与显示开关。",
    settings_network_desc: "控制模型目录、动态价目与配额探测所使用的代理策略。",
    settings_pricing_desc: "管理 OpenRouter + LiteLLM 动态价目表、自定义单价覆写与用量统计偏好。",
    settings_storage_desc: "查看本地数据库与工作树占用、清理孤立工作树与缓存、查阅诊断日志。",
    settings_card_appearance: "外观与排版",
    settings_card_workflow: "输入与工作流",
    settings_card_new_thread: "新建会话默认偏好",
    settings_card_proxy: "探测代理策略",
    settings_card_connectivity: "连通性测试",
    settings_card_dynamic_pricing: "动态模型价目表",
    settings_card_price_overrides: "自定义单价覆写",
    settings_card_usage_prefs: "用量页偏好",
    settings_card_data_dir: "本地存储与工作树",
    settings_card_diagnostics: "运行诊断与启动记录",
    settings_card_shortcuts: "快捷键与关于",
    settings_lang_label: "界面语言",
    settings_lang_desc: "切换所有页面文案与内置组件语言",
    settings_theme_label: "颜色主题",
    settings_theme_desc: "在深色工作台与浅色高对比模式间切换",
    settings_theme_dark: "深色",
    settings_theme_light: "浅色",
    settings_font_size_label: "界面字号",
    settings_font_size_desc: "调整主界面基础排版尺寸",
    settings_mono_font_label: "代码与 Diff 字体",
    settings_mono_font_desc: "用于代码块、差异视图与终端命令行",
    settings_mono_size_label: "等宽字号",
    settings_auto: "自动",
    settings_send_key_label: "发送快捷键",
    settings_send_key_desc: "长提示词或中文输入法建议切换为 Ctrl+Enter 发送",
    settings_send_enter: "Enter 发送",
    settings_send_ctrl_enter: "Ctrl+Enter 发送",
    settings_diff_mode_label: "Diff 默认视图",
    settings_diff_mode_desc: "查看工作树变更时的默认展示模式",
    settings_workspace_label: "默认 Git 仓库",
    settings_workspace_desc: "新建会话时默认挂载的目标仓库目录",
    settings_default_agent_label: "新建会话默认代理",
    settings_default_agent_desc: "自动模式下优先选择首个已就绪的可见代理",
    settings_default_access_label: "默认权限模式",
    settings_default_access_desc: "新建会话时默认开启标准权限或完全授权",
    settings_refresh_models: "刷新模型目录",
    settings_cli_path_label: "CLI 路径",
    settings_cli_browse: "浏览…",
    settings_apply: "应用",
    settings_reset: "恢复自动",
    settings_save: "保存",
    settings_default_model_label: "默认模型",
    settings_default_effort_label: "默认思考强度",
    settings_agent_visible_label: "显示",
    settings_agent_hidden_badge: "已隐藏",
    settings_models_count_unit: "个模型",
    settings_proxy_mode_label: "网络探测模式",
    settings_proxy_auto: "自动",
    settings_proxy_custom: "自定义代理",
    settings_proxy_direct: "直连",
    settings_proxy_offline: "纯离线",
    settings_proxy_auto_desc:
        "优先读取环境变量 HTTPS_PROXY；直连失败时自动回退 Windows 系统本地代理。",
    settings_proxy_custom_desc: "所有模型、价目与配额探测固定走下方配置的 HTTP/HTTPS 代理地址。",
    settings_proxy_direct_desc: "强制直连，忽略环境变量与 Windows 系统代理。",
    settings_proxy_offline_desc:
        "禁止所有后台外联探测（模型目录、动态价目、配额窗口），纯本地离线运行。",
    settings_proxy_url_label: "自定义代理地址",
    settings_proxy_url_placeholder: "http://127.0.0.1:7897",
    settings_inject_proxy_label: "透传代理给代理 CLI 子进程",
    settings_inject_proxy_desc: "启动各代理 CLI 时自动注入 HTTP_PROXY / HTTPS_PROXY 环境变量",
    settings_test_connectivity: "测试连通性",
    settings_testing_connectivity: "正在测试…",
    settings_conn_ok: "连通正常",
    settings_conn_offline: "已处于离线模式",
    settings_conn_fail: "无法连接，请检查代理或网络",
    settings_pricing_models: "已加载模型",
    settings_pricing_source: "数据源",
    settings_pricing_updated: "上次同步",
    settings_pricing_sync_now: "立即同步并重算",
    settings_pricing_never: "尚未同步",
    settings_overrides_path: "覆写文件",
    settings_overrides_loaded: "已生效覆写",
    settings_open_file: "打开文件",
    settings_reload_overrides: "重新加载并重算",
    settings_default_period_label: "默认统计周期",
    settings_default_period_desc: "打开「用量」页时默认展示的时间窗口",
    settings_auto_probe_label: "打开用量页自动刷新配额",
    settings_auto_probe_desc: "配额数据为空或超过 2 分钟时自动后台探测实时窗口",
    settings_open_folder: "打开目录",
    settings_refresh_stats: "刷新统计",
    settings_stat_db: "SQLite 数据库",
    settings_stat_worktrees: "隔离工作树",
    settings_stat_orphans: "孤立工作树",
    settings_stat_iolog: "运行日志 io.log",
    settings_prune_worktrees: "清理孤立工作树",
    settings_clear_caches: "清理模型与价目缓存",
    settings_open_iolog: "打开 io.log",
    settings_recent_launches: "最近代理启动记录",
    settings_no_launches: "暂无代理启动记录，发起会话后这里会记录完整启动命令以便排查。",
    settings_shortcut_new_thread: "新建会话",
    settings_shortcut_sidebar: "折叠 / 展开侧栏",
    settings_shortcut_settings: "打开 / 关闭设置",
    settings_shortcut_quit: "退出应用",
    settings_shortcut_send: "发送消息",
    settings_choose_binary: "选择代理可执行文件",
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
    tab_usage: "Usage",
    model_placeholder: "Default model",
    model_search_placeholder: "Search models…",
    standard_access: "Default",
    full_access: "Full Access",
    worktree_hint: "Isolated Git worktree · Hidden checkpoints · Zero telemetry",
    worktree_verified: "Isolated worktree & hidden checkpoints ready",
    checkpoint_ready: "Checkpoint ready",
    checkpoint_badge: "CKPT",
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
    switch_lang_tooltip: "Switch to Chinese",
    toggle_sidebar: "Toggle sidebar (Ctrl+B)",
    close: "Close",
    status_creating: "Creating thread and worktree…",
    status_sent: "Prompt sent, awaiting agent…",
    status_cancel_sent: "Cancel requested",
    status_approval_sent: "Approval sent",
    status_model_updated: "Model updated for next turn",
    status_effort_updated: "Reasoning effort updated",
    status_switching: "Switching provider with handoff…",
    status_commit_sent: "Committing worktree changes…",
    status_push_sent: "Pushing branch to remote…",
    status_restore_sent: "Restoring checkpoint…",
    status_path_rescanned: "Local PATH rescanned",
    status_commit_empty: "Enter a commit message first",
    db_open_error_title: "Failed to open state directory",
    keyboard_hint: "Enter to send · Shift+Enter for new line",
    keyboard_hint_ctrl_enter: "Ctrl+Enter to send · Enter for new line",
    copy: "Copy",
    usage_title: "Agent Usage & Limits",
    usage_subtitle: "Token usage, reported or estimated cost, and account rate-limit windows per agent; independent thread context appears below.",
    refresh_limits: "Refresh limits",
    status_limits_refreshed: "Requested live usage & rate-limit refresh",
    status_models_refreshed: "Requested live model catalog refresh",
    status_pricing_refreshed: "Requested dynamic pricing catalog sync",
    status_proxy_saved: "Network & proxy settings saved",
    status_binary_updated: "Agent CLI path updated",
    status_caches_cleared: "Cleared model catalog and pricing caches",
    status_no_orphan_worktrees: "No orphan worktrees to prune",
    kpi_total_tokens: "TOTAL TOKENS",
    kpi_total_cost: "TOTAL COST",
    kpi_peak_limit: "PEAK QUOTA",
    kpi_activity: "ACTIVITY",
    usage_agents_section: "LOCAL AGENTS",
    usage_threads_section: "BY THREAD",
    usage_no_threads: "Start a thread to track independent token usage, context fill, and cost.",
    usage_no_period_threads: "No thread usage recorded in this period.",
    usage_period_live_hint: "Account quota bars always show live status",
    usage_input: "In",
    usage_cached: "Cached",
    usage_output: "Out",
    usage_reasoning: "Think",
    usage_reported: "Reported",
    usage_estimated: "Est.",
    usage_cost_sub: "Reported first · local rates",
    usage_no_quota_note: "No account quota windows reported",
    usage_probe_codex_note: "Click Refresh limits to probe live quota & credit windows",
    usage_turns_unit: "turns",
    usage_threads_unit: "threads",
    usage_tokens_unit: "tokens",
    usage_context_short: "ctx",
    usage_resets_soon: "Resets soon",
    usage_resets_in: "until reset",
    usage_combined_tokens: "Protocol reports combined token total only",
    usage_view_tooltip: "View token usage, cost, and limits across all agents",
    settings_title: "Settings",
    settings_subtitle: "Local preferences, agent binaries, network & diagnostics",
    settings_tooltip: "Settings (Ctrl+,)",
    settings_nav_general: "General",
    settings_nav_agents: "Agents",
    settings_nav_network: "Network",
    settings_nav_pricing: "Usage & Pricing",
    settings_nav_storage: "Storage & Logs",
    settings_general_desc: "Language, theme typography, send shortcut, and default Git repository.",
    settings_agents_desc: "New-thread defaults, per-agent CLI overrides, preferred models, and visibility.",
    settings_network_desc: "Proxy policy for model catalog, dynamic pricing, and account quota probes.",
    settings_pricing_desc: "Manage OpenRouter + LiteLLM live rates, custom price overrides, and usage defaults.",
    settings_storage_desc: "Inspect local database and worktree footprint, prune orphans, and view diagnostics.",
    settings_card_appearance: "Appearance & Typography",
    settings_card_workflow: "Input & Workflow",
    settings_card_new_thread: "New Thread Defaults",
    settings_card_proxy: "Probe Proxy Policy",
    settings_card_connectivity: "Connectivity Test",
    settings_card_dynamic_pricing: "Dynamic Model Pricing",
    settings_card_price_overrides: "Custom Price Overrides",
    settings_card_usage_prefs: "Usage View Preferences",
    settings_card_data_dir: "Local Storage & Worktrees",
    settings_card_diagnostics: "Diagnostics & Launch History",
    settings_card_shortcuts: "Shortcuts & About",
    settings_lang_label: "Language",
    settings_lang_desc: "Switches all app copy and built-in component locales",
    settings_theme_label: "Theme",
    settings_theme_desc: "Toggle between dark workbench and high-contrast light mode",
    settings_theme_dark: "Dark",
    settings_theme_light: "Light",
    settings_font_size_label: "UI font size",
    settings_font_size_desc: "Base typography scale across views",
    settings_mono_font_label: "Code & diff font",
    settings_mono_font_desc: "Used for code blocks, diffs, and CLI diagnostics",
    settings_mono_size_label: "Mono size",
    settings_auto: "Auto",
    settings_send_key_label: "Send shortcut",
    settings_send_key_desc: "Use Ctrl+Enter if you frequently type multi-line prompts or use IMEs",
    settings_send_enter: "Enter to send",
    settings_send_ctrl_enter: "Ctrl+Enter to send",
    settings_diff_mode_label: "Default diff layout",
    settings_diff_mode_desc: "Initial view mode when inspecting worktree changes",
    settings_workspace_label: "Default Git repository",
    settings_workspace_desc: "Repository preselected when starting a new thread",
    settings_default_agent_label: "Default agent",
    settings_default_agent_desc: "Auto selects the first ready visible agent on launch",
    settings_default_access_label: "Default access mode",
    settings_default_access_desc: "Initial permission mode for newly created threads",
    settings_refresh_models: "Refresh models",
    settings_cli_path_label: "CLI path",
    settings_cli_browse: "Browse…",
    settings_apply: "Apply",
    settings_reset: "Reset",
    settings_save: "Save",
    settings_default_model_label: "Default model",
    settings_default_effort_label: "Default effort",
    settings_agent_visible_label: "Show",
    settings_agent_hidden_badge: "Hidden",
    settings_models_count_unit: "models",
    settings_proxy_mode_label: "Probe network mode",
    settings_proxy_auto: "Auto",
    settings_proxy_custom: "Custom proxy",
    settings_proxy_direct: "Direct",
    settings_proxy_offline: "Offline",
    settings_proxy_auto_desc: "Uses HTTPS_PROXY env first; falls back to Windows local system proxy if direct fails.",
    settings_proxy_custom_desc: "Routes all model, pricing, and quota probes through the HTTP/HTTPS proxy below.",
    settings_proxy_direct_desc: "Connects directly, ignoring environment variables and Windows system proxy.",
    settings_proxy_offline_desc: "Disables all background network probes (models, pricing, quotas) for offline use.",
    settings_proxy_url_label: "Custom proxy URL",
    settings_proxy_url_placeholder: "http://127.0.0.1:7897",
    settings_inject_proxy_label: "Forward proxy to agent CLIs",
    settings_inject_proxy_desc: "Injects HTTP_PROXY / HTTPS_PROXY into spawned agent child processes",
    settings_test_connectivity: "Test connection",
    settings_testing_connectivity: "Testing…",
    settings_conn_ok: "Connected",
    settings_conn_offline: "Offline mode active",
    settings_conn_fail: "Connection failed — check proxy or network",
    settings_pricing_models: "Loaded models",
    settings_pricing_source: "Source",
    settings_pricing_updated: "Last synced",
    settings_pricing_sync_now: "Sync & reprice now",
    settings_pricing_never: "Not synced yet",
    settings_overrides_path: "Overrides file",
    settings_overrides_loaded: "Active overrides",
    settings_open_file: "Open file",
    settings_reload_overrides: "Reload & reprice",
    settings_default_period_label: "Default usage period",
    settings_default_period_desc: "Time range preselected when opening the Usage page",
    settings_auto_probe_label: "Auto-probe quotas on open",
    settings_auto_probe_desc: "Refresh live rate-limit windows when empty or older than 2 minutes",
    settings_open_folder: "Open folder",
    settings_refresh_stats: "Refresh stats",
    settings_stat_db: "SQLite DB",
    settings_stat_worktrees: "Worktrees",
    settings_stat_orphans: "Orphan worktrees",
    settings_stat_iolog: "Runtime io.log",
    settings_prune_worktrees: "Prune orphan worktrees",
    settings_clear_caches: "Clear model & price caches",
    settings_open_iolog: "Open io.log",
    settings_recent_launches: "Recent agent launches",
    settings_no_launches: "No agent launches yet. Commands appear here to help debug CLI arguments.",
    settings_shortcut_new_thread: "New thread",
    settings_shortcut_sidebar: "Toggle sidebar",
    settings_shortcut_settings: "Toggle settings",
    settings_shortcut_quit: "Quit app",
    settings_shortcut_send: "Send prompt",
    settings_choose_binary: "Choose agent executable",
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bilingual_helpers_cover_zh_and_en() {
        assert_eq!(Lang::Zh.component_locale(), "zh-CN");
        assert_eq!(Lang::En.component_locale(), "en");
        assert_eq!(Lang::Zh.phase_label("idle"), "空闲");
        assert_eq!(Lang::En.phase_label("idle"), "Idle");
        assert_eq!(Lang::Zh.restore_result_text("restored"), "检查点已恢复");
        assert_eq!(
            Lang::En.restore_result_text("restored"),
            "Checkpoint restored"
        );
        assert_eq!(
            Lang::Zh.restore_result_text("revert_failed"),
            "协议回滚失败，工作树未改动"
        );
        assert_eq!(Lang::Zh.git_note_text("commit ok"), "提交成功");
        assert_eq!(Lang::En.git_note_text("push ok"), "Pushed branch to remote");
        assert_eq!(
            Lang::Zh.git_note_text("diff error: not a repo"),
            "获取差异失败：not a repo"
        );
        assert_eq!(
            Notice::ModelUpdated.text(Lang::Zh),
            Lang::Zh.t().status_model_updated
        );
        assert_eq!(
            Notice::ModelUpdated.text(Lang::En),
            Lang::En.t().status_model_updated
        );
        assert_eq!(
            Notice::Reason(Some("binary_missing".into())).text(Lang::En),
            Lang::En.reason_text(Some("binary_missing"))
        );
    }
}
