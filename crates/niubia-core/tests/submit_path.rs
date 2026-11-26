use niubia_core::{Command, Core, LaunchRecord, ProviderKind, Settings, ThreadSnapshot};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as Proc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static IDS: AtomicU64 = AtomicU64::new(1);

fn unique(prefix: &str) -> String {
    format!(
        "{prefix}-{}-{}",
        std::process::id(),
        IDS.fetch_add(1, Ordering::Relaxed)
    )
}

fn temp_dir(prefix: &str) -> PathBuf {
    let path = std::env::temp_dir().join(unique(prefix));
    fs::create_dir_all(&path).unwrap();
    path
}

fn binaries(path: PathBuf) -> std::collections::HashMap<ProviderKind, PathBuf> {
    [
        ProviderKind::Codex,
        ProviderKind::Grok,
        ProviderKind::Kiro,
        ProviderKind::Antigravity,
        ProviderKind::Zcode,
    ]
    .into_iter()
    .map(|kind| (kind, path.clone()))
    .collect()
}

fn fake_bin() -> PathBuf {
    let mut path = std::env::current_exe().unwrap();
    path.pop();
    path.pop();
    path.push("niubia-fake.exe");
    path
}

fn open_core(settings: Settings) -> Core {
    let home = temp_dir("niubia-home");
    Core::open_with(home, binaries(fake_bin()), settings).unwrap()
}

fn git(dir: &Path, args: &[&str]) {
    let mut command = Proc::new("git");
    command
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "Niubia")
        .env("GIT_AUTHOR_EMAIL", "niubia@example.com")
        .env("GIT_COMMITTER_NAME", "Niubia")
        .env("GIT_COMMITTER_EMAIL", "niubia@example.com");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn init_repo() -> PathBuf {
    let dir = temp_dir("niubia-repo");
    git(&dir, &["init"]);
    git(&dir, &["config", "user.email", "niubia@example.com"]);
    git(&dir, &["config", "user.name", "Niubia"]);
    git(&dir, &["config", "commit.gpgsign", "false"]);
    fs::write(dir.join("marker.txt"), "original\n").unwrap();
    git(&dir, &["add", "marker.txt"]);
    git(&dir, &["commit", "-m", "init"]);
    dir
}

fn log_text(core: &Core) -> String {
    fs::read_to_string(core.io_log()).unwrap_or_default()
}

fn tail(text: &str) -> String {
    let start = text.len().saturating_sub(2500);
    text[start..].to_string()
}

