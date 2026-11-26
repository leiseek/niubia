use crate::gitops;
use crate::model::{provider_args, Job, ProviderKind};
use crate::store::Store;
use crate::Settings;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

struct InFlight {
    thread_id: String,
    request_id: i64,
    buffer: String,
}

struct Proc {
    stdin: Mutex<ChildStdin>,
    child: Mutex<Option<Child>>,
    pid: u32,
    provider: ProviderKind,
    next_id: AtomicI64,
    waiters: Mutex<HashMap<i64, Sender<Value>>>,
    in_flight: Mutex<Option<InFlight>>,
    natives: Mutex<HashMap<String, String>>,
    by_native: Mutex<HashMap<String, String>>,
    retired: Arc<AtomicBool>,
}

pub(crate) struct Host {
    store: Arc<Store>,
    home: PathBuf,
    binaries: HashMap<ProviderKind, PathBuf>,
    settings: Settings,
    procs: Mutex<HashMap<String, Arc<Proc>>>,
    codex: Mutex<Option<Arc<Proc>>>,
}

pub(crate) fn run_worker(store: Arc<Store>, host: Arc<Host>) {
    while !store.stopped() {
        match store.claim_job() {
            Some((id, job)) => {
                if let Err(err) = host.execute(&job) {
                    if let Some(thread_id) = job_thread(&job) {
                        store.set_error(&thread_id, &err);
                    }
                }
                store.finish_job(id);
            }
            None => store.wait_for_job(Duration::from_millis(30)),
        }
    }
}

impl Host {
    pub(crate) fn new(
        store: Arc<Store>,
        home: PathBuf,
        binaries: HashMap<ProviderKind, PathBuf>,
        settings: Settings,
    ) -> Arc<Self> {
        Arc::new(Self {
            store,
            home,
            binaries,
            settings,
            procs: Mutex::new(HashMap::new()),
            codex: Mutex::new(None),
        })
    }

    pub(crate) fn retire_all(&self) {
        let procs: Vec<Arc<Proc>> = {
            let mut guard = self.procs.lock().expect("procs");
            guard.drain().map(|(_, proc)| proc).collect()
        };
        let codex = self.codex.lock().expect("codex").take();
        for proc in procs {
            retire(&proc);
        }
        if let Some(proc) = codex {
            retire(&proc);
        }
    }

    fn execute(&self, job: &Job) -> Result<(), String> {
        match job {
            Job::Bootstrap {
                thread_id,
                workspace,
                provider,
                model,
                full_access,
            } => {
                let worktree = make_worktree(&self.home, workspace, thread_id)?;
                self.spawn_session(
                    thread_id,
                    *provider,
                    *full_access,
                    model.clone(),
                    &worktree,
                    None,
                )
            }
            Job::StartTurn { thread_id, text } => self.send_prompt(thread_id, text),
            Job::AnswerApproval {
                thread_id,
                provider_request_id,
                option_id,
            } => self.send_approval(thread_id, provider_request_id, option_id),
            Job::SetModel {
                thread_id,
                provider,
                model,
                transcript,
            } => match provider {
                ProviderKind::Zcode => self.restart(thread_id, *provider, transcript),
                // Keep the app-server process and the native thread. The next turn/start
                // reads the model already stored on the thread.
                ProviderKind::Codex => Ok(()),
                _ => self.set_config(thread_id, "model", model),
            },
            Job::SwitchProvider {
                thread_id,
                provider,
                model,
                full_access,
                transcript,
            } => {
                self.stop_thread_process(thread_id);
                let worktree = self.worktree(thread_id)?;
                self.spawn_session(
                    thread_id,
                    *provider,
                    *full_access,
                    model.clone(),
                    Path::new(&worktree),
                    Some(transcript),
                )
            }
            Job::SetFullAccess {
                thread_id,
                provider,
                enabled,
                transcript,
            } => match provider {
                ProviderKind::Kiro => {
                    let value = if *enabled { "on" } else { "off" };
                    self.set_config(thread_id, "autopilot", value)
                }
                // Full access is the next turn/start's sandbox fields. The native thread stays.
                ProviderKind::Codex => Ok(()),
                _ => self.restart(thread_id, *provider, transcript),
            },
            Job::Restore {
                thread_id,
                provider,
                checkpoint_id: _,
            } => self.restore(thread_id, *provider),
            Job::CaptureCheckpoint { thread_id } => self.capture(thread_id),
            Job::Cancel { thread_id } => self.cancel(thread_id),
            Job::TerminalOpen { cwd } => self.terminal(cwd),
            Job::GitDiff { thread_id } => self.git_diff(thread_id),
            Job::GitCommit { thread_id, message } => self.git_commit(thread_id, message),
            Job::GitPush { thread_id } => self.git_push(thread_id),
        }
    }

