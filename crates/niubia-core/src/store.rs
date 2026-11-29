use crate::gitops;
use crate::model::{
    bound_transcript, decide, Command, Decision, Facts, Job, ProviderKind, Receipt, StoredMessage,
    ThreadState,
};
use crate::models::ModelInfo;
use crate::usage::{
    default_context_limit, estimate_cost_usd, local_midnight_epoch_secs, merge_rate_limit_windows,
    now_epoch_secs, ProviderUsageSummary, RateLimitWindow, ThreadUsage, UsagePeriod, UsageUpdate,
};
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct ThreadSnapshot {
    pub id: String,
    pub provider: String,
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub full_access: bool,
    pub phase: String,
    pub session_ready: bool,
    pub native_session_id: Option<String>,
    pub can_rollback: bool,
    pub checkpoint_id: Option<String>,
    pub checkpoint_commit: Option<String>,
    pub worktree: Option<String>,
    pub workspace: String,
    pub approval_request_id: Option<String>,
    pub approval_option_id: Option<String>,
    pub messages: Vec<(String, String)>,
    pub message_count: usize,
    pub last_error: Option<String>,
    pub restore_result: Option<String>,
    pub note: Option<String>,
    pub last_turn_id: Option<String>,
    pub usage: ThreadUsage,
}

#[derive(Clone, Debug)]
pub struct LaunchRecord {
    pub thread_id: String,
    pub provider: String,
    pub command: String,
    pub args: Vec<String>,
    pub display: String,
}

pub(crate) struct Store {
    home: PathBuf,
    conn: Mutex<Connection>,
    wake_mu: Mutex<()>,
    wake: Condvar,
    stop: Mutex<bool>,
    revision: AtomicU64,
}

