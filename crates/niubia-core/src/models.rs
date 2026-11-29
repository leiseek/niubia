use crate::model::ProviderKind;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

/// Selectable model metadata including per-model reasoning intensity capabilities.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    #[serde(default)]
    pub reasoning_levels: Vec<String>,
    #[serde(default)]
    pub default_reasoning: Option<String>,
    /// ACP config option id when applicable (e.g. `reasoning_effort`, `effort`, `thought_level`).
    #[serde(default)]
    pub reasoning_config_id: Option<String>,
    /// True when the provider encodes thinking intensity as a `-<level>` suffix on the model id
    /// (Antigravity `fetchAvailableModels` grouped families such as `gemini-4-neon` + `high`).
    #[serde(default)]
    pub reasoning_via_model_suffix: bool,
}

impl ModelInfo {
    pub fn plain(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            reasoning_levels: Vec::new(),
            default_reasoning: None,
            reasoning_config_id: None,
            reasoning_via_model_suffix: false,
        }
    }

    pub fn with_reasoning(
        id: impl Into<String>,
        levels: &[&str],
        default_reasoning: Option<&str>,
        config_id: Option<&str>,
        via_suffix: bool,
    ) -> Self {
        let reasoning_levels = canonical_reasoning_levels(levels.iter().map(|s| (*s).to_string()));
        let default_reasoning = default_reasoning
            .map(normalize_reasoning_level)
            .filter(|d| !d.is_empty() && reasoning_levels.iter().any(|l| l == d));
        Self {
            id: id.into(),
            reasoning_levels,
            default_reasoning,
            reasoning_config_id: config_id.map(str::to_string),
            reasoning_via_model_suffix: via_suffix,
        }
    }
}

pub fn normalize_reasoning_level(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    match lower.as_str() {
        "off" | "disabled" => "none".to_string(),
        "extra_high" | "extra-high" | "extra high" | "very_high" | "very-high" => {
            "xhigh".to_string()
        }
        "med" => "medium".to_string(),
        _ => lower,
    }
}

fn reasoning_rank(level: &str) -> u8 {
    match level {
        "none" => 0,
        "minimal" => 1,
        "low" => 2,
        "medium" => 3,
        "high" => 4,
        "xhigh" => 5,
        "max" => 6,
        "ultra" => 7,
        _ => 100,
    }
}

pub fn canonical_reasoning_levels(raw: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut entries: Vec<(u8, usize, String)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for (idx, item) in raw.into_iter().enumerate() {
        let norm = normalize_reasoning_level(&item);
        if norm.is_empty() || !seen.insert(norm.clone()) {
            continue;
        }
        entries.push((reasoning_rank(&norm), idx, norm));
    }
    entries.sort_by_key(|(rank, idx, _)| (*rank, *idx));
    entries.into_iter().map(|(_, _, lvl)| lvl).collect()
}

pub fn fallback_models(provider: ProviderKind) -> &'static [&'static str] {
    match provider {
        ProviderKind::Codex => &[
            "gpt-6.2-sol",
            "gpt-6.2-astra",
            "gpt-6.1-terra",
            "gpt-6.1-sol",
            "gpt-6-astra",
            "gpt-6-sol",
            "gpt-6-luna",
            "gpt-5.6-sol",
            "gpt-5.6-terra",
            "gpt-5.6-luna",
            "gpt-5.4",
            "gpt-5.3-codex",
        ],
        ProviderKind::Claude => &[
            "claude-opus-5-5",
            "claude-sonnet-5-5",
            "claude-fable-5-2",
            "claude-fable-5-1",
            "claude-opus-5",
            "claude-sonnet-5",
            "claude-opus-4-8",
            "claude-opus-4-7",
            "claude-opus-4-6",
            "claude-sonnet-4-6",
            "claude-haiku-5-5",
            "claude-opus-4-5",
            "claude-haiku-4-5",
        ],
        ProviderKind::Grok => &[
            "grok-4.7",
            "grok-4.7-build-fast",
            "grok-4.6",
            "grok-4.5",
            "grok-code-fast-1",
        ],
        ProviderKind::Kiro => &[
            "auto",
            "claude-opus-5.5",
            "claude-sonnet-5.5",
            "claude-haiku-5.5",
            "gpt-5.6-sol",
            "gpt-5.6-terra",
            "gpt-5.6-luna",
            "grok-4.7",
            "kimi-k3",
            "claude-opus-5",
            "claude-sonnet-5",
            "claude-opus-4.8",
            "claude-opus-4.7",
            "claude-opus-4.6",
            "claude-sonnet-4.6",
            "claude-opus-4.5",
            "claude-sonnet-4.5",
            "claude-haiku-4.5",
            "deepseek-3.2",
            "minimax-m2.5",
            "minimax-m2.1",
            "glm-5",
            "qwen3-coder-next",
        ],
        ProviderKind::Antigravity => &[
            "gemini-4-neon",
            "gemini-4-carbon",
            "gemini-4-argon",
            "gemini-4-hydrogen",
            "gemini-3.8-flash",
            "claude-opus-5-5",
            "claude-sonnet-5-5",
            "gpt-oss-120b-medium",
            "gemini-3-flash",
            "gemini-3.5-flash-lite",
            "gemini-3.1-flash-lite",
        ],
        ProviderKind::Zcode => &[
            "GLM-5.3",
            "GLM-5.3-Flash",
            "GLM-5V-Turbo",
            "GLM-5.2",
            "GLM-5.1",
            "GLM-5.1-Highspeed",
            "GLM-5",
            "GLM-5-Turbo",
            "GLM-4.7",
            "GLM-4.7-FlashX",
            "GLM-4.7-Flash",
            "GLM-4.6",
            "GLM-4.5-Air",
            "GLM-4.5",
            "GLM-4.6V",
            "GLM-4.6V-Flash",
            "GLM-4.6V-FlashX",
            "GLM-4.1V-Thinking-FlashX",
            "GLM-4.1V-Thinking-Flash",
            "GLM-4-FlashX-250414",
            "GLM-4-Flash-250414",
            "GLM-4V-Flash",
        ],
    }
}

