use serde_json::{json, Value};
use std::env;
use std::fs::OpenOptions;
use std::io::{self, BufRead, Write};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

fn main() {
    log_argv();
    let args: Vec<String> = env::args().skip(1).collect();
    let kind = if args.iter().any(|arg| arg == "--stdio") {
        "zcode"
    } else if args == ["app-server".to_string()] {
        "codex"
    } else {
        "acp"
    };
    let stdin = io::stdin();
    let mut lines = stdin.lock().lines();
    match kind {
        "codex" => serve_codex(&mut lines),
        "zcode" => serve_zcode(&mut lines),
        _ => serve_acp(&mut lines),
    }
}

fn serve_acp(lines: &mut impl Iterator<Item = io::Result<String>>) {
    let mut session_count = 0u32;
    let mut prompt_count = 0u32;
    let fail_after = env_u32("NIUBIA_FAIL_NEW_AFTER");
    let fail_prompt_after = env_u32("NIUBIA_FAIL_PROMPT_AFTER");
    while let Some(msg) = read_json(lines) {
        let method = msg["method"].as_str().unwrap_or("");
        let id = msg.get("id").cloned();
        match method {
            "initialize" => send(&ok(id, json!({"protocolVersion": 2}), true)),
            "session/new" | "session/resume" => {
                session_count += 1;
                if fail_after.is_some_and(|limit| session_count > limit) {
                    send(&err(id, "session new failed", true));
                } else {
                    send(&ok(
                        id,
                        json!({"sessionId": format!("sess-{session_count}")}),
                        true,
                    ));
                }
            }
            "session/prompt" => {
                prompt_count += 1;
                if fail_prompt_after.is_some_and(|limit| prompt_count > limit) {
                    send(&err(id, "prompt failed", true));
                    continue;
                }
                let text = text_from(&msg["params"]["prompt"]);
                if text.contains("PLEASE_APPROVE") {
                    let option = format!("opt-{}", std::process::id());
                    send(&json!({
                        "jsonrpc": "2.0",
                        "id": 9177,
                        "method": "session/request_permission",
                        "params": {
                            "sessionId": msg["params"]["sessionId"],
                            "options": [{
                                "optionId": option,
                                "name": "Allow once",
                                "kind": "allow_once"
                            }]
                        }
                    }));
                    while let Some(next) = read_json(lines) {
                        if id_is(&next, 9177) && next.get("method").is_none() {
                            break;
                        }
                    }
                }
                if text.contains("STALL") {
                    wait_release();
                }
                for part in ["aa", "bb", "cc", &format!("echo:{text}")] {
                    send(&json!({
                        "jsonrpc": "2.0",
                        "method": "session/update",
                        "params": {
                            "update": {
                                "sessionUpdate": "agent_message_chunk",
                                "content": {"type": "text", "text": part}
                            }
                        }
                    }));
                }
                send(&ok(id, json!({"stopReason": "end_turn"}), true));
            }
            "session/set_config_option" => send(&ok(id, json!({"ok": true}), true)),
            "session/cancel" => {}
            _ => {
                if id.is_some() {
                    send(&ok(id, json!({}), true));
                }
            }
        }
    }
}

fn serve_codex(lines: &mut impl Iterator<Item = io::Result<String>>) {
    let mut threads = 0u32;
    while let Some(msg) = read_json(lines) {
        let method = msg["method"].as_str().unwrap_or("");
        let id = msg.get("id").cloned();
        match method {
            "initialize" => send(&ok(id, json!({"userAgent": "niubia-fake"}), false)),
            "thread/start" | "thread/resume" => {
                threads += 1;
                let thread_id = format!("thr-{threads}");
                send(&ok(id, json!({"thread": {"id": thread_id}}), false));
            }
            "turn/start" => {
                let text = text_from(&msg["params"]["input"]);
                let thread_id = msg["params"]["threadId"].as_str().unwrap_or("thr-1");
                if text.contains("PLEASE_APPROVE") {
                    let option = format!("opt-{}", std::process::id());
                    send(&json!({
                        "id": 9177,
                        "method": "item/commandExecution/requestApproval",
                        "params": {
                            "threadId": thread_id,
                            "options": [{"optionId": option, "name": "Allow once"}]
                        }
                    }));
                    while let Some(next) = read_json(lines) {
                        if id_is(&next, 9177) && next.get("method").is_none() {
                            break;
                        }
                    }
                }
                if text.contains("STALL") {
                    wait_release();
                }
                for part in ["aa", "bb", "cc", &format!("echo:{text}")] {
                    send(&json!({
                        "method": "item/agentMessage/delta",
                        "params": {"threadId": thread_id, "delta": part}
                    }));
                }
                send(&json!({
                    "method": "turn/completed",
                    "params": {"threadId": thread_id, "turn": {"id": "turn-1"}}
                }));
                send(&ok(id, json!({"turn": {"id": "turn-1"}}), false));
            }
            "thread/revert" => {
                if env::var("NIUBIA_REVERT_FAIL").ok().as_deref() == Some("1") {
                    send(&err(id, "revert failed", false));
                } else {
                    send(&ok(id, json!({"ok": true}), false));
                }
            }
            _ => {
                if id.is_some() {
                    send(&ok(id, json!({}), false));
                }
            }
        }
    }
}

