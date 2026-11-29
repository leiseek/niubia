use crate::models::{parse_antigravity_available_models, parse_kiro_available_models, ModelInfo};
use crate::usage::RateLimitWindow;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, RwLock};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProxyMode {
    #[default]
    Auto,
    Custom,
    Direct,
    Offline,
}

impl ProxyMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Custom => "custom",
            Self::Direct => "direct",
            Self::Offline => "offline",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "custom" => Self::Custom,
            "direct" => Self::Direct,
            "offline" => Self::Offline,
            _ => Self::Auto,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NetworkConfig {
    pub mode: ProxyMode,
    pub custom_proxy: String,
    pub inject_cli_proxy: bool,
}

fn network_config_lock() -> &'static RwLock<NetworkConfig> {
    static CONFIG: OnceLock<RwLock<NetworkConfig>> = OnceLock::new();
    CONFIG.get_or_init(|| RwLock::new(NetworkConfig::default()))
}

pub fn network_config() -> NetworkConfig {
    network_config_lock()
        .read()
        .map(|g| g.clone())
        .unwrap_or_default()
}

pub fn set_network_config(cfg: NetworkConfig) {
    if let Ok(mut guard) = network_config_lock().write() {
        *guard = cfg;
    }
    #[cfg(windows)]
    if let Ok(mut guard) = cached_fallback_proxy().lock() {
        *guard = None;
    }
}

pub(crate) fn is_offline() -> bool {
    if std::env::var("NIUBIA_DISABLE_NETWORK_PROBE")
        .ok()
        .as_deref()
        == Some("1")
    {
        return true;
    }
    network_config().mode == ProxyMode::Offline
}

pub(crate) fn effective_cli_proxy_url() -> Option<String> {
    let cfg = network_config();
    if !cfg.inject_cli_proxy {
        return None;
    }
    match cfg.mode {
        ProxyMode::Direct | ProxyMode::Offline => None,
        ProxyMode::Custom => {
            let host_port = normalize_winhttp_proxy(&cfg.custom_proxy)?;
            Some(format!("http://{host_port}"))
        }
        ProxyMode::Auto => {
            if let Some(hp) = env_http_proxy() {
                return Some(format!("http://{hp}"));
            }
            #[cfg(windows)]
            if let Some(hp) = detect_local_registry_proxy() {
                return Some(format!("http://{hp}"));
            }
            None
        }
    }
}

const ANTIGRAVITY_DAILY_HOST: &str = "daily-cloudcode-pa.googleapis.com";
const ANTIGRAVITY_PROD_HOST: &str = "cloudcode-pa.googleapis.com";
const ANTIGRAVITY_UA: &str =
    "antigravity/hub/2.24.0 (aidev_client; os_type=win32; arch=x64; cl=963137146)";
const GROK_BILLING_HOST: &str = "cli-chat-proxy.grok.com";
const GROK_BILLING_PATH: &str = "/v1/billing?format=credits";
const BIGMODEL_QUOTA_HOST: &str = "open.bigmodel.cn";
const ZAI_QUOTA_HOST: &str = "api.z.ai";
const ZCODE_QUOTA_PATH: &str = "/api/monitor/usage/quota/limit";

const SUMMARY_5H_MINS: u64 = 5 * 60;
const SUMMARY_WEEKLY_MINS: u64 = 7 * 24 * 60;
const SUMMARY_MONTHLY_MINS: u64 = 30 * 24 * 60;

pub fn probe_antigravity_limits(home: &Path) -> Option<(Option<String>, Vec<RateLimitWindow>)> {
    if is_offline() {
        return None;
    }
    let (access_token, mut project_id, cred_tier) = load_antigravity_access_token(home)?;
    let initial_body = match project_id {
        Some(ref proj) if !proj.is_empty() => json!({ "project": proj }).to_string(),
        _ => "{}".to_string(),
    };
    let mut load_payload = json!({
        "metadata": {
            "ideType": "ANTIGRAVITY",
            "platform": "WINDOWS_AMD64",
            "pluginType": "GEMINI",
        }
    });
    if let Some(ref proj) = project_id.as_ref().filter(|s| !s.is_empty()) {
        load_payload["cloudaicompanionProject"] = Value::String((*proj).clone());
    }
    let load_body = load_payload.to_string();

    let auth = format!("Bearer {access_token}");
    let headers = [
        ("Authorization", auth.as_str()),
        ("User-Agent", ANTIGRAVITY_UA),
        ("Content-Type", "application/json"),
    ];
    let endpoints = [ANTIGRAVITY_DAILY_HOST, ANTIGRAVITY_PROD_HOST];

    // Query `loadCodeAssist` (for Plus/Pro/Ultra membership tier + project ID) in parallel
    // with `retrieveUserQuotaSummary` (for 5h & weekly buckets) so latency stays bounded.
    let (load_results, summary_results, any_http_reply) = std::thread::scope(|scope| {
        let load_handle = scope.spawn(|| {
            probe_hosts_parallel(
                &endpoints,
                "/v1internal:loadCodeAssist",
                &headers,
                &load_body,
            )
        });
        let summary_handle = scope.spawn(|| {
            probe_hosts_parallel(
                &endpoints,
                "/v1internal:retrieveUserQuotaSummary",
                &headers,
                &initial_body,
            )
        });
        let (l_vals, l_replied) = load_handle.join().unwrap_or_else(|_| (Vec::new(), false));
        let (s_vals, s_replied) = summary_handle
            .join()
            .unwrap_or_else(|_| (Vec::new(), false));
        (l_vals, s_vals, l_replied || s_replied)
    });

    let mut plan: Option<String> = None;
    let mut discovered_project: Option<String> = None;
    for (resp, _) in &load_results {
        let (tier, proj) = parse_antigravity_load_code_assist(resp);
        if plan.is_none() || tier_priority(tier.as_deref()) > tier_priority(plan.as_deref()) {
            if tier.is_some() {
                plan = tier;
            }
        }
        if discovered_project.is_none() {
            discovered_project = proj;
        }
    }
    if plan.is_none() {
        plan = cred_tier;
    }

    let mut summary_windows: Vec<RateLimitWindow> = Vec::new();
    for (resp, requested_at) in summary_results {
        for win in parse_antigravity_summary(&resp, requested_at) {
            if !summary_windows.iter().any(|existing| existing.id == win.id) {
                summary_windows.push(win);
            }
        }
    }

    // If `loadCodeAssist` revealed a project ID we didn't have and summary was empty, retry once with it.
    if summary_windows.is_empty() && project_id.is_none() && discovered_project.is_some() {
        project_id = discovered_project;
        if let Some(ref proj) = project_id {
            let proj_body = json!({ "project": proj }).to_string();
            let (retry_results, _) = probe_hosts_parallel(
                &endpoints,
                "/v1internal:retrieveUserQuotaSummary",
                &headers,
                &proj_body,
            );
            for (resp, requested_at) in retry_results {
                for win in parse_antigravity_summary(&resp, requested_at) {
                    if !summary_windows.iter().any(|existing| existing.id == win.id) {
                        summary_windows.push(win);
                    }
                }
            }
        }
    }

    if !summary_windows.is_empty() {
        sort_antigravity_windows(&mut summary_windows);
        return Some((plan, summary_windows));
    }
    if !any_http_reply {
        return plan.map(|p| (Some(p), Vec::new()));
    }

    let fallback_body = match project_id {
        Some(ref proj) if !proj.is_empty() => json!({ "project": proj }).to_string(),
        _ => "{}".to_string(),
    };
    let (model_results, _) = probe_hosts_parallel(
        &endpoints,
        "/v1internal:fetchAvailableModels",
        &headers,
        &fallback_body,
    );
    let mut model_windows: Vec<RateLimitWindow> = Vec::new();
    for (resp, _) in model_results {
        for win in parse_antigravity_models(&resp) {
            if !model_windows.iter().any(|existing| existing.id == win.id) {
                model_windows.push(win);
            }
        }
    }
    sort_antigravity_windows(&mut model_windows);
    if plan.is_none() && model_windows.is_empty() {
        None
    } else {
        Some((plan, model_windows))
    }
}

pub fn probe_antigravity_models(home: &Path) -> Option<Vec<ModelInfo>> {
    if is_offline() {
        return None;
    }
    let (access_token, project_id, _) = load_antigravity_access_token(home)?;
    let body = match project_id {
        Some(ref proj) if !proj.is_empty() => json!({ "project": proj }).to_string(),
        _ => "{}".to_string(),
    };
    let auth = format!("Bearer {access_token}");
    let headers = [
        ("Authorization", auth.as_str()),
        ("User-Agent", ANTIGRAVITY_UA),
        ("Content-Type", "application/json"),
    ];
    let endpoints = [ANTIGRAVITY_DAILY_HOST, ANTIGRAVITY_PROD_HOST];
    let (results, _) = probe_hosts_parallel(
        &endpoints,
        "/v1internal:fetchAvailableModels",
        &headers,
        &body,
    );
    let mut best: Vec<ModelInfo> = Vec::new();
    for (resp, _) in results {
        let parsed = parse_antigravity_available_models(&resp);
        if parsed.len() > best.len() {
            best = parsed;
        }
    }
    (!best.is_empty()).then_some(best)
}

pub fn parse_antigravity_load_code_assist(value: &Value) -> (Option<String>, Option<String>) {
    let project = value
        .get("cloudaicompanionProject")
        .or_else(|| value.get("cloudaicompanion_project"))
        .and_then(|v| {
            v.as_str()
                .map(str::to_string)
                .or_else(|| v.get("id").and_then(Value::as_str).map(str::to_string))
        })
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let tier = extract_tier_field(value, &["paidTier", "paid_tier"])
        .or_else(|| extract_tier_field(value, &["g1Tier", "g1_tier"]))
        .or_else(|| extract_tier_field(value, &["currentTier", "current_tier"]))
        .or_else(|| extract_tier_field(value, &["userTier", "user_tier"]));

    (tier, project)
}

fn extract_tier_field(root: &Value, keys: &[&str]) -> Option<String> {
    for key in keys {
        let Some(v) = root.get(*key) else {
            continue;
        };
        if let Some(s) = v.as_str() {
            if let Some(norm) = normalize_antigravity_tier(Some(s), None) {
                return Some(norm);
            }
        } else if let Some(obj) = v.as_object() {
            let id = obj.get("id").and_then(Value::as_str);
            let name = obj
                .get("name")
                .or_else(|| obj.get("displayName"))
                .or_else(|| obj.get("display_name"))
                .and_then(Value::as_str);
            if let Some(norm) = normalize_antigravity_tier(id, name) {
                return Some(norm);
            }
        }
    }
    None
}

