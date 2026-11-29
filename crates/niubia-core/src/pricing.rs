use crate::model::ProviderKind;
use crate::probe::{http_json_with_options, HttpResult};
use crate::usage::now_epoch_secs;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};

const OPENROUTER_HOST: &str = "openrouter.ai";
const OPENROUTER_PATH: &str = "/api/v1/models";
const LITELLM_HOST: &str = "raw.githubusercontent.com";
const LITELLM_PATH: &str = "/BerriAI/litellm/main/model_prices_and_context_window.json";

const CATALOG_TTL_SECS: u64 = 24 * 60 * 60;
const REFRESH_COOLDOWN_SECS: u64 = 60;
const CATALOG_FILE: &str = "model_prices.json";
const OVERRIDES_FILE: &str = "model_price_overrides.json";

const FIRST_PARTY_PREFIXES: &[&str] = &[
    "openai/",
    "anthropic/",
    "google/",
    "gemini/",
    "x-ai/",
    "xai/",
    "z-ai/",
    "zai/",
    "zhipu/",
    "deepseek/",
    "qwen/",
    "moonshotai/",
    "minimax/",
    "mistralai/",
    "mistral/",
    "meta-llama/",
    "meta/",
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContextPriceTier {
    pub min_prompt_tokens: u64,
    pub input_per_m: f64,
    pub cache_read_per_m: f64,
    pub output_per_m: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelPrice {
    /// USD per 1,000,000 uncached input tokens.
    pub input_per_m: f64,
    /// USD per 1,000,000 cached input (cache read) tokens.
    pub cache_read_per_m: f64,
    /// USD per 1,000,000 output tokens.
    pub output_per_m: f64,
    /// Optional model context window size in tokens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
    /// Optional long-context tiered pricing (sorted descending by `min_prompt_tokens`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub context_tiers: Vec<ContextPriceTier>,
}

impl ModelPrice {
    pub fn rates_for_prompt(&self, prompt_tokens: u64) -> (f64, f64, f64) {
        if prompt_tokens > 0 {
            for tier in &self.context_tiers {
                if prompt_tokens > tier.min_prompt_tokens {
                    return (tier.input_per_m, tier.cache_read_per_m, tier.output_per_m);
                }
            }
        }
        (self.input_per_m, self.cache_read_per_m, self.output_per_m)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PricingCatalog {
    pub fetched_at: u64,
    pub source: String,
    pub models: HashMap<String, ModelPrice>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PricingStatus {
    pub model_count: usize,
    pub fetched_at: Option<u64>,
    pub source: String,
}

struct PricingState {
    catalog: PricingCatalog,
    overrides: HashMap<String, ModelPrice>,
    last_attempt_at: u64,
    refreshing: bool,
}

impl Default for PricingState {
    fn default() -> Self {
        Self {
            catalog: PricingCatalog::default(),
            overrides: HashMap::new(),
            last_attempt_at: 0,
            refreshing: false,
        }
    }
}

static STATE: OnceLock<RwLock<PricingState>> = OnceLock::new();
static REVISION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

pub fn revision() -> u64 {
    REVISION.load(std::sync::atomic::Ordering::Acquire)
}

#[inline]
fn bump_revision() {
    REVISION.fetch_add(1, std::sync::atomic::Ordering::Release);
}

fn state() -> &'static RwLock<PricingState> {
    STATE.get_or_init(|| RwLock::new(PricingState::default()))
}

impl PricingCatalog {
    pub fn lookup(&self, provider: ProviderKind, model: &str) -> Option<&ModelPrice> {
        lookup_in_map(&self.models, provider, model)
    }
}

pub fn init_from_home(home: &Path) {
    let catalog = load_catalog_file(&home.join(CATALOG_FILE)).unwrap_or_default();
    let overrides = load_overrides_file(&home.join(OVERRIDES_FILE)).unwrap_or_default();
    if let Ok(mut guard) = state().write() {
        guard.overrides = overrides;
        if !catalog.models.is_empty() && catalog.fetched_at >= guard.catalog.fetched_at {
            guard.catalog = catalog;
        }
    }
    bump_revision();
}

pub fn status() -> PricingStatus {
    let Ok(guard) = state().read() else {
        return PricingStatus::default();
    };
    let count = canonical_model_count(&guard.catalog.models);
    PricingStatus {
        model_count: count,
        fetched_at: (guard.catalog.fetched_at > 0).then_some(guard.catalog.fetched_at),
        source: guard.catalog.source.clone(),
    }
}

fn canonical_model_count(models: &HashMap<String, ModelPrice>) -> usize {
    let mut names = std::collections::HashSet::with_capacity(models.len());
    for key in models.keys() {
        if let Some(bare) = bare_alias_of(key) {
            names.insert(bare);
        } else if !key.contains(':') {
            names.insert(key.clone());
        }
    }
    names.len()
}

pub fn lookup_rates(
    provider: ProviderKind,
    model: Option<&str>,
    prompt_tokens: u64,
) -> Option<(f64, f64, f64)> {
    let model = model?.trim();
    if model.is_empty() {
        return None;
    }
    let guard = state().read().ok()?;
    if let Some(price) = lookup_in_map(&guard.overrides, provider, model) {
        return Some(price.rates_for_prompt(prompt_tokens));
    }
    let price = guard.catalog.lookup(provider, model)?;
    Some(price.rates_for_prompt(prompt_tokens))
}

pub fn lookup_context_window(provider: ProviderKind, model: Option<&str>) -> Option<u64> {
    let model = model?.trim();
    if model.is_empty() {
        return None;
    }
    let guard = state().read().ok()?;
    if let Some(ctx) = lookup_in_map(&guard.overrides, provider, model)
        .and_then(|p| p.context_window)
        .filter(|&v| v > 0)
    {
        return Some(ctx);
    }
    guard
        .catalog
        .lookup(provider, model)
        .and_then(|p| p.context_window)
        .filter(|&v| v > 0)
}

pub fn is_unlisted_model(provider: ProviderKind, model: &str) -> bool {
    let trimmed = model.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "default" | "auto" | "<synthetic>" | "synthetic" | "opus" | "sonnet" | "haiku"
    ) {
        return false;
    }
    let Ok(guard) = state().read() else {
        return false;
    };
    if lookup_in_map(&guard.overrides, provider, trimmed).is_some() {
        return false;
    }
    guard.catalog.lookup(provider, trimmed).is_none()
}

pub fn needs_periodic_refresh() -> bool {
    let now = now_epoch_secs();
    let Ok(guard) = state().read() else {
        return false;
    };
    guard.catalog.models.is_empty()
        || now.saturating_sub(guard.catalog.fetched_at) >= CATALOG_TTL_SECS
}

pub fn should_refresh_now(force: bool) -> bool {
    if network_disabled() {
        return false;
    }
    let now = now_epoch_secs();
    let Ok(guard) = state().read() else {
        return false;
    };
    if guard.refreshing {
        return false;
    }
    if now.saturating_sub(guard.last_attempt_at) < REFRESH_COOLDOWN_SECS {
        return false;
    }
    force || needs_periodic_refresh_locked(&guard, now)
}

fn needs_periodic_refresh_locked(guard: &PricingState, now: u64) -> bool {
    guard.catalog.models.is_empty()
        || now.saturating_sub(guard.catalog.fetched_at) >= CATALOG_TTL_SECS
}

/// Fetches fresh dynamic model pricing from OpenRouter + LiteLLM, merges them, persists
/// `<home>/model_prices.json`, and updates the shared in-memory catalog.
/// Returns `true` when the catalog was updated.
pub fn refresh_now(home: &Path, force: bool) -> bool {
    if network_disabled() {
        return false;
    }
    let now = now_epoch_secs();
    {
        let Ok(mut guard) = state().write() else {
            return false;
        };
        if guard.refreshing {
            return false;
        }
        if now.saturating_sub(guard.last_attempt_at) < REFRESH_COOLDOWN_SECS {
            return false;
        }
        if !force && !needs_periodic_refresh_locked(&guard, now) {
            return false;
        }
        guard.refreshing = true;
        guard.last_attempt_at = now;
    }

    let fetched = fetch_merged_catalog(now);

    let updated = if let Some(catalog) = fetched {
        let _ = save_catalog_file(&home.join(CATALOG_FILE), &catalog);
        if let Ok(mut guard) = state().write() {
            guard.catalog = catalog;
            guard.refreshing = false;
        }
        bump_revision();
        true
    } else {
        if let Ok(mut guard) = state().write() {
            guard.refreshing = false;
        }
        false
    };
    updated
}

pub fn install_catalog_in_memory(catalog: PricingCatalog) {
    if let Ok(mut guard) = state().write() {
        guard.catalog = catalog;
    }
    bump_revision();
}

pub fn overrides_path(home: &Path) -> PathBuf {
    home.join(OVERRIDES_FILE)
}

pub fn overrides_count() -> usize {
    state()
        .read()
        .map(|guard| canonical_model_count(&guard.overrides))
        .unwrap_or(0)
}

pub fn ensure_overrides_file(home: &Path) -> Result<PathBuf, String> {
    let path = overrides_path(home);
    if !path.exists() {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
        let template = serde_json::json!({
            "custom/example-model": {
                "input_per_m": 1.0,
                "cache_read_per_m": 0.1,
                "output_per_m": 4.0,
                "context_window": 128000
            }
        });
        let text = serde_json::to_string_pretty(&template).map_err(|err| err.to_string())?;
        std::fs::write(&path, format!("{text}\n")).map_err(|err| err.to_string())?;
    }
    Ok(path)
}

pub fn reload_overrides(home: &Path) -> usize {
    let overrides = load_overrides_file(&overrides_path(home)).unwrap_or_default();
    let count = canonical_model_count(&overrides);
    if let Ok(mut guard) = state().write() {
        guard.overrides = overrides;
    }
    bump_revision();
    count
}

pub fn clear_catalog_cache(home: &Path) {
    let _ = std::fs::remove_file(home.join(CATALOG_FILE));
    if let Ok(mut guard) = state().write() {
        guard.catalog = PricingCatalog::default();
        guard.last_attempt_at = 0;
    }
    bump_revision();
}

fn network_disabled() -> bool {
    crate::probe::is_offline()
}

fn fetch_merged_catalog(now: u64) -> Option<PricingCatalog> {
    let headers = [("Accept", "application/json")];
    let (or_res, ll_res) = std::thread::scope(|scope| {
        let or_handle = scope.spawn(|| {
            http_json_with_options(
                "GET",
                OPENROUTER_HOST,
                OPENROUTER_PATH,
                &headers,
                None,
                10_000,
                6 * 1024 * 1024,
            )
        });
        let ll_handle = scope.spawn(|| {
            http_json_with_options(
                "GET",
                LITELLM_HOST,
                LITELLM_PATH,
                &headers,
                None,
                12_000,
                16 * 1024 * 1024,
            )
        });
        let or_val = or_handle.join().unwrap_or(HttpResult::TransportError);
        let ll_val = ll_handle.join().unwrap_or(HttpResult::TransportError);
        (or_val, ll_val)
    });

    let mut models: HashMap<String, ModelPrice> = HashMap::new();
    let mut sources: Vec<&str> = Vec::new();

    if let HttpResult::Ok(val) = or_res {
        let parsed = parse_openrouter_models(&val);
        if !parsed.is_empty() {
            models.extend(parsed);
            sources.push("openrouter");
        }
    }
    if let HttpResult::Ok(val) = ll_res {
        let parsed = parse_litellm_prices(&val);
        if !parsed.is_empty() {
            merge_supplement(&mut models, parsed);
            sources.push("litellm");
        }
    }

    if models.is_empty() {
        return None;
    }
    Some(PricingCatalog {
        fetched_at: now,
        source: sources.join("+"),
        models,
    })
}

pub fn parse_openrouter_models(value: &Value) -> HashMap<String, ModelPrice> {
    let mut exact: HashMap<String, ModelPrice> = HashMap::new();
    let Some(items) = value.get("data").and_then(Value::as_array) else {
        return exact;
    };
    for item in items {
        let Some(raw_id) = item
            .get("id")
            .and_then(Value::as_str)
            .map(normalize_model_key)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let Some(pricing) = item.get("pricing").filter(|v| v.is_object()) else {
            continue;
        };
        let Some(prompt) = read_non_neg_number(pricing, "prompt") else {
            continue;
        };
        let Some(completion) = read_non_neg_number(pricing, "completion") else {
            continue;
        };
        let cache_read = read_non_neg_number(pricing, "input_cache_read").unwrap_or(prompt);
        let context_window = item
            .get("context_length")
            .and_then(Value::as_u64)
            .filter(|&v| v > 0);

        let mut context_tiers: Vec<ContextPriceTier> = Vec::new();
        if let Some(overrides) = pricing.get("overrides").and_then(Value::as_array) {
            for ov in overrides {
                let Some(min_toks) = ov
                    .get("min_prompt_tokens")
                    .and_then(Value::as_u64)
                    .filter(|&v| v > 0)
                else {
                    continue;
                };
                let t_in = read_non_neg_number(ov, "prompt").unwrap_or(prompt);
                let t_out = read_non_neg_number(ov, "completion").unwrap_or(completion);
                let t_cache = read_non_neg_number(ov, "input_cache_read").unwrap_or_else(|| {
                    if prompt > 0.0 {
                        (cache_read / prompt) * t_in
                    } else {
                        t_in
                    }
                });
                context_tiers.push(ContextPriceTier {
                    min_prompt_tokens: min_toks,
                    input_per_m: t_in * 1_000_000.0,
                    cache_read_per_m: t_cache * 1_000_000.0,
                    output_per_m: t_out * 1_000_000.0,
                });
            }
            context_tiers.sort_by(|a, b| b.min_prompt_tokens.cmp(&a.min_prompt_tokens));
        }

        exact.insert(
            raw_id,
            ModelPrice {
                input_per_m: prompt * 1_000_000.0,
                cache_read_per_m: cache_read * 1_000_000.0,
                output_per_m: completion * 1_000_000.0,
                context_window,
                context_tiers,
            },
        );
    }
    populate_bare_aliases(&mut exact);
    exact
}

pub fn parse_litellm_prices(value: &Value) -> HashMap<String, ModelPrice> {
    let mut exact: HashMap<String, ModelPrice> = HashMap::new();
    let Some(map) = value.as_object() else {
        return exact;
    };
    for (raw_name, raw_entry) in map {
        if raw_name == "sample_spec" {
            continue;
        }
        let Some(entry) = raw_entry.as_object() else {
            continue;
        };
        if let Some(mode) = entry.get("mode").and_then(Value::as_str) {
            if !matches!(mode, "chat" | "responses" | "completion") {
                continue;
            }
        }
        let key = normalize_model_key(raw_name);
        if key.is_empty() || !is_accepted_litellm_key(&key) {
            continue;
        }
        let Some(input) = read_non_neg_number(raw_entry, "input_cost_per_token") else {
            continue;
        };
        let Some(output) = read_non_neg_number(raw_entry, "output_cost_per_token") else {
            continue;
        };
        let cache_read =
            read_non_neg_number(raw_entry, "cache_read_input_token_cost").unwrap_or(input);
        let context_window = entry
            .get("max_input_tokens")
            .or_else(|| entry.get("max_tokens"))
            .and_then(Value::as_u64)
            .filter(|&v| v > 0);

        let mut context_tiers: Vec<ContextPriceTier> = Vec::new();
        for (k, _) in entry {
            if let Some(rest) = k.strip_prefix("input_cost_per_token_above_") {
                if let Some(num_str) = rest.strip_suffix("k_tokens") {
                    if let Ok(k_val) = num_str.parse::<u64>() {
                        let suffix = format!("_above_{k_val}k_tokens");
                        let t_in = read_non_neg_number(
                            raw_entry,
                            &format!("input_cost_per_token{suffix}"),
                        )
                        .unwrap_or(input);
                        let t_out = read_non_neg_number(
                            raw_entry,
                            &format!("output_cost_per_token{suffix}"),
                        )
                        .unwrap_or(output);
                        let t_cache = read_non_neg_number(
                            raw_entry,
                            &format!("cache_read_input_token_cost{suffix}"),
                        )
                        .unwrap_or_else(|| {
                            if input > 0.0 {
                                (cache_read / input) * t_in
                            } else {
                                t_in
                            }
                        });
                        context_tiers.push(ContextPriceTier {
                            min_prompt_tokens: k_val.saturating_mul(1_000),
                            input_per_m: t_in * 1_000_000.0,
                            cache_read_per_m: t_cache * 1_000_000.0,
                            output_per_m: t_out * 1_000_000.0,
                        });
                    }
                }
            }
        }
        context_tiers.sort_by(|a, b| b.min_prompt_tokens.cmp(&a.min_prompt_tokens));

        exact.insert(
            key,
            ModelPrice {
                input_per_m: input * 1_000_000.0,
                cache_read_per_m: cache_read * 1_000_000.0,
                output_per_m: output * 1_000_000.0,
                context_window,
                context_tiers,
            },
        );
    }
    populate_bare_aliases(&mut exact);
    exact
}

pub fn merge_supplement(
    primary: &mut HashMap<String, ModelPrice>,
    supplement: HashMap<String, ModelPrice>,
) {
    for (k, v) in supplement {
        primary.entry(k).or_insert(v);
    }
}

fn populate_bare_aliases(map: &mut HashMap<String, ModelPrice>) {
    let mut aliases: HashMap<String, (ModelPrice, bool)> = HashMap::new();
    for (key, price) in map.iter() {
        let Some(bare) = bare_alias_of(key) else {
            continue;
        };
        if bare == *key || map.contains_key(&bare) {
            continue;
        }
        let first_party = is_first_party_key(key);
        match aliases.get(&bare) {
            None => {
                aliases.insert(bare, (price.clone(), first_party));
            }
            Some((_, prev_fp)) if first_party && !prev_fp => {
                aliases.insert(bare, (price.clone(), true));
            }
            _ => {}
        }
    }
    for (alias, (price, _)) in aliases {
        map.entry(alias).or_insert(price);
    }
}

fn bare_alias_of(key: &str) -> Option<String> {
    // Variant suffixes like `:free`, `:extended`, `:nitro`, `:exacto` must not
    // overwrite canonical model bare aliases.
    if key.contains(':') {
        return None;
    }
    if let Some((_, tail)) = key.rsplit_once('/') {
        let cleaned = tail.trim();
        return (!cleaned.is_empty()).then(|| cleaned.to_string());
    }
    None
}

fn is_first_party_key(key: &str) -> bool {
    FIRST_PARTY_PREFIXES.iter().any(|p| key.starts_with(p))
}

fn is_accepted_litellm_key(key: &str) -> bool {
    if key.starts_with("ft:") || key.contains(':') {
        return false;
    }
    if key.contains('/') {
        return is_first_party_key(key);
    }
    // Skip AWS Bedrock / cloud regional dotted IDs (e.g. `us.anthropic.claude-...`).
    const DOTTED_RESELLER_PREFIXES: &[&str] = &[
        "us.",
        "eu.",
        "apac.",
        "global.",
        "jp.",
        "au.",
        "ca.",
        "anthropic.",
        "amazon.",
        "meta.",
        "mistral.",
        "cohere.",
        "ai21.",
        "stability.",
        "deepseek.",
    ];
    !DOTTED_RESELLER_PREFIXES.iter().any(|p| key.starts_with(p))
}

fn lookup_in_map<'a>(
    map: &'a HashMap<String, ModelPrice>,
    provider: ProviderKind,
    model: &str,
) -> Option<&'a ModelPrice> {
    if map.is_empty() {
        return None;
    }
    let normalized = normalize_model_key(model);
    if normalized.is_empty() {
        return None;
    }
    let bare = normalized
        .rsplit_once('/')
        .map(|(_, tail)| tail)
        .unwrap_or(normalized.as_str());

    let mut variants: Vec<String> = Vec::with_capacity(12);
    if normalized.contains('/') {
        push_unique(&mut variants, normalized.clone());
    }

    let prefixes: &[&str] = match provider {
        ProviderKind::Codex => &["openai"],
        ProviderKind::Claude => &["anthropic"],
        ProviderKind::Grok => &["x-ai", "xai"],
        ProviderKind::Kiro => &["anthropic"],
        ProviderKind::Antigravity => &["google", "gemini", "anthropic", "openai"],
        ProviderKind::Zcode => &[
            "z-ai",
            "zai",
            "zhipu",
            "deepseek",
            "qwen",
            "moonshotai",
            "minimax",
        ],
    };

    let mut base_forms: Vec<String> = Vec::new();
    push_unique(&mut base_forms, bare.to_string());
    if let Some(stripped) = strip_model_suffix(bare) {
        push_unique(&mut base_forms, stripped);
    }
    let extra_forms: Vec<String> = base_forms
        .iter()
        .flat_map(|f| [swap_version_dash_to_dot(f), swap_version_dot_to_dash(f)])
        .flatten()
        .collect();
    for f in extra_forms {
        push_unique(&mut base_forms, f);
    }

    for form in &base_forms {
        for pref in prefixes {
            push_unique(&mut variants, format!("{pref}/{form}"));
        }
    }
    for form in &base_forms {
        push_unique(&mut variants, form.clone());
    }

    for key in &variants {
        if let Some(found) = map.get(key) {
            return Some(found);
        }
    }
    None
}

fn normalize_model_key(raw: &str) -> String {
    let trimmed = raw.trim().to_ascii_lowercase();
    let without_bracket = match trimmed.find('[') {
        Some(idx) => &trimmed[..idx],
        None => trimmed.as_str(),
    };
    without_bracket.trim().to_string()
}

fn strip_model_suffix(name: &str) -> Option<String> {
    let mut s = name;
    if let Some((head, _)) = s.split_once(':') {
        s = head;
    }
    for suffix in ["-preview", "-latest", "-highspeed", "-thinking"] {
        if let Some(head) = s.strip_suffix(suffix) {
            s = head;
        }
    }
    // Strip trailing `-YYYYMMDD` (8 digits) or `-YYYY-MM-DD`.
    let bytes = s.as_bytes();
    if bytes.len() > 9
        && bytes[bytes.len() - 9] == b'-'
        && bytes[bytes.len() - 8..].iter().all(u8::is_ascii_digit)
    {
        s = &s[..bytes.len() - 9];
    } else if bytes.len() > 11
        && bytes[bytes.len() - 11] == b'-'
        && bytes[bytes.len() - 6] == b'-'
        && bytes[bytes.len() - 3] == b'-'
        && bytes[bytes.len() - 10..bytes.len() - 6]
            .iter()
            .all(u8::is_ascii_digit)
        && bytes[bytes.len() - 5..bytes.len() - 3]
            .iter()
            .all(u8::is_ascii_digit)
        && bytes[bytes.len() - 2..].iter().all(u8::is_ascii_digit)
    {
        s = &s[..bytes.len() - 11];
    }
    (s != name && !s.is_empty()).then(|| s.to_string())
}

/// Converts version separators like `claude-sonnet-4-5` -> `claude-sonnet-4.5`.
fn swap_version_dash_to_dot(name: &str) -> Option<String> {
    let bytes = name.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut changed = false;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'-'
            && i > 0
            && i + 1 < bytes.len()
            && bytes[i - 1].is_ascii_digit()
            && bytes[i + 1].is_ascii_digit()
            && (i + 2 == bytes.len() || !bytes[i + 2].is_ascii_digit())
        {
            out.push(b'.');
            changed = true;
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    changed.then(|| String::from_utf8(out).unwrap_or_default())
}

/// Converts version separators like `claude-sonnet-4.5` -> `claude-sonnet-4-5`.
fn swap_version_dot_to_dash(name: &str) -> Option<String> {
    let bytes = name.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut changed = false;
    for i in 0..bytes.len() {
        if bytes[i] == b'.'
            && i > 0
            && i + 1 < bytes.len()
            && bytes[i - 1].is_ascii_digit()
            && bytes[i + 1].is_ascii_digit()
        {
            out.push(b'-');
            changed = true;
        } else {
            out.push(bytes[i]);
        }
    }
    changed.then(|| String::from_utf8(out).unwrap_or_default())
}

fn push_unique(list: &mut Vec<String>, item: String) {
    if !item.is_empty() && !list.iter().any(|existing| existing == &item) {
        list.push(item);
    }
}

fn read_non_neg_number(obj: &Value, key: &str) -> Option<f64> {
    let val = obj.get(key)?;
    let num = if let Some(f) = val.as_f64() {
        f
    } else if let Some(s) = val.as_str() {
        s.trim().parse::<f64>().ok()?
    } else {
        return None;
    };
    (num.is_finite() && num >= 0.0).then_some(num)
}

fn load_catalog_file(path: &Path) -> Option<PricingCatalog> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn save_catalog_file(path: &Path, catalog: &PricingCatalog) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("json.tmp");
    let json = serde_json::to_string(catalog).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, json).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(path);
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

fn load_overrides_file(path: &Path) -> Option<HashMap<String, ModelPrice>> {
    let text = std::fs::read_to_string(path).ok()?;
    let raw: HashMap<String, ModelPrice> = serde_json::from_str(&text).ok()?;
    Some(
        raw.into_iter()
            .map(|(k, v)| (normalize_model_key(&k), v))
            .filter(|(k, _)| !k.is_empty())
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_openrouter_models_with_cache_and_context_tiers() {
        let payload = json!({
            "data": [
                {
                    "id": "google/gemini-3.5-pro",
                    "context_length": 1048576,
                    "pricing": {
                        "prompt": "0.00000125",
                        "completion": "0.00001",
                        "input_cache_read": "0.000000125",
                        "overrides": [
                            {
                                "min_prompt_tokens": 200000,
                                "prompt": "0.0000025",
                                "completion": "0.000015",
                                "input_cache_read": "0.00000025"
                            }
                        ]
                    }
                },
                {
                    "id": "openrouter/auto",
                    "pricing": { "prompt": "-1", "completion": "-1" }
                }
            ]
        });
        let map = parse_openrouter_models(&payload);
        assert!(!map.contains_key("openrouter/auto"));
        let g = map.get("google/gemini-3.5-pro").expect("exact");
        assert_eq!(g.context_window, Some(1_048_576));
        assert!((g.input_per_m - 1.25).abs() < 1e-6);
        assert!((g.cache_read_per_m - 0.125).abs() < 1e-6);
        assert!((g.output_per_m - 10.0).abs() < 1e-6);
        assert_eq!(g.rates_for_prompt(50_000), (1.25, 0.125, 10.0));
        let (hi_in, hi_cache, hi_out) = g.rates_for_prompt(250_000);
        assert!((hi_in - 2.5).abs() < 1e-6);
        assert!((hi_cache - 0.25).abs() < 1e-6);
        assert!((hi_out - 15.0).abs() < 1e-6);
        // Bare alias should also resolve
        assert!(map.contains_key("gemini-3.5-pro"));
    }

    #[test]
    fn parses_litellm_prices_and_resolves_dash_dot_and_date_aliases() {
        let payload = json!({
            "sample_spec": { "input_cost_per_token": 0.0 },
            "anthropic/claude-sonnet-4.6": {
                "input_cost_per_token": 0.000003,
                "output_cost_per_token": 0.000015,
                "cache_read_input_token_cost": 0.0000003,
                "max_input_tokens": 1000000
            },
            "openai/gpt-6-codex": {
                "input_cost_per_token": 0.000002,
                "output_cost_per_token": 0.000012,
                "cache_read_input_token_cost": 0.0000002,
                "max_input_tokens": 400000
            }
        });
        let map = parse_litellm_prices(&payload);
        let cat = PricingCatalog {
            fetched_at: 100,
            source: "litellm".into(),
            models: map,
        };
        // Dash form (`claude-sonnet-4-6-20260501`) should match `anthropic/claude-sonnet-4.6`!
        let claude = cat
            .lookup(ProviderKind::Kiro, "claude-sonnet-4-6-20260501")
            .expect("claude alias");
        assert!((claude.input_per_m - 3.0).abs() < 1e-6);
        assert!((claude.cache_read_per_m - 0.3).abs() < 1e-6);
        assert!((claude.output_per_m - 15.0).abs() < 1e-6);
        assert_eq!(claude.context_window, Some(1_000_000));

        let codex = cat
            .lookup(ProviderKind::Codex, "gpt-6-codex-preview")
            .expect("gpt-6-codex");
        assert!((codex.input_per_m - 2.0).abs() < 1e-6);
        assert!((codex.output_per_m - 12.0).abs() < 1e-6);
    }

    #[test]
    fn skips_batch_variants_and_prefers_provider_canonical_key() {
        let or_payload = json!({
            "data": [
                {
                    "id": "openai/gpt-5.4:batch",
                    "context_length": 1050000,
                    "pricing": { "prompt": "0.00000125", "completion": "0.0000075", "input_cache_read": "0.000000125" }
                },
                {
                    "id": "openai/gpt-5.4",
                    "context_length": 1050000,
                    "pricing": { "prompt": "0.0000025", "completion": "0.000015", "input_cache_read": "0.00000025" }
                },
                {
                    "id": "x-ai/grok-4.7:batch",
                    "context_length": 500000,
                    "pricing": { "prompt": "0.0000016", "completion": "0.0000048" }
                },
                {
                    "id": "x-ai/grok-4.7",
                    "context_length": 500000,
                    "pricing": { "prompt": "0.000002", "completion": "0.000006", "input_cache_read": "0.0000005" }
                }
            ]
        });
        let ll_payload = json!({
            "bedrock/anthropic.claude-sonnet-4": {
                "mode": "chat",
                "input_cost_per_token": 0.000009,
                "output_cost_per_token": 0.000045
            },
            "us.anthropic.claude-sonnet-4": {
                "mode": "chat",
                "input_cost_per_token": 0.000009,
                "output_cost_per_token": 0.000045
            },
            "gpt-5.4": {
                "mode": "chat",
                "input_cost_per_token": 0.00000125,
                "output_cost_per_token": 0.0000075
            }
        });
        let mut models = parse_openrouter_models(&or_payload);
        merge_supplement(&mut models, parse_litellm_prices(&ll_payload));
        assert!(!models.contains_key("bedrock/anthropic.claude-sonnet-4"));
        assert!(!models.contains_key("us.anthropic.claude-sonnet-4"));
        assert_eq!(canonical_model_count(&models), 2);

        let cat = PricingCatalog {
            fetched_at: 200,
            source: "openrouter+litellm".into(),
            models,
        };
        let gpt = cat.lookup(ProviderKind::Codex, "gpt-5.4").expect("gpt-5.4");
        assert!((gpt.input_per_m - 2.5).abs() < 1e-6);
        assert!((gpt.output_per_m - 15.0).abs() < 1e-6);

        let grok = cat
            .lookup(ProviderKind::Grok, "grok-4.7")
            .expect("grok-4.7");
        assert!((grok.input_per_m - 2.0).abs() < 1e-6);
        assert!((grok.cache_read_per_m - 0.5).abs() < 1e-6);
        assert!((grok.output_per_m - 6.0).abs() < 1e-6);
    }
}
