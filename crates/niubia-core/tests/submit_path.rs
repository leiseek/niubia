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
        ProviderKind::Claude,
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
    std::env::set_var("NIUBIA_DISABLE_NETWORK_PROBE", "1");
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
        reasoning_effort: None,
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
        reasoning_effort: None,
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
        reasoning_effort: None,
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
        reasoning_effort: None,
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
        reasoning_effort: None,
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

#[test]
fn all_providers_record_token_usage_cost_and_limits() {
    let repo = init_repo();
    let core = open_core(Settings::default());

    let cases = [
        (ProviderKind::Codex, 258_400u64, true),
        (ProviderKind::Claude, 1_000_000u64, false),
        (ProviderKind::Grok, 256_000u64, false),
        (ProviderKind::Kiro, 200_000u64, false),
        (ProviderKind::Antigravity, 1_000_000u64, false),
        (ProviderKind::Zcode, 128_000u64, true),
    ];

    for (provider, expected_limit, expect_estimated) in cases {
        let tid = create_thread(&core, &repo, provider, false);
        send_turn(&core, &tid, "measure usage");
        let snap = wait_until(&core, &tid, |snap| {
            snap.phase == "completed" && snap.usage.effective_total_tokens() > 0
        });
        assert!(
            snap.usage.effective_total_tokens() > 0,
            "{provider:?} usage missing: {:?}",
            snap.usage
        );
        assert_eq!(
            snap.usage.context_limit,
            Some(expected_limit),
            "{provider:?} context limit mismatch: {:?}",
            snap.usage
        );
        assert!(
            snap.usage.cost_usd.is_some_and(|c| c > 0.0),
            "{provider:?} cost missing: {:?}",
            snap.usage
        );
        assert_eq!(
            snap.usage.cost_estimated, expect_estimated,
            "{provider:?} cost_estimated mismatch: {:?}",
            snap.usage
        );
        assert!(
            snap.usage.turns >= 1,
            "{provider:?} turns: {:?}",
            snap.usage
        );
    }

    let probe = core.submit(Command::ProbeUsage {
        command_id: unique("probe-codex"),
        provider: ProviderKind::Codex,
    });
    assert!(probe.accepted, "{probe:?}");
    wait_idle(&core);

    let summaries = core.provider_usage_summaries();
    assert_eq!(summaries.len(), 6);
    for summary in &summaries {
        assert!(
            summary.total_tokens > 0,
            "{:?} summary tokens empty: {summary:?}",
            summary.provider
        );
        assert!(
            summary.has_cost && summary.cost_usd > 0.0,
            "{:?} summary cost empty: {summary:?}",
            summary.provider
        );
    }
    let codex = summaries
        .iter()
        .find(|s| s.provider == ProviderKind::Codex)
        .expect("codex summary");
    assert_eq!(codex.plan.as_deref(), Some("pro"));
    assert_eq!(codex.rate_limits.len(), 2);
    assert!((codex.rate_limits[0].used_percent - 24.0).abs() < 0.01);
    assert!((codex.rate_limits[1].used_percent - 11.0).abs() < 0.01);
}