pub fn normalize_antigravity_tier(id: Option<&str>, name: Option<&str>) -> Option<String> {
    let raw_id = id.map(str::trim).unwrap_or("");
    let raw_name = name.map(str::trim).unwrap_or("");
    if raw_id.is_empty() && raw_name.is_empty() {
        return None;
    }
    let combined = format!("{} {}", raw_id, raw_name).to_ascii_lowercase();
    if combined.contains("unspecified") && raw_name.is_empty() {
        return None;
    }
    if combined.contains("ultra-lite")
        || combined.contains("ultra_lite")
        || combined.contains("ultra lite")
    {
        return Some("Ultra Lite".to_string());
    }
    if combined.contains("ultra") {
        return Some("Ultra".to_string());
    }
    if combined.contains("pro") {
        return Some("Pro".to_string());
    }
    if combined.contains("plus") {
        return Some("Plus".to_string());
    }
    if combined.contains("enterprise") || combined.contains("business") {
        return Some("Enterprise".to_string());
    }
    if combined.contains("standard") {
        return Some("Standard".to_string());
    }
    if combined.contains("free") || combined.contains("legacy") {
        return Some("Free".to_string());
    }
    let fallback = if !raw_name.is_empty() {
        raw_name
            .strip_prefix("Google AI ")
            .or_else(|| raw_name.strip_prefix("Gemini Code Assist "))
            .unwrap_or(raw_name)
    } else {
        raw_id
    };
    let trimmed = fallback.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn tier_priority(tier: Option<&str>) -> u8 {
    match tier.unwrap_or("").to_ascii_lowercase().as_str() {
        "ultra" => 6,
        "ultra lite" => 5,
        "pro" => 4,
        "plus" => 3,
        "enterprise" => 3,
        "standard" => 2,
        "free" => 1,
        "" => 0,
        _ => 2,
    }
}

fn probe_hosts_parallel(
    endpoints: &[&str],
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> (Vec<(Value, u64)>, bool) {
    let raw_results: Vec<(HttpResult, u64)> = std::thread::scope(|scope| {
        let handles: Vec<_> = endpoints
            .iter()
            .map(|&host| {
                scope.spawn(move || {
                    let now = crate::usage::now_epoch_secs();
                    (http_json("POST", host, path, headers, Some(body)), now)
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap_or((HttpResult::TransportError, 0)))
            .collect()
    });
    let mut ok_values = Vec::new();
    let mut any_http_reply = false;
    for (res, ts) in raw_results {
        match res {
            HttpResult::Ok(val) => {
                any_http_reply = true;
                ok_values.push((val, ts));
            }
            HttpResult::HttpError => {
                any_http_reply = true;
            }
            HttpResult::TransportError => {}
        }
    }
    (ok_values, any_http_reply)
}

pub fn probe_grok_limits() -> Option<(Option<String>, Vec<RateLimitWindow>)> {
    if is_offline() {
        return None;
    }
    if std::env::var("XAI_API_KEY")
        .ok()
        .is_some_and(|v| !v.trim().is_empty())
    {
        return None;
    }
    let token = load_grok_bearer_token()?;
    let auth = format!("Bearer {token}");
    let headers = [("Authorization", auth.as_str())];
    let resp = match http_json("GET", GROK_BILLING_HOST, GROK_BILLING_PATH, &headers, None) {
        HttpResult::Ok(v) => v,
        _ => return None,
    };
    parse_grok_billing(&resp)
}

pub fn probe_kiro_limits() -> Option<(Option<String>, Vec<RateLimitWindow>)> {
    if is_offline() {
        return None;
    }
    let (access_token, profile_arn, region) = load_kiro_credentials()?;
    let host = format!("q.{region}.amazonaws.com");
    let auth = format!("Bearer {access_token}");
    let headers = [
        ("Authorization", auth.as_str()),
        ("Content-Type", "application/x-amz-json-1.0"),
        ("x-amz-target", "AmazonCodeWhispererService.GetUsageLimits"),
    ];
    let mut payload = json!({
        "origin": "AI_EDITOR",
        "resourceType": "AGENTIC_REQUEST",
        "isEmailRequired": false,
    });
    if let Some(arn) = profile_arn.filter(|s| !s.is_empty()) {
        payload["profileArn"] = Value::String(arn);
    }
    let body = payload.to_string();
    let resp = match http_json("POST", &host, "/", &headers, Some(&body)) {
        HttpResult::Ok(v) => v,
        _ => return None,
    };
    parse_kiro_usage_limits(&resp)
}

pub fn probe_kiro_models() -> Option<Vec<ModelInfo>> {
    if is_offline() {
        return None;
    }
    let (access_token, profile_arn, region) = load_kiro_credentials()?;
    let host = format!("q.{region}.amazonaws.com");
    let auth = format!("Bearer {access_token}");
    let headers = [
        ("Authorization", auth.as_str()),
        ("Content-Type", "application/x-amz-json-1.0"),
        (
            "x-amz-target",
            "AmazonCodeWhispererService.ListAvailableModels",
        ),
    ];
    let mut payload = json!({
        "origin": "AI_EDITOR",
    });
    if let Some(arn) = profile_arn.filter(|s| !s.is_empty()) {
        payload["profileArn"] = Value::String(arn);
    }
    let body = payload.to_string();
    let resp = match http_json("POST", &host, "/", &headers, Some(&body)) {
        HttpResult::Ok(v) => v,
        _ => return None,
    };
    let parsed = parse_kiro_available_models(&resp);
    (!parsed.is_empty()).then_some(parsed)
}

pub fn probe_zcode_limits() -> Option<(Option<String>, Vec<RateLimitWindow>)> {
    if is_offline() {
        return None;
    }
    let candidates = load_zcode_quota_candidates();
    for (host, api_key) in candidates {
        let headers = [("Authorization", api_key.as_str())];
        if let HttpResult::Ok(resp) = http_json("GET", &host, ZCODE_QUOTA_PATH, &headers, None) {
            if let Some(parsed) = parse_zcode_quota(&resp) {
                return Some(parsed);
            }
        }
    }
    None
}

pub fn parse_kiro_usage_limits(value: &Value) -> Option<(Option<String>, Vec<RateLimitWindow>)> {
    let plan = value
        .pointer("/subscriptionInfo/subscriptionTitle")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("unknown"))
        .map(str::to_string);
    let top_reset = value
        .get("nextDateReset")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(|v| v.round() as u64);

    let mut windows: Vec<RateLimitWindow> = Vec::new();
    let list = value
        .get("usageBreakdownList")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    for (idx, item) in list.iter().enumerate() {
        let limit = item
            .get("usageLimitWithPrecision")
            .or_else(|| item.get("usageLimit"))
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let used = item
            .get("currentUsageWithPrecision")
            .or_else(|| item.get("currentUsage"))
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let reset = item
            .get("nextDateReset")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|v| v.round() as u64)
            .or(top_reset);
        let raw_name = item
            .get("displayNamePlural")
            .or_else(|| item.get("displayName"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Credits");

        if limit.is_finite() && limit > 0.0 && used.is_finite() {
            let pct = ((used.max(0.0) / limit) * 100.0).clamp(0.0, 100.0);
            let label = if raw_name.eq_ignore_ascii_case("credit")
                || raw_name.eq_ignore_ascii_case("credits")
            {
                format!(
                    "Credits · {} / {}",
                    format_credit_amount(used),
                    format_credit_amount(limit)
                )
            } else {
                format!(
                    "{raw_name} · {} / {}",
                    format_credit_amount(used),
                    format_credit_amount(limit)
                )
            };
            windows.push(RateLimitWindow {
                id: if idx == 0 {
                    "kiro-credits".to_string()
                } else {
                    format!("kiro-credits-{idx}")
                },
                label,
                used_percent: pct,
                resets_at: reset,
                window_mins: Some(SUMMARY_MONTHLY_MINS),
            });
        }

        if let Some(trial) = item.get("freeTrialInfo").filter(|v| v.is_object()) {
            let active = trial
                .get("freeTrialStatus")
                .and_then(Value::as_str)
                .map(|s| s.eq_ignore_ascii_case("ACTIVE"))
                .unwrap_or(false);
            let t_limit = trial
                .get("usageLimitWithPrecision")
                .or_else(|| trial.get("usageLimit"))
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let t_used = trial
                .get("currentUsageWithPrecision")
                .or_else(|| trial.get("currentUsage"))
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            if active && t_limit.is_finite() && t_limit > 0.0 && t_used.is_finite() {
                let expiry = trial
                    .get("freeTrialExpiry")
                    .and_then(Value::as_f64)
                    .filter(|v| v.is_finite() && *v > 0.0)
                    .map(|v| v.round() as u64);
                windows.push(RateLimitWindow {
                    id: "kiro-trial".to_string(),
                    label: format!(
                        "Trial · {} / {}",
                        format_credit_amount(t_used),
                        format_credit_amount(t_limit)
                    ),
                    used_percent: ((t_used.max(0.0) / t_limit) * 100.0).clamp(0.0, 100.0),
                    resets_at: expiry,
                    window_mins: None,
                });
            }
        }

        if let Some(bonuses) = item.get("bonuses").and_then(Value::as_array) {
            for (b_idx, bonus) in bonuses.iter().enumerate() {
                let status = bonus.get("status").and_then(Value::as_str).unwrap_or("");
                if !status.is_empty() && !status.eq_ignore_ascii_case("ACTIVE") {
                    continue;
                }
                let b_limit = bonus
                    .get("usageLimit")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                let b_used = bonus
                    .get("currentUsage")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                if !b_limit.is_finite() || b_limit <= 0.0 || !b_used.is_finite() {
                    continue;
                }
                let name = bonus
                    .get("displayName")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Bonus");
                let code = bonus
                    .get("bonusCode")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("b{b_idx}"));
                let expires = bonus
                    .get("expiresAt")
                    .and_then(Value::as_f64)
                    .filter(|v| v.is_finite() && *v > 0.0)
                    .map(|v| v.round() as u64);
                windows.push(RateLimitWindow {
                    id: format!("kiro-bonus-{code}"),
                    label: format!(
                        "Bonus ({name}) · {} / {}",
                        format_credit_amount(b_used),
                        format_credit_amount(b_limit)
                    ),
                    used_percent: ((b_used.max(0.0) / b_limit) * 100.0).clamp(0.0, 100.0),
                    resets_at: expires,
                    window_mins: None,
                });
            }
        }
    }

    if plan.is_none() && windows.is_empty() {
        None
    } else {
        Some((plan, windows))
    }
}

pub fn parse_zcode_quota(value: &Value) -> Option<(Option<String>, Vec<RateLimitWindow>)> {
    let code = value.get("code").and_then(Value::as_i64);
    if matches!(code, Some(c) if c != 0 && c != 200) {
        return None;
    }
    let data = value.get("data").unwrap_or(value);
    let plan = data
        .get("level")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let limits = data.get("limits").and_then(Value::as_array)?;

    let mut windows: Vec<RateLimitWindow> = Vec::new();
    for (idx, item) in limits.iter().enumerate() {
        let kind = item.get("type").and_then(Value::as_str).unwrap_or("");
        if kind.is_empty() {
            continue;
        }
        let unit = item.get("unit").and_then(Value::as_u64);
        let number = item.get("number").and_then(Value::as_u64);
        let usage_max = item.get("usage").and_then(Value::as_f64);
        let cur_val = item.get("currentValue").and_then(Value::as_f64);
        let pct = item
            .get("percentage")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite())
            .or_else(|| match (cur_val, usage_max) {
                (Some(c), Some(m)) if m > 0.0 && c.is_finite() && m.is_finite() => {
                    Some((c / m) * 100.0)
                }
                _ => None,
            })?;
        let resets_at = item
            .get("nextResetTime")
            .and_then(Value::as_u64)
            .filter(|&v| v > 0)
            .map(|v| if v > 10_000_000_000 { v / 1000 } else { v });

        let is_token_or_credit = matches!(kind, "TOKENS_LIMIT" | "CREDIT_LIMIT");
        let (id, label, window_mins) = if is_token_or_credit && unit == Some(3) && number == Some(5)
        {
            (
                "zcode-5h".to_string(),
                "Coding Plan · 5h".to_string(),
                Some(SUMMARY_5H_MINS),
            )
        } else if is_token_or_credit && unit == Some(6) {
            (
                "zcode-weekly".to_string(),
                "Coding Plan · Weekly".to_string(),
                Some(SUMMARY_WEEKLY_MINS),
            )
        } else if kind == "TIME_LIMIT" && unit == Some(5) && number == Some(1) {
            let lbl = match (cur_val, usage_max) {
                (Some(c), Some(m)) if m > 0.0 => format!(
                    "MCP Monthly · {} / {}",
                    format_credit_amount(c),
                    format_credit_amount(m)
                ),
                _ => "MCP Monthly".to_string(),
            };
            (
                "zcode-mcp-monthly".to_string(),
                lbl,
                Some(SUMMARY_MONTHLY_MINS),
            )
        } else if kind == "TIME_LIMIT" {
            (
                format!("zcode-time-{idx}"),
                "MCP Monthly".to_string(),
                Some(SUMMARY_MONTHLY_MINS),
            )
        } else {
            (
                format!("zcode-quota-{idx}"),
                "Coding Plan · Quota".to_string(),
                None,
            )
        };

        if !windows.iter().any(|w| w.id == id) {
            windows.push(RateLimitWindow {
                id,
                label,
                used_percent: pct.clamp(0.0, 100.0),
                resets_at,
                window_mins,
            });
        }
    }

    // Order: 5h -> Weekly -> MCP Monthly -> others
    windows.sort_by_key(|w| match w.id.as_str() {
        "zcode-5h" => 0u8,
        "zcode-weekly" => 1,
        "zcode-mcp-monthly" => 2,
        _ => 3,
    });

    if windows.is_empty() {
        None
    } else {
        Some((plan, windows))
    }
}

fn format_credit_amount(val: f64) -> String {
    let clamped = val.max(0.0);
    let rounded_tenth = (clamped * 10.0).round() / 10.0;
    let is_whole = (rounded_tenth - rounded_tenth.round()).abs() < 1e-6;
    let (int_part, frac_part) = if is_whole {
        (rounded_tenth.round() as u64, None)
    } else {
        let whole = rounded_tenth.floor() as u64;
        let tenth = ((rounded_tenth - whole as f64) * 10.0).round() as u64;
        (whole, Some(tenth))
    };
    let s = int_part.to_string();
    let mut with_commas = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            with_commas.push(',');
        }
        with_commas.push(ch);
    }
    let formatted_int: String = with_commas.chars().rev().collect();
    match frac_part {
        Some(t) if t > 0 => format!("{formatted_int}.{t}"),
        _ => formatted_int,
    }
}

fn load_kiro_credentials() -> Option<(String, Option<String>, String)> {
    let db_path = kiro_db_path()?;
    if !db_path.exists() {
        return None;
    }
    let conn = rusqlite::Connection::open_with_flags(
        &db_path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()?;
    let now = crate::usage::now_epoch_secs();

    let mut chosen: Option<(String, Option<String>, Option<String>)> = None;
    for key in [
        "kirocli:social:token",
        "kirocli:odic:token",
        "kirocli:external-idp:token",
    ] {
        let raw: Option<String> = conn
            .query_row(
                "SELECT value FROM auth_kv WHERE key = ?1",
                rusqlite::params![key],
                |row| row.get(0),
            )
            .ok();
        let Some(raw) = raw else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        let Some(access) = v
            .get("access_token")
            .or_else(|| v.get("accessToken"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        if let Some(exp_str) = v
            .get("expires_at")
            .or_else(|| v.get("expiresAt"))
            .and_then(Value::as_str)
        {
            if let Some(exp) = parse_rfc3339_epoch(exp_str) {
                if exp <= now.saturating_add(30) {
                    continue;
                }
            }
        }
        let arn = v
            .get("profile_arn")
            .or_else(|| v.get("profileArn"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let reg = v
            .get("region")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        chosen = Some((access.to_string(), arn, reg));
        break;
    }

    let (access, mut arn, reg) = chosen?;
    if arn.is_none() {
        let prof_bytes: Option<Vec<u8>> = conn
            .query_row(
                "SELECT value FROM state WHERE key = 'api.codewhisperer.profile'",
                [],
                |row| row.get(0),
            )
            .ok();
        if let Some(bytes) = prof_bytes {
            if let Ok(v) = serde_json::from_slice::<Value>(&bytes) {
                arn = v
                    .get("arn")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
            }
        }
    }
    let region = reg
        .or_else(|| {
            arn.as_deref().and_then(|a| {
                let mut parts = a.split(':');
                let _arn = parts.next()?;
                let _aws = parts.next()?;
                let _svc = parts.next()?;
                let r = parts.next()?.trim();
                (!r.is_empty()).then(|| r.to_string())
            })
        })
        .unwrap_or_else(|| "us-east-1".to_string());
    Some((access, arn, region))
}

fn kiro_db_path() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let p = PathBuf::from(local).join("Kiro-Cli").join("data.sqlite3");
            if p.exists() {
                return Some(p);
            }
        }
    }
    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .ok()?;
    for rel in [
        ".local/share/kiro-cli/data.sqlite3",
        "Library/Application Support/kiro-cli/data.sqlite3",
    ] {
        let p = PathBuf::from(&home).join(rel);
        if p.exists() {
            return Some(p);
        }
    }
    None
}

fn load_zcode_quota_candidates() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let prefer_zai = zcode_prefers_zai();

    if let Some(cred_path) = zcode_credentials_path() {
        if let Ok(raw) = std::fs::read_to_string(&cred_path) {
            if let Ok(map) = serde_json::from_str::<serde_json::Map<String, Value>>(&raw) {
                let os_key = load_zcode_os_key(&cred_path);
                let mut bigmodel_keys: Vec<String> = Vec::new();
                let mut zai_keys: Vec<String> = Vec::new();
                for (k, v) in &map {
                    if !k.starts_with("account-provider:coding-plan:") || !k.ends_with(":api-key") {
                        continue;
                    }
                    let Some(encoded) = v.as_str() else {
                        continue;
                    };
                    let Some(plain) =
                        decrypt_zcode_secret(encoded, os_key.as_ref().map(|k| k.as_slice()))
                    else {
                        continue;
                    };
                    let trimmed = plain.trim().to_string();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let lower = k.to_ascii_lowercase();
                    if lower.contains("zai") {
                        zai_keys.push(trimmed);
                    } else if lower.contains("bigmodel") {
                        bigmodel_keys.push(trimmed);
                    }
                }
                if prefer_zai {
                    for k in zai_keys {
                        out.push((ZAI_QUOTA_HOST.to_string(), k));
                    }
                    for k in bigmodel_keys {
                        out.push((BIGMODEL_QUOTA_HOST.to_string(), k));
                    }
                } else {
                    for k in bigmodel_keys {
                        out.push((BIGMODEL_QUOTA_HOST.to_string(), k));
                    }
                    for k in zai_keys {
                        out.push((ZAI_QUOTA_HOST.to_string(), k));
                    }
                }
            }
        }
    }

    for (env_key, host) in [
        ("BIGMODEL_API_KEY", BIGMODEL_QUOTA_HOST),
        ("ZHIPU_API_KEY", BIGMODEL_QUOTA_HOST),
        ("ZAI_API_KEY", ZAI_QUOTA_HOST),
    ] {
        if let Ok(val) = std::env::var(env_key) {
            let trimmed = val.trim();
            if !trimmed.is_empty() && !out.iter().any(|(h, k)| h == host && k == trimmed) {
                out.push((host.to_string(), trimmed.to_string()));
            }
        }
    }
    out
}

fn zcode_credentials_path() -> Option<PathBuf> {
    if let Ok(override_path) = std::env::var("ZCODE_CLI_CREDENTIALS_FILE") {
        let trimmed = override_path.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed));
        }
    }
    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .ok()?;
    Some(
        PathBuf::from(home)
            .join(".zcode")
            .join("v2")
            .join("credentials.json"),
    )
}

