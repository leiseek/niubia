use niubia_core::{
    resolve_claude_native_binary, Command, Core, ProviderKind, Settings, ThreadSnapshot,
};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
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

fn find_on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        for cand in [
            format!("{name}.exe"),
            format!("{name}.cmd"),
            format!("{name}.bat"),
            name.to_string(),
        ] {
            let full = dir.join(cand);
            if full.is_file() {
                return Some(full);
            }
        }
    }
    None
}

fn init_repo() -> PathBuf {
    let dir = temp_dir("niubia-live-repo");
    let run = |args: &[&str]| {
        let mut cmd = Proc::new("git");
        cmd.args(args)
            .current_dir(&dir)
            .env("GIT_AUTHOR_NAME", "Niubia")
            .env("GIT_AUTHOR_EMAIL", "niubia@example.com")
            .env("GIT_COMMITTER_NAME", "Niubia")
            .env("GIT_COMMITTER_EMAIL", "niubia@example.com");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let out = cmd.output().unwrap();
        assert!(out.status.success(), "git {args:?} failed");
    };
    run(&["init"]);
    run(&["config", "user.email", "niubia@example.com"]);
    run(&["config", "user.name", "Niubia"]);
    run(&["config", "commit.gpgsign", "false"]);
    fs::write(dir.join("hello.txt"), "initial-content\n").unwrap();
    run(&["add", "hello.txt"]);
    run(&["commit", "-m", "init"]);
    dir
}

fn wait_until(
    core: &Core,
    tid: &str,
    timeout: Duration,
    mut pred: impl FnMut(&ThreadSnapshot) -> bool,
) -> ThreadSnapshot {
    let start = Instant::now();
    loop {
        if let Some(snap) = core.snapshot(tid) {
            if pred(&snap) {
                return snap;
            }
            if snap.phase == "error" {
                panic!("live thread error: {:?}", snap.last_error);
            }
        }
        assert!(
            start.elapsed() < timeout,
            "timeout waiting for live thread: {:?}",
            core.snapshot(tid)
                .map(|s| (s.phase, s.last_error, s.messages.len()))
        );
        std::thread::sleep(Duration::from_millis(80));
    }
}