impl Store {
    pub(crate) fn open(home: &Path) -> Result<Arc<Self>, String> {
        let db_path = home.join("state.sqlite");
        let conn = Connection::open(&db_path).map_err(|err| err.to_string())?;
        conn.execute_batch(
            "
            PRAGMA journal_mode=WAL;
            PRAGMA synchronous=NORMAL;
            PRAGMA temp_store=MEMORY;
            PRAGMA busy_timeout=3000;
            CREATE TABLE IF NOT EXISTS receipts (
                command_id TEXT PRIMARY KEY,
                accepted INTEGER NOT NULL,
                reason TEXT,
                thread_id TEXT
            );
            CREATE TABLE IF NOT EXISTS threads (
                id TEXT PRIMARY KEY,
                workspace TEXT NOT NULL,
                worktree TEXT,
                provider TEXT NOT NULL,
                model TEXT,
                full_access INTEGER NOT NULL DEFAULT 0,
                phase TEXT NOT NULL,
                session_ready INTEGER NOT NULL DEFAULT 0,
                native_session_id TEXT,
                can_rollback INTEGER NOT NULL DEFAULT 0,
                last_error TEXT,
                restore_result TEXT,
                checkpoint_id TEXT,
                checkpoint_commit TEXT,
                last_turn_id TEXT,
                note TEXT
            );
            CREATE TABLE IF NOT EXISTS messages (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                thread_id TEXT NOT NULL,
                role TEXT NOT NULL,
                body TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS approvals (
                thread_id TEXT PRIMARY KEY,
                request_id TEXT NOT NULL,
                option_id TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS checkpoints (
                id TEXT PRIMARY KEY,
                thread_id TEXT NOT NULL,
                ordinal INTEGER NOT NULL,
                commit_hash TEXT NOT NULL,
                can_rollback INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS outbox (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                job_json TEXT NOT NULL,
                status TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS launches (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                thread_id TEXT,
                provider TEXT NOT NULL,
                command TEXT NOT NULL,
                args_json TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS events (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                kind TEXT NOT NULL,
                payload TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS kv (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS thread_usage (
                thread_id TEXT PRIMARY KEY,
                input_tokens INTEGER NOT NULL DEFAULT 0,
                cached_input_tokens INTEGER NOT NULL DEFAULT 0,
                output_tokens INTEGER NOT NULL DEFAULT 0,
                reasoning_tokens INTEGER NOT NULL DEFAULT 0,
                total_tokens INTEGER NOT NULL DEFAULT 0,
                context_limit INTEGER,
                cost_usd REAL,
                cost_estimated INTEGER NOT NULL DEFAULT 1,
                cost_currency TEXT NOT NULL DEFAULT 'USD',
                turns INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER
            );
            CREATE TABLE IF NOT EXISTS provider_limits (
                provider TEXT PRIMARY KEY,
                plan TEXT,
                windows_json TEXT NOT NULL DEFAULT '[]',
                updated_at INTEGER
            );
            CREATE TABLE IF NOT EXISTS usage_events (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                thread_id TEXT NOT NULL,
                provider TEXT NOT NULL,
                model TEXT,
                input_tokens INTEGER NOT NULL DEFAULT 0,
                cached_input_tokens INTEGER NOT NULL DEFAULT 0,
                output_tokens INTEGER NOT NULL DEFAULT 0,
                reasoning_tokens INTEGER NOT NULL DEFAULT 0,
                total_tokens INTEGER NOT NULL DEFAULT 0,
                cost_usd REAL,
                cost_estimated INTEGER NOT NULL DEFAULT 1,
                turns INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_messages_thread_id
                ON messages(thread_id, id);
            CREATE INDEX IF NOT EXISTS idx_checkpoints_thread_id
                ON checkpoints(thread_id, ordinal);
            CREATE INDEX IF NOT EXISTS idx_outbox_status_id
                ON outbox(status, id);
            CREATE INDEX IF NOT EXISTS idx_usage_events_thread_id
                ON usage_events(thread_id);
            CREATE INDEX IF NOT EXISTS idx_usage_events_created_at
                ON usage_events(created_at);
            INSERT INTO usage_events(
                thread_id, provider, model, input_tokens, cached_input_tokens,
                output_tokens, reasoning_tokens, total_tokens, cost_usd, cost_estimated,
                turns, created_at
            )
            SELECT u.thread_id, t.provider, t.model, u.input_tokens, u.cached_input_tokens,
                   u.output_tokens, u.reasoning_tokens, u.total_tokens, u.cost_usd, u.cost_estimated,
                   u.turns, COALESCE(u.updated_at, 0)
            FROM thread_usage u
            JOIN threads t ON t.id = u.thread_id
            WHERE NOT EXISTS (SELECT 1 FROM usage_events e WHERE e.thread_id = u.thread_id);
            ",
        )
        .map_err(|err| err.to_string())?;
        // Idempotent migration for databases created before `reasoning_effort` existed.
        let _ = conn.execute("ALTER TABLE threads ADD COLUMN reasoning_effort TEXT", []);
        Ok(Arc::new(Self {
            home: home.to_path_buf(),
            conn: Mutex::new(conn),
            wake_mu: Mutex::new(()),
            wake: Condvar::new(),
            stop: Mutex::new(false),
            revision: AtomicU64::new(1),
        }))
    }

    pub(crate) fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    #[inline]
    pub(crate) fn bump_revision(&self) {
        self.revision.fetch_add(1, Ordering::Release);
    }

    pub(crate) fn request_stop(&self) {
        *self.stop.lock().expect("stop") = true;
        self.notify();
    }

    pub(crate) fn stopped(&self) -> bool {
        *self.stop.lock().expect("stop")
    }

    pub(crate) fn notify(&self) {
        self.wake.notify_all();
    }

    pub(crate) fn wait_for_job(&self, timeout: Duration) {
        let guard = self.wake_mu.lock().expect("wake");
        let _ = self.wake.wait_timeout(guard, timeout);
    }

    pub(crate) fn submit(
        &self,
        command: Command,
        binaries: &HashMap<ProviderKind, PathBuf>,
    ) -> Receipt {
        let is_git = match &command {
            Command::CreateThread { workspace_path, .. } => {
                gitops::is_git_repo(Path::new(workspace_path))
            }
            _ => true,
        };
        let conn = self.conn.lock().expect("db");
        if let Some(existing) = fetch_receipt(&conn, command.command_id()) {
            return existing;
        }
        let thread = match command.thread_id() {
            Some(id) => load_thread(&conn, id).unwrap_or(None),
            None => None,
        };
        let provider = match &command {
            Command::CreateThread { provider, .. }
            | Command::SwitchProvider { provider, .. }
            | Command::ProbeUsage { provider, .. } => Some(*provider),
            _ => thread.as_ref().map(|state| state.provider),
        };
        let binary_exists = provider
            .and_then(|kind| binaries.get(&kind))
            .map(|path| path.exists())
            .unwrap_or(false);
        let facts = Facts {
            binary_exists,
            is_git,
        };
        let decision = decide(&command, thread.as_ref(), &facts);
        if let Err(err) = apply(&conn, &command, &decision) {
            return Receipt {
                command_id: command.command_id().to_string(),
                accepted: false,
                reason: Some(err),
                thread_id: decision.receipt.thread_id,
            };
        }
        drop(conn);
        self.bump_revision();
        self.notify();
        decision.receipt
    }

    pub(crate) fn claim_job(&self) -> Option<(i64, Job)> {
        let conn = self.conn.lock().expect("db");
        let tx = conn.unchecked_transaction().ok()?;
        let row = tx
            .query_row(
                "SELECT id, job_json FROM outbox WHERE status = 'pending' ORDER BY id LIMIT 1",
                [],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
            )
            .optional()
            .ok()
            .flatten()?;
        tx.execute(
            "UPDATE outbox SET status = 'running' WHERE id = ?1",
            params![row.0],
        )
        .ok()?;
        tx.commit().ok()?;
        let job = serde_json::from_str(&row.1).ok()?;
        Some((row.0, job))
    }

    pub(crate) fn finish_job(&self, id: i64) {
        let conn = self.conn.lock().expect("db");
        let _ = conn.execute(
            "UPDATE outbox SET status = 'done' WHERE id = ?1",
            params![id],
        );
    }

    pub(crate) fn snapshot(&self, thread_id: &str) -> Option<ThreadSnapshot> {
        let conn = self.conn.lock().expect("db");
        load_snapshot(&conn, thread_id).ok().flatten()
    }

    pub(crate) fn session_ready(&self, thread_id: &str, native: &str, worktree: &str) {
        let conn = self.conn.lock().expect("db");
        let _ = conn.execute(
            "UPDATE threads
             SET native_session_id = ?2,
                 worktree = ?3,
                 session_ready = 1,
                 phase = CASE WHEN phase IN ('bootstrapping', 'restoring') THEN 'ready' ELSE phase END
             WHERE id = ?1",
            params![thread_id, native, worktree],
        );
        self.bump_revision();
    }

    pub(crate) fn settle_turn(&self, thread_id: &str, assistant: &str, turn_id: Option<&str>) {
        let conn = self.conn.lock().expect("db");
        let phase: Option<String> = conn
            .query_row(
                "SELECT phase FROM threads WHERE id = ?1",
                params![thread_id],
                |row| row.get(0),
            )
            .optional()
            .ok()
            .flatten();
        if phase.as_deref() == Some("completed") {
            return;
        }
        let tx = match conn.unchecked_transaction() {
            Ok(tx) => tx,
            Err(_) => return,
        };
        let _ = tx.execute(
            "UPDATE threads
             SET phase = 'completed',
                 last_turn_id = COALESCE(?2, last_turn_id),
                 last_error = NULL
             WHERE id = ?1",
            params![thread_id, turn_id],
        );
        let _ = tx.execute(
            "INSERT INTO messages(thread_id, role, body) VALUES (?1, 'assistant', ?2)",
            params![thread_id, assistant],
        );
        let now = now_epoch_secs() as i64;
        let _ = tx.execute(
            "INSERT INTO thread_usage(thread_id, turns, updated_at) VALUES (?1, 1, ?2)
             ON CONFLICT(thread_id) DO UPDATE SET turns = turns + 1, updated_at = excluded.updated_at",
            params![thread_id, now],
        );
        let meta: Option<(String, Option<String>)> = tx
            .query_row(
                "SELECT provider, model FROM threads WHERE id = ?1",
                params![thread_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .ok()
            .flatten();
        if let Some((prov, model)) = meta {
            let _ = tx.execute(
                "INSERT INTO usage_events(
                    thread_id, provider, model, turns, cost_estimated, created_at
                 ) VALUES (?1, ?2, ?3, 1, 1, ?4)",
                params![thread_id, prov, model, now],
            );
        }
        let job = serde_json::to_string(&Job::CaptureCheckpoint {
            thread_id: thread_id.to_string(),
        })
        .unwrap_or_default();
        let _ = tx.execute(
            "INSERT INTO outbox(job_json, status) VALUES (?1, 'pending')",
            params![job],
        );
        let _ = tx.commit();
        drop(conn);
        self.bump_revision();
        self.notify();
    }

    pub(crate) fn record_approval(
        &self,
        thread_id: &str,
        request_id: &str,
        option_id: &str,
    ) -> Result<(), String> {
        let conn = self.conn.lock().expect("db");
        let res = conn
            .execute(
                "INSERT INTO approvals(thread_id, request_id, option_id) VALUES (?1, ?2, ?3)
                 ON CONFLICT(thread_id) DO UPDATE SET request_id = excluded.request_id, option_id = excluded.option_id",
                params![thread_id, request_id, option_id],
            )
            .map(|_| ())
            .map_err(|err| err.to_string());
        if res.is_ok() {
            self.bump_revision();
        }
        res
    }

    pub(crate) fn next_ordinal(&self, thread_id: &str) -> i64 {
        let conn = self.conn.lock().expect("db");
        conn.query_row(
            "SELECT COUNT(*) FROM checkpoints WHERE thread_id = ?1",
            params![thread_id],
            |row| row.get::<_, i64>(0),
        )
        .unwrap_or(0)
            + 1
    }

    pub(crate) fn insert_checkpoint(
        &self,
        thread_id: &str,
        ordinal: i64,
        commit_hash: &str,
        can_rollback: bool,
    ) {
        let conn = self.conn.lock().expect("db");
        let id = format!("{thread_id}:{ordinal}");
        let flag = i64::from(can_rollback);
        let tx = match conn.unchecked_transaction() {
            Ok(tx) => tx,
            Err(_) => return,
        };
        let _ = tx.execute(
            "INSERT INTO checkpoints(id, thread_id, ordinal, commit_hash, can_rollback)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, thread_id, ordinal, commit_hash, flag],
        );
        let _ = tx.execute(
            "UPDATE threads
             SET checkpoint_id = ?2, checkpoint_commit = ?3, can_rollback = ?4
             WHERE id = ?1",
            params![thread_id, id, commit_hash, flag],
        );
        let _ = tx.commit();
        self.bump_revision();
    }

    pub(crate) fn restore_result(&self, thread_id: &str, result: &str) {
        let conn = self.conn.lock().expect("db");
        let _ = conn.execute(
            "UPDATE threads SET restore_result = ?2, phase = 'completed' WHERE id = ?1",
            params![thread_id, result],
        );
        self.bump_revision();
    }

    pub(crate) fn set_note(&self, thread_id: &str, note: &str) {
        let conn = self.conn.lock().expect("db");
        let _ = conn.execute(
            "UPDATE threads SET note = ?2 WHERE id = ?1",
            params![thread_id, note],
        );
        self.bump_revision();
    }

    pub(crate) fn set_error(&self, thread_id: &str, error: &str) {
        let conn = self.conn.lock().expect("db");
        let _ = conn.execute(
            "UPDATE threads SET last_error = ?2, phase = 'error' WHERE id = ?1",
            params![thread_id, error],
        );
        self.bump_revision();
    }

    pub(crate) fn record_launch(
        &self,
        thread_id: &str,
        provider: ProviderKind,
        command: &str,
        args: &[String],
    ) {
        let conn = self.conn.lock().expect("db");
        let args_json = serde_json::to_string(args).unwrap_or_else(|_| "[]".to_string());
        let _ = conn.execute(
            "INSERT INTO launches(thread_id, provider, command, args_json) VALUES (?1, ?2, ?3, ?4)",
            params![thread_id, provider.as_str(), command, args_json],
        );
        self.bump_revision();
    }

    pub(crate) fn launches(&self) -> Vec<LaunchRecord> {
        let conn = self.conn.lock().expect("db");
        let mut stmt = match conn
            .prepare("SELECT thread_id, provider, command, args_json FROM launches ORDER BY id")
        {
            Ok(stmt) => stmt,
            Err(_) => return Vec::new(),
        };
        let rows = stmt.query_map([], |row| {
            let args_json: String = row.get(3)?;
            let args: Vec<String> = serde_json::from_str(&args_json).unwrap_or_default();
            let command: String = row.get(2)?;
            Ok(LaunchRecord {
                thread_id: row.get::<_, Option<String>>(0)?.unwrap_or_default(),
                provider: row.get(1)?,
                command: command.clone(),
                args: args.clone(),
                display: format!("{command} {}", args.join(" ")),
            })
        });
        match rows {
            Ok(rows) => rows.filter_map(Result::ok).collect(),
            Err(_) => Vec::new(),
        }
    }

    pub(crate) fn outbox_count(&self) -> i64 {
        let conn = self.conn.lock().expect("db");
        conn.query_row("SELECT COUNT(*) FROM outbox", [], |row| row.get(0))
            .unwrap_or(0)
    }

    pub(crate) fn pending_jobs(&self) -> i64 {
        let conn = self.conn.lock().expect("db");
        conn.query_row(
            "SELECT COUNT(*) FROM outbox WHERE status != 'done'",
            [],
            |row| row.get(0),
        )
        .unwrap_or(0)
    }

    pub(crate) fn thread_count(&self) -> i64 {
        let conn = self.conn.lock().expect("db");
        conn.query_row("SELECT COUNT(*) FROM threads", [], |row| row.get(0))
            .unwrap_or(0)
    }

    /// Batched thread list for sidebar and usage rankings (3 constant-count SQL queries,
    /// avoiding N+1 full-transcript loads across inactive threads).
    pub(crate) fn list_threads(&self) -> Vec<ThreadSnapshot> {
        let conn = self.conn.lock().expect("db");
        let mut msg_counts: HashMap<String, usize> = HashMap::new();
        if let Ok(mut stmt) =
            conn.prepare("SELECT thread_id, COUNT(*) FROM messages GROUP BY thread_id")
        {
            if let Ok(rows) = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?.max(0) as usize,
                ))
            }) {
                for (tid, cnt) in rows.flatten() {
                    msg_counts.insert(tid, cnt);
                }
            }
        }
        let mut first_user_msg: HashMap<String, String> = HashMap::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT m.thread_id, substr(m.body, 1, 256)
             FROM messages m
             JOIN (
                 SELECT thread_id, MIN(id) AS first_id
                 FROM messages
                 WHERE role = 'user'
                 GROUP BY thread_id
             ) f ON m.id = f.first_id",
        ) {
            if let Ok(rows) = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            }) {
                for (tid, body) in rows.flatten() {
                    first_user_msg.insert(tid, body);
                }
            }
        }
        let mut stmt = match conn.prepare(
            "SELECT t.id, t.workspace, t.worktree, t.provider, t.model, t.full_access, t.phase,
                    t.session_ready, t.native_session_id, t.can_rollback, t.last_error,
                    t.restore_result, t.checkpoint_id, t.checkpoint_commit, t.last_turn_id,
                    t.note, t.reasoning_effort,
                    a.request_id, a.option_id,
                    u.input_tokens, u.cached_input_tokens, u.output_tokens, u.reasoning_tokens,
                    u.total_tokens, u.context_limit, u.cost_usd, u.cost_estimated, u.cost_currency,
                    u.turns, u.updated_at
             FROM threads t
             LEFT JOIN approvals a ON a.thread_id = t.id
             LEFT JOIN thread_usage u ON u.thread_id = t.id
             ORDER BY t.rowid",
        ) {
            Ok(stmt) => stmt,
            Err(_) => return Vec::new(),
        };
        let rows = match stmt.query_map([], |row| {
            let id: String = row.get(0)?;
            let provider: String = row.get(3)?;
            let model: Option<String> = row.get(4)?;
            let has_usage = row.get::<_, Option<i64>>(19)?.is_some();
            let mut usage = if has_usage {
                ThreadUsage {
                    input_tokens: row.get::<_, Option<i64>>(19)?.unwrap_or(0).max(0) as u64,
                    cached_input_tokens: row.get::<_, Option<i64>>(20)?.unwrap_or(0).max(0) as u64,
                    output_tokens: row.get::<_, Option<i64>>(21)?.unwrap_or(0).max(0) as u64,
                    reasoning_tokens: row.get::<_, Option<i64>>(22)?.unwrap_or(0).max(0) as u64,
                    total_tokens: row.get::<_, Option<i64>>(23)?.unwrap_or(0).max(0) as u64,
                    context_limit: row.get::<_, Option<i64>>(24)?.map(|v| v.max(0) as u64),
                    cost_usd: row.get(25)?,
                    cost_estimated: row.get::<_, Option<i64>>(26)?.unwrap_or(1) != 0,
                    cost_currency: row
                        .get::<_, Option<String>>(27)?
                        .unwrap_or_else(|| "USD".to_string()),
                    turns: row.get::<_, Option<i64>>(28)?.unwrap_or(0).max(0) as u64,
                    updated_at: row.get::<_, Option<i64>>(29)?.map(|v| v.max(0) as u64),
                }
            } else {
                ThreadUsage {
                    cost_currency: "USD".to_string(),
                    ..ThreadUsage::default()
                }
            };
            if usage.context_limit.is_none() {
                if let Some(kind) = ProviderKind::parse(&provider) {
                    usage.context_limit = Some(default_context_limit(kind, model.as_deref()));
                }
            }
            if usage.cost_usd.is_none() && usage.effective_total_tokens() > 0 {
                if let Some(kind) = ProviderKind::parse(&provider) {
                    usage.cost_usd = estimate_cost_usd(
                        kind,
                        model.as_deref(),
                        usage.input_tokens,
                        usage.cached_input_tokens,
                        usage.output_tokens,
                        usage.effective_total_tokens(),
                    );
                    usage.cost_estimated = true;
                }
            }
            let message_count = msg_counts.get(&id).copied().unwrap_or(0);
            let messages = first_user_msg
                .remove(&id)
                .map(|body| vec![("user".to_string(), body)])
                .unwrap_or_default();
            Ok(ThreadSnapshot {
                id,
                workspace: row.get(1)?,
                worktree: row.get(2)?,
                provider,
                model,
                reasoning_effort: row.get(16)?,
                full_access: row.get::<_, i64>(5)? != 0,
                phase: row.get(6)?,
                session_ready: row.get::<_, i64>(7)? != 0,
                native_session_id: row.get(8)?,
                can_rollback: row.get::<_, i64>(9)? != 0,
                last_error: row.get(10)?,
                restore_result: row.get(11)?,
                checkpoint_id: row.get(12)?,
                checkpoint_commit: row.get(13)?,
                last_turn_id: row.get(14)?,
                note: row.get(15)?,
                approval_request_id: row.get(17)?,
                approval_option_id: row.get(18)?,
                messages,
                message_count,
                usage,
            })
        }) {
            Ok(rows) => rows.filter_map(Result::ok).collect(),
            Err(_) => Vec::new(),
        };
        rows
    }

    pub(crate) fn transcript(&self, thread_id: &str) -> String {
        let conn = self.conn.lock().expect("db");
        let messages = load_messages(&conn, thread_id).unwrap_or_default();
        bound_transcript(&messages)
    }

    pub(crate) fn set_kv(&self, key: &str, value: &str) {
        let conn = self.conn.lock().expect("db");
        let _ = conn.execute(
            "INSERT INTO kv(key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        );
        self.bump_revision();
    }

    pub(crate) fn kv(&self, key: &str) -> Option<String> {
        let conn = self.conn.lock().expect("db");
        conn.query_row("SELECT value FROM kv WHERE key = ?1", params![key], |row| {
            row.get(0)
        })
        .optional()
        .ok()
        .flatten()
    }

    pub(crate) fn delete_kv(&self, key: &str) {
        let conn = self.conn.lock().expect("db");
        let _ = conn.execute("DELETE FROM kv WHERE key = ?1", params![key]);
        self.bump_revision();
    }

    pub(crate) fn active_thread_ids(&self) -> HashSet<String> {
        let conn = self.conn.lock().expect("db");
        let mut out = HashSet::new();
        if let Ok(mut stmt) = conn.prepare("SELECT id FROM threads") {
            if let Ok(rows) = stmt.query_map([], |row| row.get::<_, String>(0)) {
                for id in rows.flatten() {
                    out.insert(id);
                }
            }
        }
        out
    }

    pub(crate) fn provider_model_catalog_updated_at(&self, provider: ProviderKind) -> Option<u64> {
        let ts_key = format!("model_catalog_at.{}", provider.as_str());
        self.kv(&ts_key)
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|&v| v > 0)
    }

    pub(crate) fn clear_model_catalog_caches(&self) {
        let conn = self.conn.lock().expect("db");
        let _ = conn.execute(
            "DELETE FROM kv WHERE key LIKE 'model_catalog.%' OR key LIKE 'model_catalog_at.%' OR key LIKE 'models.%'",
            [],
        );
        crate::models::invalidate_local_catalog_cache();
        self.bump_revision();
    }

    pub(crate) fn set_provider_model_catalog(&self, provider: ProviderKind, models: &[ModelInfo]) {
        if models.is_empty() {
            return;
        }
        let key = format!("model_catalog.{}", provider.as_str());
        if let Ok(json) = serde_json::to_string(models) {
            self.set_kv(&key, &json);
        }
        let ts_key = format!("model_catalog_at.{}", provider.as_str());
        self.set_kv(&ts_key, &now_epoch_secs().to_string());
    }

    pub(crate) fn merge_provider_model_catalog(
        &self,
        provider: ProviderKind,
        incoming: &[ModelInfo],
    ) {
        if incoming.is_empty() {
            return;
        }
        let existing = self.cached_live_model_catalog(provider);
        let merged = crate::models::merge_catalogs(&existing, incoming);
        self.set_provider_model_catalog(provider, &merged);
    }

    fn cached_live_model_catalog(&self, provider: ProviderKind) -> Vec<ModelInfo> {
        let rich_key = format!("model_catalog.{}", provider.as_str());
        if let Some(raw) = self.kv(&rich_key) {
            if let Ok(parsed) = serde_json::from_str::<Vec<ModelInfo>>(&raw) {
                if !parsed.is_empty() {
                    return parsed;
                }
            }
        }
        let legacy_key = format!("models.{}", provider.as_str());
        self.kv(&legacy_key)
            .and_then(|raw| serde_json::from_str::<Vec<String>>(&raw).ok())
            .map(|ids| ids.into_iter().map(ModelInfo::plain).collect())
            .unwrap_or_default()
    }

    pub(crate) fn provider_model_catalog(&self, provider: ProviderKind) -> Vec<ModelInfo> {
        let cached = self.cached_live_model_catalog(provider);
        crate::models::resolve_provider_catalog(provider, &cached)
    }

    pub(crate) fn provider_models(&self, provider: ProviderKind) -> Vec<String> {
        self.provider_model_catalog(provider)
            .into_iter()
            .map(|m| m.id)
            .collect()
    }

    pub(crate) fn spawn_model_catalog_refresh(store: Arc<Self>, force: bool) {
        if crate::probe::is_offline() {
            return;
        }
        const TTL_SECS: u64 = 6 * 3_600;
        let now = now_epoch_secs();
        let is_stale = |prov: ProviderKind| -> bool {
            if force {
                return true;
            }
            let ts_key = format!("model_catalog_at.{}", prov.as_str());
            let updated_at = store
                .kv(&ts_key)
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            updated_at == 0 || now.saturating_sub(updated_at) >= TTL_SECS
        };
        let need_kiro = is_stale(ProviderKind::Kiro);
        let need_agy = is_stale(ProviderKind::Antigravity);
        let need_claude = is_stale(ProviderKind::Claude);
        if !need_kiro && !need_agy && !need_claude {
            return;
        }
        let home = store.home.clone();
        std::thread::spawn(move || {
            std::thread::scope(|scope| {
                let kiro_h = need_kiro.then(|| scope.spawn(crate::probe::probe_kiro_models));
                let agy_h =
                    need_agy.then(|| scope.spawn(|| crate::probe::probe_antigravity_models(&home)));
                let claude_h =
                    need_claude.then(|| scope.spawn(|| crate::probe::probe_claude_live(None)));
                if let Some(h) = kiro_h {
                    if let Ok(Some(models)) = h.join() {
                        store.set_provider_model_catalog(ProviderKind::Kiro, &models);
                    }
                }
                if let Some(h) = agy_h {
                    if let Ok(Some(models)) = h.join() {
                        store.set_provider_model_catalog(ProviderKind::Antigravity, &models);
                    }
                }
                if let Some(h) = claude_h {
                    if let Ok(Some(res)) = h.join() {
                        if !res.models.is_empty() {
                            store.set_provider_model_catalog(ProviderKind::Claude, &res.models);
                        }
                        if res.plan.is_some() || !res.windows.is_empty() {
                            store.replace_provider_limits(
                                ProviderKind::Claude,
                                res.plan,
                                &res.windows,
                            );
                        }
                    }
                }
            });
        });
    }

    pub(crate) fn record_thread_usage(self: &Arc<Self>, thread_id: &str, update: &UsageUpdate) {
        if update.is_empty() {
            return;
        }
        let mut trigger_unlisted_refresh = false;
        {
            let conn = self.conn.lock().expect("db");
            let meta: Option<(String, Option<String>)> = conn
                .query_row(
                    "SELECT provider, model FROM threads WHERE id = ?1",
                    params![thread_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .ok()
                .flatten();
            let Some((provider_str, model)) = meta else {
                return;
            };
            let provider = ProviderKind::parse(&provider_str).unwrap_or(ProviderKind::Codex);
            let existing = load_thread_usage(&conn, thread_id).unwrap_or_default();

            let (input_tokens, cached_input_tokens, output_tokens, reasoning_tokens, total_tokens) =
                if update.cumulative {
                    let input = if update.input_tokens > 0 {
                        update.input_tokens
                    } else {
                        existing.input_tokens
                    };
                    let cached = if update.cached_input_tokens > 0 {
                        update.cached_input_tokens.min(input)
                    } else {
                        existing.cached_input_tokens.min(input)
                    };
                    let output = if update.output_tokens > 0 {
                        update.output_tokens
                    } else {
                        existing.output_tokens
                    };
                    let reasoning = if update.reasoning_tokens > 0 {
                        update.reasoning_tokens.min(output)
                    } else {
                        existing.reasoning_tokens.min(output)
                    };
                    let total = update
                        .total_tokens
                        .max(input.saturating_add(output))
                        .max(existing.total_tokens);
                    (input, cached, output, reasoning, total)
                } else {
                    let input = existing.input_tokens.saturating_add(update.input_tokens);
                    let cached = existing
                        .cached_input_tokens
                        .saturating_add(update.cached_input_tokens)
                        .min(input);
                    let output = existing.output_tokens.saturating_add(update.output_tokens);
                    let reasoning = existing
                        .reasoning_tokens
                        .saturating_add(update.reasoning_tokens)
                        .min(output);
                    let delta_total = update
                        .total_tokens
                        .max(update.input_tokens.saturating_add(update.output_tokens));
                    let total = existing
                        .total_tokens
                        .saturating_add(delta_total)
                        .max(input.saturating_add(output));
                    (input, cached, output, reasoning, total)
                };

            let context_limit = update
                .context_limit
                .or(existing.context_limit)
                .or_else(|| Some(default_context_limit(provider, model.as_deref())));

            let (cost_usd, cost_estimated) = match update.cost_usd {
                Some(reported) => {
                    if update.cumulative {
                        (Some(reported), false)
                    } else if !existing.cost_estimated {
                        (Some(existing.cost_usd.unwrap_or(0.0) + reported), false)
                    } else {
                        (Some(reported), false)
                    }
                }
                None => {
                    if existing.cost_usd.is_some() && !existing.cost_estimated {
                        (existing.cost_usd, false)
                    } else {
                        let est = estimate_cost_usd(
                            provider,
                            model.as_deref(),
                            input_tokens,
                            cached_input_tokens,
                            output_tokens,
                            total_tokens,
                        );
                        (est, true)
                    }
                }
            };

            let cost_currency = update
                .cost_currency
                .clone()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| {
                    if existing.cost_currency.is_empty() {
                        "USD".to_string()
                    } else {
                        existing.cost_currency
                    }
                });
            let now = now_epoch_secs() as i64;
            let _ = conn.execute(
                "INSERT INTO thread_usage(
                    thread_id, input_tokens, cached_input_tokens, output_tokens, reasoning_tokens,
                    total_tokens, context_limit, cost_usd, cost_estimated, cost_currency, turns, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                 ON CONFLICT(thread_id) DO UPDATE SET
                    input_tokens = excluded.input_tokens,
                    cached_input_tokens = excluded.cached_input_tokens,
                    output_tokens = excluded.output_tokens,
                    reasoning_tokens = excluded.reasoning_tokens,
                    total_tokens = excluded.total_tokens,
                    context_limit = excluded.context_limit,
                    cost_usd = excluded.cost_usd,
                    cost_estimated = excluded.cost_estimated,
                    cost_currency = excluded.cost_currency,
                    updated_at = excluded.updated_at",
                params![
                    thread_id,
                    input_tokens as i64,
                    cached_input_tokens as i64,
                    output_tokens as i64,
                    reasoning_tokens as i64,
                    total_tokens as i64,
                    context_limit.map(|v| v as i64),
                    cost_usd,
                    i64::from(cost_estimated),
                    cost_currency,
                    existing.turns as i64,
                    now,
                ],
            );

            let d_in = input_tokens.saturating_sub(existing.input_tokens);
            let d_cached = cached_input_tokens.saturating_sub(existing.cached_input_tokens);
            let d_out = output_tokens.saturating_sub(existing.output_tokens);
            let d_reasoning = reasoning_tokens.saturating_sub(existing.reasoning_tokens);
            let d_total = total_tokens
                .saturating_sub(existing.total_tokens)
                .max(d_in.saturating_add(d_out));
            let (d_cost, d_est) = match update.cost_usd {
                Some(reported) => {
                    if update.cumulative {
                        let prev = if !existing.cost_estimated {
                            existing.cost_usd.unwrap_or(0.0)
                        } else {
                            0.0
                        };
                        let delta = (reported - prev).max(0.0);
                        ((delta > 0.0).then_some(delta), false)
                    } else {
                        ((reported > 0.0).then_some(reported), false)
                    }
                }
                None => (
                    estimate_cost_usd(provider, model.as_deref(), d_in, d_cached, d_out, d_total),
                    true,
                ),
            };
            if d_total > 0 || d_cost.is_some_and(|c| c > 0.0) {
                let _ = conn.execute(
                    "INSERT INTO usage_events(
                        thread_id, provider, model, input_tokens, cached_input_tokens,
                        output_tokens, reasoning_tokens, total_tokens, cost_usd, cost_estimated,
                        turns, created_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 0, ?11)",
                    params![
                        thread_id,
                        provider_str,
                        model,
                        d_in as i64,
                        d_cached as i64,
                        d_out as i64,
                        d_reasoning as i64,
                        d_total as i64,
                        d_cost,
                        i64::from(d_est),
                        now,
                    ],
                );
            }

            if cost_estimated {
                if let Some(ref m) = model {
                    if crate::pricing::is_unlisted_model(provider, m)
                        && crate::pricing::should_refresh_now(true)
                    {
                        trigger_unlisted_refresh = true;
                    }
                }
            }
        }
        self.bump_revision();
        if trigger_unlisted_refresh {
            Self::spawn_pricing_refresh(self.clone(), true);
        }
    }

    pub(crate) fn spawn_pricing_refresh(store: Arc<Self>, force: bool) {
        if !crate::pricing::should_refresh_now(force) {
            return;
        }
        let home = store.home.clone();
        std::thread::spawn(move || {
            if crate::pricing::refresh_now(&home, force) {
                store.reprice_estimated_usage();
            }
        });
    }

    /// Re-calculates estimated costs in SQLite after a fresh dynamic pricing catalog arrives.
    pub(crate) fn reprice_estimated_usage(&self) {
        let conn = self.conn.lock().expect("db");
        let thread_rows: Vec<(String, String, Option<String>, u64, u64, u64, u64)> = conn
            .prepare(
                "SELECT u.thread_id, t.provider, t.model,
                        u.input_tokens, u.cached_input_tokens, u.output_tokens, u.total_tokens
                 FROM thread_usage u
                 JOIN threads t ON t.id = u.thread_id
                 WHERE u.cost_estimated = 1",
            )
            .and_then(|mut stmt| {
                stmt.query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, i64>(3)?.max(0) as u64,
                        row.get::<_, i64>(4)?.max(0) as u64,
                        row.get::<_, i64>(5)?.max(0) as u64,
                        row.get::<_, i64>(6)?.max(0) as u64,
                    ))
                })
                .map(|r| r.flatten().collect())
            })
            .unwrap_or_default();

        let event_rows: Vec<(i64, String, Option<String>, u64, u64, u64, u64)> = conn
            .prepare(
                "SELECT id, provider, model, input_tokens, cached_input_tokens, output_tokens, total_tokens
                 FROM usage_events
                 WHERE cost_estimated = 1 AND (total_tokens > 0 OR input_tokens > 0 OR output_tokens > 0)",
            )
            .and_then(|mut stmt| {
                stmt.query_map([], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, i64>(3)?.max(0) as u64,
                        row.get::<_, i64>(4)?.max(0) as u64,
                        row.get::<_, i64>(5)?.max(0) as u64,
                        row.get::<_, i64>(6)?.max(0) as u64,
                    ))
                })
                .map(|r| r.flatten().collect())
            })
            .unwrap_or_default();

        let tx = match conn.unchecked_transaction() {
            Ok(tx) => tx,
            Err(_) => return,
        };
        if let Ok(mut stmt) = tx.prepare(
            "UPDATE thread_usage SET cost_usd = ?2 WHERE thread_id = ?1 AND cost_estimated = 1",
        ) {
            for (tid, prov_str, model, input, cached, output, total) in thread_rows {
                let Some(kind) = ProviderKind::parse(&prov_str) else {
                    continue;
                };
                let Some(new_cost) =
                    estimate_cost_usd(kind, model.as_deref(), input, cached, output, total)
                else {
                    continue;
                };
                let _ = stmt.execute(params![tid, new_cost]);
            }
        }

        if let Ok(mut stmt) =
            tx.prepare("UPDATE usage_events SET cost_usd = ?2 WHERE id = ?1 AND cost_estimated = 1")
        {
            for (id, prov_str, model, input, cached, output, total) in event_rows {
                let Some(kind) = ProviderKind::parse(&prov_str) else {
                    continue;
                };
                let Some(new_cost) =
                    estimate_cost_usd(kind, model.as_deref(), input, cached, output, total)
                else {
                    continue;
                };
                let _ = stmt.execute(params![id, new_cost]);
            }
        }
        let _ = tx.commit();
        self.bump_revision();
    }

    pub(crate) fn record_provider_limits(
        &self,
        provider: ProviderKind,
        plan: Option<String>,
        windows: &[RateLimitWindow],
    ) {
        self.write_provider_limits(provider, plan, windows, false);
    }

    pub(crate) fn replace_provider_limits(
        &self,
        provider: ProviderKind,
        plan: Option<String>,
        windows: &[RateLimitWindow],
    ) {
        self.write_provider_limits(provider, plan, windows, true);
    }

    fn write_provider_limits(
        &self,
        provider: ProviderKind,
        plan: Option<String>,
        windows: &[RateLimitWindow],
        replace_windows: bool,
    ) {
        if plan.is_none() && windows.is_empty() {
            return;
        }
        let conn = self.conn.lock().expect("db");
        let existing: Option<(Option<String>, String)> = conn
            .query_row(
                "SELECT plan, windows_json FROM provider_limits WHERE provider = ?1",
                params![provider.as_str()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .ok()
            .flatten();
        let (prev_plan, prev_windows) = match existing {
            Some((p, json)) => (
                p,
                serde_json::from_str::<Vec<RateLimitWindow>>(&json).unwrap_or_default(),
            ),
            None => (None, Vec::new()),
        };
        let merged_plan = plan.or(prev_plan);
        let merged_windows = if replace_windows && !windows.is_empty() {
            windows.to_vec()
        } else {
            merge_rate_limit_windows(&prev_windows, windows)
        };
        let windows_json =
            serde_json::to_string(&merged_windows).unwrap_or_else(|_| "[]".to_string());
        let now = now_epoch_secs() as i64;
        let _ = conn.execute(
            "INSERT INTO provider_limits(provider, plan, windows_json, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(provider) DO UPDATE SET
                plan = excluded.plan,
                windows_json = excluded.windows_json,
                updated_at = excluded.updated_at",
            params![provider.as_str(), merged_plan, windows_json, now],
        );
        self.bump_revision();
    }

    pub(crate) fn provider_usage_summaries(
        &self,
        period: UsagePeriod,
    ) -> Vec<ProviderUsageSummary> {
        let conn = self.conn.lock().expect("db");
        let order = [
            ProviderKind::Codex,
            ProviderKind::Claude,
            ProviderKind::Grok,
            ProviderKind::Kiro,
            ProviderKind::Antigravity,
            ProviderKind::Zcode,
        ];
        let mut by_provider: HashMap<ProviderKind, ProviderUsageSummary> = order
            .into_iter()
            .map(|kind| (kind, ProviderUsageSummary::empty(kind)))
            .collect();
        let mut seen_threads: HashMap<ProviderKind, HashSet<String>> = HashMap::new();
        let cutoff = period
            .cutoff_epoch(now_epoch_secs(), local_midnight_epoch_secs())
            .map(|v| v as i64);

        let sql = if cutoff.is_some() {
            "SELECT thread_id, provider, model,
                    input_tokens, cached_input_tokens, output_tokens, reasoning_tokens,
                    total_tokens, cost_usd, cost_estimated, turns
             FROM usage_events
             WHERE created_at >= ?1"
        } else {
            "SELECT thread_id, provider, model,
                    input_tokens, cached_input_tokens, output_tokens, reasoning_tokens,
                    total_tokens, cost_usd, cost_estimated, turns
             FROM usage_events"
        };

        if let Ok(mut stmt) = conn.prepare(sql) {
            let map_row = |row: &rusqlite::Row<'_>| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, i64>(3)?.max(0) as u64,
                    row.get::<_, i64>(4)?.max(0) as u64,
                    row.get::<_, i64>(5)?.max(0) as u64,
                    row.get::<_, i64>(6)?.max(0) as u64,
                    row.get::<_, i64>(7)?.max(0) as u64,
                    row.get::<_, Option<f64>>(8)?,
                    row.get::<_, i64>(9)? != 0,
                    row.get::<_, i64>(10)?.max(0) as u64,
                ))
            };
            let rows_vec: Vec<_> = match cutoff {
                Some(ts) => stmt
                    .query_map(params![ts], map_row)
                    .map(|r| r.flatten().collect())
                    .unwrap_or_default(),
                None => stmt
                    .query_map([], map_row)
                    .map(|r| r.flatten().collect())
                    .unwrap_or_default(),
            };
            for (
                tid,
                prov_str,
                model,
                input,
                cached,
                output,
                reasoning,
                total,
                cost_usd,
                cost_estimated,
                turns,
            ) in rows_vec
            {
                let Some(kind) = ProviderKind::parse(&prov_str) else {
                    continue;
                };
                let Some(entry) = by_provider.get_mut(&kind) else {
                    continue;
                };
                let eff_total = total.max(input.saturating_add(output));
                if eff_total > 0 || turns > 0 || cost_usd.is_some_and(|c| c > 0.0) {
                    seen_threads.entry(kind).or_default().insert(tid);
                }
                entry.turns = entry.turns.saturating_add(turns);
                entry.input_tokens = entry.input_tokens.saturating_add(input);
                entry.cached_input_tokens = entry.cached_input_tokens.saturating_add(cached);
                entry.output_tokens = entry.output_tokens.saturating_add(output);
                entry.reasoning_tokens = entry.reasoning_tokens.saturating_add(reasoning);
                entry.total_tokens = entry.total_tokens.saturating_add(eff_total);
                let resolved_cost = cost_usd.or_else(|| {
                    estimate_cost_usd(kind, model.as_deref(), input, cached, output, eff_total)
                });
                if let Some(usd) = resolved_cost {
                    if usd > 0.0 {
                        entry.cost_usd += usd;
                        if !entry.has_cost {
                            entry.cost_estimated = cost_estimated || cost_usd.is_none();
                        } else {
                            entry.cost_estimated =
                                entry.cost_estimated || cost_estimated || cost_usd.is_none();
                        }
                        entry.has_cost = true;
                    }
                }
            }
        }

        for (kind, ids) in seen_threads {
            if let Some(entry) = by_provider.get_mut(&kind) {
                entry.threads = ids.len() as u64;
            }
        }

        if let Ok(mut stmt) =
            conn.prepare("SELECT provider, plan, windows_json, updated_at FROM provider_limits")
        {
            if let Ok(rows) = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<i64>>(3)?.map(|v| v.max(0) as u64),
                ))
            }) {
                for row in rows.flatten() {
                    let (prov_str, plan, windows_json, updated_at) = row;
                    let Some(kind) = ProviderKind::parse(&prov_str) else {
                        continue;
                    };
                    if let Some(entry) = by_provider.get_mut(&kind) {
                        entry.plan = plan;
                        entry.rate_limits = serde_json::from_str(&windows_json).unwrap_or_default();
                        entry.limits_updated_at = updated_at;
                    }
                }
            }
        }

        order
            .into_iter()
            .filter_map(|kind| by_provider.remove(&kind))
            .collect()
    }

    pub(crate) fn period_thread_usages(&self, period: UsagePeriod) -> HashMap<String, ThreadUsage> {
        let conn = self.conn.lock().expect("db");
        let mut by_thread: HashMap<String, ThreadUsage> = HashMap::new();
        let cutoff = period
            .cutoff_epoch(now_epoch_secs(), local_midnight_epoch_secs())
            .map(|v| v as i64);
        let sql = if cutoff.is_some() {
            "SELECT thread_id, provider, model,
                    input_tokens, cached_input_tokens, output_tokens, reasoning_tokens,
                    total_tokens, cost_usd, cost_estimated, turns, created_at
             FROM usage_events
             WHERE created_at >= ?1"
        } else {
            "SELECT thread_id, provider, model,
                    input_tokens, cached_input_tokens, output_tokens, reasoning_tokens,
                    total_tokens, cost_usd, cost_estimated, turns, created_at
             FROM usage_events"
        };
        if let Ok(mut stmt) = conn.prepare(sql) {
            let map_row = |row: &rusqlite::Row<'_>| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, i64>(3)?.max(0) as u64,
                    row.get::<_, i64>(4)?.max(0) as u64,
                    row.get::<_, i64>(5)?.max(0) as u64,
                    row.get::<_, i64>(6)?.max(0) as u64,
                    row.get::<_, i64>(7)?.max(0) as u64,
                    row.get::<_, Option<f64>>(8)?,
                    row.get::<_, i64>(9)? != 0,
                    row.get::<_, i64>(10)?.max(0) as u64,
                    row.get::<_, i64>(11)?.max(0) as u64,
                ))
            };
            let rows_vec: Vec<_> = match cutoff {
                Some(ts) => stmt
                    .query_map(params![ts], map_row)
                    .map(|r| r.flatten().collect())
                    .unwrap_or_default(),
                None => stmt
                    .query_map([], map_row)
                    .map(|r| r.flatten().collect())
                    .unwrap_or_default(),
            };
            for (
                tid,
                prov_str,
                model,
                input,
                cached,
                output,
                reasoning,
                total,
                cost_usd,
                cost_estimated,
                turns,
                created_at,
            ) in rows_vec
            {
                let eff_total = total.max(input.saturating_add(output));
                let entry = by_thread.entry(tid).or_insert_with(|| ThreadUsage {
                    cost_currency: "USD".to_string(),
                    cost_estimated: false,
                    ..ThreadUsage::default()
                });
                entry.input_tokens = entry.input_tokens.saturating_add(input);
                entry.cached_input_tokens = entry.cached_input_tokens.saturating_add(cached);
                entry.output_tokens = entry.output_tokens.saturating_add(output);
                entry.reasoning_tokens = entry.reasoning_tokens.saturating_add(reasoning);
                entry.total_tokens = entry.total_tokens.saturating_add(eff_total);
                entry.turns = entry.turns.saturating_add(turns);
                entry.updated_at = Some(entry.updated_at.unwrap_or(0).max(created_at));
                let resolved_cost = cost_usd.or_else(|| {
                    ProviderKind::parse(&prov_str).and_then(|kind| {
                        estimate_cost_usd(kind, model.as_deref(), input, cached, output, eff_total)
                    })
                });
                if let Some(usd) = resolved_cost {
                    if usd > 0.0 {
                        let was_none = entry.cost_usd.is_none();
                        entry.cost_usd = Some(entry.cost_usd.unwrap_or(0.0) + usd);
                        let is_est = cost_estimated || cost_usd.is_none();
                        entry.cost_estimated = if was_none {
                            is_est
                        } else {
                            entry.cost_estimated || is_est
                        };
                    }
                }
            }
        }
        by_thread
    }
}