    fn worktree(&self, thread_id: &str) -> Result<String, String> {
        self.store
            .snapshot(thread_id)
            .and_then(|snap| snap.worktree)
            .ok_or_else(|| "worktree is not ready".to_string())
    }

    fn spawn_session(
        &self,
        thread_id: &str,
        provider: ProviderKind,
        full_access: bool,
        model: Option<String>,
        worktree: &Path,
        transcript: Option<&String>,
    ) -> Result<(), String> {
        let proc = if provider == ProviderKind::Codex {
            self.ensure_codex(thread_id)?
        } else {
            self.spawn_process(thread_id, provider, full_access)?
        };
        if provider.is_acp() {
            rpc(
                &proc,
                "initialize",
                json!({
                    "protocolVersion": 2,
                    "clientInfo": {"name": "niubia", "version": "0.1.0"},
                    "_meta": {"clientType": "extension"}
                }),
            )?;
        }
        let native = match provider {
            ProviderKind::Codex => {
                codex_thread_start(&proc, worktree, full_access, model.as_deref())?
            }
            ProviderKind::Zcode => zcode_create(&proc, worktree, full_access, model.as_deref())?,
            _ => acp_session_new(&proc, worktree)?,
        };
        {
            let mut natives = proc.natives.lock().expect("natives");
            let mut by_native = proc.by_native.lock().expect("by native");
            natives.insert(thread_id.to_string(), native.clone());
            by_native.insert(native.clone(), thread_id.to_string());
        }
        self.store
            .session_ready(thread_id, &native, &worktree.to_string_lossy());
        if provider == ProviderKind::Kiro {
            let value = if full_access { "on" } else { "off" };
            rpc(
                &proc,
                "session/set_config_option",
                json!({"sessionId": native, "configId": "autopilot", "value": value}),
            )?;
        }
        if let Some(transcript) = transcript {
            if !transcript.trim().is_empty() {
                self.write_prompt(&proc, thread_id, transcript)?;
            }
        }
        Ok(())
    }

    fn ensure_codex(&self, thread_id: &str) -> Result<Arc<Proc>, String> {
        if let Some(proc) = self.codex.lock().expect("codex").clone() {
            return Ok(proc);
        }
        let proc = self.spawn_process(thread_id, ProviderKind::Codex, false)?;
        rpc(
            &proc,
            "initialize",
            json!({
                "clientInfo": {"name": "niubia", "version": "0.1.0"}
            }),
        )?;
        *self.codex.lock().expect("codex") = Some(proc.clone());
        Ok(proc)
    }

    fn spawn_process(
        &self,
        thread_id: &str,
        provider: ProviderKind,
        full_access: bool,
    ) -> Result<Arc<Proc>, String> {
        let bin = self
            .binaries
            .get(&provider)
            .cloned()
            .ok_or_else(|| format!("no binary configured for {}", provider.as_str()))?;
        let profile = self.home.join("profiles").join("antigravity");
        let _ = std::fs::create_dir_all(&profile);
        let args = provider_args(provider, full_access, &profile);
        self.store
            .record_launch(thread_id, provider, provider.command_name(), &args);
        let mut command = Command::new(&bin);
        command
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .env("NIUBIA_IO_LOG", self.home.join("io.log"))
            .env("NIUBIA_ARGV_LOG", self.home.join("argv.log"))
            .env("NIUBIA_RELEASE", self.home.join("release"));
        if self.settings.revert_fail {
            command.env("NIUBIA_REVERT_FAIL", "1");
        }
        if let Some(after) = self.settings.fail_new_after {
            command.env("NIUBIA_FAIL_NEW_AFTER", after.to_string());
        }
        if let Some(after) = self.settings.fail_prompt_after {
            command.env("NIUBIA_FAIL_PROMPT_AFTER", after.to_string());
        }
        if let Ok(file) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.home.join("fake-stderr.log"))
        {
            command.stderr(Stdio::from(file));
        } else {
            command.stderr(Stdio::null());
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        let mut child = command.spawn().map_err(|err| err.to_string())?;
        let stdin = child.stdin.take().ok_or("provider stdin missing")?;
        let stdout = child.stdout.take().ok_or("provider stdout missing")?;
        let proc = Arc::new(Proc {
            stdin: Mutex::new(stdin),
            pid: child.id(),
            child: Mutex::new(Some(child)),
            provider,
            next_id: AtomicI64::new(1),
            waiters: Mutex::new(HashMap::new()),
            in_flight: Mutex::new(None),
            natives: Mutex::new(HashMap::new()),
            by_native: Mutex::new(HashMap::new()),
            retired: Arc::new(AtomicBool::new(false)),
        });
        start_reader(self.store.clone(), proc.clone(), stdout);
        if provider != ProviderKind::Codex {
            self.procs
                .lock()
                .expect("procs")
                .insert(thread_id.to_string(), proc.clone());
        }
        Ok(proc)
    }