/// Real live-CLI end-to-end test driving the locally installed native `claude.exe`
/// (using the cheapest fast model `claude-haiku-5-5`).
/// Run explicitly with: `cargo test -p niubia-core --test live_cli_e2e -- --ignored --nocapture`
#[test]
#[ignore]
fn live_claude_code_full_end_to_end() {
    let Some(claude_exe) = resolve_claude_native_binary(None) else {
        println!("SKIP: claude binary not found on PATH");
        return;
    };
    println!("LIVE CLAUDE BIN: {}", claude_exe.display());

    std::env::remove_var("NIUBIA_DISABLE_NETWORK_PROBE");
    let repo = init_repo();
    let home = temp_dir("niubia-live-claude-home");
    let mut bins = HashMap::new();
    bins.insert(ProviderKind::Claude, claude_exe);
    let core = Core::open_with(&home, bins, Settings::default()).expect("open core");

    // 1. Create thread with cheapest Claude model (`claude-haiku-5-5`)
    let t_boot = Instant::now();
    let r = core.submit(Command::CreateThread {
        command_id: unique("live-claude-create"),
        workspace_path: repo.display().to_string(),
        provider: ProviderKind::Claude,
        model: Some("claude-haiku-5-5".into()),
        reasoning_effort: Some("low".into()),
        full_access: false,
    });
    assert!(r.accepted, "{r:?}");
    let tid = r.thread_id.unwrap();
    let ready = wait_until(&core, &tid, Duration::from_secs(30), |s| s.session_ready);
    println!(
        "1. Session ready in {:.2}s (worktree={:?})",
        t_boot.elapsed().as_secs_f64(),
        ready.worktree
    );

    // 2. Send a minimal real turn & verify streaming reply + real usage/cost.
    //    If the developer's local Claude OAuth token is expired, verify that Niubia surfaces
    //    the real Claude CLI auth error cleanly without hanging or crashing.
    let t_turn1 = Instant::now();
    assert!(
        core.submit(Command::SendTurn {
            command_id: unique("live-claude-t1"),
            thread_id: tid.clone(),
            text: "Reply with ONLY the single word: NIUBIA_OK".into(),
        })
        .accepted
    );
    let done1 = {
        let start = Instant::now();
        loop {
            if let Some(snap) = core.snapshot(&tid) {
                if (snap.phase == "completed" && snap.messages.len() >= 2) || snap.phase == "error"
                {
                    break snap;
                }
            }
            assert!(
                start.elapsed() < Duration::from_secs(45),
                "live claude turn timed out"
            );
            std::thread::sleep(Duration::from_millis(80));
        }
    };
    if done1.phase == "error" {
        let err = done1.last_error.clone().unwrap_or_default();
        println!(
            "2. Turn 1 surfaced real Claude CLI error in {:.2}s: {err}",
            t_turn1.elapsed().as_secs_f64()
        );
        if err.contains("/login") || err.contains("OAuth") || err.contains("authenticate") {
            println!("NOTE: Local Claude OAuth token expired; verifying live controls + probe + cleanup anyway.");
        } else {
            panic!("Unexpected live Claude error: {err}");
        }
    } else {
        let reply1 = done1
            .messages
            .iter()
            .rev()
            .find(|(r, _)| r == "assistant")
            .map(|(_, b)| b.clone())
            .unwrap_or_default();
        println!(
            "2. Turn 1 done in {:.2}s | reply={:?} | tokens={} | cost=${:.5} (est={}) | ctx={:?}",
            t_turn1.elapsed().as_secs_f64(),
            reply1.trim(),
            done1.usage.effective_total_tokens(),
            done1.usage.cost_usd.unwrap_or(0.0),
            done1.usage.cost_estimated,
            done1.usage.context_limit,
        );
        assert!(!reply1.trim().is_empty(), "empty live assistant reply");
        assert!(
            done1.usage.effective_total_tokens() > 0,
            "expected real token usage"
        );
    }

    // 3. Live controls without restarting process (`set_model`, `apply_flag_settings`, `set_permission_mode`)
    assert!(
        core.submit(Command::SetReasoningEffort {
            command_id: unique("live-claude-eff"),
            thread_id: tid.clone(),
            effort: Some("medium".into()),
        })
        .accepted
    );
    assert!(
        core.submit(Command::SetFullAccess {
            command_id: unique("live-claude-fa"),
            thread_id: tid.clone(),
            enabled: true,
        })
        .accepted
    );
    let idle_deadline = Instant::now() + Duration::from_secs(15);
    while core.pending_jobs() > 0 {
        assert!(Instant::now() < idle_deadline, "live controls hung");
        std::thread::sleep(Duration::from_millis(40));
    }
    assert_eq!(
        core.launches().len(),
        1,
        "live controls must not respawn claude"
    );
    println!("3. Live effort + full-access controls applied without process restart (launches=1)");

    // 4. Probe usage & verify plan/catalog populated
    assert!(
        core.submit(Command::ProbeUsage {
            command_id: unique("live-claude-probe"),
            provider: ProviderKind::Claude,
        })
        .accepted
    );
    let probe_deadline = Instant::now() + Duration::from_secs(20);
    while core.pending_jobs() > 0 {
        assert!(Instant::now() < probe_deadline, "probe hung");
        std::thread::sleep(Duration::from_millis(60));
    }
    let summary = core
        .provider_usage_summaries()
        .into_iter()
        .find(|s| s.provider == ProviderKind::Claude)
        .expect("claude summary");
    let catalog = core.provider_model_catalog(ProviderKind::Claude);
    println!(
        "4. Live probe OK | plan={:?} | limits={} | catalog_models={}",
        summary.plan,
        summary.rate_limits.len(),
        catalog.len()
    );
    assert!(catalog.len() >= 4);

    // 5. Checkpoint restore on real worktree (when turn 1 succeeded & captured a checkpoint)
    if done1.phase == "completed" {
        let snap = wait_until(&core, &tid, Duration::from_secs(15), |s| {
            s.checkpoint_id.is_some()
        });
        let worktree = PathBuf::from(snap.worktree.as_ref().unwrap());
        let cp_id = snap.checkpoint_id.clone().unwrap();
        fs::write(worktree.join("hello.txt"), "dirty-live-edit\n").unwrap();
        let t_restore = Instant::now();
        assert!(
            core.submit(Command::RestoreCheckpoint {
                command_id: unique("live-claude-restore"),
                thread_id: tid.clone(),
                checkpoint_id: cp_id,
            })
            .accepted
        );
        let restored = wait_until(&core, &tid, Duration::from_secs(45), |s| {
            s.restore_result.is_some()
        });
        println!(
            "5. Checkpoint restore done in {:.2}s | result={:?}",
            t_restore.elapsed().as_secs_f64(),
            restored.restore_result
        );
        assert_eq!(restored.restore_result.as_deref(), Some("restored"));
        assert_eq!(
            fs::read_to_string(worktree.join("hello.txt"))
                .unwrap()
                .trim(),
            "initial-content"
        );
    }

    drop(core);
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
    println!("LIVE CLAUDE E2E: COMPLETED!");
}

/// Live probe & bootstrap check for all other locally installed providers.
#[test]
#[ignore]
fn live_all_installed_providers_probe_check() {
    std::env::remove_var("NIUBIA_DISABLE_NETWORK_PROBE");
    let home = temp_dir("niubia-live-probe-all");
    let mut bins = HashMap::new();
    for p in [
        ProviderKind::Codex,
        ProviderKind::Claude,
        ProviderKind::Grok,
        ProviderKind::Kiro,
        ProviderKind::Antigravity,
        ProviderKind::Zcode,
    ] {
        let found = if p == ProviderKind::Claude {
            resolve_claude_native_binary(None)
        } else {
            find_on_path(p.command_name())
        };
        if let Some(exe) = found {
            bins.insert(p, exe);
        }
    }
    let core = Core::open_with(&home, bins.clone(), Settings::default()).expect("open core");
    for p in [
        ProviderKind::Codex,
        ProviderKind::Claude,
        ProviderKind::Grok,
        ProviderKind::Kiro,
        ProviderKind::Antigravity,
        ProviderKind::Zcode,
    ] {
        let has_bin = bins.contains_key(&p);
        if has_bin {
            let _ = core.submit(Command::ProbeUsage {
                command_id: unique(&format!("probe-{}", p.as_str())),
                provider: p,
            });
        }
    }
    let deadline = Instant::now() + Duration::from_secs(35);
    while core.pending_jobs() > 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    println!("\n=== LIVE INSTALLED PROVIDERS PROBE SUMMARY ===");
    for s in core.provider_usage_summaries() {
        let models = core.provider_model_catalog(s.provider);
        println!(
            "{:12} | bin={:<5} | models={:2} | plan={:<12} | limits={}",
            s.provider.as_str(),
            bins.contains_key(&s.provider),
            models.len(),
            s.plan.as_deref().unwrap_or("-"),
            s.rate_limits.len()
        );
        assert!(!models.is_empty(), "empty catalog for {:?}", s.provider);
    }
    drop(core);
    let _ = fs::remove_dir_all(&home);
}