pub fn fallback_model_catalog(provider: ProviderKind) -> Vec<ModelInfo> {
    match provider {
        ProviderKind::Codex => {
            const FULL: &[&str] = &["low", "medium", "high", "xhigh", "max", "ultra"];
            const NO_ULTRA: &[&str] = &["low", "medium", "high", "xhigh", "max"];
            const CLASSIC: &[&str] = &["low", "medium", "high", "xhigh"];
            vec![
                ModelInfo::with_reasoning("gpt-6.2-sol", FULL, Some("medium"), None, false),
                ModelInfo::with_reasoning("gpt-6.2-astra", FULL, Some("medium"), None, false),
                ModelInfo::with_reasoning("gpt-6.1-terra", FULL, Some("low"), None, false),
                ModelInfo::with_reasoning("gpt-6.1-sol", FULL, Some("medium"), None, false),
                ModelInfo::with_reasoning("gpt-6-astra", FULL, Some("medium"), None, false),
                ModelInfo::with_reasoning("gpt-6-sol", FULL, Some("medium"), None, false),
                ModelInfo::with_reasoning("gpt-6-luna", NO_ULTRA, Some("medium"), None, false),
                ModelInfo::with_reasoning("gpt-5.6-sol", FULL, Some("medium"), None, false),
                ModelInfo::with_reasoning("gpt-5.6-terra", FULL, Some("low"), None, false),
                ModelInfo::with_reasoning("gpt-5.6-luna", NO_ULTRA, Some("medium"), None, false),
                ModelInfo::with_reasoning("gpt-5.4", CLASSIC, Some("medium"), None, false),
                ModelInfo::with_reasoning("gpt-5.3-codex", CLASSIC, Some("medium"), None, false),
            ]
        }
        ProviderKind::Claude => {
            const FIVE: &[&str] = &["low", "medium", "high", "xhigh", "max"];
            const FOUR: &[&str] = &["low", "medium", "high", "max"];
            vec![
                ModelInfo::with_reasoning("claude-opus-5-5", FIVE, Some("medium"), None, false),
                ModelInfo::with_reasoning("claude-sonnet-5-5", FIVE, Some("medium"), None, false),
                ModelInfo::with_reasoning("claude-fable-5-2", FIVE, Some("medium"), None, false),
                ModelInfo::with_reasoning("claude-fable-5-1", FIVE, Some("medium"), None, false),
                ModelInfo::with_reasoning("claude-opus-5", FIVE, Some("high"), None, false),
                ModelInfo::with_reasoning("claude-sonnet-5", FIVE, Some("high"), None, false),
                ModelInfo::with_reasoning("claude-opus-4-8", FIVE, Some("high"), None, false),
                ModelInfo::with_reasoning("claude-opus-4-7", FIVE, Some("xhigh"), None, false),
                ModelInfo::with_reasoning("claude-opus-4-6", FOUR, Some("high"), None, false),
                ModelInfo::with_reasoning("claude-sonnet-4-6", FOUR, Some("high"), None, false),
                ModelInfo::with_reasoning("claude-haiku-5-5", FIVE, Some("medium"), None, false),
                ModelInfo::plain("claude-opus-4-5"),
                ModelInfo::plain("claude-haiku-4-5"),
            ]
        }
        ProviderKind::Grok => {
            const XHIGH: &[&str] = &["low", "medium", "high", "xhigh"];
            const HIGH: &[&str] = &["low", "medium", "high"];
            vec![
                ModelInfo::with_reasoning(
                    "grok-4.7",
                    XHIGH,
                    Some("high"),
                    Some("reasoning_effort"),
                    false,
                ),
                ModelInfo::with_reasoning(
                    "grok-4.7-build-fast",
                    XHIGH,
                    Some("high"),
                    Some("reasoning_effort"),
                    false,
                ),
                ModelInfo::with_reasoning(
                    "grok-4.6",
                    XHIGH,
                    Some("high"),
                    Some("reasoning_effort"),
                    false,
                ),
                ModelInfo::with_reasoning(
                    "grok-4.5",
                    HIGH,
                    Some("high"),
                    Some("reasoning_effort"),
                    false,
                ),
                ModelInfo::plain("grok-code-fast-1"),
            ]
        }
        ProviderKind::Kiro => {
            const CLAUDE_5: &[&str] = &["low", "medium", "high", "xhigh", "max"];
            const CLAUDE_46: &[&str] = &["low", "medium", "high", "max"];
            const GPT_56: &[&str] = &["none", "low", "medium", "high", "xhigh", "max"];
            const GROK_47: &[&str] = &["low", "medium", "high", "xhigh"];
            const KIMI_K3: &[&str] = &["low", "high", "max"];
            vec![
                ModelInfo::plain("auto"),
                ModelInfo::with_reasoning(
                    "claude-opus-5.5",
                    CLAUDE_5,
                    Some("medium"),
                    Some("effort"),
                    false,
                ),
                ModelInfo::with_reasoning(
                    "claude-sonnet-5.5",
                    CLAUDE_5,
                    Some("high"),
                    Some("effort"),
                    false,
                ),
                ModelInfo::with_reasoning(
                    "claude-haiku-5.5",
                    CLAUDE_5,
                    Some("medium"),
                    Some("effort"),
                    false,
                ),
                ModelInfo::with_reasoning(
                    "gpt-5.6-sol",
                    GPT_56,
                    Some("high"),
                    Some("effort"),
                    false,
                ),
                ModelInfo::with_reasoning(
                    "gpt-5.6-terra",
                    GPT_56,
                    Some("high"),
                    Some("effort"),
                    false,
                ),
                ModelInfo::with_reasoning(
                    "gpt-5.6-luna",
                    GPT_56,
                    Some("high"),
                    Some("effort"),
                    false,
                ),
                ModelInfo::with_reasoning("grok-4.7", GROK_47, Some("high"), Some("effort"), false),
                ModelInfo::with_reasoning("kimi-k3", KIMI_K3, Some("max"), Some("effort"), false),
                ModelInfo::with_reasoning(
                    "claude-opus-5",
                    CLAUDE_5,
                    Some("high"),
                    Some("effort"),
                    false,
                ),
                ModelInfo::with_reasoning(
                    "claude-sonnet-5",
                    CLAUDE_5,
                    Some("high"),
                    Some("effort"),
                    false,
                ),
                ModelInfo::with_reasoning(
                    "claude-opus-4.8",
                    CLAUDE_5,
                    Some("high"),
                    Some("effort"),
                    false,
                ),
                ModelInfo::with_reasoning(
                    "claude-opus-4.7",
                    CLAUDE_5,
                    Some("xhigh"),
                    Some("effort"),
                    false,
                ),
                ModelInfo::with_reasoning(
                    "claude-opus-4.6",
                    CLAUDE_46,
                    Some("high"),
                    Some("effort"),
                    false,
                ),
                ModelInfo::with_reasoning(
                    "claude-sonnet-4.6",
                    CLAUDE_46,
                    Some("high"),
                    Some("effort"),
                    false,
                ),
                ModelInfo::plain("claude-opus-4.5"),
                ModelInfo::plain("claude-sonnet-4.5"),
                ModelInfo::plain("claude-haiku-4.5"),
                ModelInfo::plain("deepseek-3.2"),
                ModelInfo::plain("minimax-m2.5"),
                ModelInfo::plain("minimax-m2.1"),
                ModelInfo::plain("glm-5"),
                ModelInfo::plain("qwen3-coder-next"),
            ]
        }
        ProviderKind::Antigravity => {
            const FOUR: &[&str] = &["low", "medium", "high", "xhigh"];
            const THREE: &[&str] = &["low", "medium", "high"];
            vec![
                ModelInfo::with_reasoning("gemini-4-neon", FOUR, Some("high"), None, true),
                ModelInfo::with_reasoning("gemini-4-carbon", THREE, Some("medium"), None, true),
                ModelInfo::with_reasoning("gemini-4-argon", THREE, Some("medium"), None, true),
                ModelInfo::with_reasoning("gemini-4-hydrogen", FOUR, Some("high"), None, true),
                ModelInfo::with_reasoning("gemini-3.8-flash", THREE, Some("high"), None, true),
                ModelInfo::with_reasoning("claude-opus-5-5", THREE, Some("medium"), None, true),
                ModelInfo::with_reasoning("claude-sonnet-5-5", THREE, Some("medium"), None, true),
                ModelInfo::plain("gpt-oss-120b-medium"),
                ModelInfo::plain("gemini-3-flash"),
                ModelInfo::plain("gemini-3.5-flash-lite"),
                ModelInfo::plain("gemini-3.1-flash-lite"),
            ]
        }
        ProviderKind::Zcode => zcode_builtin_glm_catalog(),
    }
}

/// Official ZCode built-in GLM catalog (mirrors zcode-app-cli `BIr` built-in list).
pub fn zcode_builtin_glm_catalog() -> Vec<ModelInfo> {
    const GLM_THINK: &[&str] = &["low", "high", "max"];
    vec![
        ModelInfo::with_reasoning("GLM-5.3", GLM_THINK, Some("max"), None, false),
        ModelInfo::with_reasoning("GLM-5.3-Flash", GLM_THINK, Some("max"), None, false),
        ModelInfo::plain("GLM-5V-Turbo"),
        ModelInfo::with_reasoning("GLM-5.2", GLM_THINK, Some("max"), None, false),
        ModelInfo::with_reasoning("GLM-5.1", GLM_THINK, Some("max"), None, false),
        ModelInfo::with_reasoning("GLM-5.1-Highspeed", GLM_THINK, Some("max"), None, false),
        ModelInfo::with_reasoning("GLM-5", GLM_THINK, Some("high"), None, false),
        ModelInfo::with_reasoning("GLM-5-Turbo", GLM_THINK, Some("high"), None, false),
        ModelInfo::with_reasoning("GLM-4.7", GLM_THINK, Some("high"), None, false),
        ModelInfo::plain("GLM-4.7-FlashX"),
        ModelInfo::plain("GLM-4.7-Flash"),
        ModelInfo::with_reasoning("GLM-4.6", GLM_THINK, Some("high"), None, false),
        ModelInfo::plain("GLM-4.5-Air"),
        ModelInfo::with_reasoning("GLM-4.5", GLM_THINK, Some("high"), None, false),
        ModelInfo::plain("GLM-4.6V"),
        ModelInfo::plain("GLM-4.6V-Flash"),
        ModelInfo::plain("GLM-4.6V-FlashX"),
        ModelInfo::with_reasoning(
            "GLM-4.1V-Thinking-FlashX",
            GLM_THINK,
            Some("high"),
            None,
            false,
        ),
        ModelInfo::with_reasoning(
            "GLM-4.1V-Thinking-Flash",
            GLM_THINK,
            Some("high"),
            None,
            false,
        ),
        ModelInfo::plain("GLM-4-FlashX-250414"),
        ModelInfo::plain("GLM-4-Flash-250414"),
        ModelInfo::plain("GLM-4V-Flash"),
    ]
}