fn fetch_receipt(conn: &Connection, command_id: &str) -> Option<Receipt> {
    conn.query_row(
        "SELECT command_id, accepted, reason, thread_id FROM receipts WHERE command_id = ?1",
        params![command_id],
        |row| {
            Ok(Receipt {
                command_id: row.get(0)?,
                accepted: row.get::<_, i64>(1)? != 0,
                reason: row.get(2)?,
                thread_id: row.get(3)?,
            })
        },
    )
    .optional()
    .ok()
    .flatten()
}

fn apply(conn: &Connection, command: &Command, decision: &Decision) -> Result<(), String> {
    let tx = conn
        .unchecked_transaction()
        .map_err(|err| err.to_string())?;
    tx.execute(
        "INSERT INTO receipts(command_id, accepted, reason, thread_id) VALUES (?1, ?2, ?3, ?4)",
        params![
            decision.receipt.command_id,
            i64::from(decision.receipt.accepted),
            decision.receipt.reason,
            decision.receipt.thread_id,
        ],
    )
    .map_err(|err| err.to_string())?;
    let payload = serde_json::to_string(command).unwrap_or_else(|_| "{}".to_string());
    tx.execute(
        "INSERT INTO events(kind, payload) VALUES ('command', ?1)",
        params![payload],
    )
    .map_err(|err| err.to_string())?;
    for job in &decision.jobs {
        let job_json = serde_json::to_string(job).map_err(|err| err.to_string())?;
        tx.execute(
            "INSERT INTO outbox(job_json, status) VALUES (?1, 'pending')",
            params![job_json],
        )
        .map_err(|err| err.to_string())?;
    }
    if decision.receipt.accepted {
        apply_projection(&tx, command, decision)?;
    }
    tx.commit().map_err(|err| err.to_string())
}