#[test]
fn usage_periods_filter_tokens_and_cost() {
    use niubia_core::UsagePeriod;
    use rusqlite::{params, Connection};
    use std::time::{SystemTime, UNIX_EPOCH};

    let core = open_core(Settings::default());
    let db_path = core.home().join("state.sqlite");
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let conn = Connection::open(&db_path).expect("open sqlite");

    // Seed events across distinct age buckets on the same provider.
    let rows = [
        (
            "t-now",
            "codex",
            "gpt-5.3-codex",
            10_000i64,
            0.05f64,
            now - 30,
        ),
        (
            "t-3d",
            "codex",
            "gpt-5.3-codex",
            20_000,
            0.10,
            now - 3 * 86_400,
        ),
        (
            "t-10d",
            "codex",
            "gpt-5.3-codex",
            30_000,
            0.15,
            now - 10 * 86_400,
        ),
        (
            "t-20d",
            "codex",
            "gpt-5.3-codex",
            40_000,
            0.20,
            now - 20 * 86_400,
        ),
        (
            "t-45d",
            "codex",
            "gpt-5.3-codex",
            50_000,
            0.25,
            now - 45 * 86_400,
        ),
    ];
    for (tid, prov, model, toks, cost, ts) in rows {
        conn.execute(
            "INSERT INTO usage_events(
                thread_id, provider, model, input_tokens, output_tokens,
                total_tokens, cost_usd, cost_estimated, turns, created_at
             ) VALUES (?1, ?2, ?3, ?4, 0, ?4, ?5, 0, 1, ?6)",
            params![tid, prov, model, toks, cost, ts],
        )
        .expect("insert usage event");
    }
    drop(conn);

    let codex_for = |period: UsagePeriod| {
        core.provider_usage_summaries_for(period)
            .into_iter()
            .find(|s| s.provider == ProviderKind::Codex)
            .expect("codex")
    };

    let p24 = codex_for(UsagePeriod::Last24h);
    let p7 = codex_for(UsagePeriod::Last7d);
    let p14 = codex_for(UsagePeriod::Last14d);
    let p30 = codex_for(UsagePeriod::Last30d);
    let pall = codex_for(UsagePeriod::All);

    assert_eq!(p24.total_tokens, 10_000);
    assert!((p24.cost_usd - 0.05).abs() < 1e-6);
    assert_eq!(p24.threads, 1);

    assert_eq!(p7.total_tokens, 30_000);
    assert!((p7.cost_usd - 0.15).abs() < 1e-6);
    assert_eq!(p7.threads, 2);

    assert_eq!(p14.total_tokens, 60_000);
    assert!((p14.cost_usd - 0.30).abs() < 1e-6);

    assert_eq!(p30.total_tokens, 100_000);
    assert!((p30.cost_usd - 0.50).abs() < 1e-6);

    assert_eq!(pall.total_tokens, 150_000);
    assert!((pall.cost_usd - 0.75).abs() < 1e-6);
    assert_eq!(pall.threads, 5);

    let t7 = core.period_thread_usages(UsagePeriod::Last7d);
    assert_eq!(t7.len(), 2);
    assert_eq!(t7.get("t-now").unwrap().effective_total_tokens(), 10_000);
    assert_eq!(t7.get("t-3d").unwrap().effective_total_tokens(), 20_000);
}

