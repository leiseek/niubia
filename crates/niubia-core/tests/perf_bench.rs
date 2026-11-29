use niubia_core::{
    default_context_limit, estimate_cost_usd, Command, Core, ModelPrice, PricingCatalog,
    ProviderKind, Settings, UsagePeriod,
};
use rusqlite::{params, Connection};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as Proc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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

fn fake_bin() -> PathBuf {
    let mut path = std::env::current_exe().unwrap();
    path.pop();
    path.pop();
    path.push("niubia-fake.exe");
    path
}

fn all_binaries(path: PathBuf) -> HashMap<ProviderKind, PathBuf> {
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

fn init_repo() -> PathBuf {
    let dir = temp_dir("niubia-perf-repo");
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
    fs::write(dir.join("README.md"), "# Niubia perf fixture\n").unwrap();
    run(&["add", "README.md"]);
    run(&["commit", "-m", "init"]);
    dir
}

fn seed_heavy_db(home: &Path, thread_count: usize, msgs_per_thread: usize, usage_events: usize) {
    let core = Core::open(home, HashMap::new()).expect("bootstrap db");
    drop(core);

    let db_path = home.join("state.sqlite");
    let conn = Connection::open(&db_path).expect("open sqlite");
    let tx = conn.unchecked_transaction().expect("tx");
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let providers = ["codex", "claude", "grok", "kiro", "antigravity", "zcode"];
    let models = [
        "gpt-5.4",
        "claude-opus-5-5",
        "grok-4.20",
        "claude-sonnet-4-6",
        "gemini-3.1-pro",
        "glm-5.3",
    ];
    let body_sample = "Implement bidirectional stream-json protocol with zero-copy NDJSON parsing, checkpoint restore, and multi-agent usage tracking. ".repeat(6);

    for t in 0..thread_count {
        let tid = format!("perf-thread-{t:04}");
        let p = providers[t % providers.len()];
        let m = models[t % models.len()];
        tx.execute(
            "INSERT INTO threads(id, workspace, provider, model, full_access, phase, session_ready, can_rollback)
             VALUES (?1, 'D:/opensource/niubia', ?2, ?3, 0, 'completed', 1, 1)",
            params![tid, p, m],
        )
        .unwrap();
        for msg_i in 0..msgs_per_thread {
            let role = if msg_i % 2 == 0 { "user" } else { "assistant" };
            let body = format!("[t{t} m{msg_i}] {body_sample}");
            tx.execute(
                "INSERT INTO messages(thread_id, role, body) VALUES (?1, ?2, ?3)",
                params![tid, role, body],
            )
            .unwrap();
        }
        tx.execute(
            "INSERT INTO thread_usage(
                thread_id, input_tokens, cached_input_tokens, output_tokens, reasoning_tokens,
                total_tokens, context_limit, cost_usd, cost_estimated, cost_currency, turns, updated_at
             ) VALUES (?1, 45000, 18000, 6200, 1200, 51200, 258400, 0.145, 1, 'USD', 8, ?2)",
            params![tid, now - (t as i64) * 600],
        )
        .unwrap();
    }

    for ev in 0..usage_events {
        let tid = format!("perf-thread-{:04}", ev % thread_count);
        let p = providers[ev % providers.len()];
        let m = models[ev % models.len()];
        let ts = now - ((ev as i64) * 1_800);
        tx.execute(
            "INSERT INTO usage_events(
                thread_id, provider, model, input_tokens, cached_input_tokens, output_tokens,
                reasoning_tokens, total_tokens, cost_usd, cost_estimated, turns, created_at
             ) VALUES (?1, ?2, ?3, 12000, 4000, 1800, 300, 13800, 0.04, 1, 1, ?4)",
            params![tid, p, m, ts],
        )
        .unwrap();
    }
    tx.commit().unwrap();

    // Seed 50 orphan worktrees to stress storage_stats()
    let wt_root = home.join("worktrees");
    for w in 0..50 {
        let dir = wt_root.join(format!("orphan-wt-{w:03}"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("blob.bin"), vec![b'a'; 4096]).unwrap();
    }
}

