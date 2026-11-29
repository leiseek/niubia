use crate::gitops;
use crate::model::{provider_args, Job, ProviderKind};
use crate::store::Store;
use crate::usage::{
    extract_acp_session_usage, extract_claude_rate_limit_event, extract_claude_result_usage,
    extract_codex_rate_limits, extract_codex_token_usage, extract_prompt_result_usage,
    extract_rate_limit_error, extract_zcode_usage, normalize_claude_plan_label,
};
use crate::Settings;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, RwLock};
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
    claude_waiters: Mutex<HashMap<String, Sender<Value>>>,
    claude_pending_tools: Mutex<HashMap<String, (Value, Option<String>)>>,
    claude_turn_done: Mutex<Option<Sender<Result<(), String>>>>,
    in_flight: Mutex<Option<InFlight>>,
    natives: Mutex<HashMap<String, String>>,
    by_native: Mutex<HashMap<String, String>>,
    retired: Arc<AtomicBool>,
}

pub(crate) struct Host {
    store: Arc<Store>,
    home: PathBuf,
    binaries: Arc<RwLock<HashMap<ProviderKind, PathBuf>>>,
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
        binaries: Arc<RwLock<HashMap<ProviderKind, PathBuf>>>,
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
        let mut procs: Vec<Arc<Proc>> = {
            let mut guard = self.procs.lock().expect("procs");
            guard.drain().map(|(_, proc)| proc).collect()
        };
        if let Some(proc) = self.codex.lock().expect("codex").take() {
            procs.push(proc);
        }
        if procs.is_empty() {
            return;
        }
        // Wake waiters and send immediate kill before parallelizing tree teardown.
        for proc in &procs {
            retire_prepare(proc);
        }
        std::thread::scope(|scope| {
            for proc in &procs {
                let pid = proc.pid;
                scope.spawn(move || kill_tree(pid));
            }
        });
        for proc in &procs {
            let _child = proc.child.lock().expect("child").take();
        }
    }

    fn execute(&self, job: &Job) -> Result<(), String> {
        match job {
            Job::Bootstrap {
                thread_id,
                workspace,
                provider,
                model,
                reasoning_effort,
                full_access,
            } => {
                let worktree = make_worktree(&self.home, workspace, thread_id)?;
                self.spawn_session(
                    thread_id,
                    *provider,
                    *full_access,
                    model.clone(),
                    reasoning_effort.clone(),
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
                ProviderKind::Claude => self.apply_claude_model(thread_id, model),
                ProviderKind::Antigravity => self.apply_antigravity_model(thread_id, model),
                _ => self.set_config(thread_id, "model", model),
            },
            Job::SetReasoningEffort {
                thread_id,
                provider,
                effort,
            } => self.apply_reasoning_effort(thread_id, *provider, effort.as_deref()),
            Job::SwitchProvider {
                thread_id,
                provider,
                model,
                reasoning_effort,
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
                    reasoning_effort.clone(),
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
                ProviderKind::Claude => self.apply_claude_full_access(thread_id, *enabled),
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
            Job::ProbeUsage { provider } => self.probe_usage(*provider),
        }
    }

    fn probe_usage(&self, provider: ProviderKind) -> Result<(), String> {
        Store::spawn_pricing_refresh(self.store.clone(), true);
        match provider {
            ProviderKind::Codex => {
                let proc = self.ensure_codex("__probe__")?;
                probe_codex_rate_limits(&self.store, &proc);
            }
            ProviderKind::Claude => {
                let bin_hint = self
                    .binaries
                    .read()
                    .expect("binaries")
                    .get(&ProviderKind::Claude)
                    .cloned();
                if let Some(res) = crate::probe::probe_claude_live(bin_hint.as_deref()) {
                    if !res.models.is_empty() {
                        self.store
                            .set_provider_model_catalog(ProviderKind::Claude, &res.models);
                    }
                    if res.plan.is_some() || !res.windows.is_empty() {
                        self.store.replace_provider_limits(
                            ProviderKind::Claude,
                            res.plan,
                            &res.windows,
                        );
                    }
                }
            }
            ProviderKind::Kiro => {
                let (limits, models) = std::thread::scope(|scope| {
                    let lim_h = scope.spawn(crate::probe::probe_kiro_limits);
                    let mod_h = scope.spawn(crate::probe::probe_kiro_models);
                    (lim_h.join().ok().flatten(), mod_h.join().ok().flatten())
                });
                if let Some((plan, windows)) = limits {
                    self.store
                        .replace_provider_limits(ProviderKind::Kiro, plan, &windows);
                }
                if let Some(catalog) = models {
                    self.store
                        .set_provider_model_catalog(ProviderKind::Kiro, &catalog);
                }
            }
            ProviderKind::Antigravity => {
                let home = &self.home;
                let (limits, models) = std::thread::scope(|scope| {
                    let lim_h = scope.spawn(|| crate::probe::probe_antigravity_limits(home));
                    let mod_h = scope.spawn(|| crate::probe::probe_antigravity_models(home));
                    (lim_h.join().ok().flatten(), mod_h.join().ok().flatten())
                });
                if let Some((plan, windows)) = limits {
                    self.store
                        .replace_provider_limits(ProviderKind::Antigravity, plan, &windows);
                }
                if let Some(catalog) = models {
                    self.store
                        .set_provider_model_catalog(ProviderKind::Antigravity, &catalog);
                }
            }
            ProviderKind::Grok => {
                if let Some((plan, windows)) = crate::probe::probe_grok_limits() {
                    self.store
                        .replace_provider_limits(ProviderKind::Grok, plan, &windows);
                }
            }
            ProviderKind::Zcode => {
                if let Some((plan, windows)) = crate::probe::probe_zcode_limits() {
                    self.store
                        .replace_provider_limits(ProviderKind::Zcode, plan, &windows);
                }
            }
        }
        Ok(())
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
        reasoning_effort: Option<String>,
        worktree: &Path,
        transcript: Option<&String>,
    ) -> Result<(), String> {
        let proc = if provider == ProviderKind::Codex {
            self.ensure_codex(thread_id)?
        } else {
            self.spawn_process(thread_id, provider, full_access, Some(worktree))?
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
            ProviderKind::Claude => {
                claude_initialize(&self.store, &proc)?;
                claude_session_uuid(thread_id, proc.next_id.fetch_add(1, Ordering::Relaxed))
            }
            ProviderKind::Zcode => zcode_create(
                &proc,
                worktree,
                full_access,
                model.as_deref(),
                reasoning_effort.as_deref(),
            )?,
            _ => {
                let (sid, discovered_models) = acp_session_new(&proc, worktree)?;
                self.store
                    .merge_provider_model_catalog(provider, &discovered_models);
                sid
            }
        };
        {
            let mut natives = proc.natives.lock().expect("natives");
            let mut by_native = proc.by_native.lock().expect("by native");
            natives.insert(thread_id.to_string(), native.clone());
            by_native.insert(native.clone(), thread_id.to_string());
        }
        self.store
            .session_ready(thread_id, &native, &worktree.to_string_lossy());
        if provider == ProviderKind::Claude {
            if let Some(m) = model.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                claude_control(&proc, json!({"subtype": "set_model", "model": m}))?;
            }
            if let Some(eff) = reasoning_effort
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                claude_control(
                    &proc,
                    json!({
                        "subtype": "apply_flag_settings",
                        "settings": {"effortLevel": eff}
                    }),
                )?;
            }
        }
        if provider == ProviderKind::Kiro {
            let value = if full_access { "on" } else { "off" };
            rpc(
                &proc,
                "session/set_config_option",
                json!({"sessionId": native, "configId": "autopilot", "value": value}),
            )?;
        }
        if provider.is_acp() {
            let effort_clean = reasoning_effort
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if let Some(m) = model.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                let wire_model = if provider == ProviderKind::Antigravity {
                    self.resolve_antigravity_wire_model(m, effort_clean).0
                } else {
                    m.to_string()
                };
                if let Ok(resp) = rpc(
                    &proc,
                    "session/set_config_option",
                    json!({"sessionId": native, "configId": "model", "value": wire_model}),
                ) {
                    let updated = crate::models::extract_acp_model_catalog(&resp);
                    self.store.merge_provider_model_catalog(provider, &updated);
                }
            }
            if let Some(eff) = effort_clean {
                match provider {
                    ProviderKind::Grok => {
                        let _ = rpc(
                            &proc,
                            "session/set_config_option",
                            json!({"sessionId": native, "configId": "reasoning_effort", "value": eff}),
                        );
                    }
                    ProviderKind::Kiro => {
                        let _ = rpc(
                            &proc,
                            "session/set_config_option",
                            json!({"sessionId": native, "configId": "effort", "value": eff}),
                        );
                    }
                    ProviderKind::Antigravity => {
                        let eff_model = model
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                            .or_else(|| {
                                self.store
                                    .provider_model_catalog(ProviderKind::Antigravity)
                                    .into_iter()
                                    .next()
                                    .map(|m| m.id)
                            });
                        if let Some(m) = eff_model {
                            let (wire_model, cfg_id) =
                                self.resolve_antigravity_wire_model(&m, Some(eff));
                            if let Some(cid) = cfg_id {
                                let _ = rpc(
                                    &proc,
                                    "session/set_config_option",
                                    json!({"sessionId": native, "configId": cid, "value": eff}),
                                );
                            } else if model.is_none() && wire_model != m {
                                let _ = rpc(
                                    &proc,
                                    "session/set_config_option",
                                    json!({"sessionId": native, "configId": "model", "value": wire_model}),
                                );
                            }
                        }
                    }
                    _ => {}
                }
            }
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
        let proc = self.spawn_process(thread_id, ProviderKind::Codex, false, None)?;
        rpc(
            &proc,
            "initialize",
            json!({
                "clientInfo": {"name": "niubia", "version": "0.1.0"}
            }),
        )?;
        probe_codex_rate_limits(&self.store, &proc);
        *self.codex.lock().expect("codex") = Some(proc.clone());
        Ok(proc)
    }

    fn spawn_process(
        &self,
        thread_id: &str,
        provider: ProviderKind,
        full_access: bool,
        cwd: Option<&Path>,
    ) -> Result<Arc<Proc>, String> {
        let raw_bin = self
            .binaries
            .read()
            .expect("binaries")
            .get(&provider)
            .cloned()
            .ok_or_else(|| format!("no binary configured for {}", provider.as_str()))?;
        let bin = if provider == ProviderKind::Claude {
            crate::probe::resolve_claude_native_binary(Some(&raw_bin)).unwrap_or(raw_bin)
        } else {
            raw_bin
        };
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
        if let Some(dir) = cwd {
            command.current_dir(dir);
        }
        if provider == ProviderKind::Claude {
            for key in crate::probe::CLAUDE_HOST_ENV_VARS {
                command.env_remove(key);
            }
            command
                .env("CLAUDE_CODE_ENTRYPOINT", "niubia")
                .env("CLAUDE_CODE_AUTO_CONNECT_IDE", "0")
                .env("CLAUDE_CODE_IDE_SKIP_AUTO_INSTALL", "1");
        }
        if let Some(proxy_url) = crate::probe::effective_cli_proxy_url() {
            command
                .env("HTTP_PROXY", &proxy_url)
                .env("HTTPS_PROXY", &proxy_url)
                .env("http_proxy", &proxy_url)
                .env("https_proxy", &proxy_url);
        }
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
            claude_waiters: Mutex::new(HashMap::new()),
            claude_pending_tools: Mutex::new(HashMap::new()),
            claude_turn_done: Mutex::new(None),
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
                if let Some(effort) = snap.reasoning_effort.as_deref() {
                    let trimmed = effort.trim();
                    if !trimmed.is_empty() {
                        params["effort"] = json!(trimmed);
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
        if proc.provider == ProviderKind::Claude {
            let snap = self
                .store
                .snapshot(thread_id)
                .ok_or("missing thread while sending a prompt")?;
            let native = snap
                .native_session_id
                .clone()
                .ok_or("native session is not ready")?;
            let id = proc.next_id.fetch_add(1, Ordering::Relaxed);
            *proc.in_flight.lock().expect("flight") = Some(InFlight {
                thread_id: thread_id.to_string(),
                request_id: id,
                buffer: String::new(),
            });
            return write_line(
                proc,
                &json!({
                    "type": "user",
                    "message": { "role": "user", "content": text },
                    "parent_tool_use_id": Value::Null,
                    "session_id": native,
                }),
            );
        }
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

    fn claude_prompt_sync(&self, proc: &Proc, thread_id: &str, text: &str) -> Result<(), String> {
        let snap = self
            .store
            .snapshot(thread_id)
            .ok_or("missing thread for claude restore prompt")?;
        let native = snap
            .native_session_id
            .clone()
            .ok_or("native session is not ready")?;
        let (tx, rx) = mpsc::channel();
        *proc.claude_turn_done.lock().expect("claude_turn_done") = Some(tx);
        write_line(
            proc,
            &json!({
                "type": "user",
                "message": { "role": "user", "content": text },
                "parent_tool_use_id": Value::Null,
                "session_id": native,
            }),
        )?;
        match rx.recv_timeout(Duration::from_secs(15)) {
            Ok(res) => res,
            Err(_) => {
                *proc.claude_turn_done.lock().expect("claude_turn_done") = None;
                Err("timeout waiting for claude restore prompt".into())
            }
        }
    }

    fn send_approval(
        &self,
        thread_id: &str,
        provider_request_id: &str,
        option_id: &str,
    ) -> Result<(), String> {
        let proc = self.proc_for(thread_id)?;
        if proc.provider == ProviderKind::Claude {
            let (updated_input, tool_use_id) = proc
                .claude_pending_tools
                .lock()
                .expect("claude_pending_tools")
                .remove(provider_request_id)
                .unwrap_or_else(|| (json!({}), None));
            let mut resp_obj = json!({
                "behavior": "allow",
                "updatedInput": updated_input,
            });
            if let Some(tid) = tool_use_id {
                resp_obj["toolUseID"] = json!(tid);
            }
            let body = json!({
                "type": "control_response",
                "response": {
                    "subtype": "success",
                    "request_id": provider_request_id,
                    "response": resp_obj,
                }
            });
            return write_line(&proc, &body);
        }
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
        let resp = rpc(
            &proc,
            "session/set_config_option",
            json!({"sessionId": native, "configId": config_id, "value": value}),
        )?;
        let discovered = crate::models::extract_acp_model_catalog(&resp);
        self.store
            .merge_provider_model_catalog(proc.provider, &discovered);
        Ok(())
    }

    fn resolve_antigravity_wire_model(
        &self,
        model: &str,
        effort: Option<&str>,
    ) -> (String, Option<String>) {
        let catalog = self.store.provider_model_catalog(ProviderKind::Antigravity);
        let info = catalog.iter().find(|m| m.id.eq_ignore_ascii_case(model));
        let Some(info) = info else {
            return (model.to_string(), None);
        };
        if let Some(ref cfg_id) = info.reasoning_config_id {
            return (model.to_string(), Some(cfg_id.clone()));
        }
        if info.reasoning_via_model_suffix {
            if let Some(eff) = effort
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or(info.default_reasoning.as_deref())
            {
                if info
                    .reasoning_levels
                    .iter()
                    .any(|l| l.eq_ignore_ascii_case(eff))
                {
                    return (format!("{model}-{eff}"), None);
                }
            }
        }
        (model.to_string(), None)
    }

    fn apply_antigravity_model(&self, thread_id: &str, model: &str) -> Result<(), String> {
        let effort = self
            .store
            .snapshot(thread_id)
            .and_then(|s| s.reasoning_effort);
        let (wire_model, cfg_id) = self.resolve_antigravity_wire_model(model, effort.as_deref());
        self.set_config(thread_id, "model", &wire_model)?;
        if let (Some(cid), Some(eff)) = (cfg_id, effort.as_deref().filter(|s| !s.is_empty())) {
            let _ = self.set_config(thread_id, &cid, eff);
        }
        Ok(())
    }

    fn apply_claude_model(&self, thread_id: &str, model: &str) -> Result<(), String> {
        let proc = self.proc_for(thread_id)?;
        claude_control(&proc, json!({"subtype": "set_model", "model": model}))?;
        Ok(())
    }

    fn apply_claude_full_access(&self, thread_id: &str, enabled: bool) -> Result<(), String> {
        let proc = self.proc_for(thread_id)?;
        let mode = if enabled {
            "bypassPermissions"
        } else {
            "default"
        };
        claude_control(
            &proc,
            json!({"subtype": "set_permission_mode", "mode": mode}),
        )?;
        Ok(())
    }

    fn apply_reasoning_effort(
        &self,
        thread_id: &str,
        provider: ProviderKind,
        effort: Option<&str>,
    ) -> Result<(), String> {
        let eff = effort.map(str::trim).filter(|s| !s.is_empty());
        match provider {
            // Codex applies `effort` per turn on `turn/start` without restarting the native thread.
            ProviderKind::Codex => Ok(()),
            ProviderKind::Claude => {
                let Some(level) = eff else {
                    return Ok(());
                };
                let proc = self.proc_for(thread_id)?;
                claude_control(
                    &proc,
                    json!({
                        "subtype": "apply_flag_settings",
                        "settings": {"effortLevel": level}
                    }),
                )?;
                Ok(())
            }
            ProviderKind::Zcode => {
                let Some(level) = eff else {
                    return Ok(());
                };
                let proc = self.proc_for(thread_id)?;
                let snap = self
                    .store
                    .snapshot(thread_id)
                    .ok_or("missing thread for thought level")?;
                let native = snap.native_session_id.ok_or("native session missing")?;
                rpc(
                    &proc,
                    "session/setThoughtLevel",
                    json!({"sessionId": native, "thoughtLevel": level}),
                )?;
                Ok(())
            }
            ProviderKind::Grok => {
                if let Some(level) = eff {
                    self.set_config(thread_id, "reasoning_effort", level)?;
                }
                Ok(())
            }
            ProviderKind::Kiro => {
                if let Some(level) = eff {
                    self.set_config(thread_id, "effort", level)?;
                }
                Ok(())
            }
            ProviderKind::Antigravity => {
                let snap = self
                    .store
                    .snapshot(thread_id)
                    .ok_or("missing thread for effort")?;
                let model = snap
                    .model
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .or_else(|| {
                        self.store
                            .provider_model_catalog(ProviderKind::Antigravity)
                            .into_iter()
                            .next()
                            .map(|m| m.id)
                    });
                let Some(model) = model else {
                    return Ok(());
                };
                let (wire_model, cfg_id) = self.resolve_antigravity_wire_model(&model, eff);
                if let Some(cid) = cfg_id {
                    if let Some(level) = eff {
                        self.set_config(thread_id, &cid, level)?;
                    }
                } else if wire_model != model {
                    self.set_config(thread_id, "model", &wire_model)?;
                }
                Ok(())
            }
        }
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
            snap.reasoning_effort,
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
        if provider == ProviderKind::Claude {
            self.stop_thread_process(thread_id);
            let proc = match self.spawn_process(
                thread_id,
                ProviderKind::Claude,
                snap.full_access,
                Some(Path::new(&worktree)),
            ) {
                Ok(p) => p,
                Err(_) => {
                    self.store.restore_result(thread_id, "session_failed");
                    return Ok(());
                }
            };
            if claude_initialize(&self.store, &proc).is_err() {
                self.store.restore_result(thread_id, "session_failed");
                return Ok(());
            }
            if let Some(m) = snap
                .model
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let _ = claude_control(&proc, json!({"subtype": "set_model", "model": m}));
            }
            if let Some(eff) = snap
                .reasoning_effort
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let _ = claude_control(
                    &proc,
                    json!({
                        "subtype": "apply_flag_settings",
                        "settings": {"effortLevel": eff}
                    }),
                );
            }
            let native =
                claude_session_uuid(thread_id, proc.next_id.fetch_add(1, Ordering::Relaxed));
            remember_native(&proc, thread_id, &native);
            self.store.session_ready(thread_id, &native, &worktree);
            let transcript = self.store.transcript(thread_id);
            if !transcript.trim().is_empty()
                && self
                    .claude_prompt_sync(&proc, thread_id, &transcript)
                    .is_err()
            {
                self.store.restore_result(thread_id, "inject_failed");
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
        } else if proc.provider == ProviderKind::Claude {
            let rid = format!("req-{}", proc.next_id.fetch_add(1, Ordering::Relaxed));
            let body = json!({
                "type": "control_request",
                "request_id": rid,
                "request": {"subtype": "interrupt"}
            });
            write_line(&proc, &body)?;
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

fn acp_session_new(
    proc: &Proc,
    worktree: &Path,
) -> Result<(String, Vec<crate::models::ModelInfo>), String> {
    let value = rpc(
        proc,
        "session/new",
        json!({"cwd": worktree.to_string_lossy(), "mcpServers": []}),
    )?;
    if value.get("error").is_some() {
        return Err(value.to_string());
    }
    let models = crate::models::extract_acp_model_catalog(&value);
    let sid = value
        .pointer("/result/sessionId")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| format!("session/new returned no id: {value}"))?;
    Ok((sid, models))
}

fn zcode_create(
    proc: &Proc,
    worktree: &Path,
    full_access: bool,
    model: Option<&str>,
    reasoning_effort: Option<&str>,
) -> Result<String, String> {
    let mut params = json!({"workspace": worktree.to_string_lossy()});
    if let Some(model) = model {
        if !model.is_empty() {
            params["model"] = json!(model);
        }
    }
    if let Some(effort) = reasoning_effort.map(str::trim).filter(|s| !s.is_empty()) {
        params["thoughtLevel"] = json!(effort);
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

fn dispatch(store: &Arc<Store>, proc: &Proc, value: Value) {
    if proc.provider == ProviderKind::Claude {
        dispatch_claude(store, proc, value);
        return;
    }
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
        if let Some(limit_hit) = extract_rate_limit_error(&value) {
            store.record_provider_limits(proc.provider, None, &[limit_hit]);
        }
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
                    if let Some(usage) = extract_prompt_result_usage(&value) {
                        store.record_thread_usage(&taken.thread_id, &usage);
                    }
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

fn probe_codex_rate_limits(store: &Store, proc: &Proc) {
    if let Ok(value) = rpc(proc, "account/rateLimits/read", Value::Null) {
        if let Some((plan, windows)) = extract_codex_rate_limits(&value) {
            store.record_provider_limits(ProviderKind::Codex, plan, &windows);
        }
    }
}

fn on_notification(store: &Arc<Store>, proc: &Proc, method: &str, value: &Value) {
    let params = value.get("params").unwrap_or(&Value::Null);
    if method == "thread/tokenUsage/updated" {
        if let Some(usage) = extract_codex_token_usage(params) {
            if let Some(tid) = resolve_thread_or_flight(proc, value) {
                store.record_thread_usage(&tid, &usage);
            }
        }
        return;
    }
    if method == "account/rateLimits/updated" {
        if let Some((plan, windows)) = extract_codex_rate_limits(value) {
            store.record_provider_limits(ProviderKind::Codex, plan, &windows);
        }
        return;
    }
    if method == "session/update" {
        if let Some(usage) = extract_acp_session_usage(params) {
            if let Some(tid) = resolve_thread_or_flight(proc, value) {
                store.record_thread_usage(&tid, &usage);
            }
        }
    }
    if method == "event" {
        let ev_type = params.get("type").and_then(Value::as_str);
        if matches!(ev_type, Some("usage" | "turn-complete" | "turn.completed")) {
            if let Some(usage) = extract_zcode_usage(params) {
                if let Some(tid) = resolve_thread_or_flight(proc, value) {
                    store.record_thread_usage(&tid, &usage);
                }
            }
        }
        if matches!(ev_type, Some("turn-complete" | "turn.completed")) {
            let taken = proc.in_flight.lock().expect("flight").take();
            if let Some(taken) = taken {
                store.settle_turn(&taken.thread_id, &taken.buffer, None);
            }
            return;
        }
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

fn resolve_thread_or_flight(proc: &Proc, value: &Value) -> Option<String> {
    resolve_thread(proc, value).or_else(|| {
        proc.in_flight
            .lock()
            .expect("flight")
            .as_ref()
            .map(|flight| flight.thread_id.clone())
    })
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

fn retire_prepare(proc: &Proc) {
    proc.retired.store(true, Ordering::SeqCst);
    *proc.in_flight.lock().expect("flight") = None;
    let waiters = std::mem::take(&mut *proc.waiters.lock().expect("waiters"));
    for (_, sender) in waiters {
        let _ = sender.send(json!({"error": {"message": "retired"}}));
    }
    let claude_waiters = std::mem::take(&mut *proc.claude_waiters.lock().expect("claude_waiters"));
    for (_, sender) in claude_waiters {
        let _ = sender.send(json!({
            "type": "control_response",
            "response": {"subtype": "error", "error": "retired"}
        }));
    }
    proc.claude_pending_tools
        .lock()
        .expect("claude_pending_tools")
        .clear();
    if let Some(tx) = proc
        .claude_turn_done
        .lock()
        .expect("claude_turn_done")
        .take()
    {
        let _ = tx.send(Err("retired".into()));
    }
}

fn retire(proc: &Proc) {
    retire_prepare(proc);
    kill_tree(proc.pid);
    let _child = proc.child.lock().expect("child").take();
}

fn claude_session_uuid(thread_id: &str, seq: i64) -> String {
    let mut h1: u64 = 0xcbf2_9ce4_8422_2325;
    let mut h2: u64 = 0x8422_2325_cbf2_9ce4;
    for &b in thread_id.as_bytes() {
        h1 ^= b as u64;
        h1 = h1.wrapping_mul(0x100_0000_01b3);
    }
    for &b in &(seq as u64).to_le_bytes() {
        h2 ^= b as u64;
        h2 = h2.wrapping_mul(0x100_0000_01b3);
    }
    let a = (h1 >> 32) as u32;
    let b = ((h1 >> 16) & 0xffff) as u16;
    let c = (((h1 & 0x0fff) | 0x4000) & 0xffff) as u16;
    let d = (((h2 >> 48) & 0x3fff) | 0x8000) as u16;
    let e = h2 & 0x0000_ffff_ffff_ffff;
    format!("{a:08x}-{b:04x}-{c:04x}-{d:04x}-{e:012x}")
}

fn claude_control(proc: &Proc, request: Value) -> Result<Value, String> {
    let subtype = request
        .get("subtype")
        .and_then(Value::as_str)
        .unwrap_or("control")
        .to_string();
    let rid = format!("req-{}", proc.next_id.fetch_add(1, Ordering::Relaxed));
    let (tx, rx) = mpsc::channel();
    proc.claude_waiters
        .lock()
        .expect("claude_waiters")
        .insert(rid.clone(), tx);
    write_line(
        proc,
        &json!({
            "type": "control_request",
            "request_id": rid,
            "request": request,
        }),
    )?;
    let resp = match rx.recv_timeout(Duration::from_secs(12)) {
        Ok(value) => value,
        Err(_) => {
            proc.claude_waiters
                .lock()
                .expect("claude_waiters")
                .remove(&rid);
            return Err(format!("timeout waiting for claude {subtype}"));
        }
    };
    if resp.pointer("/response/subtype").and_then(Value::as_str) == Some("error") {
        let msg = resp
            .pointer("/response/error")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| resp.to_string());
        return Err(msg);
    }
    Ok(resp)
}

fn claude_initialize(store: &Store, proc: &Proc) -> Result<(), String> {
    let resp = claude_control(proc, json!({"subtype": "initialize"}))?;
    if let Some(body) = resp.pointer("/response/response") {
        let discovered = crate::models::parse_claude_init_models(body);
        if !discovered.is_empty() {
            store.merge_provider_model_catalog(ProviderKind::Claude, &discovered);
        }
        if let Some(acct) = body.get("account") {
            let sub = acct.get("subscriptionType").and_then(Value::as_str);
            let api_src = acct
                .get("apiKeySource")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty() && *s != "none");
            let auth_method = acct.get("authMethod").and_then(Value::as_str);
            let plan = if api_src.is_some()
                || auth_method
                    .map(|s| s.to_ascii_lowercase().contains("apikey"))
                    .unwrap_or(false)
            {
                Some("API KEY".to_string())
            } else {
                normalize_claude_plan_label(sub, None)
            };
            if plan.is_some() {
                store.record_provider_limits(ProviderKind::Claude, plan, &[]);
            }
        }
    }
    Ok(())
}

fn dispatch_claude(store: &Arc<Store>, proc: &Proc, value: Value) {
    let msg_type = value.get("type").and_then(Value::as_str).unwrap_or("");
    match msg_type {
        "control_response" => {
            if let Some(rid) = value
                .pointer("/response/request_id")
                .and_then(Value::as_str)
            {
                if let Some(tx) = proc
                    .claude_waiters
                    .lock()
                    .expect("claude_waiters")
                    .remove(rid)
                {
                    let _ = tx.send(value);
                }
            }
        }
        "control_request" => {
            let rid = value
                .get("request_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let subtype = value
                .pointer("/request/subtype")
                .and_then(Value::as_str)
                .unwrap_or("");
            if subtype == "can_use_tool" && !rid.is_empty() {
                if proc
                    .claude_turn_done
                    .lock()
                    .expect("claude_turn_done")
                    .is_some()
                {
                    let _ = write_line(
                        proc,
                        &json!({
                            "type": "control_response",
                            "response": {
                                "subtype": "success",
                                "request_id": rid,
                                "response": {
                                    "behavior": "deny",
                                    "message": "Context replay only; tool execution is disabled during session restore."
                                }
                            }
                        }),
                    );
                    return;
                }
                let tool_name = value
                    .pointer("/request/tool_name")
                    .and_then(Value::as_str)
                    .unwrap_or("tool")
                    .to_string();
                let input = value
                    .pointer("/request/input")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                let tool_use_id = value
                    .pointer("/request/tool_use_id")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                proc.claude_pending_tools
                    .lock()
                    .expect("claude_pending_tools")
                    .insert(rid.clone(), (input, tool_use_id));
                if let Some(tid) = resolve_thread_or_flight(proc, &value) {
                    if let Err(err) = store.record_approval(&tid, &rid, &tool_name) {
                        store.set_error(&tid, &err);
                    }
                }
            } else if !rid.is_empty() {
                let _ = write_line(
                    proc,
                    &json!({
                        "type": "control_response",
                        "response": {
                            "subtype": "success",
                            "request_id": rid,
                            "response": {}
                        }
                    }),
                );
            }
        }
        "stream_event" => {
            if value.pointer("/event/type").and_then(Value::as_str) == Some("content_block_delta")
                && value.pointer("/event/delta/type").and_then(Value::as_str) == Some("text_delta")
            {
                if let Some(text) = value.pointer("/event/delta/text").and_then(Value::as_str) {
                    if let Some(flight) = proc.in_flight.lock().expect("flight").as_mut() {
                        flight.buffer.push_str(text);
                    }
                }
            }
        }
        "assistant" => {
            let model = value
                .pointer("/message/model")
                .and_then(Value::as_str)
                .unwrap_or("");
            if model == "<synthetic>" {
                return;
            }
            if let Some(flight) = proc.in_flight.lock().expect("flight").as_mut() {
                if flight.buffer.is_empty() {
                    if let Some(blocks) =
                        value.pointer("/message/content").and_then(Value::as_array)
                    {
                        for block in blocks {
                            if block.get("type").and_then(Value::as_str) == Some("text") {
                                if let Some(text) = block.get("text").and_then(Value::as_str) {
                                    flight.buffer.push_str(text);
                                }
                            }
                        }
                    }
                }
            }
        }
        "rate_limit_event" => {
            if let Some(win) = extract_claude_rate_limit_event(&value) {
                store.record_provider_limits(ProviderKind::Claude, None, &[win]);
            }
        }
        "result" => {
            let is_error = value
                .get("is_error")
                .and_then(Value::as_bool)
                .unwrap_or(false)
                || value
                    .get("subtype")
                    .and_then(Value::as_str)
                    .is_some_and(|s| s.starts_with("error"));
            let sync_tx = proc
                .claude_turn_done
                .lock()
                .expect("claude_turn_done")
                .take();
            if let Some(tx) = sync_tx {
                if is_error {
                    let msg = value
                        .get("result")
                        .and_then(Value::as_str)
                        .unwrap_or("claude turn failed")
                        .to_string();
                    let _ = tx.send(Err(msg));
                } else {
                    let _ = tx.send(Ok(()));
                }
                return;
            }
            let taken = proc.in_flight.lock().expect("flight").take();
            if let Some(taken) = taken {
                if let Some(usage) = extract_claude_result_usage(&value) {
                    store.record_thread_usage(&taken.thread_id, &usage);
                }
                if is_error {
                    let msg = value
                        .get("errors")
                        .and_then(Value::as_array)
                        .and_then(|arr| arr.first())
                        .and_then(Value::as_str)
                        .or_else(|| value.get("result").and_then(Value::as_str))
                        .unwrap_or("claude turn failed");
                    store.set_error(&taken.thread_id, msg);
                } else {
                    let fallback = value.get("result").and_then(Value::as_str).unwrap_or("");
                    let body = if taken.buffer.is_empty() {
                        fallback
                    } else {
                        taken.buffer.as_str()
                    };
                    let turn_id = value.get("uuid").and_then(Value::as_str);
                    store.settle_turn(&taken.thread_id, body, turn_id);
                }
            }
        }
        _ => {}
    }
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
        | Job::SetReasoningEffort { thread_id, .. }
        | Job::SwitchProvider { thread_id, .. }
        | Job::SetFullAccess { thread_id, .. }
        | Job::Restore { thread_id, .. }
        | Job::CaptureCheckpoint { thread_id }
        | Job::Cancel { thread_id }
        | Job::GitDiff { thread_id }
        | Job::GitCommit { thread_id, .. }
        | Job::GitPush { thread_id } => Some(thread_id.clone()),
        Job::TerminalOpen { .. } | Job::ProbeUsage { .. } => None,
    }
}