    fn proc_for(&self, thread_id: &str) -> Result<Arc<Proc>, String> {
        if let Some(proc) = self.procs.lock().expect("procs").get(thread_id).cloned() {
            return Ok(proc);
        }
        if let Some(proc) = self.codex.lock().expect("codex").clone() {
            if proc
                .natives
                .lock()
                .expect("natives")
                .contains_key(thread_id)
            {
                return Ok(proc);
            }
        }
        Err("provider process is not running".into())
    }

    fn stop_thread_process(&self, thread_id: &str) {
        if let Some(proc) = self.procs.lock().expect("procs").remove(thread_id) {
            retire(&proc);
        }
        if let Some(proc) = self.codex.lock().expect("codex").clone() {
            let native = proc.natives.lock().expect("natives").remove(thread_id);
            if let Some(native) = native {
                proc.by_native.lock().expect("by native").remove(&native);
            }
        }
    }

    fn send_prompt(&self, thread_id: &str, text: &str) -> Result<(), String> {
        let proc = self.proc_for(thread_id)?;
        self.write_prompt(&proc, thread_id, text)
    }

    fn prompt_request(
        &self,
        proc: &Proc,
        thread_id: &str,
        text: &str,
    ) -> Result<(&'static str, Value), String> {
        let snap = self
            .store
            .snapshot(thread_id)
            .ok_or("missing thread while sending a prompt")?;
        let native = snap
            .native_session_id
            .clone()
            .ok_or("native session is not ready")?;
        let (method, params) = match proc.provider {
            ProviderKind::Codex => {
                let mut params = json!({
                    "threadId": native,
                    "input": [{"type": "text", "text": text}]
                });
                if let Some(model) = snap.model.as_deref() {
                    if !model.is_empty() {
                        params["model"] = json!(model);
                    }
                }
                if snap.full_access {
                    params["approvalPolicy"] = json!("never");
                    params["sandboxPolicy"] = json!({"type": "dangerFullAccess"});
                }
                ("turn/start", params)
            }
            ProviderKind::Zcode => (
                "session/send",
                json!({
                    "sessionId": native,
                    "content": [{"type": "text", "text": text}]
                }),
            ),
            _ => (
                "session/prompt",
                json!({
                    "sessionId": native,
                    "prompt": [{"type": "text", "text": text}]
                }),
            ),
        };
        Ok((method, params))
    }

    fn write_prompt(&self, proc: &Proc, thread_id: &str, text: &str) -> Result<(), String> {
        let (method, params) = self.prompt_request(proc, thread_id, text)?;
        let id = proc.next_id.fetch_add(1, Ordering::Relaxed);
        *proc.in_flight.lock().expect("flight") = Some(InFlight {
            thread_id: thread_id.to_string(),
            request_id: id,
            buffer: String::new(),
        });
        write_request(proc, id, method, params)
    }

    fn prompt_sync(&self, proc: &Proc, thread_id: &str, text: &str) -> Result<Value, String> {
        let (method, params) = self.prompt_request(proc, thread_id, text)?;
        rpc(proc, method, params)
    }