fn measure_ms(iters: usize, mut f: impl FnMut()) -> (f64, f64, f64) {
    let mut samples = Vec::with_capacity(iters);
    for _ in 0..iters {
        let t0 = Instant::now();
        f();
        samples.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    samples.sort_by(|a, b| a.total_cmp(b));
    let p50 = samples[samples.len() / 2];
    let p95 = samples[((samples.len() as f64) * 0.95)
        .floor()
        .min((samples.len() - 1) as f64) as usize];
    let max = *samples.last().unwrap();
    (p50, p95, max)
}

#[test]
fn perf_core_heavy_db_and_queries() {
    std::env::set_var("NIUBIA_DISABLE_NETWORK_PROBE", "1");
    let home = temp_dir("niubia-perf-heavy");
    seed_heavy_db(&home, 200, 30, 1_000);

    let t_open = Instant::now();
    let core = Core::open(&home, HashMap::new()).expect("open heavy core");
    let open_ms = t_open.elapsed().as_secs_f64() * 1000.0;

    let (lt_p50, lt_p95, lt_max) = measure_ms(25, || {
        let list = core.list_threads();
        assert_eq!(list.len(), 200);
    });
    let (sn_p50, sn_p95, sn_max) = measure_ms(50, || {
        let snap = core.snapshot("perf-thread-0042").expect("snap");
        assert_eq!(snap.messages.len(), 30);
    });
    let (us_p50, us_p95, us_max) = measure_ms(30, || {
        let s = core.provider_usage_summaries_for(UsagePeriod::All);
        assert_eq!(s.len(), 6);
    });
    let (tu_p50, tu_p95, tu_max) = measure_ms(30, || {
        let m = core.period_thread_usages(UsagePeriod::Last30d);
        assert!(!m.is_empty());
    });
    let (cat_p50, cat_p95, cat_max) = measure_ms(60, || {
        for p in [
            ProviderKind::Codex,
            ProviderKind::Claude,
            ProviderKind::Grok,
            ProviderKind::Kiro,
            ProviderKind::Antigravity,
            ProviderKind::Zcode,
        ] {
            assert!(!core.provider_model_catalog(p).is_empty());
        }
    });
    let (st_p50, st_p95, st_max) = measure_ms(10, || {
        let st = core.storage_stats();
        assert_eq!(st.orphan_worktree_count, 50);
    });

    // Reprice 200 threads + 1,000 usage events
    let mut models = HashMap::new();
    models.insert(
        "anthropic/claude-opus-5-5".into(),
        ModelPrice {
            input_per_m: 4.0,
            cache_read_per_m: 0.4,
            output_per_m: 20.0,
            context_window: Some(1_000_000),
            context_tiers: Vec::new(),
        },
    );
    let t_reprice = Instant::now();
    core.apply_pricing_catalog(PricingCatalog {
        fetched_at: 1_800_000_000,
        source: "bench".into(),
        models,
    });
    let reprice_ms = t_reprice.elapsed().as_secs_f64() * 1000.0;

    // 10,000 pricing + context window micro-lookups
    let t_micro = Instant::now();
    let mut acc = 0.0f64;
    for i in 0..10_000u64 {
        let p = match i % 6 {
            0 => ProviderKind::Codex,
            1 => ProviderKind::Claude,
            2 => ProviderKind::Grok,
            3 => ProviderKind::Kiro,
            4 => ProviderKind::Antigravity,
            _ => ProviderKind::Zcode,
        };
        let m = match i % 6 {
            0 => "gpt-5.4",
            1 => "claude-opus-5-5",
            2 => "grok-4.20",
            3 => "claude-sonnet-4-6",
            4 => "gemini-3.1-pro",
            _ => "glm-5.3",
        };
        acc += estimate_cost_usd(p, Some(m), 25_000, 10_000, 3_000, 28_000).unwrap_or(0.0);
        acc += default_context_limit(p, Some(m)) as f64 * 1e-9;
    }
    let micro_ms = t_micro.elapsed().as_secs_f64() * 1000.0;
    assert!(acc > 0.0);

    println!(
        "\n=== NIUBIA CORE PERF (200 threads / 6,000 msgs / 1,000 usage_events / 50 worktrees) ==="
    );
    println!("Core::open                : {open_ms:7.2} ms");
    println!(
        "list_threads (200)        : p50={lt_p50:6.2} ms  p95={lt_p95:6.2} ms  max={lt_max:6.2} ms"
    );
    println!(
        "snapshot (30 msgs)        : p50={sn_p50:6.2} ms  p95={sn_p95:6.2} ms  max={sn_max:6.2} ms"
    );
    println!(
        "usage_summaries (1000 ev) : p50={us_p50:6.2} ms  p95={us_p95:6.2} ms  max={us_max:6.2} ms"
    );
    println!(
        "period_thread_usages      : p50={tu_p50:6.2} ms  p95={tu_p95:6.2} ms  max={tu_max:6.2} ms"
    );
    println!("model_catalog (all 6)     : p50={cat_p50:6.2} ms  p95={cat_p95:6.2} ms  max={cat_max:6.2} ms");
    println!(
        "storage_stats (50 wt)     : p50={st_p50:6.2} ms  p95={st_p95:6.2} ms  max={st_max:6.2} ms"
    );
    println!("reprice (200t + 1000ev)   : {reprice_ms:7.2} ms");
    println!(
        "10,000 pricing lookups    : {micro_ms:7.2} ms ({:.0} ops/s)",
        10_000.0 / (micro_ms / 1000.0)
    );

    drop(core);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn perf_six_providers_concurrent_turns_and_clean_teardown() {
    std::env::set_var("NIUBIA_DISABLE_NETWORK_PROBE", "1");
    let repo = init_repo();
    let home = temp_dir("niubia-perf-conc");
    let core = Core::open_with(&home, all_binaries(fake_bin()), Settings::default()).unwrap();

    let providers = [
        ProviderKind::Codex,
        ProviderKind::Claude,
        ProviderKind::Grok,
        ProviderKind::Kiro,
        ProviderKind::Antigravity,
        ProviderKind::Zcode,
    ];

    let t_total = Instant::now();
    let mut thread_ids = Vec::new();
    let mut submit_latencies_ms = Vec::new();

    for p in providers {
        let t0 = Instant::now();
        let r = core.submit(Command::CreateThread {
            command_id: unique("conc-create"),
            workspace_path: repo.display().to_string(),
            provider: p,
            model: None,
            reasoning_effort: None,
            full_access: false,
        });
        submit_latencies_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
        assert!(r.accepted, "{p:?}: {r:?}");
        thread_ids.push((p, r.thread_id.unwrap()));
    }

    // Wait for all 6 sessions to become ready
    let deadline = Instant::now() + Duration::from_secs(25);
    loop {
        if thread_ids
            .iter()
            .all(|(_, tid)| core.snapshot(tid).is_some_and(|s| s.session_ready))
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "timeout waiting for 6 sessions ready"
        );
        std::thread::sleep(Duration::from_millis(15));
    }
    let ready_ms = t_total.elapsed().as_secs_f64() * 1000.0;

    // Fire 3 consecutive turns on each of the 6 threads (18 turns total)
    let t_turns = Instant::now();
    for round in 1..=3 {
        for (_, tid) in &thread_ids {
            let t0 = Instant::now();
            let r = core.submit(Command::SendTurn {
                command_id: unique(&format!("conc-r{round}")),
                thread_id: tid.clone(),
                text: format!("round-{round} benchmark payload"),
            });
            submit_latencies_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
            assert!(r.accepted, "{r:?}");
        }
        let expected_msgs = round * 2;
        let round_deadline = Instant::now() + Duration::from_secs(25);
        loop {
            if thread_ids.iter().all(|(_, tid)| {
                core.snapshot(tid)
                    .is_some_and(|s| s.phase == "completed" && s.messages.len() >= expected_msgs)
            }) {
                break;
            }
            assert!(
                Instant::now() < round_deadline,
                "timeout waiting for round {round}"
            );
            std::thread::sleep(Duration::from_millis(15));
        }
    }
    let turns_ms = t_turns.elapsed().as_secs_f64() * 1000.0;

    submit_latencies_ms.sort_by(|a, b| a.total_cmp(b));
    let sub_p50 = submit_latencies_ms[submit_latencies_ms.len() / 2];
    let sub_max = *submit_latencies_ms.last().unwrap();

    // Verify every provider accumulated tokens and cost across all 3 rounds
    let summaries = core.provider_usage_summaries();
    assert_eq!(summaries.len(), 6);
    for s in &summaries {
        assert!(s.total_tokens > 0, "missing tokens for {:?}", s.provider);
        assert!(
            s.turns >= 3,
            "expected >=3 turns for {:?}, got {}",
            s.provider,
            s.turns
        );
    }

    // Measure clean teardown time
    let t_drop = Instant::now();
    drop(core);
    let drop_ms = t_drop.elapsed().as_secs_f64() * 1000.0;

    println!("\n=== NIUBIA 6-PROVIDER CONCURRENT THROUGHPUT ===");
    println!("6 worktrees + 6 sessions ready : {ready_ms:7.2} ms");
    println!(
        "18 turns across 6 providers    : {turns_ms:7.2} ms ({:.1} ms/turn)",
        turns_ms / 18.0
    );
    println!("Core::submit receipt latency   : p50={sub_p50:5.2} ms  max={sub_max:5.2} ms");
    println!("Core::drop process tree cleanup: {drop_ms:7.2} ms");

    assert!(
        sub_p50 < 25.0,
        "submit receipt too slow: p50={sub_p50:.2}ms"
    );

    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
}