fn zcode_prefers_zai() -> bool {
    let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) else {
        return false;
    };
    let path = PathBuf::from(home)
        .join(".zcode")
        .join("v2")
        .join("provider_config.json");
    let Ok(text) = std::fs::read_to_string(path) else {
        return false;
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return false;
    };
    v.pointer("/config/defaultModelSelection/providerId")
        .and_then(Value::as_str)
        .is_some_and(|p| p.to_ascii_lowercase().contains("zai"))
}

#[cfg(windows)]
fn load_zcode_os_key(cred_path: &Path) -> Option<[u8; 32]> {
    let resolved = cred_path.to_string_lossy().to_string();
    let normalized = resolved.strip_prefix(r"\\?\").unwrap_or(&resolved);
    let path_hash = sha256_hex(normalized.as_bytes());
    let target = format!("{path_hash}.ZCode Credential Encryption");
    let raw = read_windows_generic_credential(&target)?;
    let key_text = if raw.len() >= 4 && raw.len() % 2 == 0 && raw[1] == 0 && raw[3] == 0 {
        let units: Vec<u16> = raw
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16(&units).ok()?
    } else {
        String::from_utf8(raw).ok()?
    };
    let decoded = decode_base64_any(key_text.trim())?;
    if decoded.len() != 32 {
        return None;
    }
    let mut key = [0u8; 32];
    key.copy_from_slice(&decoded);
    Some(key)
}

#[cfg(not(windows))]
fn load_zcode_os_key(_cred_path: &Path) -> Option<[u8; 32]> {
    None
}

fn decrypt_zcode_secret(value: &str, os_key: Option<&[u8]>) -> Option<String> {
    if !value.starts_with("enc:") {
        return Some(value.to_string());
    }
    let rest = value.strip_prefix("enc:v2:os:")?;
    let (fp, payload) = rest.split_once(':')?;
    let key = os_key?;
    let actual_fp = &sha256_hex(key)[..24];
    if actual_fp != fp {
        return None;
    }
    let mut parts = payload.split('.');
    let iv = decode_base64_any(parts.next()?)?;
    let tag = decode_base64_any(parts.next()?)?;
    let ct = decode_base64_any(parts.next()?)?;
    if parts.next().is_some() || iv.len() != 12 || tag.len() != 16 {
        return None;
    }
    let plain = aes_256_gcm_decrypt(key, &iv, &tag, &ct)?;
    String::from_utf8(plain).ok()
}

fn decode_base64_any(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity((s.len() * 3) / 4);
    let mut buf = 0u32;
    let mut bits = 0u8;
    for b in s.bytes() {
        if b == b'=' || b.is_ascii_whitespace() {
            continue;
        }
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        buf = (buf << 6) | (val as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Some(out)
}

fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64) * 8;
    let mut msg = data.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(delta);
        }
    }
    let mut hex = String::with_capacity(64);
    for word in h {
        hex.push_str(&format!("{word:08x}"));
    }
    hex
}

#[cfg(windows)]
fn aes_256_gcm_decrypt(key: &[u8], iv: &[u8], tag: &[u8], ct: &[u8]) -> Option<Vec<u8>> {
    use std::ffi::c_void;
    type Handle = *mut c_void;

    #[repr(C)]
    struct AuthenticatedCipherModeInfo {
        cb_size: u32,
        dw_info_version: u32,
        pb_nonce: *mut u8,
        cb_nonce: u32,
        pb_auth_data: *mut u8,
        cb_auth_data: u32,
        pb_tag: *mut u8,
        cb_tag: u32,
        pb_mac_context: *mut u8,
        cb_mac_context: u32,
        cb_aad: u32,
        cb_data: u64,
        dw_flags: u32,
    }

    #[link(name = "bcrypt")]
    extern "system" {
        fn BCryptOpenAlgorithmProvider(
            alg: *mut Handle,
            alg_id: *const u16,
            implementation: *const u16,
            flags: u32,
        ) -> i32;
        fn BCryptSetProperty(
            obj: Handle,
            prop: *const u16,
            input: *const u8,
            input_len: u32,
            flags: u32,
        ) -> i32;
        fn BCryptGenerateSymmetricKey(
            alg: Handle,
            key: *mut Handle,
            key_obj: *mut u8,
            key_obj_len: u32,
            secret: *const u8,
            secret_len: u32,
            flags: u32,
        ) -> i32;
        fn BCryptDecrypt(
            key: Handle,
            input: *const u8,
            input_len: u32,
            padding_info: *mut c_void,
            iv: *mut u8,
            iv_len: u32,
            output: *mut u8,
            output_len: u32,
            result: *mut u32,
            flags: u32,
        ) -> i32;
        fn BCryptDestroyKey(key: Handle) -> i32;
        fn BCryptCloseAlgorithmProvider(alg: Handle, flags: u32) -> i32;
    }

    struct AlgGuard(Handle);
    impl Drop for AlgGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    BCryptCloseAlgorithmProvider(self.0, 0);
                }
            }
        }
    }
    struct KeyGuard(Handle);
    impl Drop for KeyGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    BCryptDestroyKey(self.0);
                }
            }
        }
    }

    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    let mut alg_raw: Handle = std::ptr::null_mut();
    let aes_w = wide("AES");
    if unsafe { BCryptOpenAlgorithmProvider(&mut alg_raw, aes_w.as_ptr(), std::ptr::null(), 0) }
        != 0
    {
        return None;
    }
    let alg = AlgGuard(alg_raw);

    let prop_w = wide("ChainingMode");
    let gcm_w = wide("ChainingModeGCM");
    let gcm_bytes_len = (gcm_w.len() * std::mem::size_of::<u16>()) as u32;
    if unsafe {
        BCryptSetProperty(
            alg.0,
            prop_w.as_ptr(),
            gcm_w.as_ptr() as *const u8,
            gcm_bytes_len,
            0,
        )
    } != 0
    {
        return None;
    }

    let mut key_raw: Handle = std::ptr::null_mut();
    if unsafe {
        BCryptGenerateSymmetricKey(
            alg.0,
            &mut key_raw,
            std::ptr::null_mut(),
            0,
            key.as_ptr(),
            key.len() as u32,
            0,
        )
    } != 0
    {
        return None;
    }
    let sym_key = KeyGuard(key_raw);

    let mut iv_buf = iv.to_vec();
    let mut tag_buf = tag.to_vec();
    let mut info = AuthenticatedCipherModeInfo {
        cb_size: std::mem::size_of::<AuthenticatedCipherModeInfo>() as u32,
        dw_info_version: 1,
        pb_nonce: iv_buf.as_mut_ptr(),
        cb_nonce: iv_buf.len() as u32,
        pb_auth_data: std::ptr::null_mut(),
        cb_auth_data: 0,
        pb_tag: tag_buf.as_mut_ptr(),
        cb_tag: tag_buf.len() as u32,
        pb_mac_context: std::ptr::null_mut(),
        cb_mac_context: 0,
        cb_aad: 0,
        cb_data: 0,
        dw_flags: 0,
    };

    let mut out = vec![0u8; ct.len()];
    let mut written: u32 = 0;
    let status = unsafe {
        BCryptDecrypt(
            sym_key.0,
            ct.as_ptr(),
            ct.len() as u32,
            &mut info as *mut AuthenticatedCipherModeInfo as *mut c_void,
            std::ptr::null_mut(),
            0,
            out.as_mut_ptr(),
            out.len() as u32,
            &mut written,
            0,
        )
    };
    if status != 0 {
        return None;
    }
    out.truncate(written as usize);
    Some(out)
}