#[test]
fn dynamic_pricing_catalog_reprices_new_model_estimated_costs() {
    use niubia_core::{ModelPrice, PricingCatalog, UsagePeriod};
    use rusqlite::{params, Connection};
    use std::collections::HashMap;
    use std::time::{SystemTime, UNIX_EPOCH};

    std::env::set_var("NIUBIA_DISABLE_NETWORK_PROBE", "1");
    let core = open_core(Settings::default());
    let db_path = core.home().join("state.sqlite");
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let conn = Connection::open(&db_path).expect("open sqlite");
    conn.execute(
        "INSERT INTO threads(id, workspace, provider, model, full_access, phase, session_ready)
         VALUES ('t-new-model', '.', 'codex', 'gpt-7-frontier', 0, 'completed', 1)",
        [],
    )
    .expect("insert thread");
    // 1,000,000 input (500,000 cached) + 500,000 output tokens with initial stale estimate $0.01.
    conn.execute(
        "INSERT INTO thread_usage(
            thread_id, input_tokens, cached_input_tokens, output_tokens, total_tokens,
            cost_usd, cost_estimated, turns, updated_at
         ) VALUES ('t-new-model', 1000000, 500000, 500000, 1500000, 0.01, 1, 1, ?1)",
        params![now],
    )
    .expect("insert thread_usage");
    conn.execute(
        "INSERT INTO usage_events(
            thread_id, provider, model, input_tokens, cached_input_tokens, output_tokens,
            total_tokens, cost_usd, cost_estimated, turns, created_at
         ) VALUES ('t-new-model', 'codex', 'gpt-7-frontier', 1000000, 500000, 500000, 1500000, 0.01, 1, 1, ?1)",
        params![now],
    )
    .expect("insert usage_events");
    drop(conn);

    // Deliver dynamic pricing for brand-new model `openai/gpt-7-frontier`:
    // input=$4/M, cache_read=$0.40/M, output=$20/M
    // Expected cost: 0.5M * $4 + 0.5M * $0.40 + 0.5M * $20 = $2.00 + $0.20 + $10.00 = $12.20.
    let mut models = HashMap::new();
    models.insert(
        "openai/gpt-7-frontier".to_string(),
        ModelPrice {
            input_per_m: 4.0,
            cache_read_per_m: 0.4,
            output_per_m: 20.0,
            context_window: Some(512_000),
            context_tiers: Vec::new(),
        },
    );
    core.apply_pricing_catalog(PricingCatalog {
        fetched_at: now as u64,
        source: "openrouter".into(),
        models,
    });

    assert_eq!(core.pricing_status().model_count, 1);
    let snap = core.snapshot("t-new-model").expect("snapshot");
    let cost = snap.usage.cost_usd.expect("repriced thread cost");
    assert!((cost - 12.20).abs() < 1e-6, "got {cost}");

    let codex = core
        .provider_usage_summaries_for(UsagePeriod::Today)
        .into_iter()
        .find(|s| s.provider == ProviderKind::Codex)
        .expect("codex summary");
    assert!(
        (codex.cost_usd - 12.20).abs() < 1e-6,
        "summary got {}",
        codex.cost_usd
    );
}