pub fn resolve_provider_catalog(
    provider: ProviderKind,
    cached_live: &[ModelInfo],
) -> Vec<ModelInfo> {
    let mut out: Vec<ModelInfo> = Vec::new();
    let mut index_by_key: HashMap<String, usize> = HashMap::new();

    for info in cached_live {
        merge_model_info(&mut out, &mut index_by_key, info.clone());
    }
    let local = discover_local_catalog(provider);
    for info in local {
        merge_model_info(&mut out, &mut index_by_key, info);
    }

    // For Kiro & Antigravity, local config files only hold a single user-selected model,
    // while the complete catalog comes from live API probes. Keep the curated catalog
    // merged whenever live probe data hasn't arrived yet.
    // For ZCode, `discover_zcode_catalog` already includes the full official GLM catalog
    // when a Coding Plan / built-in provider is enabled; fall back if still sparse.
    let needs_fallback = match provider {
        ProviderKind::Kiro | ProviderKind::Antigravity => cached_live.is_empty(),
        // Claude CLI `initialize` only returns the 4 top-level picker slots; keep them
        // first with live effort metadata and append pinned legacy/alternate models below.
        ProviderKind::Claude => true,
        ProviderKind::Zcode => out.len() < 4,
        ProviderKind::Codex | ProviderKind::Grok => out.len() < 2,
    };
    if needs_fallback {
        for info in fallback_model_catalog(provider) {
            merge_model_info(&mut out, &mut index_by_key, info);
        }
    }
    out
}

pub fn merge_catalogs(base: &[ModelInfo], incoming: &[ModelInfo]) -> Vec<ModelInfo> {
    let mut out = Vec::new();
    let mut index_by_key = HashMap::new();
    for info in incoming {
        merge_model_info(&mut out, &mut index_by_key, info.clone());
    }
    for info in base {
        merge_model_info(&mut out, &mut index_by_key, info.clone());
    }
    out
}

static LOCAL_CATALOG_CACHE: std::sync::OnceLock<
    std::sync::Mutex<HashMap<ProviderKind, (std::time::Instant, Vec<ModelInfo>)>>,
> = std::sync::OnceLock::new();

pub fn invalidate_local_catalog_cache() {
    if let Some(cache) = LOCAL_CATALOG_CACHE.get() {
        if let Ok(mut guard) = cache.lock() {
            guard.clear();
        }
    }
}

pub fn discover_local_catalog(provider: ProviderKind) -> Vec<ModelInfo> {
    if std::env::var("NIUBIA_DISABLE_NETWORK_PROBE")
        .ok()
        .as_deref()
        == Some("1")
    {
        return Vec::new();
    }
    const CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(10);
    let cache = LOCAL_CATALOG_CACHE.get_or_init(|| std::sync::Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some((ts, cached)) = guard.get(&provider) {
            if ts.elapsed() < CACHE_TTL {
                return cached.clone();
            }
        }
    }
    let Some(home) = user_home_dir() else {
        return Vec::new();
    };
    let found = match provider {
        ProviderKind::Codex => discover_codex_catalog(&home),
        ProviderKind::Claude => discover_claude_local_catalog(&home),
        ProviderKind::Grok => discover_grok_catalog(&home),
        ProviderKind::Zcode => discover_zcode_catalog(&home),
        ProviderKind::Antigravity => discover_antigravity_local_catalog(&home),
        ProviderKind::Kiro => discover_kiro_local_catalog(&home),
    };
    if let Ok(mut guard) = cache.lock() {
        guard.insert(provider, (std::time::Instant::now(), found.clone()));
    }
    found
}

fn strip_claude_ctx_suffix(raw: &str) -> &str {
    let trimmed = raw.trim();
    match trimmed.rfind('[') {
        Some(ix) if trimmed.ends_with(']') => trimmed[..ix].trim(),
        _ => trimmed,
    }
}

pub fn parse_claude_init_models(init_response: &Value) -> Vec<ModelInfo> {
    let Some(arr) = init_response.get("models").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut index_by_key = HashMap::new();
    for entry in arr {
        let raw_val = entry
            .get("value")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let resolved = entry
            .get("resolvedModel")
            .and_then(Value::as_str)
            .map(strip_claude_ctx_suffix)
            .filter(|s| !s.is_empty());
        let id = if raw_val.eq_ignore_ascii_case("default") {
            match resolved {
                Some(r) => r.to_string(),
                None => continue,
            }
        } else if let Some(r) = resolved {
            r.to_string()
        } else {
            let cleaned = strip_claude_ctx_suffix(raw_val);
            if cleaned.is_empty() {
                continue;
            }
            cleaned.to_string()
        };
        let supports_effort = entry
            .get("supportsEffort")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let levels: Vec<String> = if supports_effort {
            entry
                .get("supportedEffortLevels")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let levels = canonical_reasoning_levels(levels);
        let default_reasoning = if levels.iter().any(|l| l == "medium") {
            Some("medium".to_string())
        } else if levels.iter().any(|l| l == "high") {
            Some("high".to_string())
        } else {
            levels.first().cloned()
        };
        merge_model_info(
            &mut out,
            &mut index_by_key,
            ModelInfo {
                id,
                reasoning_levels: levels,
                default_reasoning,
                reasoning_config_id: None,
                reasoning_via_model_suffix: false,
            },
        );
    }
    out
}

fn discover_claude_local_catalog(home: &PathBuf) -> Vec<ModelInfo> {
    let mut out = Vec::new();
    let mut index_by_key = HashMap::new();
    let settings_path = home.join(".claude").join("settings.json");
    let Ok(text) = std::fs::read_to_string(settings_path) else {
        return out;
    };
    let Ok(val) = serde_json::from_str::<Value>(&text) else {
        return out;
    };
    let mut candidates = Vec::new();
    if let Some(m) = val.get("model").and_then(Value::as_str) {
        candidates.push(m.to_string());
    }
    if let Some(env_map) = val.get("env").and_then(Value::as_object) {
        for key in [
            "ANTHROPIC_MODEL",
            "ANTHROPIC_DEFAULT_OPUS_MODEL",
            "ANTHROPIC_DEFAULT_SONNET_MODEL",
            "ANTHROPIC_DEFAULT_HAIKU_MODEL",
        ] {
            if let Some(v) = env_map.get(key).and_then(Value::as_str) {
                candidates.push(v.to_string());
            }
        }
    }
    for raw in candidates {
        let cleaned = strip_claude_ctx_suffix(&raw);
        if cleaned.is_empty()
            || matches!(
                cleaned.to_ascii_lowercase().as_str(),
                "default" | "opus" | "sonnet" | "haiku" | "fable"
            )
        {
            continue;
        }
        let lower = cleaned.to_ascii_lowercase();
        let info = if lower.contains("claude-opus-5")
            || lower.contains("claude-sonnet-5")
            || lower.contains("claude-haiku-5")
            || lower.contains("claude-fable-5")
            || lower.contains("claude-opus-4-8")
            || lower.contains("claude-opus-4-7")
        {
            ModelInfo::with_reasoning(
                cleaned,
                &["low", "medium", "high", "xhigh", "max"],
                Some("medium"),
                None,
                false,
            )
        } else if lower.contains("4-6") || lower.contains("4.6") {
            ModelInfo::with_reasoning(
                cleaned,
                &["low", "medium", "high", "max"],
                Some("high"),
                None,
                false,
            )
        } else {
            ModelInfo::plain(cleaned)
        };
        merge_model_info(&mut out, &mut index_by_key, info);
    }
    out
}

fn discover_codex_catalog(home: &PathBuf) -> Vec<ModelInfo> {
    let mut out = Vec::new();
    let mut index_by_key = HashMap::new();
    let dir = home.join(".codex");
    let mut config_model: Option<String> = None;
    let mut config_effort: Option<String> = None;
    if let Ok(toml) = std::fs::read_to_string(dir.join("config.toml")) {
        config_model = parse_toml_top_string(&toml, "model");
        config_effort = parse_toml_top_string(&toml, "model_reasoning_effort")
            .map(|s| normalize_reasoning_level(&s))
            .filter(|s| !s.is_empty());
    }
    let mut cached_entries = Vec::new();
    if let Ok(raw) = std::fs::read_to_string(dir.join("models_cache.json")) {
        if let Ok(val) = serde_json::from_str::<Value>(&raw) {
            cached_entries = parse_codex_models_cache_info(&val);
        }
    }
    if let Some(ref cm) = config_model {
        if let Some(found) = cached_entries
            .iter()
            .find(|m| m.id.eq_ignore_ascii_case(cm))
            .cloned()
        {
            let mut m = found;
            if let Some(ref eff) = config_effort {
                if m.reasoning_levels.iter().any(|l| l == eff) {
                    m.default_reasoning = Some(eff.clone());
                }
            }
            merge_model_info(&mut out, &mut index_by_key, m);
        } else {
            merge_model_info(&mut out, &mut index_by_key, ModelInfo::plain(cm.clone()));
        }
    }
    for entry in cached_entries {
        merge_model_info(&mut out, &mut index_by_key, entry);
    }
    out
}

fn discover_grok_catalog(home: &PathBuf) -> Vec<ModelInfo> {
    let mut out = Vec::new();
    let mut index_by_key = HashMap::new();
    let dir = home.join(".grok");
    let config_model = std::fs::read_to_string(dir.join("config.toml"))
        .ok()
        .and_then(|toml| parse_toml_top_string(&toml, "model"));
    let mut cached_entries = Vec::new();
    if let Ok(raw) = std::fs::read_to_string(dir.join("models_cache.json")) {
        if let Ok(val) = serde_json::from_str::<Value>(&raw) {
            cached_entries = parse_grok_models_cache_info(&val);
        }
    }
    if let Some(ref cm) = config_model {
        if let Some(found) = cached_entries
            .iter()
            .find(|m| m.id.eq_ignore_ascii_case(cm))
            .cloned()
        {
            merge_model_info(&mut out, &mut index_by_key, found);
        } else {
            merge_model_info(&mut out, &mut index_by_key, ModelInfo::plain(cm.clone()));
        }
    }
    for entry in cached_entries {
        merge_model_info(&mut out, &mut index_by_key, entry);
    }
    out
}

fn discover_zcode_catalog(home: &PathBuf) -> Vec<ModelInfo> {
    let dir = home.join(".zcode").join("v2");
    let has_coding_plan = std::fs::read_to_string(dir.join("coding-plan-cache.json"))
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .is_some_and(|val| zcode_has_available_coding_plan(&val));
    let config_val = std::fs::read_to_string(dir.join("config.json"))
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok());
    let provider_cfg_val = std::fs::read_to_string(dir.join("provider_config.json"))
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok());
    parse_zcode_catalog(
        config_val.as_ref(),
        provider_cfg_val.as_ref(),
        has_coding_plan,
    )
}