fn apply_projection(
    tx: &rusqlite::Transaction<'_>,
    command: &Command,
    decision: &Decision,
) -> Result<(), String> {
    match command {
        Command::CreateThread {
            workspace_path,
            provider,
            model,
            reasoning_effort,
            full_access,
            ..
        } => {
            let thread_id = decision
                .receipt
                .thread_id
                .clone()
                .ok_or("create thread produced no id")?;
            tx.execute(
                "INSERT INTO threads(id, workspace, provider, model, reasoning_effort, full_access, phase, session_ready, can_rollback)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'bootstrapping', 0, 0)",
                params![
                    thread_id,
                    workspace_path,
                    provider.as_str(),
                    model,
                    reasoning_effort,
                    i64::from(*full_access)
                ],
            )
            .map_err(|err| err.to_string())?;
        }
        Command::SendTurn {
            thread_id, text, ..
        } => {
            tx.execute(
                "INSERT INTO messages(thread_id, role, body) VALUES (?1, 'user', ?2)",
                params![thread_id, text],
            )
            .map_err(|err| err.to_string())?;
            tx.execute(
                "UPDATE threads SET phase = 'running', restore_result = NULL WHERE id = ?1",
                params![thread_id],
            )
            .map_err(|err| err.to_string())?;
        }
        Command::AnswerApproval { thread_id, .. } => {
            tx.execute(
                "DELETE FROM approvals WHERE thread_id = ?1",
                params![thread_id],
            )
            .map_err(|err| err.to_string())?;
        }
        Command::SetModel {
            thread_id, model, ..
        } => {
            tx.execute(
                "UPDATE threads SET model = ?2 WHERE id = ?1",
                params![thread_id, model],
            )
            .map_err(|err| err.to_string())?;
        }
        Command::SetReasoningEffort {
            thread_id, effort, ..
        } => {
            tx.execute(
                "UPDATE threads SET reasoning_effort = ?2 WHERE id = ?1",
                params![thread_id, effort],
            )
            .map_err(|err| err.to_string())?;
        }
        Command::SwitchProvider {
            thread_id,
            provider,
            model,
            reasoning_effort,
            ..
        } => {
            tx.execute(
                "UPDATE threads
                 SET provider = ?2,
                     model = ?3,
                     reasoning_effort = ?4,
                     phase = 'bootstrapping',
                     session_ready = 0,
                     native_session_id = NULL,
                     can_rollback = 0
                 WHERE id = ?1",
                params![thread_id, provider.as_str(), model, reasoning_effort],
            )
            .map_err(|err| err.to_string())?;
        }
        Command::SetFullAccess {
            thread_id, enabled, ..
        } => {
            let provider: String = tx
                .query_row(
                    "SELECT provider FROM threads WHERE id = ?1",
                    params![thread_id],
                    |row| row.get(0),
                )
                .map_err(|err| err.to_string())?;
            if provider == "kiro" || provider == "codex" {
                tx.execute(
                    "UPDATE threads SET full_access = ?2 WHERE id = ?1",
                    params![thread_id, i64::from(*enabled)],
                )
                .map_err(|err| err.to_string())?;
            } else {
                tx.execute(
                    "UPDATE threads
                     SET full_access = ?2,
                         phase = 'bootstrapping',
                         session_ready = 0,
                         native_session_id = NULL
                     WHERE id = ?1",
                    params![thread_id, i64::from(*enabled)],
                )
                .map_err(|err| err.to_string())?;
            }
        }
        Command::RestoreCheckpoint { thread_id, .. } => {
            tx.execute(
                "UPDATE threads SET phase = 'restoring', restore_result = NULL WHERE id = ?1",
                params![thread_id],
            )
            .map_err(|err| err.to_string())?;
        }
        Command::CancelTurn { .. }
        | Command::TerminalOpen { .. }
        | Command::GitDiff { .. }
        | Command::GitCommit { .. }
        | Command::GitPush { .. }
        | Command::ProbeUsage { .. } => {}
    }
    Ok(())
}

