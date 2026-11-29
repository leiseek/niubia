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
    let kind = if args.iter().any(|arg| arg == "--input-format") {
        "claude"
    } else if args.iter().any(|arg| arg == "--stdio") {
        "zcode"
    } else if args == ["app-server".to_string()] {
        "codex"
    } else {
        "acp"
    };
    let stdin = io::stdin();
    let mut lines = stdin.lock().lines();
    match kind {
        "claude" => serve_claude(&mut lines, &args),
        "codex" => serve_codex(&mut lines),
        "zcode" => serve_zcode(&mut lines),
        _ => serve_acp(&mut lines, &args),
    }
}

fn serve_claude(lines: &mut impl Iterator<Item = io::Result<String>>, args: &[String]) {
    let mut turns = 0u32;
    let mut bypass_permissions = args
        .windows(2)
        .any(|w| w[0] == "--permission-mode" && w[1] == "bypassPermissions");
    let fail_prompt_after = env_u32("NIUBIA_FAIL_PROMPT_AFTER");
    while let Some(msg) = read_json(lines) {
        let kind = msg.get("type").and_then(Value::as_str).unwrap_or("");
        match kind {
            "control_request" => {
                let rid = msg
                    .get("request_id")
                    .and_then(Value::as_str)
                    .unwrap_or("req-1");
                let subtype = msg
                    .pointer("/request/subtype")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if subtype == "set_permission_mode" {
                    bypass_permissions = msg.pointer("/request/mode").and_then(Value::as_str)
                        == Some("bypassPermissions");
                }
                let body = match subtype {
                    "initialize" => json!({
                        "commands": [],
                        "models": [
                            {
                                "value": "claude-opus-5-5",
                                "displayName": "Opus 5.5",
                                "supportsEffort": true,
                                "supportedEffortLevels": ["low", "medium", "high", "xhigh", "max"]
                            },
                            {
                                "value": "claude-sonnet-4-6",
                                "displayName": "Sonnet 4.6",
                                "supportsEffort": true,
                                "supportedEffortLevels": ["low", "medium", "high", "max"]
                            }
                        ],
                        "account": {
                            "subscriptionType": "max",
                            "authMethod": "claude.ai"
                        }
                    }),
                    "get_usage" => json!({
                        "subscription_type": "max",
                        "rate_limits": {
                            "five_hour": { "utilization": 18.0, "resets_at": "2026-12-01T12:00:00Z" },
                            "seven_day": { "utilization": 7.5, "resets_at": "2026-12-07T00:00:00Z" }
                        }
                    }),
                    _ => json!({}),
                };
                send(&json!({
                    "type": "control_response",
                    "response": {
                        "subtype": "success",
                        "request_id": rid,
                        "response": body
                    }
                }));
            }
            "user" => {
                turns += 1;
                let session_id = msg
                    .get("session_id")
                    .and_then(Value::as_str)
                    .unwrap_or("claude-sess-1");
                let text = msg
                    .pointer("/message/content")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if fail_prompt_after.is_some_and(|limit| turns > limit) {
                    send(&json!({
                        "type": "result",
                        "subtype": "error_during_execution",
                        "is_error": true,
                        "session_id": session_id,
                        "result": "claude prompt failed"
                    }));
                    continue;
                }
                if !bypass_permissions && wants_approval(text) {
                    send(&json!({
                        "type": "control_request",
                        "request_id": "perm-9177",
                        "request": {
                            "subtype": "can_use_tool",
                            "tool_name": "Bash",
                            "input": {"command": "echo hi"},
                            "tool_use_id": "toolu_01test"
                        }
                    }));
                    while let Some(next) = read_json(lines) {
                        if next.get("type").and_then(Value::as_str) == Some("control_response")
                            && next.pointer("/response/request_id").and_then(Value::as_str)
                                == Some("perm-9177")
                        {
                            break;
                        }
                    }
                }
                if text.contains("STALL") {
                    wait_release();
                }
                for part in ["aa", "bb", "cc", &format!("echo:{text}")] {
                    send(&json!({
                        "type": "stream_event",
                        "event": {
                            "type": "content_block_delta",
                            "delta": { "type": "text_delta", "text": part }
                        },
                        "session_id": session_id
                    }));
                }
                send(&json!({
                    "type": "rate_limit_event",
                    "rate_limit_info": {
                        "status": "allowed",
                        "resetsAt": 1893456000_u64,
                        "rateLimitType": "five_hour",
                        "utilization": 0.22
                    },
                    "session_id": session_id
                }));
                send(&json!({
                    "type": "result",
                    "subtype": "success",
                    "is_error": false,
                    "uuid": format!("turn-claude-{turns}"),
                    "session_id": session_id,
                    "result": format!("aabbcc echo:{text}"),
                    "total_cost_usd": 0.042,
                    "usage": {
                        "input_tokens": 1_200,
                        "cache_read_input_tokens": 8_000,
                        "cache_creation_input_tokens": 800,
                        "output_tokens": 1_500
                    },
                    "modelUsage": {
                        "claude-opus-4-6": { "contextWindow": 1_000_000 }
                    }
                }));
            }
            _ => {}
        }
    }
}