fn discover_antigravity_local_catalog(home: &PathBuf) -> Vec<ModelInfo> {
    let mut out = Vec::new();
    let mut index_by_key = HashMap::new();
    if let Ok(raw) = std::fs::read_to_string(home.join(".gemini").join("settings.json")) {
        if let Ok(val) = serde_json::from_str::<Value>(&raw) {
            for ptr in ["/model/name", "/model", "/selectedModel"] {
                if let Some(m) = val.pointer(ptr).and_then(Value::as_str) {
                    merge_model_info(&mut out, &mut index_by_key, ModelInfo::plain(m));
                }
            }
        }
    }
    out
}

fn discover_kiro_local_catalog(home: &PathBuf) -> Vec<ModelInfo> {
    let mut out = Vec::new();
    let mut index_by_key = HashMap::new();
    for rel in [
        home.join(".kiro").join("settings").join("cli.json"),
        home.join(".kiro").join("settings.json"),
    ] {
        if let Ok(raw) = std::fs::read_to_string(rel) {
            if let Ok(val) = serde_json::from_str::<Value>(&raw) {
                for ptr in ["/chat.defaultModel", "/model", "/defaultModel"] {
                    if let Some(m) = val.pointer(ptr).and_then(Value::as_str) {
                        merge_model_info(&mut out, &mut index_by_key, ModelInfo::plain(m));
                    }
                }
            }
        }
    }
    out
}

pub fn parse_codex_models_cache_info(value: &Value) -> Vec<ModelInfo> {
    let Some(items) = value.get("models").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut entries: Vec<(i64, usize, ModelInfo)> = Vec::new();
    for (idx, item) in items.iter().enumerate() {
        let Some(slug) = item
            .get("slug")
            .or_else(|| item.get("id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let visibility = item
            .get("visibility")
            .and_then(Value::as_str)
            .unwrap_or("list");
        if visibility.eq_ignore_ascii_case("hide") || slug.contains("auto-review") {
            continue;
        }
        let priority = item
            .get("priority")
            .and_then(Value::as_i64)
            .unwrap_or(1000 + idx as i64);
        let raw_levels: Vec<String> = item
            .get("supported_reasoning_levels")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|entry| {
                        entry
                            .as_str()
                            .or_else(|| entry.get("effort").and_then(Value::as_str))
                            .or_else(|| entry.get("value").and_then(Value::as_str))
                            .map(str::to_string)
                    })
                    .collect()
            })
            .unwrap_or_default();
        let reasoning_levels = canonical_reasoning_levels(raw_levels);
        let default_reasoning = item
            .get("default_reasoning_level")
            .and_then(Value::as_str)
            .map(normalize_reasoning_level)
            .filter(|d| !d.is_empty() && reasoning_levels.iter().any(|l| l == d));
        entries.push((
            priority,
            idx,
            ModelInfo {
                id: slug.to_string(),
                reasoning_levels,
                default_reasoning,
                reasoning_config_id: None,
                reasoning_via_model_suffix: false,
            },
        ));
    }
    entries.sort_by_key(|(prio, idx, _)| (*prio, *idx));
    entries.into_iter().map(|(_, _, info)| info).collect()
}

pub fn parse_grok_models_cache_info(value: &Value) -> Vec<ModelInfo> {
    let mut out = Vec::new();
    if let Some(map) = value.get("models").and_then(Value::as_object) {
        for (k, v) in map {
            let id = v
                .get("id")
                .or_else(|| v.get("slug"))
                .and_then(Value::as_str)
                .unwrap_or(k.as_str())
                .trim();
            if id.is_empty() {
                continue;
            }
            let info_obj = v.get("info").unwrap_or(v);
            let supports = info_obj
                .get("supports_reasoning_effort")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let (reasoning_levels, default_reasoning) = if supports {
                extract_effort_entries(
                    info_obj
                        .get("reasoning_efforts")
                        .or_else(|| v.get("reasoning_efforts")),
                )
            } else {
                (Vec::new(), None)
            };
            let reasoning_config_id =
                (!reasoning_levels.is_empty()).then(|| "reasoning_effort".to_string());
            out.push(ModelInfo {
                id: id.to_string(),
                reasoning_levels,
                default_reasoning,
                reasoning_config_id,
                reasoning_via_model_suffix: false,
            });
        }
    } else if let Some(arr) = value.get("models").and_then(Value::as_array) {
        for item in arr {
            let Some(id) = item
                .as_str()
                .or_else(|| item.get("id").and_then(Value::as_str))
                .or_else(|| item.get("slug").and_then(Value::as_str))
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let info_obj = item.get("info").unwrap_or(item);
            let supports = info_obj
                .get("supports_reasoning_effort")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let (reasoning_levels, default_reasoning) = if supports {
                extract_effort_entries(info_obj.get("reasoning_efforts"))
            } else {
                (Vec::new(), None)
            };
            let reasoning_config_id =
                (!reasoning_levels.is_empty()).then(|| "reasoning_effort".to_string());
            out.push(ModelInfo {
                id: id.to_string(),
                reasoning_levels,
                default_reasoning,
                reasoning_config_id,
                reasoning_via_model_suffix: false,
            });
        }
    }
    // Sort Grok models with newest flagship version first (`grok-4.7` before `grok-4.6` before `grok-4.5`).
    out.sort_by(|a, b| grok_sort_key(&a.id).cmp(&grok_sort_key(&b.id)));
    out
}

fn grok_sort_key(id: &str) -> (u8, i32, i32, u8, String) {
    let lower = id.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("grok-") {
        let ver_part = rest.split('-').next().unwrap_or("");
        let mut nums = ver_part.split('.');
        if let Ok(major) = nums.next().unwrap_or("").parse::<i32>() {
            let minor = nums.next().and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
            let is_variant = u8::from(rest.contains('-'));
            return (0, -major, -minor, is_variant, lower);
        }
    }
    (1, 0, 0, 0, lower)
}