#[test]
fn reasoning_effort_propagates_across_all_providers() {
    let repo = init_repo();

    // 1. Codex: carries `effort` on `turn/start` without restarting native thread.
    let codex = open_core(Settings::default());
    let codex_tid = create_thread(&codex, &repo, ProviderKind::Codex, false);
    let starts = method_count(&log_text(&codex), "thread/start");
    let r = codex.submit(Command::SetReasoningEffort {
        command_id: unique("codex-eff"),
        thread_id: codex_tid.clone(),
        effort: Some("ultra".into()),
    });
    assert!(r.accepted, "{r:?}");
    wait_idle(&codex);
    assert_eq!(
        codex
            .snapshot(&codex_tid)
            .unwrap()
            .reasoning_effort
            .as_deref(),
        Some("ultra")
    );
    send_turn(&codex, &codex_tid, "codex effort check");
    wait_until(&codex, &codex_tid, |s| s.phase == "completed");
    let codex_log = log_text(&codex);
    assert!(
        codex_log
            .lines()
            .any(|l| l.contains("\"method\":\"turn/start\"") && l.contains("\"effort\":\"ultra\"")),
        "{}",
        tail(&codex_log)
    );
    assert_eq!(method_count(&codex_log, "thread/start"), starts);

    // 2. Grok: sends ACP `session/set_config_option` with `configId: "reasoning_effort"`.
    let grok = open_core(Settings::default());
    let grok_tid = create_thread(&grok, &repo, ProviderKind::Grok, false);
    assert!(
        grok.submit(Command::SetReasoningEffort {
            command_id: unique("grok-eff"),
            thread_id: grok_tid,
            effort: Some("xhigh".into()),
        })
        .accepted
    );
    let grok_log = wait_log(&grok, |t| {
        t.contains("\"configId\":\"reasoning_effort\"") && t.contains("\"value\":\"xhigh\"")
    });
    assert!(grok_log.contains("session/set_config_option"));

    // 3. Kiro: sends ACP `session/set_config_option` with `configId: "effort"`.
    let kiro = open_core(Settings::default());
    let kiro_tid = create_thread(&kiro, &repo, ProviderKind::Kiro, false);
    assert!(
        kiro.submit(Command::SetReasoningEffort {
            command_id: unique("kiro-eff"),
            thread_id: kiro_tid,
            effort: Some("max".into()),
        })
        .accepted
    );
    let kiro_log = wait_log(&kiro, |t| {
        t.contains("\"configId\":\"effort\"") && t.contains("\"value\":\"max\"")
    });
    assert!(kiro_log.contains("session/set_config_option"));

    // 4. Antigravity: encodes grouped family suffix (`gemini-4-neon-xhigh`) on `model`.
    let agy = open_core(Settings::default());
    let agy_tid = create_thread(&agy, &repo, ProviderKind::Antigravity, false);
    assert!(
        agy.submit(Command::SetModel {
            command_id: unique("agy-model"),
            thread_id: agy_tid.clone(),
            model: "gemini-4-neon".into(),
        })
        .accepted
    );
    assert!(
        agy.submit(Command::SetReasoningEffort {
            command_id: unique("agy-eff"),
            thread_id: agy_tid,
            effort: Some("xhigh".into()),
        })
        .accepted
    );
    let agy_log = wait_log(&agy, |t| {
        t.contains("\"configId\":\"model\"") && t.contains("\"value\":\"gemini-4-neon-xhigh\"")
    });
    assert!(agy_log.contains("gemini-4-neon-xhigh"));

    // 5. ZCode: sends `session/setThoughtLevel` with `thoughtLevel`.
    let zcode = open_core(Settings::default());
    let zcode_tid = create_thread(&zcode, &repo, ProviderKind::Zcode, false);
    assert!(
        zcode
            .submit(Command::SetReasoningEffort {
                command_id: unique("zcode-eff"),
                thread_id: zcode_tid,
                effort: Some("max".into()),
            })
            .accepted
    );
    let zcode_log = wait_log(&zcode, |t| {
        t.contains("session/setThoughtLevel") && t.contains("\"thoughtLevel\":\"max\"")
    });
    assert!(zcode_log.contains("session/setThoughtLevel"));
}