    fn send_approval(
        &self,
        thread_id: &str,
        provider_request_id: &str,
        option_id: &str,
    ) -> Result<(), String> {
        let proc = self.proc_for(thread_id)?;
        let id_value = match provider_request_id.parse::<i64>() {
            Ok(id) => json!(id),
            Err(_) => json!(provider_request_id),
        };
        let body = match proc.provider {
            ProviderKind::Zcode => json!({
                "id": id_value,
                "result": {"optionId": option_id}
            }),
            ProviderKind::Codex => json!({
                "id": id_value,
                "result": {"decision": "accept", "optionId": option_id}
            }),
            _ => json!({
                "jsonrpc": "2.0",
                "id": id_value,
                "result": {"outcome": {"outcome": "selected", "optionId": option_id}}
            }),
        };
        write_line(&proc, &body)
    }

    fn set_config(&self, thread_id: &str, config_id: &str, value: &str) -> Result<(), String> {
        let proc = self.proc_for(thread_id)?;
        let snap = self
            .store
            .snapshot(thread_id)
            .ok_or("missing thread for config")?;
        let native = snap.native_session_id.ok_or("native session missing")?;
        rpc(
            &proc,
            "session/set_config_option",
            json!({"sessionId": native, "configId": config_id, "value": value}),
        )?;
        Ok(())
    }

    fn restart(
        &self,
        thread_id: &str,
        provider: ProviderKind,
        transcript: &str,
    ) -> Result<(), String> {
        let snap = self
            .store
            .snapshot(thread_id)
            .ok_or("missing thread to restart")?;
        let worktree = snap.worktree.ok_or("worktree missing")?;
        self.stop_thread_process(thread_id);
        self.spawn_session(
            thread_id,
            provider,
            snap.full_access,
            snap.model,
            Path::new(&worktree),
            Some(&transcript.to_string()),
        )
    }

    fn restore(&self, thread_id: &str, provider: ProviderKind) -> Result<(), String> {
        let snap = self.store.snapshot(thread_id).ok_or("missing thread")?;
        let commit = snap
            .checkpoint_commit
            .clone()
            .ok_or("checkpoint commit missing")?;
        let worktree = snap.worktree.clone().ok_or("worktree missing")?;
        if provider == ProviderKind::Zcode {
            self.store.restore_result(thread_id, "rejected");
            return Ok(());
        }
        if provider == ProviderKind::Codex {
            let proc = self.proc_for(thread_id)?;
            let native = snap
                .native_session_id
                .clone()
                .ok_or("native session missing")?;
            let turn = snap.last_turn_id.clone().unwrap_or_else(|| "turn-1".into());
            let value = rpc(
                &proc,
                "thread/revert",
                json!({"threadId": native, "beforeTurnId": turn}),
            )?;
            if value.get("error").is_some() {
                self.store.restore_result(thread_id, "revert_failed");
                return Ok(());
            }
            apply_tree(&worktree, thread_id, &commit)?;
            self.store.restore_result(thread_id, "restored");
            return Ok(());
        }
        let proc = self.proc_for(thread_id)?;
        let value = rpc(
            &proc,
            "session/new",
            json!({"cwd": worktree, "mcpServers": []}),
        )?;
        if value.get("error").is_some() {
            self.store.restore_result(thread_id, "session_failed");
            return Ok(());
        }
        let native = value
            .pointer("/result/sessionId")
            .and_then(Value::as_str)
            .unwrap_or("sess-restored")
            .to_string();
        remember_native(&proc, thread_id, &native);
        self.store.session_ready(thread_id, &native, &worktree);
        let transcript = self.store.transcript(thread_id);
        if !transcript.trim().is_empty() {
            let injected = self.prompt_sync(&proc, thread_id, &transcript)?;
            if injected.get("error").is_some() {
                self.store.restore_result(thread_id, "inject_failed");
                return Ok(());
            }
        }
        apply_tree(&worktree, thread_id, &commit)?;
        self.store.restore_result(thread_id, "restored");
        Ok(())
    }

    fn capture(&self, thread_id: &str) -> Result<(), String> {
        let snap = self.store.snapshot(thread_id).ok_or("missing thread")?;
        let worktree = snap.worktree.ok_or("worktree missing")?;
        let ordinal = self.store.next_ordinal(thread_id);
        let commit = gitops::capture(Path::new(&worktree), thread_id, ordinal)?;
        let can_rollback = snap.provider != "zcode" && snap.native_session_id.is_some();
        self.store
            .insert_checkpoint(thread_id, ordinal, &commit, can_rollback);
        Ok(())
    }