#[cfg(not(windows))]
fn aes_256_gcm_decrypt(_key: &[u8], _iv: &[u8], _tag: &[u8], _ct: &[u8]) -> Option<Vec<u8>> {
    None
}

pub fn parse_antigravity_summary(value: &Value, requested_at_secs: u64) -> Vec<RateLimitWindow> {
    let mut groups: Vec<(Option<&str>, &[Value])> = Vec::new();
    if let Some(arr) = value.get("groups").and_then(Value::as_array) {
        let has_buckets = arr.iter().any(|g| {
            g.get("buckets")
                .and_then(Value::as_array)
                .is_some_and(|b| !b.is_empty())
        });
        if has_buckets {
            for g in arr {
                let name = g.get("displayName").and_then(Value::as_str);
                if let Some(b) = g.get("buckets").and_then(Value::as_array) {
                    groups.push((name, b.as_slice()));
                }
            }
        }
    }
    if groups.is_empty() {
        if let Some(b) = value.get("buckets").and_then(Value::as_array) {
            groups.push((None, b.as_slice()));
        }
    }

    let mut out: Vec<RateLimitWindow> = Vec::new();
    for (group_name, buckets) in groups {
        for bucket in buckets {
            if bucket.get("disabled").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            let Some(bucket_id) = bucket
                .get("bucketId")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let Some(rem) = bucket.get("remainingFraction").and_then(Value::as_f64) else {
                continue;
            };
            if !rem.is_finite() {
                continue;
            }
            let group_trimmed = group_name.map(str::trim).filter(|s| !s.is_empty());
            let family = if bucket_id.starts_with("gemini-argon-") {
                group_trimmed.unwrap_or("Gemini Argon")
            } else if bucket_id.starts_with("gemini-carbon-") {
                group_trimmed.unwrap_or("Gemini Carbon")
            } else if bucket_id.starts_with("gemini-") {
                "Gemini"
            } else if bucket_id.starts_with("3p-") {
                "Claude & GPT"
            } else {
                group_trimmed.unwrap_or(bucket_id)
            };
            let window_lower = bucket
                .get("window")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            let id_lower = bucket_id.to_ascii_lowercase();
            let (cadence, window_mins) = match window_lower.as_str() {
                "weekly" | "7d" | "1w" => ("Weekly", Some(SUMMARY_WEEKLY_MINS)),
                "5h" | "5-hour" | "5_hour" => ("5h", Some(SUMMARY_5H_MINS)),
                "" if id_lower.contains("weekly") => ("Weekly", Some(SUMMARY_WEEKLY_MINS)),
                "" if id_lower.contains("5h") => ("5h", Some(SUMMARY_5H_MINS)),
                _ => {
                    let custom = bucket
                        .get("displayName")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("Quota");
                    (custom, None)
                }
            };
            let reset_raw = bucket.get("resetTime").and_then(Value::as_str);
            let mut resets_at = reset_raw.and_then(parse_rfc3339_epoch);
            // Suppress rolling untouched reset times matching Antigravity's behavior.
            if (rem - 1.0).abs() < 1e-6 && bucket.get("description").is_none() {
                if let (Some(ts), Some(mins)) = (resets_at, window_mins) {
                    let expected = requested_at_secs.saturating_add(mins * 60);
                    if ts.abs_diff(expected) <= 60 {
                        resets_at = None;
                    }
                }
            }
            let used_percent = ((1.0 - rem.clamp(0.0, 1.0)) * 100.0).clamp(0.0, 100.0);
            if !out.iter().any(|w| w.id == bucket_id) {
                out.push(RateLimitWindow {
                    id: bucket_id.to_string(),
                    label: format!("{family} · {cadence}"),
                    used_percent,
                    resets_at,
                    window_mins,
                });
            }
        }
    }
    sort_antigravity_windows(&mut out);
    out
}

pub fn sort_antigravity_windows(windows: &mut [RateLimitWindow]) {
    windows.sort_by(|a, b| antigravity_sort_key(a).cmp(&antigravity_sort_key(b)));
}

fn antigravity_sort_key(win: &RateLimitWindow) -> (u8, u8, String) {
    let id = win.id.to_ascii_lowercase();
    let label = win.label.to_ascii_lowercase();
    let family_rank = if id.starts_with("gemini-argon") {
        1
    } else if id.starts_with("gemini-carbon") {
        2
    } else if id.starts_with("gemini") || label.starts_with("gemini") {
        0
    } else if id.starts_with("3p-") || id.starts_with("claude") || id.starts_with("gpt") {
        3
    } else {
        4
    };
    let cadence_rank = if id.contains("5h")
        || label.contains("5h")
        || label.contains("5-hour")
        || id.ends_with("-quota")
    {
        0
    } else if id.contains("weekly") || label.contains("weekly") {
        1
    } else {
        2
    };
    (family_rank, cadence_rank, id)
}

pub fn parse_antigravity_models(value: &Value) -> Vec<RateLimitWindow> {
    let Some(models) = value.get("models").and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut by_id: HashMap<String, RateLimitWindow> = HashMap::new();
    let mut order: Vec<String> = Vec::new();

    for (model_id, model) in models {
        let provider = model
            .get("modelProvider")
            .and_then(Value::as_str)
            .unwrap_or("");
        let family = if provider == "MODEL_PROVIDER_GOOGLE" || model_id.starts_with("gemini-") {
            "Gemini"
        } else if provider == "MODEL_PROVIDER_ANTHROPIC" || model_id.starts_with("claude-") {
            "Claude"
        } else if provider == "MODEL_PROVIDER_OPENAI" || model_id.starts_with("gpt-") {
            "GPT"
        } else {
            continue;
        };

        for (suffix, key, cadence, mins) in [
            ("quota", "quotaInfo", "Quota", None),
            (
                "weekly",
                "weeklyQuotaInfo",
                "Weekly",
                Some(SUMMARY_WEEKLY_MINS),
            ),
        ] {
            let Some(quota) = model.get(key).filter(|v| v.is_object()) else {
                continue;
            };
            let Some(rem) = quota.get("remainingFraction").and_then(Value::as_f64) else {
                continue;
            };
            if !rem.is_finite() {
                continue;
            }
            let used_percent = ((1.0 - rem.clamp(0.0, 1.0)) * 100.0).clamp(0.0, 100.0);
            let resets_at = quota
                .get("resetTime")
                .and_then(Value::as_str)
                .and_then(parse_rfc3339_epoch);
            let id = format!("{}-{suffix}", family.to_ascii_lowercase());
            let candidate = RateLimitWindow {
                id: id.clone(),
                label: format!("{family} · {cadence}"),
                used_percent,
                resets_at,
                window_mins: mins,
            };
            match by_id.get(&id) {
                Some(prev) if prev.used_percent >= candidate.used_percent => {}
                _ => {
                    if !by_id.contains_key(&id) {
                        order.push(id.clone());
                    }
                    by_id.insert(id, candidate);
                }
            }
        }
    }

    let mut out: Vec<RateLimitWindow> = order
        .into_iter()
        .filter_map(|id| by_id.remove(&id))
        .collect();
    sort_antigravity_windows(&mut out);
    out
}