fn serve_acp(lines: &mut impl Iterator<Item = io::Result<String>>, args: &[String]) {
    let is_grok = args.iter().any(|arg| arg == "agent");
    let is_antigravity = args.iter().any(|arg| arg == "--gemini-dir");
    let mut session_count = 0u32;
    let mut prompt_count = 0u32;
    let mut cumulative_used = 0u64;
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
                let session_id = msg["params"]["sessionId"].as_str().unwrap_or("sess-1");
                if wants_approval(&text) {
                    let option = format!("opt-{}", std::process::id());
                    send(&json!({
                        "jsonrpc": "2.0",
                        "id": 9177,
                        "method": "session/request_permission",
                        "params": {
                            "sessionId": session_id,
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
                            "sessionId": session_id,
                            "update": {
                                "sessionUpdate": "agent_message_chunk",
                                "content": {"type": "text", "text": part}
                            }
                        }
                    }));
                }
                if is_grok {
                    cumulative_used += 14_500;
                    send(&json!({
                        "jsonrpc": "2.0",
                        "method": "session/update",
                        "params": {
                            "sessionId": session_id,
                            "update": {
                                "sessionUpdate": "turn_completed",
                                "usage": {
                                    "inputTokens": 12_000,
                                    "cachedReadTokens": 4_000,
                                    "outputTokens": 2_500,
                                    "reasoningTokens": 600,
                                    "costUsdTicks": 350_000_000
                                }
                            }
                        }
                    }));
                    send(&json!({
                        "jsonrpc": "2.0",
                        "method": "session/update",
                        "params": {
                            "sessionId": session_id,
                            "update": {
                                "sessionUpdate": "usage_update",
                                "used": cumulative_used,
                                "size": 256_000
                            }
                        }
                    }));
                } else {
                    cumulative_used += 18_400;
                    let window = if is_antigravity { 1_000_000 } else { 200_000 };
                    send(&json!({
                        "jsonrpc": "2.0",
                        "method": "session/update",
                        "params": {
                            "sessionId": session_id,
                            "update": {
                                "sessionUpdate": "usage_update",
                                "used": cumulative_used,
                                "size": window,
                                "cost": { "amount": 0.045, "currency": "USD" }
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
    let mut turns = 0u64;
    while let Some(msg) = read_json(lines) {
        let method = msg["method"].as_str().unwrap_or("");
        let id = msg.get("id").cloned();
        match method {
            "initialize" => send(&ok(id, json!({"userAgent": "niubia-fake"}), false)),
            "account/rateLimits/read" => send(&ok(
                id,
                json!({
                    "rateLimits": {
                        "limitId": "codex",
                        "planType": "pro",
                        "primary": { "usedPercent": 24.0, "windowDurationMins": 300, "resetsAt": 1893456000 },
                        "secondary": { "usedPercent": 11.0, "windowDurationMins": 10080, "resetsAt": 1893974400 }
                    }
                }),
                false,
            )),
            "thread/start" | "thread/resume" => {
                threads += 1;
                let thread_id = format!("thr-{threads}");
                send(&ok(id, json!({"thread": {"id": thread_id}}), false));
            }
            "turn/start" => {
                turns += 1;
                let text = text_from(&msg["params"]["input"]);
                let thread_id = msg["params"]["threadId"].as_str().unwrap_or("thr-1");
                if wants_approval(&text) {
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
                let input_toks = 22_000 * turns;
                let cached_toks = 9_500 * turns;
                let output_toks = 2_800 * turns;
                let reasoning_toks = 700 * turns;
                send(&json!({
                    "method": "thread/tokenUsage/updated",
                    "params": {
                        "threadId": thread_id,
                        "tokenUsage": {
                            "modelContextWindow": 258_400,
                            "total": {
                                "inputTokens": input_toks,
                                "cachedInputTokens": cached_toks,
                                "outputTokens": output_toks,
                                "reasoningOutputTokens": reasoning_toks,
                                "totalTokens": input_toks + output_toks
                            }
                        }
                    }
                }));
                send(&json!({
                    "method": "turn/completed",
                    "params": {"threadId": thread_id, "turn": {"id": format!("turn-{turns}")}}
                }));
                send(&ok(
                    id,
                    json!({"turn": {"id": format!("turn-{turns}")}}),
                    false,
                ));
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
                if wants_approval(&text) {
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
                send(&json!({
                    "method": "event",
                    "params": {
                        "type": "turn-complete",
                        "usage": {
                            "input_tokens": 9_600,
                            "output_tokens": 1_800,
                            "context_window": 128_000
                        }
                    }
                }));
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

fn wants_approval(text: &str) -> bool {
    !text.contains("\nassistant:") && text.contains("PLEASE_APPROVE")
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
