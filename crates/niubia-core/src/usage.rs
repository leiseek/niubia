use crate::model::ProviderKind;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::{SystemTime, UNIX_EPOCH};

pub const GROK_COST_USD_TICKS_PER_DOLLAR: f64 = 10_000_000_000.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UsagePeriod {
    #[default]
    Today,
    Last24h,
    Last7d,
    Last14d,
    Last30d,
    All,
}

impl UsagePeriod {
    pub const ALL: [UsagePeriod; 6] = [
        UsagePeriod::Today,
        UsagePeriod::Last24h,
        UsagePeriod::Last7d,
        UsagePeriod::Last14d,
        UsagePeriod::Last30d,
        UsagePeriod::All,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            UsagePeriod::Today => "today",
            UsagePeriod::Last24h => "24h",
            UsagePeriod::Last7d => "7d",
            UsagePeriod::Last14d => "14d",
            UsagePeriod::Last30d => "30d",
            UsagePeriod::All => "all",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "today" => Some(UsagePeriod::Today),
            "24h" | "last24h" => Some(UsagePeriod::Last24h),
            "7d" | "last7d" => Some(UsagePeriod::Last7d),
            "14d" | "last14d" => Some(UsagePeriod::Last14d),
            "30d" | "last30d" => Some(UsagePeriod::Last30d),
            "all" => Some(UsagePeriod::All),
            _ => None,
        }
    }

    /// Inclusive Unix-epoch-seconds cutoff for this period (`None` means all-time).
    pub fn cutoff_epoch(self, now_secs: u64, local_midnight_secs: u64) -> Option<u64> {
        match self {
            UsagePeriod::Today => Some(local_midnight_secs),
            UsagePeriod::Last24h => Some(now_secs.saturating_sub(86_400)),
            UsagePeriod::Last7d => Some(now_secs.saturating_sub(7 * 86_400)),
            UsagePeriod::Last14d => Some(now_secs.saturating_sub(14 * 86_400)),
            UsagePeriod::Last30d => Some(now_secs.saturating_sub(30 * 86_400)),
            UsagePeriod::All => None,
        }
    }
}

