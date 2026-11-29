use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    Codex,
    Claude,
    Grok,
    Kiro,
    Antigravity,
    Zcode,
}

impl ProviderKind {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "codex" => Some(Self::Codex),
            "claude" | "claude_code" | "claude-code" | "claudeagent" => Some(Self::Claude),
            "grok" => Some(Self::Grok),
            "kiro" => Some(Self::Kiro),
            "antigravity" => Some(Self::Antigravity),
            "zcode" => Some(Self::Zcode),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
            Self::Grok => "grok",
            Self::Kiro => "kiro",
            Self::Antigravity => "antigravity",
            Self::Zcode => "zcode",
        }
    }

    pub fn command_name(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
            Self::Grok => "grok",
            Self::Kiro => "kiro-cli",
            Self::Antigravity => "agy",
            Self::Zcode => "zcode",
        }
    }

    pub fn is_acp(self) -> bool {
        matches!(self, Self::Grok | Self::Kiro | Self::Antigravity)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    CreateThread {
        command_id: String,
        workspace_path: String,
        provider: ProviderKind,
        model: Option<String>,
        #[serde(default)]
        reasoning_effort: Option<String>,
        full_access: bool,
    },
    SendTurn {
        command_id: String,
        thread_id: String,
        text: String,
    },
    CancelTurn {
        command_id: String,
        thread_id: String,
    },
    SetModel {
        command_id: String,
        thread_id: String,
        model: String,
    },
    SetReasoningEffort {
        command_id: String,
        thread_id: String,
        effort: Option<String>,
    },
    SwitchProvider {
        command_id: String,
        thread_id: String,
        provider: ProviderKind,
        model: Option<String>,
        #[serde(default)]
        reasoning_effort: Option<String>,
    },
    SetFullAccess {
        command_id: String,
        thread_id: String,
        enabled: bool,
    },
    RestoreCheckpoint {
        command_id: String,
        thread_id: String,
        checkpoint_id: String,
    },
    AnswerApproval {
        command_id: String,
        thread_id: String,
        provider_request_id: String,
        option_id: String,
    },
    TerminalOpen {
        command_id: String,
        cwd: String,
    },
    GitDiff {
        command_id: String,
        thread_id: String,
    },
    GitCommit {
        command_id: String,
        thread_id: String,
        message: String,
    },
    GitPush {
        command_id: String,
        thread_id: String,
    },
    ProbeUsage {
        command_id: String,
        provider: ProviderKind,
    },
}

impl Command {
    pub fn command_id(&self) -> &str {
        match self {
            Self::CreateThread { command_id, .. }
            | Self::SendTurn { command_id, .. }
            | Self::CancelTurn { command_id, .. }
            | Self::SetModel { command_id, .. }
            | Self::SetReasoningEffort { command_id, .. }
            | Self::SwitchProvider { command_id, .. }
            | Self::SetFullAccess { command_id, .. }
            | Self::RestoreCheckpoint { command_id, .. }
            | Self::AnswerApproval { command_id, .. }
            | Self::TerminalOpen { command_id, .. }
            | Self::GitDiff { command_id, .. }
            | Self::GitCommit { command_id, .. }
            | Self::GitPush { command_id, .. }
            | Self::ProbeUsage { command_id, .. } => command_id,
        }
    }