fn wait_until(
    core: &Core,
    thread_id: &str,
    mut pred: impl FnMut(&ThreadSnapshot) -> bool,
) -> ThreadSnapshot {
    let start = Instant::now();
    loop {
        if let Some(snap) = core.snapshot(thread_id) {
            if pred(&snap) {
                return snap;
            }
            if snap.phase == "error" {
                panic!(
                    "thread error: {:?} log={}",
                    snap.last_error,
                    tail(&log_text(core))
                );
            }
        }
        if start.elapsed() > Duration::from_secs(20) {
            panic!(
                "timeout snapshot={:?} log={}",
                core.snapshot(thread_id).map(|snap| snap.phase),
                tail(&log_text(core))
            );
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn wait_log(core: &Core, mut pred: impl FnMut(&str) -> bool) -> String {
    let start = Instant::now();
    loop {
        let text = log_text(core);
        if pred(&text) {
            return text;
        }
        if start.elapsed() > Duration::from_secs(20) {
            panic!("log timeout {}", tail(&text));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn wait_launches(core: &Core, count: usize) -> Vec<LaunchRecord> {
    let start = Instant::now();
    loop {
        let launches = core.launches();
        if launches.len() >= count {
            return launches;
        }
        if start.elapsed() > Duration::from_secs(20) {
            panic!(
                "launch timeout {} log={}",
                launches.len(),
                tail(&log_text(core))
            );
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn create_thread(core: &Core, repo: &Path, provider: ProviderKind, full_access: bool) -> String {
    let receipt = core.submit(Command::CreateThread {
        command_id: unique("create"),
        workspace_path: repo.display().to_string(),
        provider,
        model: None,
        full_access,
    });
    assert!(
        receipt.accepted,
        "{receipt:?} log={}",
        tail(&log_text(core))
    );
    let thread_id = receipt.thread_id.expect("thread id");
    wait_until(core, &thread_id, |snap| snap.session_ready);
    thread_id
}

fn send_turn(core: &Core, thread_id: &str, text: &str) {
    let receipt = core.submit(Command::SendTurn {
        command_id: unique("turn"),
        thread_id: thread_id.to_string(),
        text: text.to_string(),
    });
    assert!(receipt.accepted, "{receipt:?}");
}

fn wait_idle(core: &Core) {
    let start = Instant::now();
    loop {
        if core.pending_jobs() == 0 {
            return;
        }
        if start.elapsed() > Duration::from_secs(20) {
            panic!("jobs still pending {}", core.pending_jobs());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn method_count(log: &str, method: &str) -> usize {
    log.matches(&format!("\"method\":\"{method}\"")).count()
}

fn fingerprint(worktree: &Path) -> String {
    let run = |args: &[&str]| {
        let mut command = Proc::new("git");
        command.args(args).current_dir(worktree);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{args:?} {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).to_string()
    };
    let head = run(&["rev-parse", "HEAD"]);
    let status = run(&["status", "--porcelain"]);
    let marker = fs::read_to_string(worktree.join("marker.txt")).unwrap_or_default();
    format!("{head}\n{status}\n{marker}")
}

#[test]
fn receipt_before_completion() {
    let repo = init_repo();
    let core = open_core(Settings::default());
    let thread_id = create_thread(&core, &repo, ProviderKind::Grok, false);
    let started = Instant::now();
    let receipt = core.submit(Command::SendTurn {
        command_id: unique("stall"),
        thread_id: thread_id.clone(),
        text: "STALL please wait".into(),
    });
    assert!(receipt.accepted, "{receipt:?}");
    assert!(started.elapsed() < Duration::from_secs(2));
    let snap = core.snapshot(&thread_id).unwrap();
    assert_ne!(snap.phase, "completed");
    assert!(snap.messages.iter().all(|(role, _)| role != "assistant"));
    let log = wait_log(&core, |text| text.contains("STALL"));
    assert!(
        !log.contains("stopReason"),
        "provider finished before release"
    );
    assert_ne!(core.snapshot(&thread_id).unwrap().phase, "completed");
    fs::write(core.release_path(), "go").unwrap();
    let done = wait_until(&core, &thread_id, |snap| snap.phase == "completed");
    assert!(done
        .messages
        .iter()
        .any(|(role, body)| role == "assistant" && body.contains("STALL")));
}

#[test]
fn duplicate_command_id() {
    let repo = init_repo();
    let core = open_core(Settings::default());
    let command = Command::CreateThread {
        command_id: "same-command".into(),
        workspace_path: repo.display().to_string(),
        provider: ProviderKind::Grok,
        model: None,
        full_access: false,
    };
    let first = core.submit(command.clone());
    let second = core.submit(command);
    assert_eq!(first, second);
    assert!(first.accepted);
    assert_eq!(core.thread_count(), 1);
    assert_eq!(core.outbox_count(), 1);
    let thread_id = first.thread_id.unwrap();
    wait_until(&core, &thread_id, |snap| snap.session_ready);
    assert_eq!(core.thread_count(), 1);
    assert_eq!(core.outbox_count(), 1);
}

#[test]
fn missing_binary() {
    let home = temp_dir("niubia-home");
    let mut bins = binaries(fake_bin());
    bins.insert(
        ProviderKind::Grok,
        PathBuf::from("D:/no/such/niubia-provider-binary.exe"),
    );
    let core = Core::open(home, bins).unwrap();
    let started = Instant::now();
    let receipt = core.submit(Command::CreateThread {
        command_id: unique("missing"),
        workspace_path: "D:/no/such/repo".into(),
        provider: ProviderKind::Grok,
        model: None,
        full_access: false,
    });
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(!receipt.accepted);
    assert_eq!(receipt.reason.as_deref(), Some("binary_missing"));
    assert!(core.launches().is_empty());
    assert_eq!(core.outbox_count(), 0);
}

#[test]
fn approval_option_id() {
    let repo = init_repo();
    let core = open_core(Settings::default());
    let thread_id = create_thread(&core, &repo, ProviderKind::Grok, false);
    send_turn(&core, &thread_id, "PLEASE_APPROVE this command");
    let pending = wait_until(&core, &thread_id, |snap| snap.approval_option_id.is_some());
    let option = pending.approval_option_id.clone().unwrap();
    let request = pending.approval_request_id.clone().unwrap();
    assert!(option.starts_with("opt-"), "{option}");
    assert_ne!(option, "allow_once");
    let receipt = core.submit(Command::AnswerApproval {
        command_id: unique("answer"),
        thread_id: thread_id.clone(),
        provider_request_id: request.clone(),
        option_id: option.clone(),
    });
    assert!(receipt.accepted, "{receipt:?}");
    wait_until(&core, &thread_id, |snap| snap.phase == "completed");
    let log = log_text(&core);
    assert!(
        log.lines().any(|line| {
            line.starts_with("C ")
                && line.contains("\"outcome\"")
                && line.contains(&format!("\"optionId\":\"{option}\""))
                && line.contains(&format!("\"id\":{request}"))
        }),
        "approval response missing provider ids\n{}",
        tail(&log)
    );
}

#[test]
fn handoff_thread_id() {
    let repo = init_repo();
    let core = open_core(Settings::default());
    let thread_id = create_thread(&core, &repo, ProviderKind::Grok, false);
    send_turn(&core, &thread_id, "remember ZEPHYR");
    wait_until(&core, &thread_id, |snap| snap.phase == "completed");
    let before = log_text(&core).len();
    let receipt = core.submit(Command::SwitchProvider {
        command_id: unique("switch"),
        thread_id: thread_id.clone(),
        provider: ProviderKind::Codex,
        model: Some("codex-handoff".into()),
    });
    assert!(receipt.accepted, "{receipt:?}");
    assert_eq!(receipt.thread_id.as_deref(), Some(thread_id.as_str()));
    let log = wait_log(&core, |text| {
        let suffix = if text.len() >= before {
            &text[before..]
        } else {
            text
        };
        suffix.contains("thread/start") && suffix.contains("ZEPHYR")
    });
    let snap = core.snapshot(&thread_id).unwrap();
    assert_eq!(snap.id, thread_id);
    assert_eq!(snap.provider, "codex");
    let suffix = &log[before..];
    assert!(suffix.contains("ZEPHYR"));
    assert!(suffix.contains("thread/start"));
}

#[test]
fn model_change_injects_bounded_transcript() {
    let repo = init_repo();
    let grok = open_core(Settings::default());
    let grok_thread = create_thread(&grok, &repo, ProviderKind::Grok, false);
    send_turn(&grok, &grok_thread, "remember ZEPHYR");
    wait_until(&grok, &grok_thread, |snap| snap.phase == "completed");
    let receipt = grok.submit(Command::SetModel {
        command_id: unique("model"),
        thread_id: grok_thread.clone(),
        model: "grok-test-model".into(),
    });
    assert!(receipt.accepted, "{receipt:?}");
    let grok_log = wait_log(&grok, |text| {
        text.contains("session/set_config_option") && text.contains("grok-test-model")
    });
    assert!(grok_log.contains("\"configId\":\"model\""));
    assert!(!grok_log.contains("session/set_model"));
    assert_eq!(grok.snapshot(&grok_thread).unwrap().id, grok_thread);

    let repo = init_repo();
    let zcode = open_core(Settings::default());
    let zcode_thread = create_thread(&zcode, &repo, ProviderKind::Zcode, false);
    send_turn(&zcode, &zcode_thread, "remember ZEPHYR");
    wait_until(&zcode, &zcode_thread, |snap| snap.phase == "completed");
    let receipt = zcode.submit(Command::SetModel {
        command_id: unique("zmodel"),
        thread_id: zcode_thread.clone(),
        model: "zcode-new".into(),
    });
    assert!(receipt.accepted, "{receipt:?}");
    let log = wait_log(&zcode, |text| text.matches("session/create").count() >= 2);
    let creates: Vec<_> = log
        .match_indices("session/create")
        .map(|(index, _)| index)
        .collect();
    assert!(creates.len() >= 2, "{}", tail(&log));
    assert!(log[creates[1]..].contains("ZEPHYR"), "{}", tail(&log));
    assert_eq!(zcode.snapshot(&zcode_thread).unwrap().id, zcode_thread);
}

#[test]
fn full_access_argv_or_mode() {
    let repo = init_repo();
    let grok = open_core(Settings::default());
    let thread_id = create_thread(&grok, &repo, ProviderKind::Grok, false);
    assert_eq!(
        grok.launches()[0].display,
        "grok --permission-mode default agent stdio"
    );
    grok.submit(Command::SetFullAccess {
        command_id: unique("grok-yolo"),
        thread_id,
        enabled: true,
    });
    let launches = wait_launches(&grok, 2);
    assert_eq!(launches[1].display, "grok agent --always-approve stdio");

    let repo = init_repo();
    let agy = open_core(Settings::default());
    let thread_id = create_thread(&agy, &repo, ProviderKind::Antigravity, false);
    agy.submit(Command::SetFullAccess {
        command_id: unique("agy-yolo"),
        thread_id,
        enabled: true,
    });
    let launches = wait_launches(&agy, 2);
    assert_eq!(launches[1].args[0], "--dangerously-skip-permissions");
    assert_eq!(launches[1].args[1], "acp");
    assert!(launches[1]
        .display
        .starts_with("agy --dangerously-skip-permissions acp"));

    let repo = init_repo();
    let kiro = open_core(Settings::default());
    let thread_id = create_thread(&kiro, &repo, ProviderKind::Kiro, false);
    kiro.submit(Command::SetFullAccess {
        command_id: unique("kiro-yolo"),
        thread_id,
        enabled: true,
    });
    let log = wait_log(&kiro, |text| {
        text.lines()
            .rev()
            .find(|line| line.contains("\"configId\":\"autopilot\""))
            .map(|line| line.contains("\"value\":\"on\""))
            .unwrap_or(false)
    });
    assert_eq!(kiro.launches().len(), 1, "{}", tail(&log));
    assert_eq!(
        kiro.launches()[0].args,
        vec!["acp", "--agent-engine=v3", "--auth-method=cli"]
    );

    let repo = init_repo();
    let codex = open_core(Settings::default());
    let thread_id = create_thread(&codex, &repo, ProviderKind::Codex, true);
    send_turn(&codex, &thread_id, "ping codex");
    let log = wait_log(&codex, |text| {
        text.contains("turn/start") && text.contains("dangerFullAccess")
    });
    assert!(log.contains("danger-full-access"), "{}", tail(&log));
    assert!(
        log.contains("\"approvalPolicy\":\"never\""),
        "{}",
        tail(&log)
    );
    assert!(
        log.contains("\"type\":\"dangerFullAccess\""),
        "{}",
        tail(&log)
    );
    let start = log
        .lines()
        .find(|line| line.contains("thread/start"))
        .unwrap();
    let turn = log
        .lines()
        .find(|line| line.contains("turn/start"))
        .unwrap();
    assert!(start.contains("danger-full-access"));
    assert!(!start.contains("dangerFullAccess"));
    assert!(turn.contains("dangerFullAccess"));
    assert!(!turn.contains("danger-full-access"));
    assert_eq!(codex.launches()[0].args, vec!["app-server".to_string()]);

    let repo = init_repo();
    let zcode = open_core(Settings::default());
    let thread_id = create_thread(&zcode, &repo, ProviderKind::Zcode, true);
    let on_log = log_text(&zcode);
    let first = on_log
        .lines()
        .find(|line| line.starts_with("C ") && line.contains("session/create"))
        .unwrap();
    assert!(first.contains("\"mode\":\"yolo\""), "{first}");
    zcode.submit(Command::SetFullAccess {
        command_id: unique("zcode-off"),
        thread_id,
        enabled: false,
    });
    let off_log = wait_log(&zcode, |text| {
        text.lines()
            .filter(|line| line.starts_with("C ") && line.contains("session/create"))
            .count()
            >= 2
    });
    let creates: Vec<_> = off_log
        .lines()
        .filter(|line| line.starts_with("C ") && line.contains("session/create"))
        .collect();
    assert!(creates[0].contains("\"mode\":\"yolo\""));
    assert!(!creates[1].contains("\"mode\""), "{}", creates[1]);
    assert!(!creates[1].contains("setMode"), "{}", creates[1]);
}

#[test]
fn unchanged_worktree_hash_after_failed_revert() {
    let repo = init_repo();
    let core = open_core(Settings {
        revert_fail: true,
        ..Settings::default()
    });
    let thread_id = create_thread(&core, &repo, ProviderKind::Codex, false);
    send_turn(&core, &thread_id, "keep this turn");
    let snap = wait_until(&core, &thread_id, |snap| snap.checkpoint_id.is_some());
    assert!(snap.can_rollback);
    let worktree = PathBuf::from(snap.worktree.clone().unwrap());
    fs::write(worktree.join("marker.txt"), "dirty-sentinel\n").unwrap();
    let before = fingerprint(&worktree);
    let checkpoint_id = snap.checkpoint_id.clone().unwrap();
    let receipt = core.submit(Command::RestoreCheckpoint {
        command_id: unique("restore"),
        thread_id: thread_id.clone(),
        checkpoint_id,
    });
    assert!(receipt.accepted, "{receipt:?}");
    let done = wait_until(&core, &thread_id, |snap| snap.restore_result.is_some());
    assert_eq!(done.restore_result.as_deref(), Some("revert_failed"));
    let log = log_text(&core);
    assert!(log.contains("thread/revert"), "{}", tail(&log));
    assert_eq!(fingerprint(&worktree), before);
    assert_eq!(
        fs::read_to_string(worktree.join("marker.txt")).unwrap(),
        "dirty-sentinel\n"
    );
}

#[test]
fn e2e_create_thread() {
    let repo = init_repo();
    let core = open_core(Settings::default());
    let thread_id = create_thread(&core, &repo, ProviderKind::Grok, false);
    let snap = core.snapshot(&thread_id).unwrap();
    assert!(snap.session_ready);
    assert!(snap.worktree.is_some());
    println!("e2e create-thread completed thread={thread_id}");
}

#[test]
fn e2e_one_turn() {
    let repo = init_repo();
    let core = open_core(Settings::default());
    let thread_id = create_thread(&core, &repo, ProviderKind::Codex, false);
    send_turn(&core, &thread_id, "hello-turn");
    let snap = wait_until(&core, &thread_id, |snap| snap.phase == "completed");
    let assistants: Vec<_> = snap
        .messages
        .iter()
        .filter(|(role, _)| role == "assistant")
        .collect();
    assert_eq!(
        assistants.len(),
        1,
        "token deltas must coalesce into one message"
    );
    assert!(assistants[0].1.contains("aabbcc"));
    assert!(assistants[0].1.contains("echo:hello-turn"));
    println!("e2e one turn completed thread={thread_id}");
}

#[test]
fn e2e_approval_round_trip() {
    let repo = init_repo();
    let core = open_core(Settings::default());
    let thread_id = create_thread(&core, &repo, ProviderKind::Kiro, false);
    send_turn(&core, &thread_id, "PLEASE_APPROVE the tool");
    let pending = wait_until(&core, &thread_id, |snap| snap.approval_option_id.is_some());
    let option = pending.approval_option_id.unwrap();
    let request = pending.approval_request_id.unwrap();
    core.submit(Command::AnswerApproval {
        command_id: unique("e2e-answer"),
        thread_id: thread_id.clone(),
        provider_request_id: request.clone(),
        option_id: option.clone(),
    });
    wait_until(&core, &thread_id, |snap| snap.phase == "completed");
    let log = log_text(&core);
    assert!(log.contains(&format!("\"optionId\":\"{option}\"")));
    assert!(log.contains(&format!("\"id\":{request}")));
    println!("e2e approval round-trip completed option={option} request={request}");
}

#[test]
fn e2e_full_access() {
    let repo = init_repo();
    let core = open_core(Settings::default());
    let thread_id = create_thread(&core, &repo, ProviderKind::Grok, false);
    core.submit(Command::SetFullAccess {
        command_id: unique("e2e-yolo"),
        thread_id,
        enabled: true,
    });
    let launches = wait_launches(&core, 2);
    assert_eq!(launches[1].display, "grok agent --always-approve stdio");
    println!("e2e full-access completed argv={}", launches[1].display);
}

#[test]
fn e2e_cross_provider_handoff() {
    let repo = init_repo();
    let core = open_core(Settings::default());
    let thread_id = create_thread(&core, &repo, ProviderKind::Zcode, false);
    send_turn(&core, &thread_id, "carry ZEPHYR forward");
    wait_until(&core, &thread_id, |snap| snap.phase == "completed");
    let before = log_text(&core).len();
    let receipt = core.submit(Command::SwitchProvider {
        command_id: unique("e2e-switch"),
        thread_id: thread_id.clone(),
        provider: ProviderKind::Antigravity,
        model: None,
    });
    assert_eq!(receipt.thread_id.as_deref(), Some(thread_id.as_str()));
    let log = wait_log(&core, |text| {
        let suffix = if text.len() >= before {
            &text[before..]
        } else {
            text
        };
        suffix.contains("session/new") && suffix.contains("ZEPHYR")
    });
    assert_eq!(core.snapshot(&thread_id).unwrap().id, thread_id);
    assert_eq!(core.snapshot(&thread_id).unwrap().provider, "antigravity");
    println!("e2e cross-provider handoff completed thread={thread_id}");
    assert!(log[before..].contains("ZEPHYR"));
}

#[test]
fn e2e_checkpoint_refusal() {
    let repo = init_repo();
    let core = open_core(Settings::default());
    let thread_id = create_thread(&core, &repo, ProviderKind::Zcode, false);
    send_turn(&core, &thread_id, "capture only");
    let snap = wait_until(&core, &thread_id, |snap| snap.checkpoint_id.is_some());
    assert!(!snap.can_rollback);
    let worktree = PathBuf::from(snap.worktree.unwrap());
    fs::write(worktree.join("marker.txt"), "dirty-sentinel\n").unwrap();
    let before = fingerprint(&worktree);
    let before_outbox = core.outbox_count();
    let receipt = core.submit(Command::RestoreCheckpoint {
        command_id: unique("refuse"),
        thread_id: thread_id.clone(),
        checkpoint_id: snap.checkpoint_id.unwrap(),
    });
    assert!(!receipt.accepted);
    assert_eq!(
        receipt.reason.as_deref(),
        Some("checkpoint_not_rollbackable")
    );
    assert_eq!(core.outbox_count(), before_outbox);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(fingerprint(&worktree), before);
    println!("e2e checkpoint refusal completed thread={thread_id}");
}

#[test]
fn codex_keeps_native_thread_on_model_and_full_access() {
    let repo = init_repo();
    let core = open_core(Settings::default());
    let thread_id = create_thread(&core, &repo, ProviderKind::Codex, false);
    send_turn(&core, &thread_id, "remember ZEPHYR");
    let snap = wait_until(&core, &thread_id, |snap| snap.checkpoint_id.is_some());
    wait_idle(&core);
    let native = snap.native_session_id.clone().expect("native session");
    assert!(snap
        .messages
        .iter()
        .any(|(_, body)| body.contains("ZEPHYR")));
    let starts = method_count(&log_text(&core), "thread/start");
    assert_eq!(starts, 1, "{}", tail(&log_text(&core)));

    let receipt = core.submit(Command::SetModel {
        command_id: unique("codex-model"),
        thread_id: thread_id.clone(),
        model: "codex-next".into(),
    });
    assert!(receipt.accepted, "{receipt:?}");
    wait_idle(&core);
    let after_model = core.snapshot(&thread_id).unwrap();
    assert_eq!(
        after_model.native_session_id.as_deref(),
        Some(native.as_str())
    );
    assert_eq!(after_model.model.as_deref(), Some("codex-next"));
    assert!(after_model
        .messages
        .iter()
        .any(|(_, body)| body.contains("ZEPHYR")));
    assert_eq!(method_count(&log_text(&core), "thread/start"), starts);
    assert_eq!(core.launches().len(), 1);

    send_turn(&core, &thread_id, "turn after model");
    wait_until(&core, &thread_id, |snap| {
        snap.phase == "completed" && snap.messages.len() >= 4
    });
    wait_idle(&core);
    let modeled = log_text(&core)
        .lines()
        .filter(|line| {
            line.contains("\"method\":\"turn/start\"") && line.contains("turn after model")
        })
        .last()
        .unwrap_or("")
        .to_string();
    assert!(
        modeled.contains("\"model\":\"codex-next\""),
        "{}",
        tail(&log_text(&core))
    );
    assert!(
        modeled.contains(&format!("\"threadId\":\"{native}\"")),
        "{modeled}"
    );
    assert!(!modeled.contains("dangerFullAccess"), "{modeled}");
    assert_eq!(method_count(&log_text(&core), "thread/start"), starts);

    core.submit(Command::SetFullAccess {
        command_id: unique("codex-yolo"),
        thread_id: thread_id.clone(),
        enabled: true,
    });
    wait_idle(&core);
    let after_access = core.snapshot(&thread_id).unwrap();
    assert!(after_access.full_access);
    assert_eq!(
        after_access.native_session_id.as_deref(),
        Some(native.as_str())
    );
    assert_eq!(method_count(&log_text(&core), "thread/start"), starts);
    assert_eq!(core.launches().len(), 1);

    send_turn(&core, &thread_id, "turn after access");
    wait_until(&core, &thread_id, |snap| snap.messages.len() >= 6);
    wait_idle(&core);
    let opened = log_text(&core)
        .lines()
        .filter(|line| {
            line.contains("\"method\":\"turn/start\"") && line.contains("turn after access")
        })
        .last()
        .unwrap_or("")
        .to_string();
    assert!(opened.contains("\"approvalPolicy\":\"never\""), "{opened}");
    assert!(opened.contains("\"type\":\"dangerFullAccess\""), "{opened}");
    assert!(opened.contains("\"model\":\"codex-next\""), "{opened}");
    assert!(
        opened.contains(&format!("\"threadId\":\"{native}\"")),
        "{opened}"
    );
    assert!(!opened.contains("danger-full-access"), "{opened}");
    assert_eq!(
        core.snapshot(&thread_id)
            .unwrap()
            .native_session_id
            .as_deref(),
        Some(native.as_str())
    );
    assert_eq!(method_count(&log_text(&core), "thread/start"), starts);
}

#[test]
fn acp_failed_inject_leaves_worktree_unchanged() {
    let repo = init_repo();
    let core = open_core(Settings {
        fail_prompt_after: Some(1),
        ..Settings::default()
    });
    let thread_id = create_thread(&core, &repo, ProviderKind::Grok, false);
    send_turn(&core, &thread_id, "remember ZEPHYR");
    let snap = wait_until(&core, &thread_id, |snap| snap.checkpoint_id.is_some());
    assert!(snap.can_rollback);
    let worktree = PathBuf::from(snap.worktree.clone().unwrap());
    fs::write(worktree.join("marker.txt"), "dirty-sentinel\n").unwrap();
    let before = fingerprint(&worktree);
    let receipt = core.submit(Command::RestoreCheckpoint {
        command_id: unique("inject-fail"),
        thread_id: thread_id.clone(),
        checkpoint_id: snap.checkpoint_id.unwrap(),
    });
    assert!(receipt.accepted, "{receipt:?}");
    let done = wait_until(&core, &thread_id, |snap| snap.restore_result.is_some());
    assert_eq!(done.restore_result.as_deref(), Some("inject_failed"));
    let log = log_text(&core);
    let news: Vec<_> = log
        .match_indices("\"method\":\"session/new\"")
        .map(|(index, _)| index)
        .collect();
    assert!(news.len() >= 2, "{}", tail(&log));
    let after_new = &log[news[1]..];
    assert!(after_new.contains("session/prompt"), "{}", tail(&log));
    assert!(after_new.contains("ZEPHYR"), "{}", tail(&log));
    assert!(after_new.contains("prompt failed"), "{}", tail(&log));
    assert_eq!(fingerprint(&worktree), before);
    assert_eq!(
        fs::read_to_string(worktree.join("marker.txt")).unwrap(),
        "dirty-sentinel\n"
    );
}

#[test]
fn local_git_diff_commit_push() {
    let repo = init_repo();
    let core = open_core(Settings::default());
    let thread_id = create_thread(&core, &repo, ProviderKind::Codex, false);
    let worktree = PathBuf::from(core.snapshot(&thread_id).unwrap().worktree.unwrap());
    fs::write(worktree.join("marker.txt"), "edited\n").unwrap();
    core.submit(Command::GitDiff {
        command_id: unique("diff"),
        thread_id: thread_id.clone(),
    });
    wait_until(&core, &thread_id, |snap| {
        snap.note.as_deref().unwrap_or("").contains("marker.txt")
    });
    core.submit(Command::GitCommit {
        command_id: unique("commit"),
        thread_id: thread_id.clone(),
        message: "user edit".into(),
    });
    wait_until(&core, &thread_id, |snap| {
        snap.note.as_deref() == Some("commit ok")
    });
    let bare = temp_dir("niubia-bare");
    git(&bare, &["init", "--bare", "."]);
    git(
        &worktree,
        &["remote", "add", "origin", bare.to_str().unwrap()],
    );
    core.submit(Command::GitPush {
        command_id: unique("push"),
        thread_id: thread_id.clone(),
    });
    let snap = wait_until(&core, &thread_id, |snap| {
        snap.note.as_deref().unwrap_or("").starts_with("push")
    });
    assert_eq!(snap.note.as_deref(), Some("push ok"), "{snap:?}");
}

#[test]
fn terminal_open_records_output() {
    let cwd = temp_dir("niubia-term");
    let core = open_core(Settings::default());
    let receipt = core.submit(Command::TerminalOpen {
        command_id: unique("term"),
        cwd: cwd.display().to_string(),
    });
    assert!(receipt.accepted, "{receipt:?}");
    let start = Instant::now();
    loop {
        if let Some(text) = core.terminal_output() {
            assert!(text.contains("niubia-terminal"), "{text}");
            break;
        }
        if start.elapsed() > Duration::from_secs(10) {
            panic!("terminal produced no output");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}