pub fn parse_grok_billing(value: &Value) -> Option<(Option<String>, Vec<RateLimitWindow>)> {
    let config = value.get("config")?;
    let period = config.get("currentPeriod");
    let period_type = period
        .and_then(|p| p.get("type"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .strip_prefix("USAGE_PERIOD_TYPE_")
        .unwrap_or("");
    let (label, fallback_mins) = match period_type {
        "WEEKLY" => ("Weekly", Some(SUMMARY_WEEKLY_MINS)),
        "MONTHLY" => ("Monthly", Some(30 * 24 * 60)),
        _ => ("Subscription", None),
    };
    let start_ts = period
        .and_then(|p| p.get("start"))
        .and_then(Value::as_str)
        .and_then(parse_rfc3339_epoch);
    let end_ts = period
        .and_then(|p| p.get("end"))
        .and_then(Value::as_str)
        .and_then(parse_rfc3339_epoch);
    let window_mins = match (start_ts, end_ts) {
        (Some(s), Some(e)) if e > s => Some((e - s) / 60),
        _ => fallback_mins,
    };
    let mut used = config.get("creditUsagePercent").and_then(Value::as_f64);
    if used.is_none()
        && matches!(period_type, "WEEKLY" | "MONTHLY")
        && start_ts.is_some()
        && end_ts.is_some_and(|e| start_ts.is_some_and(|s| s < e))
    {
        used = Some(0.0);
    }
    let used_percent = used?.clamp(0.0, 100.0);
    Some((
        None,
        vec![RateLimitWindow {
            id: "subscription".to_string(),
            label: label.to_string(),
            used_percent,
            resets_at: end_ts,
            window_mins,
        }],
    ))
}

fn load_grok_bearer_token() -> Option<String> {
    let home = std::env::var("GROK_HOME")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var("USERPROFILE")
                .or_else(|_| std::env::var("HOME"))
                .ok()
                .map(|h| PathBuf::from(h).join(".grok"))
        })?;
    let raw = std::env::var("GROK_AUTH")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .or_else(|| std::fs::read_to_string(home.join("auth.json")).ok())?;
    let parsed: Value = serde_json::from_str(&raw).ok()?;
    let cred = parsed
        .get("https://auth.x.ai::b1a00492-073a-47ea-816f-4c329264a828")
        .or_else(|| parsed.get("https://accounts.x.ai/sign-in"))?;
    if cred.get("auth_mode").and_then(Value::as_str) == Some("api_key") {
        return None;
    }
    cred.get("key")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn load_antigravity_access_token(home: &Path) -> Option<(String, Option<String>, Option<String>)> {
    let mut dirs = vec![home
        .join("profiles")
        .join("antigravity")
        .join("antigravity-acp")];
    if let Ok(user_home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        let gemini = PathBuf::from(user_home).join(".gemini");
        dirs.push(gemini.join("antigravity-acp"));
        dirs.push(gemini.join("antigravity"));
    }

    for dir in &dirs {
        let token_file = dir.join("acp_token.json");
        if let Ok(text) = std::fs::read_to_string(&token_file) {
            if let Ok(v) = serde_json::from_str::<Value>(&text) {
                if let (Some(cid), Some(csec), Some(rtok)) = (
                    v.get("client_id").and_then(Value::as_str),
                    v.get("client_secret").and_then(Value::as_str),
                    v.get("refresh_token").and_then(Value::as_str),
                ) {
                    let project = v
                        .get("project_id")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    let tier = extract_tier_field(&v, &["user_tier", "userTier"]);
                    if let Some(access) = refresh_google_oauth(cid, csec, rtok) {
                        return Some((access, project, tier));
                    }
                }
            }
        }
        let cli_file = dir.join("antigravity-oauth-token");
        if let Ok(text) = std::fs::read_to_string(&cli_file) {
            if let Some(found) = parse_cli_oauth_token(&text) {
                return Some(found);
            }
        }
    }

    #[cfg(windows)]
    {
        if let Some(secret) = read_windows_generic_credential("gemini:antigravity") {
            let decoded = decode_go_keyring_secret(&secret);
            if let Some(found) = parse_cli_oauth_token(&decoded) {
                return Some(found);
            }
        }
    }

    if let Ok(user_home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        let standalone = PathBuf::from(user_home)
            .join(".gemini")
            .join("jetski-standalone-oauth-token");
        if let Ok(text) = std::fs::read_to_string(&standalone) {
            if let Some(found) = parse_cli_oauth_token(&text) {
                return Some(found);
            }
        }
    }
    None
}

fn parse_cli_oauth_token(raw: &str) -> Option<(String, Option<String>, Option<String>)> {
    let v: Value = serde_json::from_str(raw).ok()?;
    let tok = v.get("token").unwrap_or(&v);
    let access = tok
        .get("access_token")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    if let Some(exp_str) = tok.get("expiry").and_then(Value::as_str) {
        if let Some(exp) = parse_rfc3339_epoch(exp_str) {
            let now = crate::usage::now_epoch_secs();
            if exp <= now.saturating_add(30) {
                return None;
            }
        }
    }
    let project = v
        .get("project_id")
        .or_else(|| v.get("projectId"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let tier = extract_tier_field(&v, &["user_tier", "userTier"]);
    Some((access.to_string(), project, tier))
}

fn refresh_google_oauth(
    client_id: &str,
    client_secret: &str,
    refresh_token: &str,
) -> Option<String> {
    let body = format!(
        "client_id={}&client_secret={}&refresh_token={}&grant_type=refresh_token",
        url_encode(client_id),
        url_encode(client_secret),
        url_encode(refresh_token),
    );
    let headers = [("Content-Type", "application/x-www-form-urlencoded")];
    let resp = match http_json(
        "POST",
        "oauth2.googleapis.com",
        "/token",
        &headers,
        Some(&body),
    ) {
        HttpResult::Ok(v) => v,
        _ => return None,
    };
    resp.get("access_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(windows)]
fn decode_go_keyring_secret(raw: &[u8]) -> String {
    let text = String::from_utf8_lossy(raw).to_string();
    if let Some(b64) = text.strip_prefix("go-keyring-base64:") {
        if let Some(bytes) = decode_base64(b64.trim()) {
            return String::from_utf8_lossy(&bytes).to_string();
        }
    }
    if let Some(hex_str) = text.strip_prefix("go-keyring-encoded:") {
        if let Some(bytes) = decode_hex(hex_str.trim()) {
            return String::from_utf8_lossy(&bytes).to_string();
        }
    }
    text
}

#[cfg(windows)]
fn decode_hex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(s.len() / 2);
    let bytes = s.as_bytes();
    for i in (0..bytes.len()).step_by(2) {
        let hi = (bytes[i] as char).to_digit(16)? as u8;
        let lo = (bytes[i + 1] as char).to_digit(16)? as u8;
        out.push((hi << 4) | lo);
    }
    Some(out)
}

#[cfg(windows)]
fn decode_base64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity((s.len() * 3) / 4);
    let mut buf = 0u32;
    let mut bits = 0u8;
    for b in s.bytes() {
        if b == b'=' || b.is_ascii_whitespace() {
            continue;
        }
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        buf = (buf << 6) | (val as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Some(out)
}

/// Parses RFC3339 timestamps (`YYYY-MM-DDTHH:MM:SS(.fff)?(Z|+HH:MM|-HH:MM)`) into Unix epoch seconds.
pub fn parse_rfc3339_epoch(input: &str) -> Option<u64> {
    let s = input.trim();
    if s.len() < 20 {
        return None;
    }
    let bytes = s.as_bytes();
    if bytes[4] != b'-' || bytes[7] != b'-' || !matches!(bytes[10], b'T' | b't' | b' ') {
        return None;
    }
    let year: i64 = s[0..4].parse().ok()?;
    let month: u32 = s[5..7].parse().ok()?;
    let day: u32 = s[8..10].parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let hour: i64 = s[11..13].parse().ok()?;
    let min: i64 = s[14..16].parse().ok()?;
    let sec: i64 = s[17..19].parse().ok()?;
    if hour > 23 || min > 59 || sec > 60 {
        return None;
    }
    let mut rest = &s[19..];
    if let Some(after_dot) = rest.strip_prefix('.') {
        let digits_end = after_dot
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(after_dot.len());
        rest = &after_dot[digits_end..];
    }
    let tz_offset_secs: i64 = if rest.eq_ignore_ascii_case("Z") {
        0
    } else if rest.len() >= 6 && matches!(rest.as_bytes()[0], b'+' | b'-') {
        let sign = if rest.as_bytes()[0] == b'-' { -1 } else { 1 };
        let tzh: i64 = rest[1..3].parse().ok()?;
        let tzm: i64 = rest[4..6].parse().ok()?;
        sign * (tzh * 3600 + tzm * 60)
    } else {
        return None;
    };

    // Howard Hinnant's days_from_civil algorithm.
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u32;
    let m = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * m + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe as i64 - 719_468;
    let total = days * 86_400 + hour * 3_600 + min * 60 + sec - tz_offset_secs;
    u64::try_from(total).ok()
}

#[cfg(windows)]
fn read_windows_generic_credential(target: &str) -> Option<Vec<u8>> {
    use std::ffi::c_void;

    #[repr(C)]
    struct CredentialW {
        flags: u32,
        cred_type: u32,
        target_name: *mut u16,
        comment: *mut u16,
        last_written: u64,
        credential_blob_size: u32,
        credential_blob: *mut u8,
        persist: u32,
        attribute_count: u32,
        attributes: *mut c_void,
        target_alias: *mut u16,
        user_name: *mut u16,
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn CredReadW(
            target_name: *const u16,
            cred_type: u32,
            flags: u32,
            credential: *mut *mut CredentialW,
        ) -> i32;
        fn CredFree(buffer: *mut c_void);
    }

    let wide: Vec<u16> = target.encode_utf16().chain(std::iter::once(0)).collect();
    let mut ptr: *mut CredentialW = std::ptr::null_mut();
    // CRED_TYPE_GENERIC = 1
    let ok = unsafe { CredReadW(wide.as_ptr(), 1, 0, &mut ptr) };
    if ok == 0 || ptr.is_null() {
        return None;
    }
    let result = unsafe {
        let cred = &*ptr;
        if cred.credential_blob_size == 0 || cred.credential_blob.is_null() {
            None
        } else {
            Some(
                std::slice::from_raw_parts(
                    cred.credential_blob,
                    cred.credential_blob_size as usize,
                )
                .to_vec(),
            )
        }
    };
    unsafe { CredFree(ptr as *mut c_void) };
    result
}

pub(crate) enum HttpResult {
    Ok(Value),
    HttpError,
    TransportError,
}

fn env_http_proxy() -> Option<String> {
    for key in ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"] {
        if let Ok(val) = std::env::var(key) {
            if let Some(normalized) = normalize_winhttp_proxy(&val) {
                return Some(normalized);
            }
        }
    }
    None
}

fn normalize_winhttp_proxy(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.to_ascii_lowercase().starts_with("socks") {
        return None;
    }
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    // Strip optional userinfo (`user:pass@`) or trailing path.
    let after_at = without_scheme
        .rsplit_once('@')
        .map(|(_, host)| host)
        .unwrap_or(without_scheme);
    let host_port = after_at.split('/').next().unwrap_or("").trim();
    (!host_port.is_empty()).then(|| host_port.to_string())
}

#[cfg(windows)]
fn http_json(
    method: &str,
    host: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
) -> HttpResult {
    http_json_with_options(method, host, path, headers, body, 6_000, 2 * 1024 * 1024)
}

#[cfg(windows)]
fn cached_fallback_proxy() -> &'static Mutex<Option<String>> {
    static PROXY: OnceLock<Mutex<Option<String>>> = OnceLock::new();
    PROXY.get_or_init(|| Mutex::new(None))
}

#[cfg(windows)]
fn detect_local_registry_proxy() -> Option<String> {
    use std::ffi::c_void;
    use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
    use std::time::Duration;

    const HKEY_CURRENT_USER: isize = -2147483647;
    const RRF_RT_REG_SZ: u32 = 0x0000_0002;

    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(
            hkey: isize,
            sub_key: *const u16,
            value: *const u16,
            flags: u32,
            pdw_type: *mut u32,
            pv_data: *mut c_void,
            pcb_data: *mut u32,
        ) -> i32;
    }

    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    let sub_key = wide(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings");
    let val_name = wide("ProxyServer");
    let mut buf = [0u16; 256];
    let mut bytes_len = (buf.len() * std::mem::size_of::<u16>()) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            sub_key.as_ptr(),
            val_name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as *mut c_void,
            &mut bytes_len,
        )
    };
    if status != 0 || bytes_len < 2 {
        return None;
    }
    let units = (bytes_len as usize / 2).min(buf.len());
    let raw = String::from_utf16_lossy(&buf[..units]);
    let trimmed = raw.trim_end_matches('\0').trim();
    // Handle `https=127.0.0.1:7897;http=127.0.0.1:7897` or plain `127.0.0.1:7897`.
    let candidate = trimmed
        .split(';')
        .find_map(|part| {
            let p = part.trim();
            p.strip_prefix("https=")
                .or_else(|| p.strip_prefix("HTTPS="))
        })
        .or_else(|| {
            trimmed.split(';').find_map(|part| {
                let p = part.trim();
                p.strip_prefix("http=").or_else(|| p.strip_prefix("HTTP="))
            })
        })
        .unwrap_or(trimmed);
    let host_port = normalize_winhttp_proxy(candidate)?;
    let lower = host_port.to_ascii_lowercase();
    if !(lower.starts_with("127.0.0.1:") || lower.starts_with("localhost:")) {
        return None;
    }
    // Verify the local proxy port is actually accepting TCP connections (<150ms) before using it.
    let addr: SocketAddr = host_port.to_socket_addrs().ok()?.next()?;
    TcpStream::connect_timeout(&addr, Duration::from_millis(150)).ok()?;
    Some(host_port)
}

#[cfg(windows)]
#[derive(Clone, Copy)]
enum WinHttpProxy<'a> {
    Automatic,
    Direct,
    Named(&'a str),
}

#[cfg(windows)]
pub fn test_network_connectivity() -> Result<String, String> {
    let cfg = network_config();
    if is_offline() {
        return Err("offline".into());
    }
    let res = http_json_with_options(
        "GET",
        "openrouter.ai",
        "/api/v1/models",
        &[("Accept", "application/json")],
        None,
        5_000,
        4 * 1024 * 1024,
    );
    match res {
        HttpResult::Ok(_) => {
            let route = match cfg.mode {
                ProxyMode::Custom => normalize_winhttp_proxy(&cfg.custom_proxy)
                    .map(|p| format!("proxy {p}"))
                    .unwrap_or_else(|| "direct".into()),
                ProxyMode::Direct => "direct".into(),
                ProxyMode::Auto => env_http_proxy()
                    .or_else(|| cached_fallback_proxy().lock().ok().and_then(|g| g.clone()))
                    .map(|p| format!("proxy {p}"))
                    .unwrap_or_else(|| "direct".into()),
                ProxyMode::Offline => "offline".into(),
            };
            Ok(route)
        }
        HttpResult::HttpError => Err("http_error".into()),
        HttpResult::TransportError => Err("transport_error".into()),
    }
}

#[cfg(not(windows))]
pub fn test_network_connectivity() -> Result<String, String> {
    if is_offline() {
        Err("offline".into())
    } else {
        Err("unsupported".into())
    }
}

#[cfg(windows)]
pub(crate) fn http_json_with_options(
    method: &str,
    host: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
    receive_timeout_ms: i32,
    max_bytes: usize,
) -> HttpResult {
    if is_offline() {
        return HttpResult::TransportError;
    }
    let cfg = network_config();
    match cfg.mode {
        ProxyMode::Offline => return HttpResult::TransportError,
        ProxyMode::Direct => {
            return http_json_winhttp(
                method,
                host,
                path,
                headers,
                body,
                5_000,
                receive_timeout_ms,
                max_bytes,
                WinHttpProxy::Direct,
            );
        }
        ProxyMode::Custom => {
            let proxy = normalize_winhttp_proxy(&cfg.custom_proxy);
            let mode = match proxy.as_deref() {
                Some(p) => WinHttpProxy::Named(p),
                None => WinHttpProxy::Direct,
            };
            return http_json_winhttp(
                method,
                host,
                path,
                headers,
                body,
                5_000,
                receive_timeout_ms,
                max_bytes,
                mode,
            );
        }
        ProxyMode::Auto => {}
    }

    if let Some(proxy) = env_http_proxy() {
        return http_json_winhttp(
            method,
            host,
            path,
            headers,
            body,
            5_000,
            receive_timeout_ms,
            max_bytes,
            WinHttpProxy::Named(&proxy),
        );
    }
    let cached = cached_fallback_proxy().lock().ok().and_then(|g| g.clone());
    if let Some(ref proxy) = cached {
        let res = http_json_winhttp(
            method,
            host,
            path,
            headers,
            body,
            5_000,
            receive_timeout_ms,
            max_bytes,
            WinHttpProxy::Named(proxy),
        );
        if !matches!(res, HttpResult::TransportError) {
            return res;
        }
        if let Ok(mut guard) = cached_fallback_proxy().lock() {
            *guard = None;
        }
    }
    let local_proxy = detect_local_registry_proxy();
    let direct_connect_ms = if local_proxy.is_some() { 2_000 } else { 5_000 };
    let res = http_json_winhttp(
        method,
        host,
        path,
        headers,
        body,
        direct_connect_ms,
        receive_timeout_ms,
        max_bytes,
        WinHttpProxy::Automatic,
    );
    if matches!(res, HttpResult::TransportError) {
        if let Some(proxy) = local_proxy {
            let retry = http_json_winhttp(
                method,
                host,
                path,
                headers,
                body,
                5_000,
                receive_timeout_ms,
                max_bytes,
                WinHttpProxy::Named(&proxy),
            );
            if !matches!(retry, HttpResult::TransportError) {
                if let Ok(mut guard) = cached_fallback_proxy().lock() {
                    *guard = Some(proxy);
                }
                return retry;
            }
        }
    }
    res
}

#[cfg(windows)]
fn http_json_winhttp(
    method: &str,
    host: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
    connect_timeout_ms: i32,
    receive_timeout_ms: i32,
    max_bytes: usize,
    proxy_mode: WinHttpProxy<'_>,
) -> HttpResult {
    use std::ffi::c_void;
    type HInternet = *mut c_void;

    const WINHTTP_ACCESS_TYPE_NO_PROXY: u32 = 1;
    const WINHTTP_ACCESS_TYPE_NAMED_PROXY: u32 = 3;
    const WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
    const INTERNET_DEFAULT_HTTPS_PORT: u16 = 443;
    const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
    const WINHTTP_ADDREQ_FLAG_ADD: u32 = 0x2000_0000;
    const WINHTTP_ADDREQ_FLAG_REPLACE: u32 = 0x8000_0000;
    const WINHTTP_QUERY_STATUS_CODE: u32 = 19;
    const WINHTTP_QUERY_FLAG_NUMBER: u32 = 0x2000_0000;
    const WINHTTP_OPTION_REDIRECT_POLICY: u32 = 88;
    const WINHTTP_OPTION_REDIRECT_POLICY_NEVER: u32 = 0;
    const WINHTTP_OPTION_DECOMPRESSION: u32 = 118;
    const WINHTTP_DECOMPRESSION_FLAG_ALL: u32 = 0x0000_0003;

    #[link(name = "winhttp")]
    extern "system" {
        fn WinHttpOpen(
            agent: *const u16,
            access_type: u32,
            proxy: *const u16,
            proxy_bypass: *const u16,
            flags: u32,
        ) -> HInternet;
        fn WinHttpSetTimeouts(
            handle: HInternet,
            resolve_ms: i32,
            connect_ms: i32,
            send_ms: i32,
            receive_ms: i32,
        ) -> i32;
        fn WinHttpConnect(
            session: HInternet,
            server_name: *const u16,
            port: u16,
            reserved: u32,
        ) -> HInternet;
        fn WinHttpOpenRequest(
            connect: HInternet,
            verb: *const u16,
            object_name: *const u16,
            version: *const u16,
            referrer: *const u16,
            accept_types: *const *const u16,
            flags: u32,
        ) -> HInternet;
        fn WinHttpSetOption(
            handle: HInternet,
            option: u32,
            buffer: *const c_void,
            buffer_len: u32,
        ) -> i32;
        fn WinHttpAddRequestHeaders(
            request: HInternet,
            headers: *const u16,
            headers_len: u32,
            modifiers: u32,
        ) -> i32;
        fn WinHttpSendRequest(
            request: HInternet,
            headers: *const u16,
            headers_len: u32,
            optional: *const c_void,
            optional_len: u32,
            total_len: u32,
            context: usize,
        ) -> i32;
        fn WinHttpReceiveResponse(request: HInternet, reserved: *mut c_void) -> i32;
        fn WinHttpQueryHeaders(
            request: HInternet,
            info_level: u32,
            name: *const u16,
            buffer: *mut c_void,
            buffer_len: *mut u32,
            index: *mut u32,
        ) -> i32;
        fn WinHttpQueryDataAvailable(request: HInternet, bytes_available: *mut u32) -> i32;
        fn WinHttpReadData(
            request: HInternet,
            buffer: *mut c_void,
            bytes_to_read: u32,
            bytes_read: *mut u32,
        ) -> i32;
        fn WinHttpCloseHandle(handle: HInternet) -> i32;
    }

    struct Handle(HInternet);
    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    let agent = wide("Niubia/0.1");
    let proxy_w = match proxy_mode {
        WinHttpProxy::Named(p) => Some(wide(p)),
        _ => None,
    };
    let bypass_w = wide("localhost;127.0.0.1;<local>");
    let session = Handle(unsafe {
        match (&proxy_mode, &proxy_w) {
            (WinHttpProxy::Named(_), Some(pw)) => WinHttpOpen(
                agent.as_ptr(),
                WINHTTP_ACCESS_TYPE_NAMED_PROXY,
                pw.as_ptr(),
                bypass_w.as_ptr(),
                0,
            ),
            (WinHttpProxy::Direct, _) => WinHttpOpen(
                agent.as_ptr(),
                WINHTTP_ACCESS_TYPE_NO_PROXY,
                std::ptr::null(),
                std::ptr::null(),
                0,
            ),
            _ => WinHttpOpen(
                agent.as_ptr(),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                std::ptr::null(),
                std::ptr::null(),
                0,
            ),
        }
    });
    if session.0.is_null() {
        return HttpResult::TransportError;
    }
    unsafe {
        WinHttpSetTimeouts(
            session.0,
            connect_timeout_ms.min(4_000),
            connect_timeout_ms,
            5_000,
            receive_timeout_ms,
        );
    }

    let host_w = wide(host);
    let conn = Handle(unsafe {
        WinHttpConnect(session.0, host_w.as_ptr(), INTERNET_DEFAULT_HTTPS_PORT, 0)
    });
    if conn.0.is_null() {
        return HttpResult::TransportError;
    }

    let verb_w = wide(method);
    let path_w = wide(path);
    let req = Handle(unsafe {
        WinHttpOpenRequest(
            conn.0,
            verb_w.as_ptr(),
            path_w.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        )
    });
    if req.0.is_null() {
        return HttpResult::TransportError;
    }
    let no_redirect = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
    let decomp_all = WINHTTP_DECOMPRESSION_FLAG_ALL;
    unsafe {
        WinHttpSetOption(
            req.0,
            WINHTTP_OPTION_REDIRECT_POLICY,
            &no_redirect as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        );
        WinHttpSetOption(
            req.0,
            WINHTTP_OPTION_DECOMPRESSION,
            &decomp_all as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        );
    }

    for (k, v) in headers {
        let line = wide(&format!("{k}: {v}\r\n"));
        unsafe {
            WinHttpAddRequestHeaders(
                req.0,
                line.as_ptr(),
                (line.len() - 1) as u32,
                WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
            );
        }
    }

    let body_bytes = body.map(str::as_bytes).unwrap_or(&[]);
    let sent = unsafe {
        WinHttpSendRequest(
            req.0,
            std::ptr::null(),
            0,
            if body_bytes.is_empty() {
                std::ptr::null()
            } else {
                body_bytes.as_ptr() as *const c_void
            },
            body_bytes.len() as u32,
            body_bytes.len() as u32,
            0,
        )
    };
    if sent == 0 {
        return HttpResult::TransportError;
    }
    if unsafe { WinHttpReceiveResponse(req.0, std::ptr::null_mut()) } == 0 {
        return HttpResult::TransportError;
    }

    let mut status: u32 = 0;
    let mut status_len = std::mem::size_of::<u32>() as u32;
    let queried = unsafe {
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            std::ptr::null(),
            &mut status as *mut u32 as *mut c_void,
            &mut status_len,
            std::ptr::null_mut(),
        )
    };
    if queried == 0 {
        return HttpResult::TransportError;
    }
    if !(200..300).contains(&status) {
        return HttpResult::HttpError;
    }

    let deadline = std::time::Instant::now()
        + std::time::Duration::from_millis(receive_timeout_ms.max(1_000) as u64);
    let mut data: Vec<u8> = Vec::new();
    let mut read_buf = [0u8; 32 * 1024];
    loop {
        if std::time::Instant::now() >= deadline {
            return HttpResult::TransportError;
        }
        let mut avail: u32 = 0;
        if unsafe { WinHttpQueryDataAvailable(req.0, &mut avail) } == 0 || avail == 0 {
            break;
        }
        let to_read = (avail as usize).min(read_buf.len());
        if data.len().saturating_add(to_read) > max_bytes {
            return HttpResult::TransportError;
        }
        let mut read: u32 = 0;
        if unsafe {
            WinHttpReadData(
                req.0,
                read_buf.as_mut_ptr() as *mut c_void,
                to_read as u32,
                &mut read,
            )
        } == 0
            || read == 0
        {
            break;
        }
        data.extend_from_slice(&read_buf[..read as usize]);
    }

    match serde_json::from_slice(&data) {
        Ok(val) => HttpResult::Ok(val),
        Err(_) => HttpResult::HttpError,
    }
}