    pub fn thread_id(&self) -> Option<&str> {
        match self {
            Self::CreateThread { .. } | Self::TerminalOpen { .. } | Self::ProbeUsage { .. } => None,
            Self::SendTurn { thread_id, .. }
            | Self::CancelTurn { thread_id, .. }
            | Self::SetModel { thread_id, .. }
            | Self::SetReasoningEffort { thread_id, .. }
            | Self::SwitchProvider { thread_id, .. }
            | Self::SetFullAccess { thread_id, .. }
            | Self::RestoreCheckpoint { thread_id, .. }
            | Self::AnswerApproval { thread_id, .. }
            | Self::GitDiff { thread_id, .. }
            | Self::GitCommit { thread_id, .. }
            | Self::GitPush { thread_id, .. } => Some(thread_id),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    pub command_id: String,
    pub accepted: bool,
    pub reason: Option<String>,
    pub thread_id: Option<String>,
}

#[derive(Clone, Debug)]
pub struct StoredMessage {
    pub role: String,
    pub body: String,
}

#[derive(Clone, Debug)]
pub struct PendingApproval {
    pub request_id: String,
    pub option_id: String,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct ThreadState {
    pub id: String,
    pub workspace: String,
    pub worktree: Option<String>,
    pub provider: ProviderKind,
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub full_access: bool,
    pub phase: String,
    pub session_ready: bool,
    pub native_session_id: Option<String>,
    pub can_rollback: bool,
    pub last_error: Option<String>,
    pub restore_result: Option<String>,
    pub checkpoint_id: Option<String>,
    pub checkpoint_commit: Option<String>,
    pub messages: Vec<StoredMessage>,
    pub approval: Option<PendingApproval>,
    pub last_diff: Option<String>,
    pub terminal_id: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Facts {
    pub binary_exists: bool,
    pub is_git: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Job {
    Bootstrap {
        thread_id: String,
        workspace: String,
        provider: ProviderKind,
        model: Option<String>,
        #[serde(default)]
        reasoning_effort: Option<String>,
        full_access: bool,
    },
    StartTurn {
        thread_id: String,
        text: String,
    },
    AnswerApproval {
        thread_id: String,
        provider_request_id: String,
        option_id: String,
    },
    SetModel {
        thread_id: String,
        provider: ProviderKind,
        model: String,
        transcript: String,
    },
    SetReasoningEffort {
        thread_id: String,
        provider: ProviderKind,
        effort: Option<String>,
    },
    SwitchProvider {
        thread_id: String,
        provider: ProviderKind,
        model: Option<String>,
        #[serde(default)]
        reasoning_effort: Option<String>,
        full_access: bool,
        transcript: String,
    },
    SetFullAccess {
        thread_id: String,
        provider: ProviderKind,
        enabled: bool,
        transcript: String,
    },
    Restore {
        thread_id: String,
        provider: ProviderKind,
        checkpoint_id: String,
    },
    CaptureCheckpoint {
        thread_id: String,
    },
    Cancel {
        thread_id: String,
    },
    TerminalOpen {
        cwd: String,
    },
    GitDiff {
        thread_id: String,
    },
    GitCommit {
        thread_id: String,
        message: String,
    },
    GitPush {
        thread_id: String,
    },
    ProbeUsage {
        provider: ProviderKind,
    },
}

#[derive(Clone, Debug)]
pub struct Decision {
    pub receipt: Receipt,
    pub jobs: Vec<Job>,
}

pub fn provider_args(kind: ProviderKind, full_access: bool, profile: &Path) -> Vec<String> {
    let profile = profile.to_string_lossy().to_string();
    match (kind, full_access) {
        (ProviderKind::Codex, _) => vec!["app-server".into()],
        (ProviderKind::Claude, false) => vec![
            "--print".into(),
            "--input-format".into(),
            "stream-json".into(),
            "--output-format".into(),
            "stream-json".into(),
            "--verbose".into(),
            "--include-partial-messages".into(),
            "--permission-prompt-tool".into(),
            "stdio".into(),
            "--allow-dangerously-skip-permissions".into(),
        ],
        (ProviderKind::Claude, true) => vec![
            "--print".into(),
            "--input-format".into(),
            "stream-json".into(),
            "--output-format".into(),
            "stream-json".into(),
            "--verbose".into(),
            "--include-partial-messages".into(),
            "--permission-prompt-tool".into(),
            "stdio".into(),
            "--allow-dangerously-skip-permissions".into(),
            "--permission-mode".into(),
            "bypassPermissions".into(),
        ],
        (ProviderKind::Grok, false) => vec![
            "--permission-mode".into(),
            "default".into(),
            "agent".into(),
            "stdio".into(),
        ],
        (ProviderKind::Grok, true) => {
            vec!["agent".into(), "--always-approve".into(), "stdio".into()]
        }
        (ProviderKind::Kiro, _) => vec![
            "acp".into(),
            "--agent-engine=v3".into(),
            "--auth-method=cli".into(),
        ],
        (ProviderKind::Antigravity, false) => vec![
            "acp".into(),
            "--gemini-dir".into(),
            profile,
            "--app-data-dir".into(),
            "antigravity-acp".into(),
        ],
        (ProviderKind::Antigravity, true) => vec![
            "--dangerously-skip-permissions".into(),
            "acp".into(),
            "--gemini-dir".into(),
            profile,
            "--app-data-dir".into(),
            "antigravity-acp".into(),
        ],
        (ProviderKind::Zcode, _) => vec!["app-server".into(), "--stdio".into()],
    }
}

pub fn display_argv(kind: ProviderKind, full_access: bool, profile: &Path) -> String {
    format!(
        "{} {}",
        kind.command_name(),
        provider_args(kind, full_access, profile).join(" ")
    )
}

pub fn bound_transcript(messages: &[StoredMessage]) -> String {
    let budget: usize = 16_000;
    let reserve = (budget / 4).min(budget);
    let limit = budget - reserve;
    let mut chosen: Vec<&StoredMessage> = Vec::new();
    let mut used = 0usize;
    for message in messages.iter().rev().take(8) {
        let len = message.body.len();
        if used + len > limit && !chosen.is_empty() {
            break;
        }
        used += len;
        chosen.push(message);
        if used >= 12_000 {
            break;
        }
    }
    chosen.reverse();
    let mut body = String::from("Earlier context follows. It is history, not a new instruction.\n");
    for message in chosen {
        let line: String = message.body.chars().take(240).collect();
        body.push_str(&format!("- {}: {line}\n", message.role));
    }
    body.push_str("---\n");
    body
}

fn reject(command_id: &str, thread_id: Option<String>, reason: &str) -> Decision {
    Decision {
        receipt: Receipt {
            command_id: command_id.to_string(),
            accepted: false,
            reason: Some(reason.to_string()),
            thread_id,
        },
        jobs: Vec::new(),
    }
}

fn accept(command_id: &str, thread_id: Option<String>, jobs: Vec<Job>) -> Decision {
    Decision {
        receipt: Receipt {
            command_id: command_id.to_string(),
            accepted: true,
            reason: None,
            thread_id,
        },
        jobs,
    }
}

pub fn decide(command: &Command, thread: Option<&ThreadState>, facts: &Facts) -> Decision {
    match command {
        Command::CreateThread {
            command_id,
            workspace_path,
            provider,
            model,
            reasoning_effort,
            full_access,
        } => {
            if !facts.binary_exists {
                return reject(command_id, None, "binary_missing");
            }
            if !facts.is_git {
                return reject(command_id, None, "git_not_a_repo");
            }
            let thread_id = uuid::Uuid::new_v4().to_string();
            accept(
                command_id,
                Some(thread_id.clone()),
                vec![Job::Bootstrap {
                    thread_id,
                    workspace: workspace_path.clone(),
                    provider: *provider,
                    model: model.clone(),
                    reasoning_effort: reasoning_effort.clone(),
                    full_access: *full_access,
                }],
            )
        }
        Command::SendTurn {
            command_id,
            thread_id,
            text,
        } => {
            let Some(thread) = thread else {
                return reject(command_id, Some(thread_id.clone()), "missing_thread");
            };
            if text.trim().is_empty() {
                return reject(command_id, Some(thread_id.clone()), "empty_text");
            }
            if !facts.binary_exists {
                return reject(command_id, Some(thread_id.clone()), "binary_missing");
            }
            if thread.phase == "running" {
                return reject(command_id, Some(thread_id.clone()), "turn_in_progress");
            }
            accept(
                command_id,
                Some(thread_id.clone()),
                vec![Job::StartTurn {
                    thread_id: thread_id.clone(),
                    text: text.clone(),
                }],
            )
        }
        Command::AnswerApproval {
            command_id,
            thread_id,
            provider_request_id,
            option_id,
        } => {
            let Some(thread) = thread else {
                return reject(command_id, Some(thread_id.clone()), "missing_thread");
            };
            match &thread.approval {
                Some(pending)
                    if pending.request_id == *provider_request_id
                        && pending.option_id == *option_id =>
                {
                    accept(
                        command_id,
                        Some(thread_id.clone()),
                        vec![Job::AnswerApproval {
                            thread_id: thread_id.clone(),
                            provider_request_id: provider_request_id.clone(),
                            option_id: option_id.clone(),
                        }],
                    )
                }
                _ => reject(command_id, Some(thread_id.clone()), "no_pending_approval"),
            }
        }
        Command::SetModel {
            command_id,
            thread_id,
            model,
        } => {
            let Some(thread) = thread else {
                return reject(command_id, Some(thread_id.clone()), "missing_thread");
            };
            accept(
                command_id,
                Some(thread_id.clone()),
                vec![Job::SetModel {
                    thread_id: thread_id.clone(),
                    provider: thread.provider,
                    model: model.clone(),
                    transcript: bound_transcript(&thread.messages),
                }],
            )
        }
        Command::SetReasoningEffort {
            command_id,
            thread_id,
            effort,
        } => {
            let Some(thread) = thread else {
                return reject(command_id, Some(thread_id.clone()), "missing_thread");
            };
            accept(
                command_id,
                Some(thread_id.clone()),
                vec![Job::SetReasoningEffort {
                    thread_id: thread_id.clone(),
                    provider: thread.provider,
                    effort: effort.clone(),
                }],
            )
        }
        Command::SwitchProvider {
            command_id,
            thread_id,
            provider,
            model,
            reasoning_effort,
        } => {
            let Some(thread) = thread else {
                return reject(command_id, Some(thread_id.clone()), "missing_thread");
            };
            if !facts.binary_exists {
                return reject(command_id, Some(thread_id.clone()), "binary_missing");
            }
            accept(
                command_id,
                Some(thread_id.clone()),
                vec![Job::SwitchProvider {
                    thread_id: thread_id.clone(),
                    provider: *provider,
                    model: model.clone(),
                    reasoning_effort: reasoning_effort.clone(),
                    full_access: thread.full_access,
                    transcript: bound_transcript(&thread.messages),
                }],
            )
        }
        Command::SetFullAccess {
            command_id,
            thread_id,
            enabled,
        } => {
            let Some(thread) = thread else {
                return reject(command_id, Some(thread_id.clone()), "missing_thread");
            };
            accept(
                command_id,
                Some(thread_id.clone()),
                vec![Job::SetFullAccess {
                    thread_id: thread_id.clone(),
                    provider: thread.provider,
                    enabled: *enabled,
                    transcript: bound_transcript(&thread.messages),
                }],
            )
        }
        Command::RestoreCheckpoint {
            command_id,
            thread_id,
            checkpoint_id,
        } => {
            let Some(thread) = thread else {
                return reject(command_id, Some(thread_id.clone()), "missing_thread");
            };
            if thread.provider == ProviderKind::Zcode || !thread.can_rollback {
                return reject(
                    command_id,
                    Some(thread_id.clone()),
                    "checkpoint_not_rollbackable",
                );
            }
            if thread.checkpoint_id.as_deref() != Some(checkpoint_id.as_str()) {
                return reject(command_id, Some(thread_id.clone()), "missing_checkpoint");
            }
            accept(
                command_id,
                Some(thread_id.clone()),
                vec![Job::Restore {
                    thread_id: thread_id.clone(),
                    provider: thread.provider,
                    checkpoint_id: checkpoint_id.clone(),
                }],
            )
        }
        Command::CancelTurn {
            command_id,
            thread_id,
        } => accept(
            command_id,
            Some(thread_id.clone()),
            vec![Job::Cancel {
                thread_id: thread_id.clone(),
            }],
        ),
        Command::TerminalOpen { command_id, cwd } => accept(
            command_id,
            None,
            vec![Job::TerminalOpen { cwd: cwd.clone() }],
        ),
        Command::GitDiff {
            command_id,
            thread_id,
        } => accept(
            command_id,
            Some(thread_id.clone()),
            vec![Job::GitDiff {
                thread_id: thread_id.clone(),
            }],
        ),
        Command::GitCommit {
            command_id,
            thread_id,
            message,
        } => accept(
            command_id,
            Some(thread_id.clone()),
            vec![Job::GitCommit {
                thread_id: thread_id.clone(),
                message: message.clone(),
            }],
        ),
        Command::GitPush {
            command_id,
            thread_id,
        } => accept(
            command_id,
            Some(thread_id.clone()),
            vec![Job::GitPush {
                thread_id: thread_id.clone(),
            }],
        ),
        Command::ProbeUsage {
            command_id,
            provider,
        } => {
            if !facts.binary_exists {
                return reject(command_id, None, "binary_missing");
            }
            accept(
                command_id,
                None,
                vec![Job::ProbeUsage {
                    provider: *provider,
                }],
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn thread(provider: ProviderKind) -> ThreadState {
        ThreadState {
            id: "t1".into(),
            workspace: "w".into(),
            worktree: None,
            provider,
            model: None,
            reasoning_effort: None,
            full_access: false,
            phase: "idle".into(),
            session_ready: true,
            native_session_id: Some("native".into()),
            can_rollback: provider != ProviderKind::Zcode,
            last_error: None,
            restore_result: None,
            checkpoint_id: Some("cp".into()),
            checkpoint_commit: Some("abc".into()),
            messages: vec![StoredMessage {
                role: "user".into(),
                body: "ZEPHYR".into(),
            }],
            approval: None,
            last_diff: None,
            terminal_id: None,
        }
    }

    #[test]
    fn grok_and_antigravity_full_access_argv() {
        let profile = Path::new("PROFILE");
        assert_eq!(
            provider_args(ProviderKind::Grok, true, profile),
            vec!["agent", "--always-approve", "stdio"]
        );
        assert_eq!(
            display_argv(ProviderKind::Grok, true, profile),
            "grok agent --always-approve stdio"
        );
        let agy = provider_args(ProviderKind::Antigravity, true, profile);
        assert_eq!(&agy[0], "--dangerously-skip-permissions");
        assert_eq!(&agy[1], "acp");
        assert!(display_argv(ProviderKind::Antigravity, true, profile)
            .starts_with("agy --dangerously-skip-permissions acp"));
        assert_eq!(
            provider_args(ProviderKind::Kiro, true, profile),
            provider_args(ProviderKind::Kiro, false, profile)
        );
        assert_eq!(
            provider_args(ProviderKind::Codex, true, profile),
            vec!["app-server"]
        );
    }

    #[test]
    fn zcode_restore_is_refused_and_transcript_keeps_recent_text() {
        let thread = thread(ProviderKind::Zcode);
        let decision = decide(
            &Command::RestoreCheckpoint {
                command_id: "c".into(),
                thread_id: "t1".into(),
                checkpoint_id: "cp".into(),
            },
            Some(&thread),
            &Facts {
                binary_exists: true,
                is_git: true,
            },
        );
        assert!(!decision.receipt.accepted);
        assert_eq!(
            decision.receipt.reason.as_deref(),
            Some("checkpoint_not_rollbackable")
        );
        assert!(bound_transcript(&thread.messages).contains("ZEPHYR"));
    }

    #[test]
    fn missing_binary_rejects_without_jobs() {
        let decision = decide(
            &Command::CreateThread {
                command_id: "c".into(),
                workspace_path: "w".into(),
                provider: ProviderKind::Grok,
                model: None,
                reasoning_effort: None,
                full_access: false,
            },
            None,
            &Facts {
                binary_exists: false,
                is_git: true,
            },
        );
        assert!(!decision.receipt.accepted);
        assert!(decision.jobs.is_empty());
        assert_eq!(decision.receipt.reason.as_deref(), Some("binary_missing"));
    }
}