    fn cancel(&self, thread_id: &str) -> Result<(), String> {
        let proc = self.proc_for(thread_id)?;
        let snap = self.store.snapshot(thread_id).ok_or("missing thread")?;
        let Some(native) = snap.native_session_id else {
            return Ok(());
        };
        if proc.provider.is_acp() {
            let mut body = json!({
                "method": "session/cancel",
                "params": {"sessionId": native, "_meta": {"cancelTrigger": "ctrl_c"}}
            });
            body["jsonrpc"] = json!("2.0");
            write_line(&proc, &body)?;
        } else if proc.provider == ProviderKind::Codex {
            let _ = rpc(
                &proc,
                "turn/interrupt",
                json!({"threadId": native, "turnId": snap.last_turn_id.unwrap_or_else(|| "turn-1".into())}),
            );
        } else {
            let body = json!({"method": "session/stop", "params": {"sessionId": native}});
            write_line(&proc, &body)?;
        }
        Ok(())
    }

    fn terminal(&self, cwd: &str) -> Result<(), String> {
        let mut command = Command::new("cmd.exe");
        command
            .args(["/C", "echo", "niubia-terminal"])
            .current_dir(cwd)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        let output = command.output().map_err(|err| err.to_string())?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).to_string());
        }
        let text = String::from_utf8_lossy(&output.stdout).to_string();
        self.store.set_kv("terminal", &text);
        Ok(())
    }

    fn git_diff(&self, thread_id: &str) -> Result<(), String> {
        let worktree = self.worktree(thread_id)?;
        match gitops::diff(Path::new(&worktree)) {
            Ok(text) => self.store.set_note(thread_id, &text),
            Err(err) => self
                .store
                .set_note(thread_id, &format!("diff error: {err}")),
        }
        Ok(())
    }

    fn git_commit(&self, thread_id: &str, message: &str) -> Result<(), String> {
        let worktree = self.worktree(thread_id)?;
        match gitops::commit_all(Path::new(&worktree), message) {
            Ok(()) => self.store.set_note(thread_id, "commit ok"),
            Err(err) => self
                .store
                .set_note(thread_id, &format!("commit error: {err}")),
        }
        Ok(())
    }

    fn git_push(&self, thread_id: &str) -> Result<(), String> {
        let worktree = self.worktree(thread_id)?;
        match gitops::push_head(Path::new(&worktree)) {
            Ok(()) => self.store.set_note(thread_id, "push ok"),
            Err(err) => self
                .store
                .set_note(thread_id, &format!("push error: {err}")),
        }
        Ok(())
    }
}

fn make_worktree(home: &Path, workspace: &str, thread_id: &str) -> Result<PathBuf, String> {
    let dest = home.join("worktrees").join(thread_id);
    let short = thread_id.len().min(8);
    let branch = format!("niubia/{}", &thread_id[..short]);
    gitops::add_worktree(Path::new(workspace), &dest, &branch)?;
    Ok(dest)
}

fn remember_native(proc: &Proc, thread_id: &str, native: &str) {
    let mut natives = proc.natives.lock().expect("natives");
    let mut by_native = proc.by_native.lock().expect("by native");
    if let Some(old) = natives.insert(thread_id.to_string(), native.to_string()) {
        by_native.remove(&old);
    }
    by_native.insert(native.to_string(), thread_id.to_string());
}

fn apply_tree(worktree: &str, thread_id: &str, commit: &str) -> Result<(), String> {
    let path = Path::new(worktree);
    let head = gitops::head_commit(path)?;
    gitops::update_ref(path, &format!("refs/niubia/pre-restore/{thread_id}"), &head)?;
    gitops::read_tree(path, commit)
}