#[test]
fn claude_stream_json_full_lifecycle() {
    let repo = init_repo();
    let core = open_core(Settings::default());

    // 1. Bootstrap Claude thread (stream-json bidirectional protocol + initialize catalog/plan).
    let tid = create_thread(&core, &repo, ProviderKind::Claude, false);
    let launches = core.launches();
    assert_eq!(launches.len(), 1);
    assert!(
        launches[0].args.iter().any(|a| a == "--input-format")
            && launches[0]
                .args
                .iter()
                .any(|a| a == "--permission-prompt-tool")
            && launches[0]
                .args
                .iter()
                .any(|a| a == "--allow-dangerously-skip-permissions"),
        "unexpected claude args: {:?}",
        launches[0].args
    );
    assert!(!launches[0].args.iter().any(|a| a == "bypassPermissions"));

    // 2. Prompt turn: streaming text_delta + usage/cost + rate_limit_event.
    send_turn(&core, &tid, "remember CLAUDE_ALPHA");
    let done = wait_until(&core, &tid, |s| s.phase == "completed");
    assert!(
        done.messages
            .iter()
            .any(|(r, b)| r == "assistant" && b.contains("echo:remember CLAUDE_ALPHA")),
        "missing assistant reply: {:?}",
        done.messages
    );
    assert_eq!(done.usage.input_tokens, 10_000);
    assert_eq!(done.usage.cached_input_tokens, 8_000);
    assert_eq!(done.usage.output_tokens, 1_500);
    assert_eq!(done.usage.context_limit, Some(1_000_000));
    assert!((done.usage.cost_usd.unwrap() - 0.042).abs() < 1e-6);
    assert!(!done.usage.cost_estimated);

    let claude_summary = core
        .provider_usage_summaries()
        .into_iter()
        .find(|s| s.provider == ProviderKind::Claude)
        .expect("claude summary");
    assert_eq!(claude_summary.plan.as_deref(), Some("MAX"));
    assert!(claude_summary
        .rate_limits
        .iter()
        .any(|w| w.id == "five_hour" && (w.used_percent - 22.0).abs() < 0.01));

    // 3. Tool permission approval round-trip (`can_use_tool` -> `control_response` allow).
    send_turn(&core, &tid, "PLEASE_APPROVE run shell");
    let pending = wait_until(&core, &tid, |s| s.approval_option_id.is_some());
    assert_eq!(pending.approval_request_id.as_deref(), Some("perm-9177"));
    assert_eq!(pending.approval_option_id.as_deref(), Some("Bash"));
    let ans = core.submit(Command::AnswerApproval {
        command_id: unique("claude-approve"),
        thread_id: tid.clone(),
        provider_request_id: "perm-9177".into(),
        option_id: "Bash".into(),
    });
    assert!(ans.accepted, "{ans:?}");
    wait_until(&core, &tid, |s| {
        s.phase == "completed" && s.messages.len() >= 4
    });
    let log = log_text(&core);
    assert!(
        log.lines().any(|l| {
            l.starts_with("C ")
                && l.contains("\"behavior\":\"allow\"")
                && l.contains("\"toolUseID\":\"toolu_01test\"")
                && l.contains("\"request_id\":\"perm-9177\"")
        }),
        "missing claude approval control_response\n{}",
        tail(&log)
    );

    // 4. Live SetModel, SetReasoningEffort, and SetFullAccess without restarting process.
    assert!(
        core.submit(Command::SetModel {
            command_id: unique("claude-model"),
            thread_id: tid.clone(),
            model: "claude-opus-5-5".into(),
        })
        .accepted
    );
    assert!(
        core.submit(Command::SetReasoningEffort {
            command_id: unique("claude-effort"),
            thread_id: tid.clone(),
            effort: Some("max".into()),
        })
        .accepted
    );
    assert!(
        core.submit(Command::SetFullAccess {
            command_id: unique("claude-yolo"),
            thread_id: tid.clone(),
            enabled: true,
        })
        .accepted
    );
    let log = wait_log(&core, |t| {
        t.contains("\"subtype\":\"set_model\"")
            && t.contains("claude-opus-5-5")
            && t.contains("\"subtype\":\"apply_flag_settings\"")
            && t.contains("\"effortLevel\":\"max\"")
            && t.contains("\"subtype\":\"set_permission_mode\"")
            && t.contains("\"mode\":\"bypassPermissions\"")
    });
    assert_eq!(
        core.launches().len(),
        1,
        "claude live controls should not restart process\n{}",
        tail(&log)
    );

    // 5. Checkpoint restore resets worktree and respawns Claude with bounded transcript.
    wait_idle(&core);
    let snap = wait_until(&core, &tid, |s| s.checkpoint_id.is_some());
    let worktree = PathBuf::from(snap.worktree.as_ref().unwrap());
    let cp_id = snap.checkpoint_id.clone().expect("checkpoint id");
    let before_marker = fs::read_to_string(worktree.join("marker.txt")).unwrap();
    fs::write(worktree.join("marker.txt"), "mutated\n").unwrap();
    let restore = core.submit(Command::RestoreCheckpoint {
        command_id: unique("claude-restore"),
        thread_id: tid.clone(),
        checkpoint_id: cp_id,
    });
    assert!(restore.accepted, "{restore:?}");
    let restored = wait_until(&core, &tid, |s| s.restore_result.is_some());
    assert_eq!(restored.restore_result.as_deref(), Some("restored"));
    assert_eq!(
        fs::read_to_string(worktree.join("marker.txt")).unwrap(),
        before_marker
    );
    assert_eq!(core.launches().len(), 2);
}