#[cfg(not(windows))]
fn http_json(
    method: &str,
    host: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
) -> HttpResult {
    http_json_with_options(method, host, path, headers, body, 6_000, 2 * 1024 * 1024)
}

#[cfg(not(windows))]
pub(crate) fn http_json_with_options(
    _method: &str,
    _host: &str,
    _path: &str,
    _headers: &[(&str, &str)],
    _body: Option<&str>,
    _receive_timeout_ms: i32,
    _max_bytes: usize,
) -> HttpResult {
    HttpResult::TransportError
}

pub const CLAUDE_HOST_ENV_VARS: &[&str] = &[
    "CLAUDECODE",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_HOST_SESSION_ID",
    "CLAUDE_CODE_CHILD_SESSION",
    "CLAUDE_CODE_SESSION_ATTENDED",
    "CLAUDE_CODE_MESSAGING_SOCKET",
    "CLAUDE_CODE_MESSAGING_TOKEN",
    "CLAUDE_CODE_EXECPATH",
    "CLAUDE_CODE_DESKTOP_APP_VERSION",
    "CLAUDE_EFFORT",
    "CLAUDE_PID",
    "CLAUDE_AGENT_SDK_VERSION",
    "ELECTRON_RUN_AS_NODE",
    "FORCE_CODE_TERMINAL",
];

