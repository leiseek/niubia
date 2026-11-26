use crate::gitops;
use crate::model::{
    bound_transcript, decide, Command, Decision, Facts, Job, ProviderKind, Receipt, StoredMessage,
    ThreadState,
};
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct ThreadSnapshot {
    pub id: String,
    pub provider: String,
    pub model: Option<String>,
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
    pub last_error: Option<String>,
    pub restore_result: Option<String>,
    pub note: Option<String>,
    pub last_turn_id: Option<String>,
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
    conn: Mutex<Connection>,
    wake_mu: Mutex<()>,
    wake: Condvar,
    stop: Mutex<bool>,
}

impl Store {
    pub(crate) fn open(home: &Path) -> Result<Arc<Self>, String> {
        let db_path = home.join("state.sqlite");
        let conn = Connection::open(&db_path).map_err(|err| err.to_string())?;
        conn.execute_batch(
            "
            PRAGMA journal_mode=WAL;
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
            ",
        )
        .map_err(|err| err.to_string())?;
        Ok(Arc::new(Self {
            conn: Mutex::new(conn),
            wake_mu: Mutex::new(()),
            wake: Condvar::new(),
            stop: Mutex::new(false),
        }))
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
            Command::CreateThread { provider, .. } | Command::SwitchProvider { provider, .. } => {
                Some(*provider)
            }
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
        self.notify();
    }

    pub(crate) fn record_approval(
        &self,
        thread_id: &str,
        request_id: &str,
        option_id: &str,
    ) -> Result<(), String> {
        let conn = self.conn.lock().expect("db");
        conn.execute(
            "INSERT INTO approvals(thread_id, request_id, option_id) VALUES (?1, ?2, ?3)
             ON CONFLICT(thread_id) DO UPDATE SET request_id = excluded.request_id, option_id = excluded.option_id",
            params![thread_id, request_id, option_id],
        )
        .map(|_| ())
        .map_err(|err| err.to_string())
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
    }

    pub(crate) fn restore_result(&self, thread_id: &str, result: &str) {
        let conn = self.conn.lock().expect("db");
        let _ = conn.execute(
            "UPDATE threads SET restore_result = ?2, phase = 'completed' WHERE id = ?1",
            params![thread_id, result],
        );
    }

    pub(crate) fn set_note(&self, thread_id: &str, note: &str) {
        let conn = self.conn.lock().expect("db");
        let _ = conn.execute(
            "UPDATE threads SET note = ?2 WHERE id = ?1",
            params![thread_id, note],
        );
    }

    pub(crate) fn set_error(&self, thread_id: &str, error: &str) {
        let conn = self.conn.lock().expect("db");
        let _ = conn.execute(
            "UPDATE threads SET last_error = ?2, phase = 'error' WHERE id = ?1",
            params![thread_id, error],
        );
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

    pub(crate) fn list_threads(&self) -> Vec<ThreadSnapshot> {
        let conn = self.conn.lock().expect("db");
        let mut stmt = match conn.prepare("SELECT id FROM threads ORDER BY rowid") {
            Ok(stmt) => stmt,
            Err(_) => return Vec::new(),
        };
        let ids = match stmt.query_map([], |row| row.get::<_, String>(0)) {
            Ok(rows) => rows.filter_map(Result::ok).collect::<Vec<_>>(),
            Err(_) => Vec::new(),
        };
        drop(stmt);
        ids.into_iter()
            .filter_map(|id| load_snapshot(&conn, &id).ok().flatten())
            .collect()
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
            full_access,
            ..
        } => {
            let thread_id = decision
                .receipt
                .thread_id
                .clone()
                .ok_or("create thread produced no id")?;
            tx.execute(
                "INSERT INTO threads(id, workspace, provider, model, full_access, phase, session_ready, can_rollback)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'bootstrapping', 0, 0)",
                params![
                    thread_id,
                    workspace_path,
                    provider.as_str(),
                    model,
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
        Command::SwitchProvider {
            thread_id,
            provider,
            model,
            ..
        } => {
            tx.execute(
                "UPDATE threads
                 SET provider = ?2,
                     model = ?3,
                     phase = 'bootstrapping',
                     session_ready = 0,
                     native_session_id = NULL,
                     can_rollback = 0
                 WHERE id = ?1",
                params![thread_id, provider.as_str(), model],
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
        | Command::GitPush { .. } => {}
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
                    checkpoint_commit, last_turn_id, note
             FROM threads WHERE id = ?1",
            params![id],
            |row| {
                Ok(ThreadSnapshot {
                    id: row.get(0)?,
                    workspace: row.get(1)?,
                    worktree: row.get(2)?,
                    provider: row.get(3)?,
                    model: row.get(4)?,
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
    Ok(Some(snapshot))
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