fn serve_zcode(lines: &mut impl Iterator<Item = io::Result<String>>) {
    let mut session_count = 0u32;
    let fail_after = env_u32("NIUBIA_FAIL_NEW_AFTER");
    while let Some(msg) = read_json(lines) {
        let method = msg["method"].as_str().unwrap_or("");
        let id = msg.get("id").cloned();
        match method {
            "session/create" | "session/resume" => {
                session_count += 1;
                if fail_after.is_some_and(|limit| session_count > limit) {
                    send(&err(id, "session new failed", false));
                } else {
                    send(&ok(
                        id,
                        json!({"sessionId": format!("z-{session_count}")}),
                        false,
                    ));
                }
            }
            "session/send" => {
                let text = text_from(&msg["params"]["content"]);
                if text.contains("PLEASE_APPROVE") {
                    let option = format!("opt-{}", std::process::id());
                    send(&json!({
                        "id": 9177,
                        "method": "interaction/requestPermission",
                        "params": {
                            "sessionId": msg["params"]["sessionId"],
                            "options": [{"optionId": option, "name": "Allow once"}]
                        }
                    }));
                    while let Some(next) = read_json(lines) {
                        if id_is(&next, 9177) && next.get("method").is_none() {
                            break;
                        }
                    }
                }
                send(&ok(id, json!({"accepted": true}), false));
                if text.contains("STALL") {
                    wait_release();
                }
                for part in ["aa", "bb", "cc", &format!("echo:{text}")] {
                    send(&json!({
                        "method": "event",
                        "params": {"type": "message", "text": part}
                    }));
                }
                send(&json!({"method": "event", "params": {"type": "turn-complete"}}));
            }
            "session/stop" => {}
            _ => {
                if id.is_some() {
                    send(&ok(id, json!({}), false));
                }
            }
        }
    }
}

fn text_from(value: &Value) -> String {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

fn ok(id: Option<Value>, result: Value, acp: bool) -> Value {
    let mut value = json!({"id": id, "result": result});
    if acp {
        value["jsonrpc"] = json!("2.0");
    }
    value
}

fn err(id: Option<Value>, message: &str, acp: bool) -> Value {
    let mut value = json!({"id": id, "error": {"code": 1, "message": message}});
    if acp {
        value["jsonrpc"] = json!("2.0");
    }
    value
}

fn id_is(value: &Value, expected: i64) -> bool {
    match &value["id"] {
        Value::Number(number) => number.as_i64() == Some(expected),
        Value::String(text) => text == &expected.to_string(),
        _ => false,
    }
}

fn read_json(lines: &mut impl Iterator<Item = io::Result<String>>) -> Option<Value> {
    loop {
        let line = lines.next()?.ok()?;
        if line.trim().is_empty() {
            continue;
        }
        log_io("C", &line);
        if let Ok(value) = serde_json::from_str::<Value>(&line) {
            return Some(value);
        }
    }
}

fn send(value: &Value) {
    let line = serde_json::to_string(value).unwrap_or_else(|_| "{}".to_string());
    log_io("S", &line);
    let mut out = io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

fn wait_release() {
    let Ok(path) = env::var("NIUBIA_RELEASE") else {
        return;
    };
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        if Path::new(&path).exists() {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn env_u32(name: &str) -> Option<u32> {
    env::var(name).ok().and_then(|value| value.parse().ok())
}

fn log_argv() {
    let Ok(path) = env::var("NIUBIA_ARGV_LOG") else {
        return;
    };
    let args: Vec<String> = env::args().skip(1).collect();
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{}", serde_json::to_string(&args).unwrap_or_default());
        let _ = file.flush();
    }
}

fn log_io(direction: &str, line: &str) {
    let Ok(path) = env::var("NIUBIA_IO_LOG") else {
        return;
    };
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{direction} {line}");
        let _ = file.flush();
    }
}