/// Parses AWS `AmazonCodeWhispererService.ListAvailableModels` response into rich `ModelInfo`s.
pub fn parse_kiro_available_models(value: &Value) -> Vec<ModelInfo> {
    let mut out = Vec::new();
    let mut index_by_key = HashMap::new();
    let Some(models) = value.get("models").and_then(Value::as_array) else {
        return out;
    };
    for item in models {
        let Some(model_id) = item
            .get("modelId")
            .or_else(|| item.get("id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let props = item.pointer("/additionalModelRequestFieldsSchema/properties");
        let effort_schema = props.and_then(|p| {
            p.pointer("/output_config/properties/effort")
                .or_else(|| p.pointer("/reasoning/properties/effort"))
                .or_else(|| p.get("effort"))
        });
        let (reasoning_levels, default_reasoning) = if let Some(schema) = effort_schema {
            let raw: Vec<String> = schema
                .get("enum")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            let levels = canonical_reasoning_levels(raw);
            let def = schema
                .get("default")
                .and_then(Value::as_str)
                .map(normalize_reasoning_level)
                .filter(|d| !d.is_empty() && levels.iter().any(|l| l == d));
            (levels, def)
        } else {
            (Vec::new(), None)
        };
        let reasoning_config_id = (!reasoning_levels.is_empty()).then(|| "effort".to_string());
        merge_model_info(
            &mut out,
            &mut index_by_key,
            ModelInfo {
                id: model_id.to_string(),
                reasoning_levels,
                default_reasoning,
                reasoning_config_id,
                reasoning_via_model_suffix: false,
            },
        );
    }
    out
}

/// Parses Google Cloud Code `v1internal:fetchAvailableModels` response into rich `ModelInfo`s.
pub fn parse_antigravity_available_models(value: &Value) -> Vec<ModelInfo> {
    let mut out = Vec::new();
    let mut index_by_key = HashMap::new();

    let default_agent_id = value
        .get("defaultAgentModelId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());

    // 1. Collect grouped model families and their exact supported thinking suffixes.
    let mut grouped_levels: HashMap<String, Vec<String>> = HashMap::new();
    if let Some(grouped) = value.get("groupedModels").and_then(Value::as_object) {
        for (family_id, info) in grouped {
            let trimmed = family_id.trim();
            if trimmed.is_empty() {
                continue;
            }
            let raw_levels: Vec<String> = info
                .get("supportedThinkingLevels")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|entry| {
                            entry
                                .get("thinkingSuffix")
                                .or_else(|| entry.get("suffix"))
                                .or_else(|| entry.get("value"))
                                .and_then(Value::as_str)
                                .map(str::to_string)
                        })
                        .collect()
                })
                .unwrap_or_default();
            let levels = canonical_reasoning_levels(raw_levels);
            if !levels.is_empty() {
                grouped_levels.insert(trimmed.to_string(), levels);
            }
        }
    }

    // Collect ordered IDs from `agentModelSorts`.
    let mut sorted_ids: Vec<String> = Vec::new();
    if let Some(sorts) = value.get("agentModelSorts").and_then(Value::as_array) {
        for sort in sorts {
            if let Some(groups) = sort.get("groups").and_then(Value::as_array) {
                for grp in groups {
                    if let Some(ids) = grp.get("modelIds").and_then(Value::as_array) {
                        for id in ids {
                            if let Some(s) = id.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                                sorted_ids.push(s.to_string());
                            }
                        }
                    }
                }
            }
        }
    }

    // Fallback suffix grouping if `groupedModels` was omitted by an older/alternate endpoint.
    if grouped_levels.is_empty() && !sorted_ids.is_empty() {
        let mut by_base: HashMap<String, Vec<String>> = HashMap::new();
        for id in &sorted_ids {
            if let Some((base, suffix)) = split_thinking_suffix(id) {
                by_base
                    .entry(base.to_string())
                    .or_default()
                    .push(suffix.to_string());
            }
        }
        for (base, suffixes) in by_base {
            let levels = canonical_reasoning_levels(suffixes);
            if levels.len() >= 2 {
                grouped_levels.insert(base, levels);
            }
        }
    }

    // Determine default thinking suffix per grouped family (preferring `defaultAgentModelId`,
    // then the first variant listed in `agentModelSorts` since Google places the recommended default first).
    let mut grouped_default: HashMap<String, String> = HashMap::new();
    if let Some(def_id) = default_agent_id {
        if let Some((family, suffix)) = match_grouped_variant(def_id, &grouped_levels) {
            grouped_default.insert(family.to_string(), suffix);
        }
    }
    for id in &sorted_ids {
        if let Some((family, suffix)) = match_grouped_variant(id, &grouped_levels) {
            grouped_default.entry(family.to_string()).or_insert(suffix);
        }
    }

    let mut seen_display_names: HashSet<String> = HashSet::new();
    let models_map = value.get("models").and_then(Value::as_object);

    // 2. Emit recommended models in exact server sort order.
    for id in &sorted_ids {
        if let Some((family, _)) = match_grouped_variant(id, &grouped_levels) {
            let levels = grouped_levels.get(family).cloned().unwrap_or_default();
            let def = grouped_default.get(family).cloned();
            if let Some(disp) = value
                .pointer(&format!("/groupedModels/{family}/displayName"))
                .and_then(Value::as_str)
            {
                seen_display_names.insert(disp.trim().to_ascii_lowercase());
            }
            merge_model_info(
                &mut out,
                &mut index_by_key,
                ModelInfo {
                    id: family.to_string(),
                    reasoning_levels: levels,
                    default_reasoning: def,
                    reasoning_config_id: None,
                    reasoning_via_model_suffix: true,
                },
            );
        } else if !is_antigravity_internal_id(id) {
            if let Some(disp) = models_map
                .and_then(|m| m.get(id))
                .and_then(|v| v.get("displayName"))
                .and_then(Value::as_str)
            {
                seen_display_names.insert(disp.trim().to_ascii_lowercase());
            }
            merge_model_info(&mut out, &mut index_by_key, ModelInfo::plain(id.clone()));
        }
    }

    // 3. Emit any remaining grouped families not referenced in `agentModelSorts`.
    let mut extra_groups: Vec<String> = grouped_levels.keys().cloned().collect();
    extra_groups.sort();
    for family in extra_groups {
        let levels = grouped_levels.get(&family).cloned().unwrap_or_default();
        let def = grouped_default.get(&family).cloned();
        merge_model_info(
            &mut out,
            &mut index_by_key,
            ModelInfo {
                id: family,
                reasoning_levels: levels,
                default_reasoning: def,
                reasoning_config_id: None,
                reasoning_via_model_suffix: true,
            },
        );
    }

    // 4. Emit additional non-internal chat models from `models` map (e.g. `gemini-3-flash`,
    // `gemini-3.5-flash-lite`, `gemini-3.1-flash-lite`), skipping legacy alias IDs that share
    // an identical displayName with a newer model already present.
    if let Some(models) = models_map {
        let mut extras: Vec<(u8, String, String)> = Vec::new();
        for (mid, info) in models {
            if info.get("isInternal").and_then(Value::as_bool) == Some(true)
                || is_antigravity_internal_id(mid)
                || match_grouped_variant(mid, &grouped_levels).is_some()
            {
                continue;
            }
            let Some(disp) = info
                .get("displayName")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            // Prefer newer canonical IDs (e.g. `gemini-3.5-flash-lite`) over legacy aliases (`gemini-2.5-flash`).
            let is_legacy = u8::from(mid.starts_with("gemini-2."));
            extras.push((is_legacy, mid.clone(), disp.to_string()));
        }
        extras.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));
        for (_, mid, disp) in extras {
            let disp_key = disp.to_ascii_lowercase();
            if seen_display_names.contains(&disp_key) {
                continue;
            }
            seen_display_names.insert(disp_key);
            merge_model_info(&mut out, &mut index_by_key, ModelInfo::plain(mid));
        }
    }

    out
}

fn is_antigravity_internal_id(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    lower.starts_with("tab_")
        || lower.contains("-image")
        || lower.contains("-tiered")
        || lower.ends_with("-sonar")
}

fn split_thinking_suffix(id: &str) -> Option<(&str, &str)> {
    for suffix in ["xhigh", "minimal", "medium", "high", "low", "max", "ultra"] {
        if let Some(base) = id
            .strip_suffix(suffix)
            .and_then(|s| s.strip_suffix('-'))
            .filter(|b| !b.is_empty())
        {
            return Some((base, suffix));
        }
    }
    None
}

fn match_grouped_variant<'a>(
    id: &str,
    grouped: &'a HashMap<String, Vec<String>>,
) -> Option<(&'a str, String)> {
    for (family, levels) in grouped {
        if let Some(rest) = id
            .strip_prefix(family.as_str())
            .and_then(|s| s.strip_prefix('-'))
        {
            let norm = normalize_reasoning_level(rest);
            if levels.iter().any(|l| l == &norm) {
                return Some((family.as_str(), norm));
            }
        }
    }
    None
}