fn codex_thread_start(
    proc: &Proc,
    worktree: &Path,
    full_access: bool,
    model: Option<&str>,
) -> Result<String, String> {
    let mut params = json!({"cwd": worktree.to_string_lossy()});
    if let Some(model) = model {
        if !model.is_empty() {
            params["model"] = json!(model);
        }
    }
    if full_access {
        params["approvalPolicy"] = json!("never");
        params["sandbox"] = json!("danger-full-access");
    }
    let value = rpc(proc, "thread/start", params)?;
    if value.get("error").is_some() {
        return Err(value.to_string());
    }
    value
        .pointer("/result/thread/id")
        .or_else(|| value.pointer("/result/threadId"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| format!("thread/start returned no id: {value}"))
}

fn acp_session_new(proc: &Proc, worktree: &Path) -> Result<String, String> {
    let value = rpc(
        proc,
        "session/new",
        json!({"cwd": worktree.to_string_lossy(), "mcpServers": []}),
    )?;
    if value.get("error").is_some() {
        return Err(value.to_string());
    }
    value
        .pointer("/result/sessionId")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| format!("session/new returned no id: {value}"))
}

fn zcode_create(
    proc: &Proc,
    worktree: &Path,
    full_access: bool,
    model: Option<&str>,
) -> Result<String, String> {
    let mut params = json!({"workspace": worktree.to_string_lossy()});
    if let Some(model) = model {
        if !model.is_empty() {
            params["model"] = json!(model);
        }
    }
    if full_access {
        params["mode"] = json!("yolo");
    }
    let value = rpc(proc, "session/create", params)?;
    if value.get("error").is_some() {
        return Err(value.to_string());
    }
    value
        .pointer("/result/sessionId")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| format!("session/create returned no id: {value}"))
}

fn rpc(proc: &Proc, method: &str, params: Value) -> Result<Value, String> {
    let id = proc.next_id.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = mpsc::channel();
    proc.waiters.lock().expect("waiters").insert(id, tx);
    write_request(proc, id, method, params)?;
    match rx.recv_timeout(Duration::from_secs(8)) {
        Ok(value) => Ok(value),
        Err(_) => {
            proc.waiters.lock().expect("waiters").remove(&id);
            Err(format!("timeout waiting for {method}"))
        }
    }
}

fn write_request(proc: &Proc, id: i64, method: &str, params: Value) -> Result<(), String> {
    let mut body = json!({"id": id, "method": method, "params": params});
    if proc.provider.is_acp() {
        body["jsonrpc"] = json!("2.0");
    }
    write_line(proc, &body)
}

fn write_line(proc: &Proc, value: &Value) -> Result<(), String> {
    let line = serde_json::to_string(value).map_err(|err| err.to_string())?;
    let mut stdin = proc.stdin.lock().expect("stdin");
    writeln!(stdin, "{line}").map_err(|err| err.to_string())?;
    stdin.flush().map_err(|err| err.to_string())
}

fn start_reader(store: Arc<Store>, proc: Arc<Proc>, stdout: impl std::io::Read + Send + 'static) {
    thread::spawn(move || {
        let reader = BufReader::new(stdout);
        for line in reader.lines() {
            let Ok(line) = line else { break };
            if line.trim().is_empty() {
                continue;
            }
            let Ok(value) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            dispatch(&store, &proc, value);
        }
    });
}

fn dispatch(store: &Store, proc: &Proc, value: Value) {
    let method = value
        .get("method")
        .and_then(Value::as_str)
        .map(str::to_string);
    let id = value.get("id").and_then(Value::as_i64);
    if method.as_deref().is_some_and(|method| {
        method == "session/request_permission"
            || method == "interaction/requestPermission"
            || method.ends_with("requestApproval")
    }) {
        on_server_request(store, proc, &value);
        return;
    }
    if method.is_some() && id.is_some() {
        on_server_request(store, proc, &value);
        return;
    }
    if let Some(id) = id {
        if let Some(tx) = proc.waiters.lock().expect("waiters").remove(&id) {
            let _ = tx.send(value);
            return;
        }
        if proc.provider != ProviderKind::Zcode {
            let mut flight = proc.in_flight.lock().expect("flight");
            if flight.as_ref().map(|item| item.request_id) == Some(id) {
                let taken = flight.take();
                drop(flight);
                if let Some(taken) = taken {
                    let turn_id = value
                        .pointer("/result/turn/id")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    store.settle_turn(&taken.thread_id, &taken.buffer, turn_id.as_deref());
                }
            }
        }
        return;
    }
    if let Some(method) = method {
        on_notification(store, proc, &method, &value);
    }
}