fn load_thread(conn: &Connection, id: &str) -> Result<Option<ThreadState>, String> {
    let Some(snapshot) = load_snapshot(conn, id)? else {
        return Ok(None);
    };
    let provider = ProviderKind::parse(&snapshot.provider).ok_or("unknown provider")?;
    let messages = load_messages(conn, id)?;
    let approval = match (
        snapshot.approval_request_id.clone(),
        snapshot.approval_option_id.clone(),
    ) {
        (Some(request_id), Some(option_id)) => Some(crate::model::PendingApproval {
            request_id,
            option_id,
        }),
        _ => None,
    };
    Ok(Some(ThreadState {
        id: snapshot.id,
        workspace: snapshot.workspace,
        worktree: snapshot.worktree,
        provider,
        model: snapshot.model,
        reasoning_effort: snapshot.reasoning_effort,
        full_access: snapshot.full_access,
        phase: snapshot.phase,
        session_ready: snapshot.session_ready,
        native_session_id: snapshot.native_session_id,
        can_rollback: snapshot.can_rollback,
        last_error: snapshot.last_error,
        restore_result: snapshot.restore_result,
        checkpoint_id: snapshot.checkpoint_id,
        checkpoint_commit: snapshot.checkpoint_commit,
        messages,
        approval,
        last_diff: snapshot.note.clone(),
        terminal_id: None,
    }))
}