#[derive(Clone, Debug, Default)]
pub struct ClaudeProbeResult {
    pub models: Vec<ModelInfo>,
    pub plan: Option<String>,
    pub windows: Vec<RateLimitWindow>,
}

/// Resolves Windows `.cmd`/`.bat`/`.ps1` npm/WinGet launcher shims directly to the native
/// `claude.exe` binary so child processes bypass `cmd.exe` quoting and pipe issues.
pub fn resolve_claude_native_binary(hint: Option<&Path>) -> Option<PathBuf> {
    let resolved = match hint {
        Some(p) if p.is_file() => p.to_path_buf(),
        _ => find_claude_on_path()?,
    };
    let ext = resolved
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if matches!(ext.as_str(), "cmd" | "bat" | "ps1") {
        if let Some(dir) = resolved.parent() {
            let candidates = [
                dir.join("node_modules")
                    .join("@anthropic-ai")
                    .join("claude-code")
                    .join("bin")
                    .join("claude.exe"),
                dir.join("..")
                    .join("Packages")
                    .join("Anthropic.ClaudeCode_Microsoft.Winget.Source_8wekyb3d8bbwe")
                    .join("claude.exe"),
            ];
            for cand in candidates {
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
    }
    Some(resolved)
}

fn find_claude_on_path() -> Option<PathBuf> {
    let path_env = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_env) {
        for name in ["claude.exe", "claude.cmd", "claude.bat", "claude"] {
            let cand = dir.join(name);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

fn read_local_claude_credentials() -> (Option<String>, Option<String>) {
    let Some(home) = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .ok()
        .filter(|s| !s.trim().is_empty())
    else {
        return (None, None);
    };
    let cred_path = PathBuf::from(home)
        .join(".claude")
        .join(".credentials.json");
    let Ok(text) = std::fs::read_to_string(cred_path) else {
        return (None, None);
    };
    let Ok(val) = serde_json::from_str::<Value>(&text) else {
        return (None, None);
    };
    let oauth = val.get("claudeAiOauth");
    let token = oauth
        .and_then(|o| o.get("accessToken"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let sub = oauth
        .and_then(|o| o.get("subscriptionType"))
        .and_then(Value::as_str);
    let tier = oauth
        .and_then(|o| o.get("rateLimitTier"))
        .and_then(Value::as_str);
    let plan = crate::usage::normalize_claude_plan_label(sub, tier);
    (token, plan)
}

pub fn parse_claude_usage_limits_value(val: &Value) -> (Option<String>, Vec<RateLimitWindow>) {
    let sub = val
        .get("subscription_type")
        .or_else(|| val.get("subscriptionType"))
        .and_then(Value::as_str);
    let plan = crate::usage::normalize_claude_plan_label(sub, None);

    // Supports both `get_usage` `{ rate_limits: { ... } }` and direct `/api/oauth/usage` `{ five_hour, seven_day, ... }`.
    let limits = val.get("rate_limits").unwrap_or(val);
    let mut windows = Vec::new();

    if let Some(w5) = limits.get("five_hour") {
        if let Some(pct) = w5.get("utilization").and_then(Value::as_f64) {
            let resets = w5
                .get("resets_at")
                .and_then(Value::as_str)
                .and_then(parse_rfc3339_epoch);
            windows.push(RateLimitWindow {
                id: "five_hour".into(),
                label: "5h Session".into(),
                used_percent: pct.clamp(0.0, 100.0),
                resets_at: resets,
                window_mins: Some(SUMMARY_5H_MINS),
            });
        }
    }
    if let Some(w7) = limits.get("seven_day") {
        if let Some(pct) = w7.get("utilization").and_then(Value::as_f64) {
            let resets = w7
                .get("resets_at")
                .and_then(Value::as_str)
                .and_then(parse_rfc3339_epoch);
            windows.push(RateLimitWindow {
                id: "seven_day".into(),
                label: "Weekly".into(),
                used_percent: pct.clamp(0.0, 100.0),
                resets_at: resets,
                window_mins: Some(SUMMARY_WEEKLY_MINS),
            });
        }
    }
    if let Some(scoped) = limits.get("model_scoped").and_then(Value::as_array) {
        for entry in scoped {
            let Some(name) = entry
                .get("display_name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let Some(pct) = entry.get("utilization").and_then(Value::as_f64) else {
                continue;
            };
            let resets = entry
                .get("resets_at")
                .and_then(Value::as_str)
                .and_then(parse_rfc3339_epoch);
            let slug: String = name
                .to_ascii_lowercase()
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .collect();
            windows.push(RateLimitWindow {
                id: format!("seven_day_{slug}"),
                label: format!("Weekly · {name}"),
                used_percent: pct.clamp(0.0, 100.0),
                resets_at: resets,
                window_mins: Some(SUMMARY_WEEKLY_MINS),
            });
        }
    }
    for (key, label) in [
        ("seven_day_sonnet", "Weekly · Sonnet"),
        ("seven_day_opus", "Weekly · Opus"),
    ] {
        if windows.iter().any(|w| w.id == key) {
            continue;
        }
        if let Some(entry) = limits.get(key) {
            if let Some(pct) = entry.get("utilization").and_then(Value::as_f64) {
                let resets = entry
                    .get("resets_at")
                    .and_then(Value::as_str)
                    .and_then(parse_rfc3339_epoch);
                windows.push(RateLimitWindow {
                    id: key.into(),
                    label: label.into(),
                    used_percent: pct.clamp(0.0, 100.0),
                    resets_at: resets,
                    window_mins: Some(SUMMARY_WEEKLY_MINS),
                });
            }
        }
    }
    if let Some(extra) = limits.get("extra_usage") {
        if extra.get("is_enabled").and_then(Value::as_bool) == Some(true) {
            let used = extra.get("used_credits").and_then(Value::as_f64);
            let limit = extra.get("monthly_limit").and_then(Value::as_f64);
            let pct = match (used, limit) {
                (Some(u), Some(l)) if u >= 0.0 && l > 0.0 => Some((u / l) * 100.0),
                _ => extra.get("utilization").and_then(Value::as_f64),
            };
            if let Some(p) = pct.filter(|v| v.is_finite() && *v >= 0.0) {
                windows.push(RateLimitWindow {
                    id: "monthly_spend".into(),
                    label: "Monthly Spend".into(),
                    used_percent: p.clamp(0.0, 100.0),
                    resets_at: None,
                    window_mins: Some(SUMMARY_MONTHLY_MINS),
                });
            }
        }
    }
    (plan, windows)
}

pub fn probe_claude_live(bin_hint: Option<&Path>) -> Option<ClaudeProbeResult> {
    let (cred_token, cred_plan) = read_local_claude_credentials();
    let mut out = ClaudeProbeResult {
        models: Vec::new(),
        plan: cred_plan.clone(),
        windows: Vec::new(),
    };
    if is_offline() {
        return (out.plan.is_some()).then_some(out);
    }

    if let Some(exe) = resolve_claude_native_binary(bin_hint) {
        if let Some(cli_res) = run_claude_cli_probe(&exe) {
            if !cli_res.models.is_empty() {
                out.models = cli_res.models;
            }
            if cli_res.plan.is_some() {
                out.plan = cli_res.plan;
            }
            if !cli_res.windows.is_empty() {
                out.windows = cli_res.windows;
            }
        }
    }

    if out.windows.is_empty() {
        if let Some(token) = cred_token {
            let auth = format!("Bearer {token}");
            let headers = [
                ("Authorization", auth.as_str()),
                ("anthropic-beta", "oauth-2025-04-20"),
                ("User-Agent", "claude-cli/2.1.0 (external, cli)"),
                ("Accept", "application/json"),
            ];
            if let HttpResult::Ok(val) = http_json(
                "GET",
                "api.anthropic.com",
                "/api/oauth/usage",
                &headers,
                None,
            ) {
                let (p, wins) = parse_claude_usage_limits_value(&val);
                if out.plan.is_none() {
                    out.plan = p;
                }
                if !wins.is_empty() {
                    out.windows = wins;
                }
            }
        }
    }

    if out.models.is_empty() && out.plan.is_none() && out.windows.is_empty() {
        None
    } else {
        Some(out)
    }
}

fn run_claude_cli_probe(exe: &Path) -> Option<ClaudeProbeResult> {
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    let mut args = vec![
        "--print",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--no-session-persistence",
        "--settings",
        "{\"disableAllHooks\":true}",
        "--mcp-config",
        "{\"mcpServers\":{}}",
        "--allowedTools",
        "",
    ];
    let has_managed_mcp = Path::new(r"C:\Program Files\ClaudeCode\managed-mcp.json").exists();
    if !has_managed_mcp {
        args.push("--strict-mcp-config");
    }

    let mut cmd = Command::new(exe);
    cmd.args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .env("ENABLE_CLAUDEAI_MCP_SERVERS", "false")
        .env("CLAUDE_CODE_AUTO_CONNECT_IDE", "0")
        .env("CLAUDE_CODE_IDE_SKIP_AUTO_INSTALL", "1")
        .env("CLAUDE_CODE_ENTRYPOINT", "niubia");
    for key in CLAUDE_HOST_ENV_VARS {
        cmd.env_remove(key);
    }
    if let Some(proxy_url) = effective_cli_proxy_url() {
        cmd.env("HTTP_PROXY", &proxy_url)
            .env("HTTPS_PROXY", &proxy_url);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn().ok()?;
    let mut stdin = child.stdin.take()?;
    let stdout = child.stdout.take()?;

    let (tx, rx) = mpsc::channel::<Value>();
    std::thread::spawn(move || {
        let reader = BufReader::new(stdout);
        for line in reader.lines().map_while(Result::ok) {
            if let Ok(val) = serde_json::from_str::<Value>(line.trim()) {
                if tx.send(val).is_err() {
                    break;
                }
            }
        }
    });

    let send = |stdin: &mut std::process::ChildStdin, rid: &str, body: Value| -> bool {
        let msg = json!({
            "type": "control_request",
            "request_id": rid,
            "request": body,
        });
        serde_json::to_string(&msg)
            .ok()
            .and_then(|s| writeln!(stdin, "{s}").ok())
            .and_then(|_| stdin.flush().ok())
            .is_some()
    };

    let wait_for = |rid: &str, timeout: Duration| -> Option<Value> {
        let deadline = Instant::now() + timeout;
        while let Some(rem) = deadline.checked_duration_since(Instant::now()) {
            let Ok(val) = rx.recv_timeout(rem) else {
                break;
            };
            if val.get("type").and_then(Value::as_str) == Some("control_response")
                && val.pointer("/response/request_id").and_then(Value::as_str) == Some(rid)
            {
                return val.pointer("/response/response").cloned();
            }
        }
        None
    };

    let mut out = ClaudeProbeResult::default();
    if send(&mut stdin, "p_init", json!({"subtype": "initialize"})) {
        if let Some(init_body) = wait_for("p_init", Duration::from_secs(10)) {
            out.models = crate::models::parse_claude_init_models(&init_body);
            let acct = init_body.get("account");
            let sub = acct
                .and_then(|a| a.get("subscriptionType"))
                .and_then(Value::as_str);
            let api_src = acct
                .and_then(|a| a.get("apiKeySource"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty() && *s != "none");
            let auth_method = acct
                .and_then(|a| a.get("authMethod"))
                .and_then(Value::as_str);
            if api_src.is_some()
                || auth_method
                    .map(|s| s.to_ascii_lowercase().contains("apikey"))
                    .unwrap_or(false)
            {
                out.plan = Some("API KEY".into());
            } else if let Some(p) = crate::usage::normalize_claude_plan_label(sub, None) {
                out.plan = Some(p);
            }
        }
    }

    if send(
        &mut stdin,
        "p_usage",
        json!({"subtype": "get_usage", "skip_behaviors": true}),
    ) {
        if let Some(usage_body) = wait_for("p_usage", Duration::from_secs(6)) {
            let (p, wins) = parse_claude_usage_limits_value(&usage_body);
            if out.plan.is_none() {
                out.plan = p;
            }
            out.windows = wins;
        }
    }

    drop(stdin);
    let _ = child.kill();
    let _ = child.wait();
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_antigravity_summary_5h_and_weekly_buckets() {
        let resp = json!({
            "groups": [
                {
                    "displayName": "Third Party",
                    "buckets": [
                        {
                            "bucketId": "3p-weekly",
                            "window": "weekly",
                            "remainingFraction": 0.85,
                            "resetTime": "2026-12-04T00:00:00Z"
                        },
                        {
                            "bucketId": "3p-5h",
                            "window": "5h",
                            "remainingFraction": 0.50,
                            "resetTime": "2026-11-27T15:00:00Z"
                        }
                    ]
                },
                {
                    "displayName": "Gemini",
                    "buckets": [
                        {
                            "bucketId": "gemini-weekly",
                            "window": "weekly",
                            "remainingFraction": 0.61,
                            "resetTime": "2026-12-04T00:00:00Z"
                        },
                        {
                            "bucketId": "gemini-5h",
                            "window": "5h",
                            "remainingFraction": 0.72,
                            "resetTime": "2026-11-27T15:00:00Z"
                        }
                    ]
                }
            ]
        });
        let windows = parse_antigravity_summary(&resp, 1_795_680_000);
        assert_eq!(windows.len(), 4);
        assert_eq!(windows[0].label, "Gemini · 5h");
        assert!((windows[0].used_percent - 28.0).abs() < 0.01);
        assert_eq!(windows[1].label, "Gemini · Weekly");
        assert!((windows[1].used_percent - 39.0).abs() < 0.01);
        assert_eq!(windows[2].label, "Claude & GPT · 5h");
        assert!((windows[2].used_percent - 50.0).abs() < 0.01);
        assert_eq!(windows[3].label, "Claude & GPT · Weekly");
        assert!((windows[3].used_percent - 15.0).abs() < 0.01);
    }

    #[test]
    fn parses_antigravity_models_fallback_with_weekly() {
        let resp = json!({
            "models": {
                "gemini-3.1-pro": {
                    "modelProvider": "MODEL_PROVIDER_GOOGLE",
                    "quotaInfo": { "remainingFraction": 0.80, "resetTime": "2026-11-27T15:00:00Z" },
                    "weeklyQuotaInfo": { "remainingFraction": 0.55, "resetTime": "2026-12-04T00:00:00Z" }
                }
            }
        });
        let windows = parse_antigravity_models(&resp);
        assert_eq!(windows.len(), 2);
        assert_eq!(windows[0].label, "Gemini · Quota");
        assert!((windows[0].used_percent - 20.0).abs() < 0.01);
        assert_eq!(windows[1].label, "Gemini · Weekly");
        assert!((windows[1].used_percent - 45.0).abs() < 0.01);
    }

    #[test]
    fn parses_grok_billing_response() {
        let resp = json!({
            "config": {
                "creditUsagePercent": 27.5,
                "currentPeriod": {
                    "type": "USAGE_PERIOD_TYPE_MONTHLY",
                    "start": "2026-11-01T00:00:00Z",
                    "end": "2026-12-01T00:00:00Z"
                }
            }
        });
        let (_, windows) = parse_grok_billing(&resp).expect("grok billing");
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].label, "Monthly");
        assert!((windows[0].used_percent - 27.5).abs() < 0.01);
        assert!(windows[0].resets_at.is_some());
    }

    #[test]
    fn parses_rfc3339_timestamps() {
        assert_eq!(parse_rfc3339_epoch("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_rfc3339_epoch("2026-11-27T15:00:00.500Z"),
            Some(1_795_791_600)
        );
        assert_eq!(
            parse_rfc3339_epoch("2026-11-27T23:00:00+08:00"),
            Some(1_795_791_600)
        );
    }

    #[test]
    fn normalizes_winhttp_proxy_urls() {
        assert_eq!(
            normalize_winhttp_proxy("http://127.0.0.1:7897/"),
            Some("127.0.0.1:7897".into())
        );
        assert_eq!(
            normalize_winhttp_proxy("https://user:pass@proxy.local:8080"),
            Some("proxy.local:8080".into())
        );
        assert_eq!(normalize_winhttp_proxy("socks5://127.0.0.1:1080"), None);
        assert_eq!(normalize_winhttp_proxy("  "), None);
    }

    #[test]
    fn parses_kiro_usage_limits_with_credits_and_bonus() {
        let resp = json!({
            "nextDateReset": 1796083200.0,
            "subscriptionInfo": {
                "subscriptionTitle": "KIRO FREE"
            },
            "usageBreakdownList": [
                {
                    "displayName": "Credit",
                    "displayNamePlural": "Credits",
                    "currentUsageWithPrecision": 12.5,
                    "usageLimitWithPrecision": 50.0,
                    "nextDateReset": 1796083200.0,
                    "bonuses": [
                        {
                            "bonusCode": "kiroween-26-abc",
                            "displayName": "kiroween-26",
                            "status": "ACTIVE",
                            "currentUsage": 3456.09,
                            "usageLimit": 4000.0,
                            "expiresAt": 1798790400.0
                        },
                        {
                            "bonusCode": "expired-1",
                            "displayName": "old",
                            "status": "EXPIRED",
                            "currentUsage": 100.0,
                            "usageLimit": 100.0
                        }
                    ]
                }
            ]
        });
        let (plan, windows) = parse_kiro_usage_limits(&resp).expect("kiro limits");
        assert_eq!(plan.as_deref(), Some("KIRO FREE"));
        assert_eq!(windows.len(), 2);
        assert_eq!(windows[0].label, "Credits · 12.5 / 50");
        assert!((windows[0].used_percent - 25.0).abs() < 0.01);
        assert_eq!(windows[0].resets_at, Some(1_796_083_200));
        assert_eq!(windows[1].label, "Bonus (kiroween-26) · 3,456.1 / 4,000");
        assert!((windows[1].used_percent - 86.402).abs() < 0.05);
        assert_eq!(windows[1].resets_at, Some(1_798_790_400));
    }

    #[test]
    fn parses_zcode_coding_plan_and_mcp_quota() {
        let resp = json!({
            "code": 200,
            "success": true,
            "data": {
                "level": "lite",
                "limits": [
                    {
                        "type": "TIME_LIMIT",
                        "unit": 5,
                        "number": 1,
                        "usage": 100,
                        "currentValue": 25,
                        "remaining": 75,
                        "percentage": 25,
                        "nextResetTime": 1796008091982_u64
                    },
                    {
                        "type": "TOKENS_LIMIT",
                        "unit": 6,
                        "number": 1,
                        "percentage": 42,
                        "nextResetTime": 1796200000000_u64
                    },
                    {
                        "type": "TOKENS_LIMIT",
                        "unit": 3,
                        "number": 5,
                        "percentage": 18
                    }
                ]
            }
        });
        let (plan, windows) = parse_zcode_quota(&resp).expect("zcode quota");
        assert_eq!(plan.as_deref(), Some("lite"));
        assert_eq!(windows.len(), 3);
        assert_eq!(windows[0].label, "Coding Plan · 5h");
        assert!((windows[0].used_percent - 18.0).abs() < 0.01);
        assert_eq!(windows[1].label, "Coding Plan · Weekly");
        assert!((windows[1].used_percent - 42.0).abs() < 0.01);
        assert_eq!(windows[1].resets_at, Some(1_796_200_000));
        assert_eq!(windows[2].label, "MCP Monthly · 25 / 100");
        assert!((windows[2].used_percent - 25.0).abs() < 0.01);
        assert_eq!(windows[2].resets_at, Some(1_796_008_091));
    }

    #[test]
    fn computes_sha256_and_decrypts_aes_256_gcm() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        #[cfg(windows)]
        {
            // NIST SP 800-38D AES-256-GCM test case (zero key, zero 96-bit IV, 16-byte zero plaintext).
            let key = [0u8; 32];
            let iv = [0u8; 12];
            let ct: [u8; 16] = [
                0xce, 0xa7, 0x40, 0x3d, 0x4d, 0x60, 0x6b, 0x6e, 0x07, 0x4e, 0xc5, 0xd3, 0xba, 0xf3,
                0x9d, 0x18,
            ];
            let tag: [u8; 16] = [
                0xd0, 0xd1, 0xc8, 0xa7, 0x99, 0x99, 0x6b, 0xf0, 0x26, 0x5b, 0x98, 0xb5, 0xd4, 0x8a,
                0xb9, 0x19,
            ];
            let plain = aes_256_gcm_decrypt(&key, &iv, &tag, &ct).expect("aes-256-gcm decrypt");
            assert_eq!(plain, vec![0u8; 16]);
        }
    }

    #[test]
    fn parses_antigravity_load_code_assist_tiers() {
        let ultra = json!({
            "cloudaicompanionProject": "proj-ultra-1",
            "currentTier": { "id": "free-tier", "name": "Free" },
            "paidTier": { "id": "g1-ultra-tier", "name": "Google AI Ultra" }
        });
        assert_eq!(
            parse_antigravity_load_code_assist(&ultra),
            (Some("Ultra".into()), Some("proj-ultra-1".into()))
        );

        let pro = json!({
            "currentTier": { "id": "free-tier" },
            "paidTier": { "id": "G1_PRO_TIER", "name": "Google AI Pro" }
        });
        assert_eq!(
            parse_antigravity_load_code_assist(&pro),
            (Some("Pro".into()), None)
        );

        let plus = json!({
            "paidTier": { "id": "g1-plus-tier", "name": "Google AI Plus" }
        });
        assert_eq!(
            parse_antigravity_load_code_assist(&plus),
            (Some("Plus".into()), None)
        );

        let free = json!({
            "currentTier": { "id": "free-tier", "name": "Free" }
        });
        assert_eq!(
            parse_antigravity_load_code_assist(&free),
            (Some("Free".into()), None)
        );

        assert_eq!(
            normalize_antigravity_tier(Some("G1_ULTRA_LITE_TIER"), None),
            Some("Ultra Lite".into())
        );
        assert_eq!(
            normalize_antigravity_tier(Some("GCP_ENTERPRISE_TIER"), None),
            Some("Enterprise".into())
        );
    }

    #[test]
    fn parses_claude_usage_limits_from_cli_and_oauth_shapes() {
        let cli_usage = json!({
            "subscription_type": "max",
            "rate_limits": {
                "five_hour": { "utilization": 24.0, "resets_at": "2026-12-01T12:00:00Z" },
                "seven_day": { "utilization": 12.5, "resets_at": "2026-12-07T00:00:00Z" },
                "model_scoped": [
                    { "display_name": "Sonnet", "utilization": 9.0, "resets_at": "2026-12-07T00:00:00Z" }
                ],
                "extra_usage": { "is_enabled": true, "used_credits": 15.0, "monthly_limit": 100.0 }
            }
        });
        let (plan, wins) = parse_claude_usage_limits_value(&cli_usage);
        assert_eq!(plan.as_deref(), Some("MAX"));
        assert_eq!(wins.len(), 4);
        assert_eq!(wins[0].id, "five_hour");
        assert!((wins[0].used_percent - 24.0).abs() < 0.01);
        assert_eq!(wins[1].id, "seven_day");
        assert!((wins[1].used_percent - 12.5).abs() < 0.01);
        assert_eq!(wins[2].label, "Weekly · Sonnet");
        assert_eq!(wins[3].id, "monthly_spend");
        assert!((wins[3].used_percent - 15.0).abs() < 0.01);
    }
}