fn on_server_request(store: &Store, proc: &Proc, value: &Value) {
    let method = value.get("method").and_then(Value::as_str).unwrap_or("");
    if !(method == "session/request_permission"
        || method == "interaction/requestPermission"
        || method.ends_with("requestApproval"))
    {
        return;
    }
    let thread_id = resolve_thread(proc, value).or_else(|| {
        proc.in_flight
            .lock()
            .expect("flight")
            .as_ref()
            .map(|flight| flight.thread_id.clone())
    });
    let Some(thread_id) = thread_id else {
        return;
    };
    let request_id = match &value["id"] {
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.clone(),
        _ => return,
    };
    let option_id = first_option_id(&value["params"]).unwrap_or_default();
    if let Err(err) = store.record_approval(&thread_id, &request_id, &option_id) {
        store.set_error(&thread_id, &err);
    }
}

fn on_notification(store: &Store, proc: &Proc, method: &str, value: &Value) {
    if method == "event"
        && value.pointer("/params/type").and_then(Value::as_str) == Some("turn-complete")
    {
        let taken = proc.in_flight.lock().expect("flight").take();
        if let Some(taken) = taken {
            store.settle_turn(&taken.thread_id, &taken.buffer, None);
        }
        return;
    }
    let chunk = if method == "session/update" {
        value
            .pointer("/params/update/content/text")
            .and_then(Value::as_str)
            .map(str::to_string)
    } else if method == "item/agentMessage/delta" {
        value
            .pointer("/params/delta")
            .and_then(Value::as_str)
            .map(str::to_string)
    } else if method == "event"
        && value.pointer("/params/type").and_then(Value::as_str) == Some("message")
    {
        value
            .pointer("/params/text")
            .and_then(Value::as_str)
            .map(str::to_string)
    } else {
        None
    };
    if let Some(chunk) = chunk {
        if let Some(flight) = proc.in_flight.lock().expect("flight").as_mut() {
            flight.buffer.push_str(&chunk);
        }
    }
}

fn resolve_thread(proc: &Proc, value: &Value) -> Option<String> {
    if let Some(native) = value.pointer("/params/threadId").and_then(Value::as_str) {
        if let Some(thread) = proc
            .by_native
            .lock()
            .expect("by native")
            .get(native)
            .cloned()
        {
            return Some(thread);
        }
    }
    if let Some(session) = value.pointer("/params/sessionId").and_then(Value::as_str) {
        let natives = proc.natives.lock().expect("natives");
        if let Some((thread, _)) = natives
            .iter()
            .find(|(_, native)| native.as_str() == session)
        {
            return Some(thread.clone());
        }
    }
    let natives = proc.natives.lock().expect("natives");
    if natives.len() == 1 {
        return natives.keys().next().cloned();
    }
    None
}

fn first_option_id(params: &Value) -> Option<String> {
    params
        .pointer("/options/0/optionId")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| {
            params
                .pointer("/options/0/id")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
}

fn retire(proc: &Proc) {
    proc.retired.store(true, Ordering::SeqCst);
    *proc.in_flight.lock().expect("flight") = None;
    let waiters = std::mem::take(&mut *proc.waiters.lock().expect("waiters"));
    for (_, sender) in waiters {
        let _ = sender.send(json!({"error": {"message": "retired"}}));
    }
    kill_tree(proc.pid);
    let _child = proc.child.lock().expect("child").take();
}

fn kill_tree(pid: u32) {
    let mut command = Command::new("taskkill");
    command.args(["/PID", &pid.to_string(), "/T", "/F"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let _ = command.output();
}

fn job_thread(job: &Job) -> Option<String> {
    match job {
        Job::Bootstrap { thread_id, .. }
        | Job::StartTurn { thread_id, .. }
        | Job::AnswerApproval { thread_id, .. }
        | Job::SetModel { thread_id, .. }
        | Job::SwitchProvider { thread_id, .. }
        | Job::SetFullAccess { thread_id, .. }
        | Job::Restore { thread_id, .. }
        | Job::CaptureCheckpoint { thread_id }
        | Job::Cancel { thread_id }
        | Job::GitDiff { thread_id }
        | Job::GitCommit { thread_id, .. }
        | Job::GitPush { thread_id } => Some(thread_id.clone()),
        Job::TerminalOpen { .. } => None,
    }
}