fn load_snapshot(conn: &Connection, id: &str) -> Result<Option<ThreadSnapshot>, String> {
    let row = conn
        .query_row(
            "SELECT id, workspace, worktree, provider, model, full_access, phase, session_ready,
                    native_session_id, can_rollback, last_error, restore_result, checkpoint_id,
                    checkpoint_commit, last_turn_id, note, reasoning_effort
             FROM threads WHERE id = ?1",
            params![id],
            |row| {
                Ok(ThreadSnapshot {
                    id: row.get(0)?,
                    workspace: row.get(1)?,
                    worktree: row.get(2)?,
                    provider: row.get(3)?,
                    model: row.get(4)?,
                    reasoning_effort: row.get(16)?,
                    full_access: row.get::<_, i64>(5)? != 0,
                    phase: row.get(6)?,
                    session_ready: row.get::<_, i64>(7)? != 0,
                    native_session_id: row.get(8)?,
                    can_rollback: row.get::<_, i64>(9)? != 0,
                    last_error: row.get(10)?,
                    restore_result: row.get(11)?,
                    checkpoint_id: row.get(12)?,
                    checkpoint_commit: row.get(13)?,
                    last_turn_id: row.get(14)?,
                    note: row.get(15)?,
                    approval_request_id: None,
                    approval_option_id: None,
                    messages: Vec::new(),
                    message_count: 0,
                    usage: ThreadUsage::default(),
                })
            },
        )
        .optional()
        .map_err(|err| err.to_string())?;
    let Some(mut snapshot) = row else {
        return Ok(None);
    };
    if let Some((request_id, option_id)) = conn
        .query_row(
            "SELECT request_id, option_id FROM approvals WHERE thread_id = ?1",
            params![id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()
        .map_err(|err| err.to_string())?
    {
        snapshot.approval_request_id = Some(request_id);
        snapshot.approval_option_id = Some(option_id);
    }
    snapshot.messages = load_messages(conn, id)?
        .into_iter()
        .map(|message| (message.role, message.body))
        .collect();
    snapshot.message_count = snapshot.messages.len();
    let mut usage = load_thread_usage(conn, id).unwrap_or_default();
    if usage.context_limit.is_none() {
        if let Some(kind) = ProviderKind::parse(&snapshot.provider) {
            usage.context_limit = Some(default_context_limit(kind, snapshot.model.as_deref()));
        }
    }
    if usage.cost_usd.is_none() && usage.effective_total_tokens() > 0 {
        if let Some(kind) = ProviderKind::parse(&snapshot.provider) {
            usage.cost_usd = estimate_cost_usd(
                kind,
                snapshot.model.as_deref(),
                usage.input_tokens,
                usage.cached_input_tokens,
                usage.output_tokens,
                usage.effective_total_tokens(),
            );
            usage.cost_estimated = true;
        }
    }
    snapshot.usage = usage;
    Ok(Some(snapshot))
}

fn load_thread_usage(conn: &Connection, id: &str) -> Result<ThreadUsage, String> {
    let row = conn
        .query_row(
            "SELECT input_tokens, cached_input_tokens, output_tokens, reasoning_tokens,
                    total_tokens, context_limit, cost_usd, cost_estimated, cost_currency,
                    turns, updated_at
             FROM thread_usage WHERE thread_id = ?1",
            params![id],
            |row| {
                Ok(ThreadUsage {
                    input_tokens: row.get::<_, i64>(0)?.max(0) as u64,
                    cached_input_tokens: row.get::<_, i64>(1)?.max(0) as u64,
                    output_tokens: row.get::<_, i64>(2)?.max(0) as u64,
                    reasoning_tokens: row.get::<_, i64>(3)?.max(0) as u64,
                    total_tokens: row.get::<_, i64>(4)?.max(0) as u64,
                    context_limit: row.get::<_, Option<i64>>(5)?.map(|v| v.max(0) as u64),
                    cost_usd: row.get(6)?,
                    cost_estimated: row.get::<_, i64>(7)? != 0,
                    cost_currency: row.get(8)?,
                    turns: row.get::<_, i64>(9)?.max(0) as u64,
                    updated_at: row.get::<_, Option<i64>>(10)?.map(|v| v.max(0) as u64),
                })
            },
        )
        .optional()
        .map_err(|err| err.to_string())?;
    Ok(row.unwrap_or_else(|| ThreadUsage {
        cost_currency: "USD".to_string(),
        ..ThreadUsage::default()
    }))
}

fn load_messages(conn: &Connection, id: &str) -> Result<Vec<StoredMessage>, String> {
    let mut stmt = conn
        .prepare("SELECT role, body FROM messages WHERE thread_id = ?1 ORDER BY id")
        .map_err(|err| err.to_string())?;
    let rows = stmt
        .query_map(params![id], |row| {
            Ok(StoredMessage {
                role: row.get(0)?,
                body: row.get(1)?,
            })
        })
        .map_err(|err| err.to_string())?;
    let mut messages = Vec::new();
    for row in rows {
        messages.push(row.map_err(|err| err.to_string())?);
    }
    Ok(messages)
}