/// Parses both `~/.zcode/v2/config.json` and `~/.zcode/v2/provider_config.json` into rich `ModelInfo`s.
pub fn parse_zcode_catalog(
    config_json: Option<&Value>,
    provider_config_json: Option<&Value>,
    has_coding_plan: bool,
) -> Vec<ModelInfo> {
    let mut out = Vec::new();
    let mut index_by_key = HashMap::new();

    // 1. Collect per-model reasoning metadata from `config.json` (`provider.<pid>.models.<mid>.reasoning`).
    let mut config_reasoning: HashMap<String, (Vec<String>, Option<String>)> = HashMap::new();
    let mut builtin_enabled = has_coding_plan;
    let mut enabled_config_models: Vec<ModelInfo> = Vec::new();

    if let Some(providers) = config_json
        .and_then(|v| v.get("provider"))
        .and_then(Value::as_object)
    {
        for (pid, pval) in providers {
            let is_builtin = pid.starts_with("builtin:");
            let enabled = pval
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(!is_builtin);
            if is_builtin && enabled {
                builtin_enabled = true;
            }
            let Some(models) = pval.get("models").and_then(Value::as_object) else {
                continue;
            };
            let mut ranked: Vec<(i64, String, ModelInfo)> = Vec::new();
            for (mid, mval) in models {
                let (levels, def) = parse_zcode_reasoning_block(mval.get("reasoning"));
                if !levels.is_empty() {
                    config_reasoning
                        .entry(mid.to_ascii_lowercase())
                        .or_insert_with(|| (levels.clone(), def.clone()));
                }
                if enabled {
                    let prio = mval
                        .pointer("/zcode/priority")
                        .and_then(Value::as_i64)
                        .unwrap_or(500);
                    ranked.push((
                        prio,
                        mid.clone(),
                        ModelInfo {
                            id: mid.clone(),
                            reasoning_levels: levels,
                            default_reasoning: def,
                            reasoning_config_id: None,
                            reasoning_via_model_suffix: false,
                        },
                    ));
                }
            }
            ranked.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
            for (_, _, info) in ranked {
                enabled_config_models.push(info);
            }
        }
    }

    // 2. Parse `provider_config.json` (default selection, disabled pairs, custom providers, optionSpecs).
    let cfg = provider_config_json.map(|v| v.get("config").unwrap_or(v));
    let mut disabled_pairs: HashSet<(String, String)> = HashSet::new();
    let mut rule_reasoning: HashMap<String, (Vec<String>, Option<String>)> = HashMap::new();
    let mut enabled_rule_models: Vec<String> = Vec::new();

    if let Some(cfg) = cfg {
        if let Some(rules) = cfg
            .pointer("/modelConfigRules/providerModelRules")
            .and_then(Value::as_array)
        {
            for rule in rules {
                let enabled = rule
                    .pointer("/config/enabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                let prov = rule
                    .get("providerId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let Some(mid) = rule
                    .get("modelId")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    continue;
                };
                if !enabled {
                    disabled_pairs.insert((prov, mid.to_ascii_lowercase()));
                    continue;
                }
                enabled_rule_models.push(mid.to_string());
                if let Some(vals) = rule
                    .pointer("/config/optionSpecs/reasoningLevel/values")
                    .and_then(Value::as_array)
                {
                    let levels = canonical_reasoning_levels(
                        vals.iter().filter_map(Value::as_str).map(str::to_string),
                    );
                    if !levels.is_empty() {
                        let def = rule
                            .pointer("/config/optionSpecs/reasoningLevel/defaultValue")
                            .or_else(|| rule.pointer("/config/optionSpecs/reasoningLevel/default"))
                            .and_then(Value::as_str)
                            .map(normalize_reasoning_level)
                            .filter(|d| levels.iter().any(|l| l == d));
                        rule_reasoning.insert(mid.to_ascii_lowercase(), (levels, def));
                    }
                }
            }
        }
    }

    let make_zcode_info = |mid: &str| -> ModelInfo {
        let key = mid.to_ascii_lowercase();
        if let Some((levels, def)) = rule_reasoning
            .get(&key)
            .or_else(|| config_reasoning.get(&key))
        {
            return ModelInfo {
                id: mid.to_string(),
                reasoning_levels: levels.clone(),
                default_reasoning: def.clone(),
                reasoning_config_id: None,
                reasoning_via_model_suffix: false,
            };
        }
        ModelInfo::plain(mid)
    };

    // Default model first.
    if let Some(default_model) = cfg
        .and_then(|c| c.pointer("/defaultModelSelection/modelId"))
        .and_then(Value::as_str)
    {
        merge_model_info(&mut out, &mut index_by_key, make_zcode_info(default_model));
    }

    // Enabled built-in models from `config.json`, followed by full official GLM catalog.
    for info in enabled_config_models {
        let key = info.id.to_ascii_lowercase();
        // Skip models explicitly disabled across custom rules only if not a builtin GLM model.
        let mut enriched = info;
        if enriched.reasoning_levels.is_empty() {
            if let Some((levels, def)) = rule_reasoning.get(&key) {
                enriched.reasoning_levels = levels.clone();
                enriched.default_reasoning = def.clone();
            }
        }
        merge_model_info(&mut out, &mut index_by_key, enriched);
    }

    if builtin_enabled {
        for mut info in zcode_builtin_glm_catalog() {
            let key = info.id.to_ascii_lowercase();
            if let Some((levels, def)) = config_reasoning.get(&key) {
                info.reasoning_levels = levels.clone();
                if def.is_some() {
                    info.default_reasoning = def.clone();
                }
            }
            merge_model_info(&mut out, &mut index_by_key, info);
        }
    }

    // Custom providers from `provider_config.json`.
    if let Some(cfg) = cfg {
        if let Some(providers) = cfg
            .pointer("/providerConfigRules/providerRules")
            .and_then(Value::as_array)
        {
            for prov in providers {
                let pid = prov
                    .get("providerId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                for key in ["modelOrder", "personalModelIds"] {
                    if let Some(arr) = prov
                        .pointer(&format!("/config/{key}"))
                        .and_then(Value::as_array)
                    {
                        for item in arr {
                            if let Some(mid) = item.as_str() {
                                if !disabled_pairs
                                    .contains(&(pid.clone(), mid.to_ascii_lowercase()))
                                {
                                    merge_model_info(
                                        &mut out,
                                        &mut index_by_key,
                                        make_zcode_info(mid),
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
        for mid in enabled_rule_models {
            merge_model_info(&mut out, &mut index_by_key, make_zcode_info(&mid));
        }
    }

    out
}

fn parse_zcode_reasoning_block(val: Option<&Value>) -> (Vec<String>, Option<String>) {
    let Some(obj) = val.and_then(Value::as_object) else {
        return (Vec::new(), None);
    };
    if obj.get("enabled").and_then(Value::as_bool) == Some(false) {
        return (Vec::new(), None);
    }
    let raw: Vec<String> = obj
        .get("variants")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let levels = canonical_reasoning_levels(raw);
    let def = obj
        .get("defaultVariant")
        .or_else(|| obj.get("default"))
        .and_then(Value::as_str)
        .map(normalize_reasoning_level)
        .filter(|d| !d.is_empty() && levels.iter().any(|l| l == d));
    (levels, def)
}

fn zcode_has_available_coding_plan(value: &Value) -> bool {
    value
        .pointer("/entryStatus/items")
        .and_then(Value::as_object)
        .is_some_and(|items| {
            items.values().any(|entry| {
                entry
                    .get("status")
                    .and_then(Value::as_str)
                    .is_some_and(|s| s.eq_ignore_ascii_case("available"))
            })
        })
}

/// Extracts selectable model metadata (and any `thought_level` / `reasoning_effort` configOption)
/// from an ACP `session/new` or `session/set_config_option` response.
pub fn extract_acp_model_catalog(value: &Value) -> Vec<ModelInfo> {
    let mut out = Vec::new();
    let mut index_by_key = HashMap::new();
    let result = value.get("result").unwrap_or(value);

    // Inspect session-level thought_level / effort configOption (applies to the current model).
    let active_thought = extract_acp_thought_config(result);

    let current_model_id = result
        .pointer("/models/currentModelId")
        .and_then(Value::as_str)
        .or_else(|| {
            result
                .get("configOptions")
                .and_then(Value::as_array)
                .and_then(|opts| {
                    opts.iter().find_map(|opt| {
                        let id = opt.get("id").and_then(Value::as_str).unwrap_or("");
                        let cat = opt.get("category").and_then(Value::as_str).unwrap_or("");
                        if id.eq_ignore_ascii_case("model") || cat.eq_ignore_ascii_case("model") {
                            opt.get("currentValue").and_then(Value::as_str)
                        } else {
                            None
                        }
                    })
                })
        })
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if let Some(cur) = current_model_id {
        let mut info = ModelInfo::plain(cur);
        if let Some((ref cfg_id, ref levels, ref def)) = active_thought {
            info.reasoning_levels = levels.clone();
            info.default_reasoning = def.clone();
            info.reasoning_config_id = Some(cfg_id.clone());
        }
        merge_model_info(&mut out, &mut index_by_key, info);
    }

    if let Some(avail) = result
        .pointer("/models/availableModels")
        .and_then(Value::as_array)
    {
        for item in avail {
            let Some(id) = item
                .get("modelId")
                .or_else(|| item.get("id"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let (mut levels, mut def) = extract_effort_entries(
                item.pointer("/_meta/reasoningEfforts")
                    .or_else(|| item.pointer("/_meta/reasoning_efforts")),
            );
            let mut cfg_id = if !levels.is_empty() {
                active_thought
                    .as_ref()
                    .map(|(cid, _, _)| cid.clone())
                    .or_else(|| Some("reasoning_effort".to_string()))
            } else {
                None
            };
            if levels.is_empty() && current_model_id.is_some_and(|c| c.eq_ignore_ascii_case(id)) {
                if let Some((ref cid, ref t_levels, ref t_def)) = active_thought {
                    levels = t_levels.clone();
                    def = t_def.clone();
                    cfg_id = Some(cid.clone());
                }
            }
            merge_model_info(
                &mut out,
                &mut index_by_key,
                ModelInfo {
                    id: id.to_string(),
                    reasoning_levels: levels,
                    default_reasoning: def,
                    reasoning_config_id: cfg_id,
                    reasoning_via_model_suffix: false,
                },
            );
        }
    }

    if let Some(options) = result.get("configOptions").and_then(Value::as_array) {
        for opt in options {
            let id = opt.get("id").and_then(Value::as_str).unwrap_or("");
            let category = opt.get("category").and_then(Value::as_str).unwrap_or("");
            if !id.eq_ignore_ascii_case("model") && !category.eq_ignore_ascii_case("model") {
                continue;
            }
            if let Some(choices) = opt.get("options").and_then(Value::as_array) {
                for choice in choices {
                    if let Some(v) = choice
                        .get("value")
                        .or_else(|| choice.get("id"))
                        .and_then(Value::as_str)
                    {
                        merge_model_info(&mut out, &mut index_by_key, ModelInfo::plain(v));
                    } else if let Some(group_opts) = choice.get("options").and_then(Value::as_array)
                    {
                        for item in group_opts {
                            if let Some(v) = item
                                .get("value")
                                .or_else(|| item.get("id"))
                                .and_then(Value::as_str)
                            {
                                merge_model_info(&mut out, &mut index_by_key, ModelInfo::plain(v));
                            }
                        }
                    }
                }
            }
        }
    }
    out
}

/// Extracts `(config_id, levels, current_value)` for a `thought_level` / `effort` ACP configOption.
pub fn extract_acp_thought_config(value: &Value) -> Option<(String, Vec<String>, Option<String>)> {
    let result = value.get("result").unwrap_or(value);
    let options = result.get("configOptions").and_then(Value::as_array)?;
    for opt in options {
        let id = opt.get("id").and_then(Value::as_str).unwrap_or("").trim();
        let cat = opt
            .get("category")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let is_thought = cat.eq_ignore_ascii_case("thought_level")
            || cat.eq_ignore_ascii_case("thinking")
            || id.eq_ignore_ascii_case("reasoning_effort")
            || id.eq_ignore_ascii_case("effort")
            || id.eq_ignore_ascii_case("thought_level")
            || id.eq_ignore_ascii_case("thinking_level");
        if !is_thought || id.is_empty() {
            continue;
        }
        let mut raw_levels = Vec::new();
        if let Some(choices) = opt.get("options").and_then(Value::as_array) {
            for choice in choices {
                if let Some(v) = choice
                    .get("value")
                    .or_else(|| choice.get("id"))
                    .and_then(Value::as_str)
                {
                    raw_levels.push(v.to_string());
                } else if let Some(group_opts) = choice.get("options").and_then(Value::as_array) {
                    for item in group_opts {
                        if let Some(v) = item
                            .get("value")
                            .or_else(|| item.get("id"))
                            .and_then(Value::as_str)
                        {
                            raw_levels.push(v.to_string());
                        }
                    }
                }
            }
        }
        let levels = canonical_reasoning_levels(raw_levels);
        if levels.is_empty() {
            continue;
        }
        let current = opt
            .get("currentValue")
            .and_then(Value::as_str)
            .map(normalize_reasoning_level)
            .filter(|v| !v.is_empty() && levels.iter().any(|l| l == v));
        return Some((id.to_string(), levels, current));
    }
    None
}

fn extract_effort_entries(val: Option<&Value>) -> (Vec<String>, Option<String>) {
    let Some(arr) = val.and_then(Value::as_array) else {
        return (Vec::new(), None);
    };
    let mut raw = Vec::new();
    let mut default_val: Option<String> = None;
    for entry in arr {
        if let Some(s) = entry.as_str() {
            raw.push(s.to_string());
            continue;
        }
        let Some(v) = entry
            .get("value")
            .or_else(|| entry.get("id"))
            .or_else(|| entry.get("effort"))
            .and_then(Value::as_str)
        else {
            continue;
        };
        raw.push(v.to_string());
        if entry.get("default").and_then(Value::as_bool) == Some(true) && default_val.is_none() {
            default_val = Some(normalize_reasoning_level(v));
        }
    }
    let levels = canonical_reasoning_levels(raw);
    let def = default_val.filter(|d| !d.is_empty() && levels.iter().any(|l| l == d));
    (levels, def)
}

fn parse_toml_top_string(content: &str, key: &str) -> Option<String> {
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            break;
        }
        let Some((lhs, rhs)) = line.split_once('=') else {
            continue;
        };
        if lhs.trim() != key {
            continue;
        }
        let val = rhs.split('#').next().unwrap_or("").trim();
        let unquoted = val
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .or_else(|| val.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
            .unwrap_or(val)
            .trim();
        if !unquoted.is_empty() {
            return Some(unquoted.to_string());
        }
    }
    None
}

fn merge_model_info(
    out: &mut Vec<ModelInfo>,
    index_by_key: &mut HashMap<String, usize>,
    mut info: ModelInfo,
) {
    let trimmed = info.id.trim().to_string();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("default")
        || trimmed.eq_ignore_ascii_case("antigravity-default")
    {
        return;
    }
    info.id = trimmed;
    let key = info.id.to_ascii_lowercase();
    if let Some(&idx) = index_by_key.get(&key) {
        let existing = &mut out[idx];
        if existing.reasoning_levels.is_empty() && !info.reasoning_levels.is_empty() {
            existing.reasoning_levels = info.reasoning_levels;
        }
        if existing.default_reasoning.is_none() && info.default_reasoning.is_some() {
            existing.default_reasoning = info.default_reasoning;
        }
        if existing.reasoning_config_id.is_none() && info.reasoning_config_id.is_some() {
            existing.reasoning_config_id = info.reasoning_config_id;
        }
        if !existing.reasoning_via_model_suffix && info.reasoning_via_model_suffix {
            existing.reasoning_via_model_suffix = true;
        }
    } else {
        let idx = out.len();
        index_by_key.insert(key, idx);
        out.push(info);
    }
}

fn user_home_dir() -> Option<PathBuf> {
    std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_codex_and_grok_models_with_reasoning_levels() {
        let codex = json!({
            "models": [
                {
                    "slug": "gpt-6-luna",
                    "visibility": "list",
                    "priority": 2,
                    "default_reasoning_level": "medium",
                    "supported_reasoning_levels": [
                        {"effort": "max"}, {"effort": "low"}, {"effort": "high"},
                        {"effort": "medium"}, {"effort": "xhigh"}
                    ]
                },
                {
                    "slug": "gpt-6.2-sol",
                    "visibility": "list",
                    "priority": 1,
                    "default_reasoning_level": "high",
                    "supported_reasoning_levels": [
                        {"effort": "low"}, {"effort": "medium"}, {"effort": "high"},
                        {"effort": "xhigh"}, {"effort": "max"}, {"effort": "ultra"}
                    ]
                },
                {"slug": "hidden-model", "visibility": "hide", "priority": 0},
                {"slug": "codex-auto-review", "visibility": "list", "priority": 3}
            ]
        });
        let parsed = parse_codex_models_cache_info(&codex);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].id, "gpt-6.2-sol");
        assert_eq!(
            parsed[0].reasoning_levels,
            vec!["low", "medium", "high", "xhigh", "max", "ultra"]
        );
        assert_eq!(parsed[0].default_reasoning.as_deref(), Some("high"));
        assert_eq!(parsed[1].id, "gpt-6-luna");
        assert_eq!(
            parsed[1].reasoning_levels,
            vec!["low", "medium", "high", "xhigh", "max"]
        );
        assert!(!parsed[1].reasoning_levels.contains(&"ultra".to_string()));

        let grok = json!({
            "models": {
                "grok-4.5": {
                    "info": {
                        "supports_reasoning_effort": true,
                        "reasoning_efforts": [
                            {"id": "high", "value": "high", "default": true},
                            {"id": "medium", "value": "medium", "default": false},
                            {"id": "low", "value": "low", "default": false}
                        ]
                    }
                },
                "grok-4.7": {
                    "info": {
                        "supports_reasoning_effort": true,
                        "reasoning_efforts": [
                            {"id": "xhigh", "value": "xhigh", "default": false},
                            {"id": "high", "value": "high", "default": true},
                            {"id": "medium", "value": "medium", "default": false},
                            {"id": "low", "value": "low", "default": false}
                        ]
                    }
                }
            }
        });
        let grok_list = parse_grok_models_cache_info(&grok);
        assert_eq!(grok_list[0].id, "grok-4.7");
        assert_eq!(
            grok_list[0].reasoning_levels,
            vec!["low", "medium", "high", "xhigh"]
        );
        assert_eq!(
            grok_list[0].reasoning_config_id.as_deref(),
            Some("reasoning_effort")
        );
        assert_eq!(grok_list[1].id, "grok-4.5");
        assert_eq!(grok_list[1].reasoning_levels, vec!["low", "medium", "high"]);
    }

    #[test]
    fn parses_kiro_list_available_models_and_effort_schemas() {
        let resp = json!({
            "defaultModel": {"modelId": "auto"},
            "models": [
                {"modelId": "auto"},
                {
                    "modelId": "claude-opus-5.5",
                    "additionalModelRequestFieldsSchema": {
                        "properties": {
                            "output_config": {
                                "properties": {
                                    "effort": {
                                        "enum": ["low", "medium", "high", "xhigh", "max"],
                                        "default": "medium"
                                    }
                                }
                            }
                        }
                    }
                },
                {
                    "modelId": "gpt-5.6-sol",
                    "additionalModelRequestFieldsSchema": {
                        "properties": {
                            "reasoning": {
                                "properties": {
                                    "effort": {
                                        "enum": ["none", "low", "medium", "high", "xhigh", "max"],
                                        "default": "high"
                                    }
                                }
                            }
                        }
                    }
                },
                {
                    "modelId": "kimi-k3",
                    "additionalModelRequestFieldsSchema": {
                        "properties": {
                            "reasoning": {
                                "properties": {
                                    "effort": {
                                        "enum": ["low", "high", "max"],
                                        "default": "max"
                                    }
                                }
                            }
                        }
                    }
                },
                {"modelId": "deepseek-3.2"}
            ]
        });
        let models = parse_kiro_available_models(&resp);
        assert_eq!(models.len(), 5);
        assert!(models[0].reasoning_levels.is_empty());
        assert_eq!(
            models[1].reasoning_levels,
            vec!["low", "medium", "high", "xhigh", "max"]
        );
        assert_eq!(models[1].default_reasoning.as_deref(), Some("medium"));
        assert_eq!(models[1].reasoning_config_id.as_deref(), Some("effort"));
        assert_eq!(
            models[2].reasoning_levels,
            vec!["none", "low", "medium", "high", "xhigh", "max"]
        );
        assert_eq!(models[3].reasoning_levels, vec!["low", "high", "max"]);
        assert_eq!(models[3].default_reasoning.as_deref(), Some("max"));
        assert!(models[4].reasoning_levels.is_empty());
    }

    #[test]
    fn parses_antigravity_grouped_and_extra_models() {
        let resp = json!({
            "defaultAgentModelId": "gemini-4-neon-high",
            "agentModelSorts": [{
                "displayName": "Recommended",
                "groups": [{
                    "modelIds": [
                        "gemini-4-neon-high", "gemini-4-neon-xhigh", "gemini-4-neon-medium", "gemini-4-neon-low",
                        "claude-opus-5-5-medium", "claude-opus-5-5-high", "claude-opus-5-5-low",
                        "gpt-oss-120b-medium"
                    ]
                }]
            }],
            "groupedModels": {
                "gemini-4-neon": {
                    "displayName": "Gemini 4 Neon",
                    "supportedThinkingLevels": [
                        {"thinkingSuffix": "low"},
                        {"thinkingSuffix": "medium"},
                        {"thinkingSuffix": "high"},
                        {"thinkingSuffix": "xhigh"}
                    ]
                },
                "claude-opus-5-5": {
                    "displayName": "Claude Opus 5.5",
                    "supportedThinkingLevels": [
                        {"thinkingSuffix": "low"},
                        {"thinkingSuffix": "medium"},
                        {"thinkingSuffix": "high"}
                    ]
                }
            },
            "models": {
                "gemini-3-flash": {"displayName": "Gemini 3 Flash"},
                "gemini-3.5-flash-lite": {"displayName": "Gemini 3.5 Flash Lite"},
                "gemini-2.5-flash": {"displayName": "Gemini 3.5 Flash Lite"},
                "gemini-3.1-flash-image": {"displayName": "Gemini 3.1 Flash Image"},
                "tab_flash_lite_preview": {},
                "gemini-4-hydrogen-tiered-high": {"displayName": "Gemini 4 Hydrogen (High)"}
            }
        });
        let models = parse_antigravity_available_models(&resp);
        let ids: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "gemini-4-neon",
                "claude-opus-5-5",
                "gpt-oss-120b-medium",
                "gemini-3.5-flash-lite",
                "gemini-3-flash",
            ]
        );
        assert_eq!(
            models[0].reasoning_levels,
            vec!["low", "medium", "high", "xhigh"]
        );
        assert_eq!(models[0].default_reasoning.as_deref(), Some("high"));
        assert!(models[0].reasoning_via_model_suffix);
        assert_eq!(models[1].reasoning_levels, vec!["low", "medium", "high"]);
        assert_eq!(models[1].default_reasoning.as_deref(), Some("medium"));
        assert!(models[2].reasoning_levels.is_empty());
    }

    #[test]
    fn parses_zcode_config_provider_rules_and_builtin_glm_catalog() {
        let cfg = json!({
            "provider": {
                "builtin:bigmodel-coding-plan": {
                    "enabled": true,
                    "models": {
                        "GLM-5.3": {
                            "reasoning": {"enabled": true, "variants": ["low", "max", "high"], "defaultVariant": "max"},
                            "zcode": {"priority": 99}
                        },
                        "GLM-5.3-Flash": {
                            "reasoning": {"enabled": true, "variants": ["low", "max", "high"], "defaultVariant": "max"},
                            "zcode": {"priority": 100}
                        }
                    }
                }
            }
        });
        let pcfg = json!({
            "config": {
                "defaultModelSelection": {"modelId": "GLM-5.3"},
                "providerConfigRules": {
                    "providerRules": [
                        {"providerId": "p1", "config": {"modelOrder": ["MiniMax-M3", "disabled-m"]}}
                    ]
                },
                "modelConfigRules": {
                    "providerModelRules": [
                        {"providerId": "p1", "modelId": "disabled-m", "config": {"enabled": false}},
                        {"providerId": "p1", "modelId": "MiniMax-M3", "config": {"enabled": true}},
                        {"providerId": "p2", "modelId": "gpt-6.1-sol", "config": {"enabled": true, "optionSpecs": {"reasoningLevel": {"values": ["xhigh", "max"]}}}}
                    ]
                }
            }
        });
        let catalog = parse_zcode_catalog(Some(&cfg), Some(&pcfg), true);
        assert_eq!(catalog[0].id, "GLM-5.3");
        assert_eq!(catalog[0].reasoning_levels, vec!["low", "high", "max"]);
        assert_eq!(catalog[0].default_reasoning.as_deref(), Some("max"));
        assert!(catalog.iter().any(|m| m.id == "GLM-5.3-Flash"));
        assert!(catalog.iter().any(|m| m.id == "GLM-5.2"));
        assert!(catalog
            .iter()
            .any(|m| m.id == "GLM-4.7-Flash" && m.reasoning_levels.is_empty()));
        assert!(catalog.iter().any(|m| m.id == "MiniMax-M3"));
        assert!(!catalog.iter().any(|m| m.id == "disabled-m"));
        let gpt = catalog
            .iter()
            .find(|m| m.id == "gpt-6.1-sol")
            .expect("gpt-6.1-sol");
        assert_eq!(gpt.reasoning_levels, vec!["xhigh", "max"]);
    }

    #[test]
    fn parses_acp_models_and_thought_config() {
        let acp = json!({
            "result": {
                "sessionId": "s1",
                "configOptions": [
                    {
                        "id": "model",
                        "currentValue": "claude-sonnet-5.5",
                        "options": [
                            {"value": "claude-sonnet-5.5"},
                            {"value": "claude-opus-5.5"}
                        ]
                    },
                    {
                        "id": "effort",
                        "category": "thought_level",
                        "currentValue": "high",
                        "options": [
                            {"value": "low"},
                            {"value": "medium"},
                            {"value": "high"},
                            {"value": "xhigh"},
                            {"value": "max"}
                        ]
                    }
                ]
            }
        });
        let catalog = extract_acp_model_catalog(&acp);
        assert_eq!(catalog[0].id, "claude-sonnet-5.5");
        assert_eq!(
            catalog[0].reasoning_levels,
            vec!["low", "medium", "high", "xhigh", "max"]
        );
        assert_eq!(catalog[0].default_reasoning.as_deref(), Some("high"));
        assert_eq!(catalog[0].reasoning_config_id.as_deref(), Some("effort"));
        assert_eq!(catalog[1].id, "claude-opus-5.5");
    }

    #[test]
    fn every_provider_always_has_complete_catalog_and_reasoning_metadata() {
        for (kind, min_count) in [
            (ProviderKind::Codex, 8),
            (ProviderKind::Grok, 4),
            (ProviderKind::Kiro, 20),
            (ProviderKind::Antigravity, 10),
            (ProviderKind::Zcode, 18),
        ] {
            let catalog = fallback_model_catalog(kind);
            assert!(
                catalog.len() >= min_count,
                "{kind:?} catalog too small: {}",
                catalog.len()
            );
            assert!(
                catalog.iter().any(|m| !m.reasoning_levels.is_empty()),
                "{kind:?} has no models with reasoning levels"
            );
        }
    }
}