pub fn local_midnight_epoch_secs() -> u64 {
    let now = now_epoch_secs();
    #[cfg(windows)]
    {
        #[repr(C)]
        struct SystemTimeWin {
            year: u16,
            month: u16,
            day_of_week: u16,
            day: u16,
            hour: u16,
            minute: u16,
            second: u16,
            milliseconds: u16,
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn GetLocalTime(st: *mut SystemTimeWin);
        }
        let mut st = SystemTimeWin {
            year: 0,
            month: 0,
            day_of_week: 0,
            day: 0,
            hour: 0,
            minute: 0,
            second: 0,
            milliseconds: 0,
        };
        unsafe { GetLocalTime(&mut st) };
        let elapsed = (st.hour as u64) * 3_600 + (st.minute as u64) * 60 + (st.second as u64);
        now.saturating_sub(elapsed)
    }
    #[cfg(not(windows))]
    {
        now - (now % 86_400)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ThreadUsage {
    pub input_tokens: u64,
    pub cached_input_tokens: u64,
    pub output_tokens: u64,
    pub reasoning_tokens: u64,
    pub total_tokens: u64,
    pub context_limit: Option<u64>,
    pub cost_usd: Option<f64>,
    pub cost_estimated: bool,
    pub cost_currency: String,
    pub turns: u64,
    pub updated_at: Option<u64>,
}

impl ThreadUsage {
    pub fn effective_total_tokens(&self) -> u64 {
        let sum = self.input_tokens.saturating_add(self.output_tokens);
        self.total_tokens.max(sum)
    }

    pub fn context_percent(&self) -> Option<f64> {
        let limit = self.context_limit.filter(|&v| v > 0)?;
        let used = self.effective_total_tokens();
        Some(((used as f64 / limit as f64) * 100.0).clamp(0.0, 100.0))
    }

    pub fn has_usage(&self) -> bool {
        self.effective_total_tokens() > 0 || self.cost_usd.is_some_and(|c| c > 0.0)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RateLimitWindow {
    pub id: String,
    pub label: String,
    pub used_percent: f64,
    pub resets_at: Option<u64>,
    pub window_mins: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProviderUsageSummary {
    pub provider: ProviderKind,
    pub input_tokens: u64,
    pub cached_input_tokens: u64,
    pub output_tokens: u64,
    pub reasoning_tokens: u64,
    pub total_tokens: u64,
    pub cost_usd: f64,
    pub cost_estimated: bool,
    pub has_cost: bool,
    pub threads: u64,
    pub turns: u64,
    pub plan: Option<String>,
    pub rate_limits: Vec<RateLimitWindow>,
    pub limits_updated_at: Option<u64>,
}

impl ProviderUsageSummary {
    pub fn empty(provider: ProviderKind) -> Self {
        Self {
            provider,
            input_tokens: 0,
            cached_input_tokens: 0,
            output_tokens: 0,
            reasoning_tokens: 0,
            total_tokens: 0,
            cost_usd: 0.0,
            cost_estimated: true,
            has_cost: false,
            threads: 0,
            turns: 0,
            plan: None,
            rate_limits: Vec::new(),
            limits_updated_at: None,
        }
    }

    pub fn max_limit_percent(&self) -> Option<f64> {
        self.rate_limits
            .iter()
            .map(|w| w.used_percent)
            .reduce(f64::max)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct UsageUpdate {
    pub input_tokens: u64,
    pub cached_input_tokens: u64,
    pub output_tokens: u64,
    pub reasoning_tokens: u64,
    pub total_tokens: u64,
    pub context_limit: Option<u64>,
    pub cost_usd: Option<f64>,
    pub cost_currency: Option<String>,
    pub cumulative: bool,
}

impl UsageUpdate {
    pub fn is_empty(&self) -> bool {
        self.input_tokens == 0
            && self.cached_input_tokens == 0
            && self.output_tokens == 0
            && self.reasoning_tokens == 0
            && self.total_tokens == 0
            && self.context_limit.is_none()
            && self.cost_usd.is_none()
    }
}

pub fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Default context window size (tokens) when a provider does not explicitly emit one.
pub fn default_context_limit(provider: ProviderKind, model: Option<&str>) -> u64 {
    if let Some(ctx) = crate::pricing::lookup_context_window(provider, model) {
        return ctx;
    }
    let m = model.unwrap_or("").trim().to_ascii_lowercase();
    match provider {
        ProviderKind::Codex => {
            if m.contains("o3") || m.contains("o4-mini") || m.contains("4.1") {
                200_000
            } else {
                258_400
            }
        }
        ProviderKind::Claude => {
            if m.contains("4-5") || m.contains("4.5") || m.contains("haiku") {
                200_000
            } else {
                1_000_000
            }
        }
        ProviderKind::Grok => 256_000,
        ProviderKind::Kiro => 200_000,
        ProviderKind::Antigravity => {
            if m.contains("claude") || m.contains("gpt") {
                200_000
            } else {
                1_000_000
            }
        }
        ProviderKind::Zcode => 128_000,
    }
}

/// Transparent local cost estimate (USD) from token counts when a provider does not emit cost.
/// Returns `None` when total tokens are zero.
/// Note: `input_tokens` is treated as inclusive of `cached_input_tokens` (Codex / Grok convention).
pub fn estimate_cost_usd(
    provider: ProviderKind,
    model: Option<&str>,
    input_tokens: u64,
    cached_input_tokens: u64,
    output_tokens: u64,
    total_tokens: u64,
) -> Option<f64> {
    let (in_toks, cached_toks, out_toks) = if input_tokens == 0 && output_tokens == 0 {
        if total_tokens == 0 {
            return None;
        }
        // ACP `usage_update` only reports a combined `used` token count without an input/output split.
        // Estimate with an 80/20 prompt-to-completion ratio typical of coding sessions.
        let est_in = (total_tokens * 4) / 5;
        let est_out = total_tokens.saturating_sub(est_in);
        (est_in, 0, est_out)
    } else {
        (
            input_tokens,
            cached_input_tokens.min(input_tokens),
            output_tokens,
        )
    };

    let (in_rate, cache_rate, out_rate) = crate::pricing::lookup_rates(provider, model, in_toks)
        .unwrap_or_else(|| model_rates_per_million(provider, model));
    let uncached = in_toks.saturating_sub(cached_toks);
    let usd =
        (uncached as f64 * in_rate + cached_toks as f64 * cache_rate + out_toks as f64 * out_rate)
            / 1_000_000.0;
    Some(usd)
}

fn model_rates_per_million(provider: ProviderKind, model: Option<&str>) -> (f64, f64, f64) {
    let m = model.unwrap_or("").trim().to_ascii_lowercase();
    match provider {
        ProviderKind::Codex => {
            if m.contains("mini") {
                (0.25, 0.025, 2.00)
            } else if m.contains("o3") || m.contains("4.1") {
                (2.00, 0.50, 8.00)
            } else {
                (1.50, 0.15, 10.00)
            }
        }
        ProviderKind::Claude => {
            if m.contains("fable") {
                (8.00, 0.80, 40.00)
            } else if m.contains("opus-5") {
                (4.00, 0.40, 20.00)
            } else if m.contains("opus") {
                (5.00, 0.50, 25.00)
            } else if m.contains("sonnet-5") {
                (2.00, 0.20, 10.00)
            } else if m.contains("haiku-5") {
                (0.10, 0.01, 0.50)
            } else if m.contains("haiku") {
                (1.00, 0.10, 5.00)
            } else {
                (3.00, 0.30, 15.00)
            }
        }
        ProviderKind::Grok => {
            if m.contains("fast") || m.contains("code") {
                (0.20, 0.02, 1.50)
            } else {
                (3.00, 0.75, 15.00)
            }
        }
        ProviderKind::Kiro => {
            if m.contains("opus") {
                (15.00, 1.50, 75.00)
            } else if m.contains("haiku") {
                (1.00, 0.10, 5.00)
            } else {
                (3.00, 0.30, 15.00)
            }
        }
        ProviderKind::Antigravity => {
            if m.contains("opus") {
                (15.00, 1.50, 75.00)
            } else if m.contains("sonnet") {
                (3.00, 0.30, 15.00)
            } else if m.contains("haiku") {
                (1.00, 0.10, 5.00)
            } else if m.contains("flash-lite") {
                (0.10, 0.025, 0.40)
            } else if m.contains("flash") {
                (0.30, 0.075, 2.50)
            } else {
                (1.25, 0.3125, 10.00)
            }
        }
        ProviderKind::Zcode => {
            if m.contains("air") || m.contains("flash") {
                (0.14, 0.03, 0.60)
            } else {
                (0.60, 0.11, 2.20)
            }
        }
    }
}

pub fn extract_codex_token_usage(params: &Value) -> Option<UsageUpdate> {
    let token_usage = params
        .get("tokenUsage")
        .or_else(|| params.get("token_usage"))?;
    let total = token_usage.get("total");
    let last = token_usage.get("last");
    let (block, cumulative) = match (total, last) {
        (Some(t), _) if t.is_object() => (t, true),
        (_, Some(l)) if l.is_object() => (l, false),
        _ => (token_usage, true),
    };
    let input = read_u64(block, &["inputTokens", "input_tokens"]).unwrap_or(0);
    let cached = read_u64(
        block,
        &[
            "cachedInputTokens",
            "cached_input_tokens",
            "cachedReadTokens",
        ],
    )
    .unwrap_or(0);
    let output = read_u64(block, &["outputTokens", "output_tokens"]).unwrap_or(0);
    let reasoning = read_u64(
        block,
        &[
            "reasoningOutputTokens",
            "reasoning_output_tokens",
            "reasoningTokens",
        ],
    )
    .unwrap_or(0);
    let total_tokens = read_u64(block, &["totalTokens", "total_tokens"])
        .unwrap_or_else(|| input.saturating_add(output));
    let context_limit = read_u64(
        token_usage,
        &[
            "modelContextWindow",
            "model_context_window",
            "contextWindow",
        ],
    )
    .or_else(|| {
        read_u64(
            params,
            &[
                "modelContextWindow",
                "model_context_window",
                "contextWindow",
            ],
        )
    });
    let update = UsageUpdate {
        input_tokens: input,
        cached_input_tokens: cached.min(input),
        output_tokens: output,
        reasoning_tokens: reasoning.min(output),
        total_tokens: total_tokens.max(input.saturating_add(output)),
        context_limit,
        cost_usd: None,
        cost_currency: None,
        cumulative,
    };
    (!update.is_empty()).then_some(update)
}

pub fn extract_codex_rate_limits(value: &Value) -> Option<(Option<String>, Vec<RateLimitWindow>)> {
    let root = value
        .get("result")
        .or_else(|| value.get("params"))
        .unwrap_or(value);
    let snapshot = root
        .pointer("/rateLimitsByLimitId/codex")
        .or_else(|| root.get("rateLimits"))
        .or_else(|| root.get("rate_limits"))?;
    if !snapshot.is_object() {
        return None;
    }
    if let Some(limit_id) = snapshot.get("limitId").and_then(Value::as_str) {
        if !limit_id.is_empty() && limit_id != "codex" {
            return None;
        }
    }
    let plan = snapshot
        .get("planType")
        .or_else(|| snapshot.get("plan_type"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let is_monthly = matches!(plan.as_deref(), Some("free" | "go"));
    let mut windows = Vec::new();
    for (id, key, fallback_mins) in [
        (
            "primary",
            "primary",
            if is_monthly { 30 * 24 * 60 } else { 5 * 60 },
        ),
        ("secondary", "secondary", 7 * 24 * 60),
    ] {
        if let Some(win) = snapshot.get(key).filter(|v| v.is_object()) {
            if let Some(used) = read_f64(win, &["usedPercent", "used_percent"]) {
                let mins = read_u64(win, &["windowDurationMins", "window_duration_mins"])
                    .unwrap_or(fallback_mins);
                let label = if mins >= 30 * 24 * 60 {
                    "Monthly".to_string()
                } else if mins >= 7 * 24 * 60 {
                    "Weekly".to_string()
                } else if mins == 5 * 60 {
                    "5h Session".to_string()
                } else {
                    format!("{}h", (mins / 60).max(1))
                };
                let resets_at = read_u64(win, &["resetsAt", "resets_at"]);
                windows.push(RateLimitWindow {
                    id: id.to_string(),
                    label,
                    used_percent: used.clamp(0.0, 100.0),
                    resets_at,
                    window_mins: Some(mins),
                });
            }
        }
    }
    if let Some(ind) = snapshot
        .get("individualLimit")
        .or_else(|| snapshot.get("individual_limit"))
        .filter(|v| v.is_object())
    {
        if let Some(rem) = read_f64(ind, &["remainingPercent", "remaining_percent"]) {
            windows.push(RateLimitWindow {
                id: "individual".to_string(),
                label: "Monthly Credits".to_string(),
                used_percent: (100.0 - rem).clamp(0.0, 100.0),
                resets_at: read_u64(ind, &["resetsAt", "resets_at"]),
                window_mins: Some(30 * 24 * 60),
            });
        }
    }
    if plan.is_none() && windows.is_empty() {
        None
    } else {
        Some((plan, windows))
    }
}

pub fn extract_acp_session_usage(params: &Value) -> Option<UsageUpdate> {
    let update = params.get("update")?;
    let kind = update.get("sessionUpdate").and_then(Value::as_str)?;
    match kind {
        "usage_update" => {
            let used = read_u64(update, &["used", "usedTokens", "totalTokens"]).unwrap_or(0);
            let size = read_u64(update, &["size", "maxTokens", "contextWindow"]).filter(|&v| v > 0);
            let input = read_u64(update, &["inputTokens", "input_tokens"]).unwrap_or(0);
            let cached = read_u64(
                update,
                &[
                    "cachedReadTokens",
                    "cachedInputTokens",
                    "cached_input_tokens",
                ],
            )
            .unwrap_or(0);
            let output = read_u64(update, &["outputTokens", "output_tokens"]).unwrap_or(0);
            let reasoning = read_u64(update, &["reasoningTokens", "reasoning_tokens"]).unwrap_or(0);
            let (cost_usd, cost_currency) = extract_cost(update);
            let out = UsageUpdate {
                input_tokens: input,
                cached_input_tokens: cached.min(input),
                output_tokens: output,
                reasoning_tokens: reasoning.min(output),
                total_tokens: used.max(input.saturating_add(output)),
                context_limit: size,
                cost_usd,
                cost_currency,
                cumulative: true,
            };
            (!out.is_empty()).then_some(out)
        }
        "turn_completed" => {
            let usage = update.get("usage")?;
            extract_usage_object(usage, false)
        }
        _ => None,
    }
}

pub fn extract_zcode_usage(params: &Value) -> Option<UsageUpdate> {
    let block = params
        .get("usage")
        .or_else(|| params.get("tokenUsage"))
        .or_else(|| params.get("token_usage"))
        .or_else(|| params.get("stats"))
        .unwrap_or(params);
    let cumulative = params
        .get("cumulative")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    extract_usage_object(block, cumulative)
}

pub fn extract_prompt_result_usage(value: &Value) -> Option<UsageUpdate> {
    let result = value.get("result")?;
    let usage = result
        .get("usage")
        .or_else(|| result.pointer("/turn/usage"))
        .or_else(|| result.get("tokenUsage"))
        .or_else(|| result.get("token_usage"))?;
    extract_usage_object(usage, false)
}

fn extract_usage_object(usage: &Value, cumulative: bool) -> Option<UsageUpdate> {
    if !usage.is_object() {
        return None;
    }
    let input = read_u64(
        usage,
        &[
            "inputTokens",
            "input_tokens",
            "promptTokens",
            "prompt_tokens",
        ],
    )
    .unwrap_or(0);
    let cached = read_u64(
        usage,
        &[
            "cachedReadTokens",
            "cachedInputTokens",
            "cached_input_tokens",
            "cacheReadInputTokens",
            "cache_read_input_tokens",
        ],
    )
    .unwrap_or(0);
    let output = read_u64(
        usage,
        &[
            "outputTokens",
            "output_tokens",
            "completionTokens",
            "completion_tokens",
        ],
    )
    .unwrap_or(0);
    let reasoning = read_u64(
        usage,
        &[
            "reasoningTokens",
            "reasoning_tokens",
            "reasoningOutputTokens",
            "reasoning_output_tokens",
        ],
    )
    .unwrap_or(0);
    let total = read_u64(usage, &["totalTokens", "total_tokens", "used"])
        .unwrap_or_else(|| input.saturating_add(output));
    let context_limit = read_u64(
        usage,
        &[
            "contextWindow",
            "context_window",
            "modelContextWindow",
            "model_context_window",
            "maxTokens",
            "size",
        ],
    )
    .filter(|&v| v > 0);
    let (cost_usd, cost_currency) = extract_cost(usage);
    let out = UsageUpdate {
        input_tokens: input,
        cached_input_tokens: cached.min(input),
        output_tokens: output,
        reasoning_tokens: reasoning.min(output),
        total_tokens: total.max(input.saturating_add(output)),
        context_limit,
        cost_usd,
        cost_currency,
        cumulative,
    };
    (!out.is_empty()).then_some(out)
}

fn extract_cost(obj: &Value) -> (Option<f64>, Option<String>) {
    if let Some(ticks) = read_f64(obj, &["costUsdTicks", "cost_usd_ticks"]) {
        if ticks >= 0.0 {
            return (
                Some(ticks / GROK_COST_USD_TICKS_PER_DOLLAR),
                Some("USD".to_string()),
            );
        }
    }
    if let Some(cost_obj) = obj.get("cost").filter(|v| v.is_object()) {
        if let Some(amount) = read_f64(cost_obj, &["amount", "total", "usd"]) {
            if amount >= 0.0 {
                let currency = cost_obj
                    .get("currency")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("USD")
                    .to_string();
                return (Some(amount), Some(currency));
            }
        }
    }
    if let Some(usd) = read_f64(
        obj,
        &["costUsd", "cost_usd", "totalCostUsd", "total_cost_usd"],
    ) {
        if usd >= 0.0 {
            return (Some(usd), Some("USD".to_string()));
        }
    }
    (None, None)
}

pub fn merge_rate_limit_windows(
    existing: &[RateLimitWindow],
    incoming: &[RateLimitWindow],
) -> Vec<RateLimitWindow> {
    let mut merged = existing.to_vec();
    for win in incoming {
        if let Some(slot) = merged.iter_mut().find(|item| item.id == win.id) {
            *slot = win.clone();
        } else {
            merged.push(win.clone());
        }
    }
    merged
}

/// Detect explicit rate-limit errors in provider responses (e.g. Grok -32003, Antigravity 429/RESOURCE_EXHAUSTED).
pub fn extract_rate_limit_error(value: &Value) -> Option<RateLimitWindow> {
    let err = value.get("error")?;
    let code = err.get("code").and_then(Value::as_i64);
    let msg = err
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    let is_limit = code == Some(-32003)
        || code == Some(429)
        || msg.contains("rate limit")
        || msg.contains("rate_limit")
        || msg.contains("resource_exhausted")
        || msg.contains("usage_limit")
        || msg.contains("quota");
    if !is_limit {
        return None;
    }
    Some(RateLimitWindow {
        id: "rate_limit".to_string(),
        label: "Rate Limit".to_string(),
        used_percent: 100.0,
        resets_at: None,
        window_mins: None,
    })
}

fn read_u64(obj: &Value, keys: &[&str]) -> Option<u64> {
    for key in keys {
        if let Some(v) = obj.get(*key) {
            if let Some(n) = v.as_u64() {
                return Some(n);
            }
            if let Some(f) = v.as_f64() {
                if f.is_finite() && f >= 0.0 {
                    return Some(f.round() as u64);
                }
            }
        }
    }
    None
}

fn read_f64(obj: &Value, keys: &[&str]) -> Option<f64> {
    for key in keys {
        if let Some(v) = obj.get(*key) {
            if let Some(f) = v.as_f64() {
                if f.is_finite() {
                    return Some(f);
                }
            }
        }
    }
    None
}

pub fn extract_claude_result_usage(value: &Value) -> Option<UsageUpdate> {
    let usage = value.get("usage");
    let raw_in = usage
        .and_then(|u| read_u64(u, &["input_tokens", "inputTokens"]))
        .unwrap_or(0);
    let cache_read = usage
        .and_then(|u| read_u64(u, &["cache_read_input_tokens", "cacheReadInputTokens"]))
        .unwrap_or(0);
    let cache_create = usage
        .and_then(|u| {
            read_u64(
                u,
                &["cache_creation_input_tokens", "cacheCreationInputTokens"],
            )
        })
        .unwrap_or(0);
    let input = raw_in
        .saturating_add(cache_read)
        .saturating_add(cache_create);
    let output = usage
        .and_then(|u| read_u64(u, &["output_tokens", "outputTokens"]))
        .unwrap_or(0);
    let reasoning = usage
        .and_then(|u| u.pointer("/output_tokens_details/thinking_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let total = input.saturating_add(output);
    let cost_usd = read_f64(value, &["total_cost_usd", "costUSD", "cost_usd"])
        .filter(|&c| c.is_finite() && c > 0.0);
    let context_limit = value
        .get("modelUsage")
        .and_then(Value::as_object)
        .and_then(|map| {
            map.values()
                .filter_map(|v| read_u64(v, &["contextWindow", "context_window"]))
                .filter(|&w| w > 0)
                .max()
        });
    let update = UsageUpdate {
        input_tokens: input,
        cached_input_tokens: cache_read,
        output_tokens: output,
        reasoning_tokens: reasoning.min(output),
        total_tokens: total,
        context_limit,
        cost_usd,
        cost_currency: cost_usd.map(|_| "USD".to_string()),
        cumulative: false,
    };
    (!update.is_empty()).then_some(update)
}

pub fn extract_claude_rate_limit_event(value: &Value) -> Option<RateLimitWindow> {
    let info = value.get("rate_limit_info").or_else(|| value.get("info"))?;
    let rtype = info
        .get("rateLimitType")
        .or_else(|| info.get("rate_limit_type"))
        .and_then(Value::as_str)?;
    let util = read_f64(info, &["utilization"])?;
    // Streamed utilization is 0.0..=1.0; clamp to 0..=100.
    let used_percent = if util <= 1.5 { util * 100.0 } else { util }.clamp(0.0, 100.0);
    let resets_at = read_u64(info, &["resetsAt", "resets_at"]).filter(|&v| v > 0);
    match rtype {
        "five_hour" => Some(RateLimitWindow {
            id: "five_hour".into(),
            label: "5h Session".into(),
            used_percent,
            resets_at,
            window_mins: Some(300),
        }),
        "seven_day" => Some(RateLimitWindow {
            id: "seven_day".into(),
            label: "Weekly".into(),
            used_percent,
            resets_at,
            window_mins: Some(10_080),
        }),
        _ => None,
    }
}

pub fn normalize_claude_plan_label(
    subscription_type: Option<&str>,
    rate_limit_tier: Option<&str>,
) -> Option<String> {
    let tier = rate_limit_tier.unwrap_or("").trim().to_ascii_lowercase();
    if tier.contains("max_20x") || tier.contains("max20x") || tier.contains("20x") {
        return Some("MAX 20X".into());
    }
    if tier.contains("max_5x") || tier.contains("max5x") || tier.contains("5x") {
        return Some("MAX 5X".into());
    }
    let sub = subscription_type
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
        .replace([' ', '_', '-'], "");
    if sub.is_empty() {
        return None;
    }
    let label = match sub.as_str() {
        "claudemax20xsubscription" | "max20" => "MAX 20X",
        "claudemaxsubscription" | "claudemax5xsubscription" | "max" | "maxplan" | "max5" => "MAX",
        "claudeprosubscription" | "pro" => "PRO",
        "claudeteamsubscription" | "team" => "TEAM",
        "claudeenterprisesubscription" | "enterprise" => "ENTERPRISE",
        "claudefreesubscription" | "free" => "FREE",
        "apikey" | "anthropicapikey" | "anthropicauthtoken" => "API KEY",
        _ => return Some(subscription_type.unwrap_or("").trim().to_ascii_uppercase()),
    };
    Some(label.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_codex_token_usage_and_rate_limits() {
        let usage = extract_codex_token_usage(&json!({
            "threadId": "thr-1",
            "tokenUsage": {
                "modelContextWindow": 258400,
                "total": {
                    "inputTokens": 42000,
                    "cachedInputTokens": 18000,
                    "outputTokens": 3200,
                    "reasoningOutputTokens": 900,
                    "totalTokens": 45200
                }
            }
        }))
        .expect("codex usage");
        assert!(usage.cumulative);
        assert_eq!(usage.input_tokens, 42000);
        assert_eq!(usage.cached_input_tokens, 18000);
        assert_eq!(usage.output_tokens, 3200);
        assert_eq!(usage.reasoning_tokens, 900);
        assert_eq!(usage.total_tokens, 45200);
        assert_eq!(usage.context_limit, Some(258400));

        let (plan, limits) = extract_codex_rate_limits(&json!({
            "result": {
                "rateLimits": {
                    "planType": "pro",
                    "primary": { "usedPercent": 34.5, "windowDurationMins": 300, "resetsAt": 1800000000 },
                    "secondary": { "usedPercent": 12.0, "windowDurationMins": 10080, "resetsAt": 1800500000 }
                }
            }
        }))
        .expect("codex limits");
        assert_eq!(plan.as_deref(), Some("pro"));
        assert_eq!(limits.len(), 2);
        assert_eq!(limits[0].label, "5h Session");
        assert!((limits[0].used_percent - 34.5).abs() < 0.01);
        assert_eq!(limits[1].label, "Weekly");
    }

    #[test]
    fn parses_grok_ticks_and_acp_usage_update() {
        let grok = extract_acp_session_usage(&json!({
            "sessionId": "s1",
            "update": {
                "sessionUpdate": "turn_completed",
                "usage": {
                    "inputTokens": 12000,
                    "cachedReadTokens": 4000,
                    "outputTokens": 1500,
                    "reasoningTokens": 300,
                    "costUsdTicks": 500_000_000
                }
            }
        }))
        .expect("grok usage");
        assert!(!grok.cumulative);
        assert_eq!(grok.input_tokens, 12000);
        assert_eq!(grok.cached_input_tokens, 4000);
        assert_eq!(grok.output_tokens, 1500);
        assert!((grok.cost_usd.unwrap() - 0.05).abs() < 1e-6);

        let acp = extract_acp_session_usage(&json!({
            "sessionId": "s2",
            "update": {
                "sessionUpdate": "usage_update",
                "used": 64000,
                "size": 200000,
                "cost": { "amount": 0.12, "currency": "USD" }
            }
        }))
        .expect("acp usage");
        assert!(acp.cumulative);
        assert_eq!(acp.total_tokens, 64000);
        assert_eq!(acp.context_limit, Some(200000));
        assert!((acp.cost_usd.unwrap() - 0.12).abs() < 1e-6);
    }

    #[test]
    fn parses_zcode_usage_and_estimates_cost() {
        let z = extract_zcode_usage(&json!({
            "type": "turn-complete",
            "usage": {
                "input_tokens": 10000,
                "output_tokens": 2000,
                "context_window": 128000
            }
        }))
        .expect("zcode usage");
        assert_eq!(z.input_tokens, 10000);
        assert_eq!(z.output_tokens, 2000);
        assert_eq!(z.context_limit, Some(128000));
        let est = estimate_cost_usd(
            ProviderKind::Zcode,
            Some("glm-4.7"),
            z.input_tokens,
            0,
            z.output_tokens,
            z.total_tokens,
        )
        .expect("estimate");
        assert!(est > 0.0);
    }

    #[test]
    fn computes_usage_period_cutoffs() {
        let now = 1_800_050_000u64;
        let midnight = 1_800_000_000u64;
        assert_eq!(
            UsagePeriod::Today.cutoff_epoch(now, midnight),
            Some(midnight)
        );
        assert_eq!(
            UsagePeriod::Last24h.cutoff_epoch(now, midnight),
            Some(now - 86_400)
        );
        assert_eq!(
            UsagePeriod::Last7d.cutoff_epoch(now, midnight),
            Some(now - 7 * 86_400)
        );
        assert_eq!(
            UsagePeriod::Last14d.cutoff_epoch(now, midnight),
            Some(now - 14 * 86_400)
        );
        assert_eq!(
            UsagePeriod::Last30d.cutoff_epoch(now, midnight),
            Some(now - 30 * 86_400)
        );
        assert_eq!(UsagePeriod::All.cutoff_epoch(now, midnight), None);
        for p in UsagePeriod::ALL {
            assert_eq!(UsagePeriod::parse(p.as_str()), Some(p));
        }
    }

    #[test]
    fn parses_claude_result_usage_rate_limit_and_plans() {
        let result = json!({
            "type": "result",
            "subtype": "success",
            "total_cost_usd": 0.068,
            "usage": {
                "input_tokens": 1200,
                "cache_read_input_tokens": 18000,
                "cache_creation_input_tokens": 800,
                "output_tokens": 2400,
                "output_tokens_details": { "thinking_tokens": 600 }
            },
            "modelUsage": {
                "claude-opus-4-6": { "contextWindow": 1000000 }
            }
        });
        let u = extract_claude_result_usage(&result).expect("claude usage");
        assert!(!u.cumulative);
        assert_eq!(u.input_tokens, 20_000);
        assert_eq!(u.cached_input_tokens, 18_000);
        assert_eq!(u.output_tokens, 2_400);
        assert_eq!(u.reasoning_tokens, 600);
        assert_eq!(u.total_tokens, 22_400);
        assert_eq!(u.context_limit, Some(1_000_000));
        assert!((u.cost_usd.unwrap() - 0.068).abs() < 1e-6);

        let rl = extract_claude_rate_limit_event(&json!({
            "type": "rate_limit_event",
            "rate_limit_info": {
                "rateLimitType": "five_hour",
                "utilization": 0.37,
                "resetsAt": 1893456000
            }
        }))
        .expect("rate limit");
        assert_eq!(rl.id, "five_hour");
        assert_eq!(rl.label, "5h Session");
        assert!((rl.used_percent - 37.0).abs() < 0.01);
        assert_eq!(rl.resets_at, Some(1_893_456_000));

        assert_eq!(
            normalize_claude_plan_label(Some("max"), Some("default_claude_max_20x")),
            Some("MAX 20X".into())
        );
        assert_eq!(
            normalize_claude_plan_label(Some("max"), Some("default_claude_max_5x")),
            Some("MAX 5X".into())
        );
        assert_eq!(
            normalize_claude_plan_label(Some("pro"), None),
            Some("PRO".into())
        );
    }
}
