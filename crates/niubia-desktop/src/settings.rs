use crate::i18n::{Lang, Notice};
use crate::logos::provider_icon;
use crate::providers::{
    auto_detect_binary, is_binary_available, provider_display_name, provider_index,
    provider_short_badge, resolve_binaries_with_overrides, PROVIDERS,
};
use crate::shell::{
    build_effort_select_items, build_model_select_items, resolve_effort_for_model, NiubiaShell,
};
use crate::theme::{
    apply_theme_with_typography, available_mono_fonts, Palette, TypographyPrefs, RADIUS_LG,
    RADIUS_MD, RADIUS_SM, RADIUS_XS,
};
use gpui_kit::{
    assets::IconName as AssetIcon,
    component::{
        button::{Button, ButtonVariants as _},
        clipboard::Clipboard,
        diff::DiffMode,
        h_flex,
        input::Input,
        notification::NotificationType,
        scroll::ScrollableElement as _,
        select::{SearchableVec, Select},
        switch::Switch,
        v_flex, ActiveTheme as _, Disableable as _, Icon, IndexPath, Sizable as _, Size,
        StyledExt as _, ThemeMode,
    },
    div,
    prelude::FluentBuilder as _,
    px, AppContext as _, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement,
    PathPromptOptions, SharedString, StatefulInteractiveElement as _, Styled, Window,
};
use niubia_core::{Core, NetworkConfig, ProviderKind, ProxyMode, UsagePeriod};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsSection {
    General,
    Agents,
    Network,
    Pricing,
    Storage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendShortcut {
    Enter,
    CtrlEnter,
}

impl SendShortcut {
    pub fn from_kv(val: Option<&str>) -> Self {
        match val {
            Some("ctrl_enter") => Self::CtrlEnter,
            _ => Self::Enter,
        }
    }

    pub fn as_kv(self) -> &'static str {
        match self {
            Self::Enter => "enter",
            Self::CtrlEnter => "ctrl_enter",
        }
    }

    pub fn submit_on_enter(self) -> bool {
        matches!(self, Self::Enter)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ConnectivityState {
    #[default]
    Idle,
    Testing,
    Ok(String),
    Err(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentPrefs {
    pub bin_override: String,
    pub default_model: Option<String>,
    pub default_effort: Option<String>,
    pub hidden: bool,
}

#[derive(Clone, Debug)]
pub struct AppPrefs {
    pub typography: TypographyPrefs,
    pub send_shortcut: SendShortcut,
    pub default_diff_mode: DiffMode,
    pub default_provider: Option<ProviderKind>,
    pub default_full_access: bool,
    pub auto_probe_limits: bool,
    pub agents: HashMap<ProviderKind, AgentPrefs>,
    pub network: NetworkConfig,
}

impl Default for AppPrefs {
    fn default() -> Self {
        Self {
            typography: TypographyPrefs::default(),
            send_shortcut: SendShortcut::Enter,
            default_diff_mode: DiffMode::Unified,
            default_provider: None,
            default_full_access: false,
            auto_probe_limits: true,
            agents: HashMap::new(),
            network: NetworkConfig::default(),
        }
    }
}

impl AppPrefs {
    pub fn load(core: Option<&Core>) -> Self {
        let get = |k: &str| core.and_then(|c| c.get_kv(k));
        let font_size = get("ui.font_size")
            .and_then(|s| s.parse::<u16>().ok())
            .filter(|&v| (11..=16).contains(&v))
            .unwrap_or(13);
        let mono_font = get("ui.mono_font")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let mono_font_size = get("ui.mono_font_size")
            .and_then(|s| s.parse::<u16>().ok())
            .filter(|&v| (10..=15).contains(&v))
            .unwrap_or(12);
        let send_shortcut = SendShortcut::from_kv(get("ui.send_shortcut").as_deref());
        let default_diff_mode = match get("ui.diff_mode").as_deref() {
            Some("split") => DiffMode::Split,
            _ => DiffMode::Unified,
        };
        let default_provider = get("agent.default_provider")
            .as_deref()
            .and_then(ProviderKind::parse);
        let default_full_access = get("agent.default_full_access").as_deref() == Some("1");
        let auto_probe_limits = get("ui.auto_probe_limits").as_deref() != Some("0");

        let mut agents = HashMap::new();
        for kind in PROVIDERS {
            let p = kind.as_str();
            let bin_override = get(&format!("agent.{p}.bin")).unwrap_or_default();
            let default_model = get(&format!("agent.{p}.default_model"))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let default_effort = get(&format!("agent.{p}.default_effort"))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let hidden = get(&format!("agent.{p}.hidden")).as_deref() == Some("1");
            agents.insert(
                kind,
                AgentPrefs {
                    bin_override,
                    default_model,
                    default_effort,
                    hidden,
                },
            );
        }

        let network = core.map(|c| c.network_config()).unwrap_or_default();

        Self {
            typography: TypographyPrefs {
                font_size,
                mono_font,
                mono_font_size,
            },
            send_shortcut,
            default_diff_mode,
            default_provider,
            default_full_access,
            auto_probe_limits,
            agents,
            network,
        }
    }

    pub fn agent(&self, kind: ProviderKind) -> AgentPrefs {
        self.agents.get(&kind).cloned().unwrap_or_default()
    }

    pub fn binary_overrides(&self) -> HashMap<ProviderKind, String> {
        self.agents
            .iter()
            .filter_map(|(k, v)| {
                let t = v.bin_override.trim();
                (!t.is_empty()).then(|| (*k, t.to_string()))
            })
            .collect()
    }

    pub fn visible_providers(&self) -> Vec<ProviderKind> {
        let vis: Vec<ProviderKind> = PROVIDERS
            .iter()
            .copied()
            .filter(|k| !self.agents.get(k).is_some_and(|a| a.hidden))
            .collect();
        if vis.is_empty() {
            PROVIDERS.to_vec()
        } else {
            vis
        }
    }

    pub fn preferred_draft_provider(
        &self,
        binaries: &HashMap<ProviderKind, PathBuf>,
    ) -> ProviderKind {
        let visible = self.visible_providers();
        if let Some(pref) = self.default_provider {
            if visible.contains(&pref) {
                return pref;
            }
        }
        visible
            .iter()
            .copied()
            .find(|kind| is_binary_available(binaries, *kind))
            .or_else(|| visible.first().copied())
            .unwrap_or(ProviderKind::Codex)
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

pub fn format_age(lang: Lang, epoch_secs: Option<u64>) -> String {
    let Some(ts) = epoch_secs.filter(|&v| v > 0) else {
        return lang.t().settings_pricing_never.into();
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let diff = now.saturating_sub(ts);
    if diff < 60 {
        match lang {
            Lang::Zh => "刚刚".into(),
            Lang::En => "Just now".into(),
        }
    } else if diff < 3600 {
        let mins = diff / 60;
        match lang {
            Lang::Zh => format!("{mins} 分钟前"),
            Lang::En => format!("{mins}m ago"),
        }
    } else if diff < 86400 {
        let hours = diff / 3600;
        match lang {
            Lang::Zh => format!("{hours} 小时前"),
            Lang::En => format!("{hours}h ago"),
        }
    } else {
        let days = diff / 86400;
        match lang {
            Lang::Zh => format!("{days} 天前"),
            Lang::En => format!("{days}d ago"),
        }
    }
}

fn open_in_shell(path: &Path, is_dir: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let target = path.to_string_lossy().to_string();
        if is_dir {
            std::process::Command::new("explorer.exe")
                .arg(&target)
                .spawn()
                .map(|_| ())
                .map_err(|err| err.to_string())
        } else {
            std::process::Command::new("cmd")
                .args(["/C", "start", "", &target])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .map(|_| ())
                .map_err(|err| err.to_string())
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (path, is_dir);
        Err("unsupported platform".into())
    }
}

impl NiubiaShell {
    pub(crate) fn open_settings_view(
        &mut self,
        section: Option<SettingsSection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(sec) = section {
            self.settings_section = sec;
        }
        self.settings_open = true;
        self.usage_open = false;
        self.diff_open = false;
        self.refresh_settings_diagnostics(cx);
        self.sync_settings_agent_selects(window, cx);
        cx.notify();
    }

    pub(crate) fn toggle_settings_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_open {
            self.settings_open = false;
            cx.notify();
        } else {
            self.open_settings_view(None, window, cx);
        }
    }

    pub(crate) fn refresh_settings_diagnostics(&mut self, cx: &mut Context<Self>) {
        if let Some(core) = self.core.as_ref() {
            self.storage_stats = core.storage_stats();
            self.recent_launches = core.launches();
            self.pricing_status = core.pricing_status();
            self.pricing_overrides_count = core.pricing_overrides_count();
        }
        cx.notify();
    }

    pub(crate) fn sync_settings_inputs_lang(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let t = self.lang.t();
        self.proxy_input.update(cx, |state, cx| {
            state.set_placeholder(t.settings_proxy_url_placeholder, window, cx);
        });
        for (idx, kind) in PROVIDERS.iter().enumerate() {
            let ph = auto_detect_binary(*kind)
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| format!("{}.exe", kind.command_name()));
            self.settings_bin_inputs[idx].update(cx, |state, cx| {
                state.set_placeholder(ph, window, cx);
            });
        }
        self.sync_settings_agent_selects(window, cx);
    }

    pub(crate) fn sync_settings_agent_selects(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let default_label = self.lang.t().model_placeholder;
        self.syncing_settings_selects = true;
        for (idx, kind) in PROVIDERS.iter().enumerate() {
            let catalog = self.provider_catalog_for(*kind);
            let ap = self.prefs.agent(*kind);
            let sel_model = ap.default_model.as_deref();
            let model_items =
                build_model_select_items(*kind, default_label, &catalog, sel_model, self.dark_mode);
            let model_ix = sel_model
                .and_then(|sel| {
                    model_items
                        .iter()
                        .position(|item| item.value.as_ref().eq_ignore_ascii_case(sel))
                })
                .unwrap_or(0);
            self.settings_model_selects[idx].update(cx, |state, cx| {
                state.set_items(SearchableVec::new(model_items), window, cx);
                state.set_selected_index(Some(IndexPath::new(model_ix)), window, cx);
            });

            let (levels, default_lvl) = resolve_effort_for_model(&catalog, sel_model);
            let effort_items =
                build_effort_select_items(self.lang, &levels, default_lvl.as_deref());
            let effort_ix = ap
                .default_effort
                .as_deref()
                .and_then(|e| levels.iter().position(|l| l.eq_ignore_ascii_case(e)))
                .map(|i| i + 1)
                .unwrap_or(0);
            self.settings_effort_levels[idx] = levels;
            self.settings_effort_selects[idx].update(cx, |state, cx| {
                state.set_items(SearchableVec::new(effort_items), window, cx);
                state.set_selected_index(Some(IndexPath::new(effort_ix)), window, cx);
            });
        }
        self.syncing_settings_selects = false;
    }

    pub(crate) fn reapply_appearance(&self, window: &mut Window, cx: &mut Context<Self>) {
        let mode = if self.dark_mode {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        apply_theme_with_typography(mode, &self.prefs.typography, Some(window), cx);
    }

    pub(crate) fn set_theme_mode(
        &mut self,
        dark: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dark_mode == dark {
            return;
        }
        self.dark_mode = dark;
        self.reapply_appearance(window, cx);
        if let Some(core) = &self.core {
            core.set_kv("ui.theme", if dark { "dark" } else { "light" });
        }
        let active_prov = self
            .active_snap
            .as_ref()
            .and_then(|s| ProviderKind::parse(&s.provider))
            .unwrap_or(self.draft_provider);
        let cur_model = self
            .active_snap
            .as_ref()
            .map(|s| s.model.clone())
            .unwrap_or_else(|| self.draft_model.clone());
        self.rebuild_provider_select_items(window, cx);
        self.sync_model_select(active_prov, cur_model.as_deref(), window, cx);
        self.sync_settings_agent_selects(window, cx);
        cx.notify();
    }

    pub(crate) fn set_lang(&mut self, lang: Lang, window: &mut Window, cx: &mut Context<Self>) {
        if self.lang == lang {
            return;
        }
        self.toggle_lang(window, cx);
    }

    pub(crate) fn set_font_size(&mut self, size: u16, window: &mut Window, cx: &mut Context<Self>) {
        if self.prefs.typography.font_size == size {
            return;
        }
        self.prefs.typography.font_size = size;
        if let Some(core) = &self.core {
            core.set_kv("ui.font_size", &size.to_string());
        }
        self.reapply_appearance(window, cx);
        cx.notify();
    }

    pub(crate) fn set_mono_font(
        &mut self,
        font: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.prefs.typography.mono_font == font {
            return;
        }
        self.prefs.typography.mono_font = font.clone();
        if let Some(core) = &self.core {
            match font {
                Some(ref name) if !name.trim().is_empty() => core.set_kv("ui.mono_font", name),
                _ => core.delete_kv("ui.mono_font"),
            }
        }
        self.reapply_appearance(window, cx);
        cx.notify();
    }

    pub(crate) fn set_mono_font_size(
        &mut self,
        size: u16,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.prefs.typography.mono_font_size == size {
            return;
        }
        self.prefs.typography.mono_font_size = size;
        if let Some(core) = &self.core {
            core.set_kv("ui.mono_font_size", &size.to_string());
        }
        self.reapply_appearance(window, cx);
        cx.notify();
    }

    pub(crate) fn set_send_shortcut(&mut self, shortcut: SendShortcut, cx: &mut Context<Self>) {
        if self.prefs.send_shortcut == shortcut {
            return;
        }
        self.prefs.send_shortcut = shortcut;
        if let Some(core) = &self.core {
            core.set_kv("ui.send_shortcut", shortcut.as_kv());
        }
        self.composer_input.update(cx, |state, cx| {
            state.set_submit_on_enter(shortcut.submit_on_enter(), cx);
        });
        cx.notify();
    }

    pub(crate) fn set_default_diff_mode(&mut self, mode: DiffMode, cx: &mut Context<Self>) {
        self.prefs.default_diff_mode = mode;
        self.diff_mode = mode;
        if let Some(core) = &self.core {
            core.set_kv(
                "ui.diff_mode",
                match mode {
                    DiffMode::Split => "split",
                    _ => "unified",
                },
            );
        }
        cx.notify();
    }

    pub(crate) fn set_default_provider(
        &mut self,
        provider: Option<ProviderKind>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prefs.default_provider = provider;
        if let Some(core) = &self.core {
            match provider {
                Some(kind) => core.set_kv("agent.default_provider", kind.as_str()),
                None => core.delete_kv("agent.default_provider"),
            }
        }
        if self.selected_id.is_none() {
            let next = self.prefs.preferred_draft_provider(&self.binaries);
            self.apply_draft_provider(next, window, cx);
        }
        cx.notify();
    }

    pub(crate) fn set_default_full_access(&mut self, full: bool, cx: &mut Context<Self>) {
        self.prefs.default_full_access = full;
        if let Some(core) = &self.core {
            core.set_kv("agent.default_full_access", if full { "1" } else { "0" });
        }
        if self.selected_id.is_none() {
            self.draft_full_access = full;
        }
        cx.notify();
    }

    pub(crate) fn set_agent_hidden(
        &mut self,
        kind: ProviderKind,
        hidden: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if hidden {
            let currently_visible = self.prefs.visible_providers();
            if currently_visible.len() <= 1 && currently_visible.contains(&kind) {
                return;
            }
        }
        self.prefs.agents.entry(kind).or_default().hidden = hidden;
        if let Some(core) = &self.core {
            core.set_kv(
                &format!("agent.{}.hidden", kind.as_str()),
                if hidden { "1" } else { "0" },
            );
        }
        let visible = self.prefs.visible_providers();
        if self.selected_id.is_none() && !visible.contains(&self.draft_provider) {
            let fallback = self.prefs.preferred_draft_provider(&self.binaries);
            self.apply_draft_provider(fallback, window, cx);
        }
        self.rebuild_provider_select_items(window, cx);
        cx.notify();
    }

    pub(crate) fn apply_agent_bin_override(
        &mut self,
        kind: ProviderKind,
        raw: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let trimmed = raw.trim().to_string();
        let idx = provider_index(kind);
        self.prefs.agents.entry(kind).or_default().bin_override = trimmed.clone();
        self.settings_bin_inputs[idx].update(cx, |state, cx| {
            state.set_value(trimmed.clone(), window, cx);
        });
        if let Some(core) = &self.core {
            let key = format!("agent.{}.bin", kind.as_str());
            if trimmed.is_empty() {
                core.delete_kv(&key);
            } else {
                core.set_kv(&key, &trimmed);
            }
        }
        let binaries = resolve_binaries_with_overrides(&self.prefs.binary_overrides());
        self.binaries = binaries.clone();
        if let Some(core) = &self.core {
            core.set_binaries(binaries);
        }
        self.rebuild_provider_select_items(window, cx);
        self.notify_toast(NotificationType::Info, Notice::BinaryUpdated, window, cx);
    }

    pub(crate) fn browse_agent_binary(
        &mut self,
        kind: ProviderKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prompt = SharedString::from(self.lang.t().settings_choose_binary);
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(prompt),
        });
        let win_handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = receiver.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let path_str = path.to_string_lossy().to_string();
            let _ = cx.update_window(win_handle, |_, window, cx| {
                let _ = this.update(cx, |shell, cx| {
                    shell.apply_agent_bin_override(kind, path_str, window, cx);
                });
            });
        })
        .detach();
    }

    pub(crate) fn set_agent_default_model(
        &mut self,
        kind: ProviderKind,
        model: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let clean = model
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let catalog = self.provider_catalog_for(kind);
        let (levels, _) = resolve_effort_for_model(&catalog, clean.as_deref());
        {
            let entry = self.prefs.agents.entry(kind).or_default();
            entry.default_model = clean.clone();
            if let Some(ref eff) = entry.default_effort {
                if !levels.iter().any(|l| l.eq_ignore_ascii_case(eff)) {
                    entry.default_effort = None;
                }
            }
        }
        if let Some(core) = &self.core {
            let mk = format!("agent.{}.default_model", kind.as_str());
            match clean.as_deref() {
                Some(m) => core.set_kv(&mk, m),
                None => core.delete_kv(&mk),
            }
            let ek = format!("agent.{}.default_effort", kind.as_str());
            match self.prefs.agent(kind).default_effort.as_deref() {
                Some(e) => core.set_kv(&ek, e),
                None => core.delete_kv(&ek),
            }
        }
        if self.selected_id.is_none() && self.draft_provider == kind {
            self.draft_model = clean.clone();
            let eff = self.prefs.agent(kind).default_effort;
            self.sync_model_select(kind, clean.as_deref(), window, cx);
            self.draft_effort =
                self.sync_effort_select(clean.as_deref(), eff.as_deref(), window, cx);
        }
        self.sync_settings_agent_selects(window, cx);
        cx.notify();
    }

    pub(crate) fn set_agent_default_effort(
        &mut self,
        kind: ProviderKind,
        effort: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let clean = effort
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        self.prefs.agents.entry(kind).or_default().default_effort = clean.clone();
        if let Some(core) = &self.core {
            let ek = format!("agent.{}.default_effort", kind.as_str());
            match clean.as_deref() {
                Some(e) => core.set_kv(&ek, e),
                None => core.delete_kv(&ek),
            }
        }
        if self.selected_id.is_none() && self.draft_provider == kind {
            let draft_model = self.draft_model.clone();
            self.draft_effort =
                self.sync_effort_select(draft_model.as_deref(), clean.as_deref(), window, cx);
        }
        cx.notify();
    }

    pub(crate) fn refresh_all_model_catalogs(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(core) = &self.core {
            core.refresh_model_catalogs();
        }
        self.notify_toast(NotificationType::Info, Notice::ModelsRefreshed, window, cx);
    }

    pub(crate) fn set_proxy_mode(
        &mut self,
        mode: ProxyMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.prefs.network.mode == mode {
            return;
        }
        self.prefs.network.mode = mode;
        self.prefs.network.custom_proxy = self.proxy_input.read(cx).value().trim().to_string();
        if let Some(core) = &self.core {
            core.set_network_config(self.prefs.network.clone());
        }
        self.connectivity_state = ConnectivityState::Idle;
        self.notify_toast(NotificationType::Info, Notice::ProxySaved, window, cx);
    }

    pub(crate) fn save_custom_proxy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.proxy_input.read(cx).value().trim().to_string();
        self.prefs.network.custom_proxy = raw;
        if let Some(core) = &self.core {
            core.set_network_config(self.prefs.network.clone());
        }
        self.connectivity_state = ConnectivityState::Idle;
        self.notify_toast(NotificationType::Info, Notice::ProxySaved, window, cx);
    }

    pub(crate) fn set_inject_cli_proxy(
        &mut self,
        inject: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prefs.network.inject_cli_proxy = inject;
        if let Some(core) = &self.core {
            core.set_network_config(self.prefs.network.clone());
        }
        self.notify_toast(NotificationType::Info, Notice::ProxySaved, window, cx);
    }

    pub(crate) fn run_connectivity_test(&mut self, cx: &mut Context<Self>) {
        if matches!(self.connectivity_state, ConnectivityState::Testing) {
            return;
        }
        self.connectivity_state = ConnectivityState::Testing;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { niubia_core::test_network_connectivity() })
                .await;
            let _ = this.update(cx, |shell, cx| {
                shell.connectivity_state = match result {
                    Ok(route) => ConnectivityState::Ok(route),
                    Err(code) => ConnectivityState::Err(code),
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn sync_pricing_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(core) = &self.core {
            core.refresh_pricing();
            self.pricing_status = core.pricing_status();
        }
        self.notify_toast(NotificationType::Info, Notice::PricingRefreshed, window, cx);
    }

    pub(crate) fn open_pricing_overrides_file(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(core) = &self.core else {
            return;
        };
        let res = core
            .ensure_pricing_overrides_file()
            .and_then(|path| open_in_shell(&path, false));
        if let Err(err) = res {
            self.notify_toast(
                NotificationType::Warning,
                Notice::OpenPathFailed(err),
                window,
                cx,
            );
        }
    }

    pub(crate) fn reload_pricing_overrides(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = &self.core else {
            return;
        };
        let count = core.reload_pricing_overrides();
        self.pricing_overrides_count = count;
        self.provider_usages = core.provider_usage_summaries_for(self.usage_period);
        self.period_thread_usages = core.period_thread_usages(self.usage_period);
        self.notify_toast(
            NotificationType::Info,
            Notice::OverridesReloaded(count),
            window,
            cx,
        );
    }

    pub(crate) fn set_auto_probe_limits(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.prefs.auto_probe_limits = enabled;
        if let Some(core) = &self.core {
            core.set_kv("ui.auto_probe_limits", if enabled { "1" } else { "0" });
        }
        cx.notify();
    }

    pub(crate) fn open_data_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = &self.core else {
            return;
        };
        if let Err(err) = open_in_shell(core.home(), true) {
            self.notify_toast(
                NotificationType::Warning,
                Notice::OpenPathFailed(err),
                window,
                cx,
            );
        }
    }

    pub(crate) fn open_io_log_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = &self.core else {
            return;
        };
        let log_path = core.io_log();
        if !log_path.exists() {
            let _ = std::fs::write(&log_path, "");
        }
        if let Err(err) = open_in_shell(&log_path, false) {
            self.notify_toast(
                NotificationType::Warning,
                Notice::OpenPathFailed(err),
                window,
                cx,
            );
        }
    }

    pub(crate) fn prune_orphan_worktrees(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = &self.core else {
            return;
        };
        let (count, freed) = core.prune_orphan_worktrees();
        self.storage_stats = core.storage_stats();
        if count == 0 {
            self.notify_toast(
                NotificationType::Info,
                Notice::NoOrphanWorktrees,
                window,
                cx,
            );
        } else {
            self.notify_toast(
                NotificationType::Success,
                Notice::WorktreesPruned(count, format_bytes(freed)),
                window,
                cx,
            );
        }
    }

    pub(crate) fn clear_local_caches(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = &self.core else {
            return;
        };
        core.clear_caches();
        self.pricing_status = core.pricing_status();
        self.storage_stats = core.storage_stats();
        self.pending_models_refresh = true;
        self.sync_settings_agent_selects(window, cx);
        self.notify_toast(NotificationType::Info, Notice::CachesCleared, window, cx);
    }

    pub(crate) fn render_settings_view(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.lang.t();
        let p = self.palette();
        let mono = cx.theme().mono_font_family.clone();

        let nav_items: [(SettingsSection, AssetIcon, &'static str); 5] = [
            (
                SettingsSection::General,
                AssetIcon::SlidersHorizontal,
                t.settings_nav_general,
            ),
            (
                SettingsSection::Agents,
                AssetIcon::Bot,
                t.settings_nav_agents,
            ),
            (
                SettingsSection::Network,
                AssetIcon::Globe,
                t.settings_nav_network,
            ),
            (
                SettingsSection::Pricing,
                AssetIcon::Coins,
                t.settings_nav_pricing,
            ),
            (
                SettingsSection::Storage,
                AssetIcon::HardDrive,
                t.settings_nav_storage,
            ),
        ];

        div()
            .relative()
            .flex()
            .flex_row()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(p.canvas)
            .overflow_hidden()
            .child(self.render_top_glow(p))
            .child(
                v_flex()
                    .w(px(208.))
                    .h_full()
                    .flex_shrink_0()
                    .bg(p.sidebar.opacity(0.62))
                    .border_r_1()
                    .border_color(p.border_subtle)
                    .justify_between()
                    .child(
                        v_flex()
                            .p_3()
                            .gap_1()
                            .child(
                                v_flex()
                                    .px_2()
                                    .pt_1()
                                    .pb_2p5()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_size(px(14.))
                                            .font_semibold()
                                            .text_color(p.text_primary)
                                            .child(t.settings_title),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(p.text_muted)
                                            .child(t.settings_subtitle),
                                    ),
                            )
                            .children(nav_items.into_iter().map(|(sec, icon, label)| {
                                let active = self.settings_section == sec;
                                h_flex()
                                    .id(SharedString::from(format!("settings-nav-{sec:?}")))
                                    .relative()
                                    .h(px(33.))
                                    .px_2p5()
                                    .rounded(RADIUS_MD)
                                    .gap_2()
                                    .items_center()
                                    .cursor_pointer()
                                    .bg(if active {
                                        p.surface
                                    } else {
                                        p.canvas.opacity(0.)
                                    })
                                    .when(active, |el| el.border_1().border_color(p.border_subtle))
                                    .text_size(px(12.))
                                    .font_medium()
                                    .text_color(if active {
                                        p.text_primary
                                    } else {
                                        p.text_secondary
                                    })
                                    .hover(|s| {
                                        s.bg(p.surface_hover.opacity(0.75))
                                            .text_color(p.text_primary)
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.settings_section = sec;
                                        if matches!(
                                            sec,
                                            SettingsSection::Storage | SettingsSection::Pricing
                                        ) {
                                            this.refresh_settings_diagnostics(cx);
                                        }
                                        if matches!(sec, SettingsSection::Agents) {
                                            this.sync_settings_agent_selects(window, cx);
                                        }
                                        cx.notify();
                                    }))
                                    .when(active, |el| {
                                        el.child(
                                            div()
                                                .absolute()
                                                .left(px(3.))
                                                .top(px(7.))
                                                .bottom(px(7.))
                                                .w(px(2.5))
                                                .rounded_full()
                                                .bg(p.accent_brand),
                                        )
                                    })
                                    .child(Icon::new(icon).ml_1().size(px(14.)).text_color(
                                        if active { p.accent_brand } else { p.text_muted },
                                    ))
                                    .child(label)
                            })),
                    )
                    .child(
                        v_flex()
                            .px_3p5()
                            .py_2p5()
                            .gap_1()
                            .border_t_1()
                            .border_color(p.border_subtle)
                            .child(
                                h_flex()
                                    .items_center()
                                    .justify_between()
                                    .text_size(px(10.5))
                                    .text_color(p.text_muted)
                                    .child(t.zero_telemetry)
                                    .child(
                                        div()
                                            .px_1p5()
                                            .py(px(1.))
                                            .rounded(RADIUS_XS)
                                            .bg(p.surface)
                                            .border_1()
                                            .border_color(p.border_subtle)
                                            .font_family(mono)
                                            .text_size(px(9.5))
                                            .child("Ctrl+,"),
                                    ),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .id("settings-scroll")
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .px(px(32.))
                    .py(px(26.))
                    .child(
                        v_flex()
                            .w_full()
                            .max_w(px(760.))
                            .mx_auto()
                            .gap(px(16.))
                            .child(match self.settings_section {
                                SettingsSection::General => {
                                    self.render_settings_general(cx).into_any_element()
                                }
                                SettingsSection::Agents => {
                                    self.render_settings_agents(window, cx).into_any_element()
                                }
                                SettingsSection::Network => {
                                    self.render_settings_network(cx).into_any_element()
                                }
                                SettingsSection::Pricing => {
                                    self.render_settings_pricing(cx).into_any_element()
                                }
                                SettingsSection::Storage => {
                                    self.render_settings_storage(cx).into_any_element()
                                }
                            }),
                    ),
            )
    }

    fn render_settings_general(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.lang.t();
        let p = self.palette();
        let mono = cx.theme().mono_font_family.clone();
        let installed_monos = available_mono_fonts(cx);

        v_flex()
            .w_full()
            .gap(px(16.))
            .child(section_header(p, t.settings_nav_general, t.settings_general_desc))
            .child(
                settings_card(p, t.settings_card_appearance)
                    .child(settings_row(
                        p,
                        t.settings_lang_label,
                        t.settings_lang_desc,
                        h_flex()
                            .gap_1()
                            .child(seg_btn(
                                "set-lang-zh",
                                "中文",
                                self.lang == Lang::Zh,
                                p,
                                cx.listener(|this, _, window, cx| {
                                    this.set_lang(Lang::Zh, window, cx)
                                }),
                            ))
                            .child(seg_btn(
                                "set-lang-en",
                                "English",
                                self.lang == Lang::En,
                                p,
                                cx.listener(|this, _, window, cx| {
                                    this.set_lang(Lang::En, window, cx)
                                }),
                            )),
                    ))
                    .child(row_divider(p))
                    .child(settings_row(
                        p,
                        t.settings_theme_label,
                        t.settings_theme_desc,
                        h_flex()
                            .gap_1()
                            .child(seg_btn(
                                "set-theme-dark",
                                t.settings_theme_dark,
                                self.dark_mode,
                                p,
                                cx.listener(|this, _, window, cx| {
                                    this.set_theme_mode(true, window, cx)
                                }),
                            ))
                            .child(seg_btn(
                                "set-theme-light",
                                t.settings_theme_light,
                                !self.dark_mode,
                                p,
                                cx.listener(|this, _, window, cx| {
                                    this.set_theme_mode(false, window, cx)
                                }),
                            )),
                    ))
                    .child(row_divider(p))
                    .child(settings_row(
                        p,
                        t.settings_font_size_label,
                        t.settings_font_size_desc,
                        h_flex().gap_1().children([12u16, 13, 14].into_iter().map(|sz| {
                            seg_btn(
                                SharedString::from(format!("set-fs-{sz}")),
                                SharedString::from(format!("{sz}px")),
                                self.prefs.typography.font_size == sz,
                                p,
                                cx.listener(move |this, _, window, cx| {
                                    this.set_font_size(sz, window, cx)
                                }),
                            )
                        })),
                    ))
                    .child(row_divider(p))
                    .child(
                        v_flex()
                            .gap_2()
                            .child(settings_row(
                                p,
                                t.settings_mono_font_label,
                                t.settings_mono_font_desc,
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .mr_1()
                                            .text_size(px(11.))
                                            .text_color(p.text_muted)
                                            .child(t.settings_mono_size_label),
                                    )
                                    .children([11u16, 12, 13].into_iter().map(|sz| {
                                    seg_btn(
                                        SharedString::from(format!("set-mfs-{sz}")),
                                        SharedString::from(format!("{sz}px")),
                                        self.prefs.typography.mono_font_size == sz,
                                        p,
                                        cx.listener(move |this, _, window, cx| {
                                            this.set_mono_font_size(sz, window, cx)
                                        }),
                                    )
                                })),
                            ))
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .gap_1()
                                    .child(seg_btn(
                                        "set-mono-auto",
                                        t.settings_auto,
                                        self.prefs.typography.mono_font.is_none(),
                                        p,
                                        cx.listener(|this, _, window, cx| {
                                            this.set_mono_font(None, window, cx)
                                        }),
                                    ))
                                    .children(installed_monos.into_iter().take(6).map(|name| {
                                        let active = self
                                            .prefs
                                            .typography
                                            .mono_font
                                            .as_deref()
                                            .is_some_and(|v| v.eq_ignore_ascii_case(&name));
                                        let chosen = name.clone();
                                        seg_btn(
                                            SharedString::from(format!("set-mono-{name}")),
                                            SharedString::from(name),
                                            active,
                                            p,
                                            cx.listener(move |this, _, window, cx| {
                                                this.set_mono_font(Some(chosen.clone()), window, cx)
                                            }),
                                        )
                                    })),
                            )
                            .child(
                                div()
                                    .px_3()
                                    .py_2()
                                    .rounded(RADIUS_MD)
                                    .bg(p.surface_recessed)
                                    .border_1()
                                    .border_color(p.border_subtle)
                                    .font_family(mono.clone())
                                    .text_size(px(self.prefs.typography.mono_font_size as f32))
                                    .text_color(p.text_secondary)
                                    .child("fn main() -> Result<(), Error> { println!(\"Niubia 0123456789\"); Ok(()) }"),
                            ),
                    ),
            )
            .child(
                settings_card(p, t.settings_card_workflow)
                    .child(settings_row(
                        p,
                        t.settings_send_key_label,
                        t.settings_send_key_desc,
                        h_flex()
                            .gap_1()
                            .child(seg_btn(
                                "set-send-enter",
                                t.settings_send_enter,
                                self.prefs.send_shortcut == SendShortcut::Enter,
                                p,
                                cx.listener(|this, _, _, cx| {
                                    this.set_send_shortcut(SendShortcut::Enter, cx)
                                }),
                            ))
                            .child(seg_btn(
                                "set-send-ctrl-enter",
                                t.settings_send_ctrl_enter,
                                self.prefs.send_shortcut == SendShortcut::CtrlEnter,
                                p,
                                cx.listener(|this, _, _, cx| {
                                    this.set_send_shortcut(SendShortcut::CtrlEnter, cx)
                                }),
                            )),
                    ))
                    .child(row_divider(p))
                    .child(settings_row(
                        p,
                        t.settings_diff_mode_label,
                        t.settings_diff_mode_desc,
                        h_flex()
                            .gap_1()
                            .child(seg_btn(
                                "set-diff-unified",
                                t.unified,
                                self.prefs.default_diff_mode == DiffMode::Unified,
                                p,
                                cx.listener(|this, _, _, cx| {
                                    this.set_default_diff_mode(DiffMode::Unified, cx)
                                }),
                            ))
                            .child(seg_btn(
                                "set-diff-split",
                                t.split,
                                self.prefs.default_diff_mode == DiffMode::Split,
                                p,
                                cx.listener(|this, _, _, cx| {
                                    this.set_default_diff_mode(DiffMode::Split, cx)
                                }),
                            )),
                    ))
                    .child(row_divider(p))
                    .child(
                        v_flex()
                            .gap_2()
                            .child(settings_row(
                                p,
                                t.settings_workspace_label,
                                t.settings_workspace_desc,
                                Button::new("settings-browse-workspace")
                                    .secondary()
                                    .small()
                                    .h(px(26.))
                                    .px_2p5()
                                    .icon(AssetIcon::FolderGit)
                                    .label(t.switch_repo)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.browse_workspace(window, cx);
                                    })),
                            ))
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .px_3()
                                    .py_2()
                                    .rounded(RADIUS_MD)
                                    .bg(p.surface_recessed)
                                    .border_1()
                                    .border_color(p.border_subtle)
                                    .child(
                                        div()
                                            .size(px(6.))
                                            .rounded_full()
                                            .flex_shrink_0()
                                            .bg(if self.workspace_is_git {
                                                p.success
                                            } else {
                                                p.warning
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .font_family(mono)
                                            .text_size(px(11.5))
                                            .text_color(p.text_secondary)
                                            .child(self.workspace.clone()),
                                    ),
                            ),
                    ),
            )
    }

    fn render_settings_agents(&self, _window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.lang.t();
        let p = self.palette();
        let mono = cx.theme().mono_font_family.clone();
        let visible_count = self.prefs.visible_providers().len();

        v_flex()
            .w_full()
            .gap(px(16.))
            .child(
                h_flex()
                    .w_full()
                    .items_end()
                    .justify_between()
                    .gap_3()
                    .child(section_header(
                        p,
                        t.settings_nav_agents,
                        t.settings_agents_desc,
                    ))
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .gap_1p5()
                            .child(
                                Button::new("settings-rescan-path")
                                    .secondary()
                                    .small()
                                    .h(px(26.))
                                    .px_2p5()
                                    .icon(AssetIcon::RefreshCw)
                                    .label(t.rescan_path)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.rescan_binaries(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("settings-refresh-models")
                                    .secondary()
                                    .small()
                                    .h(px(26.))
                                    .px_2p5()
                                    .icon(AssetIcon::Sparkles)
                                    .label(t.settings_refresh_models)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.refresh_all_model_catalogs(window, cx);
                                    })),
                            ),
                    ),
            )
            .child(
                settings_card(p, t.settings_card_new_thread)
                    .child(
                        v_flex()
                            .gap_2()
                            .child(
                                v_flex()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_medium()
                                            .text_color(p.text_primary)
                                            .child(t.settings_default_agent_label),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(p.text_muted)
                                            .child(t.settings_default_agent_desc),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .gap_1()
                                    .child(seg_btn(
                                        "set-def-prov-auto",
                                        t.settings_auto,
                                        self.prefs.default_provider.is_none(),
                                        p,
                                        cx.listener(|this, _, window, cx| {
                                            this.set_default_provider(None, window, cx)
                                        }),
                                    ))
                                    .children(PROVIDERS.into_iter().map(|kind| {
                                        let ready = is_binary_available(&self.binaries, kind);
                                        seg_btn_with_icon(
                                            SharedString::from(format!(
                                                "set-def-prov-{}",
                                                kind.as_str()
                                            )),
                                            provider_icon(kind, px(12.5), p.is_dark, ready),
                                            provider_display_name(kind),
                                            self.prefs.default_provider == Some(kind),
                                            p,
                                            cx.listener(move |this, _, window, cx| {
                                                this.set_default_provider(Some(kind), window, cx)
                                            }),
                                        )
                                    })),
                            ),
                    )
                    .child(row_divider(p))
                    .child(settings_row(
                        p,
                        t.settings_default_access_label,
                        t.settings_default_access_desc,
                        h_flex()
                            .gap_1()
                            .child(seg_btn(
                                "set-def-access-std",
                                t.standard_access,
                                !self.prefs.default_full_access,
                                p,
                                cx.listener(|this, _, _, cx| {
                                    this.set_default_full_access(false, cx)
                                }),
                            ))
                            .child(seg_btn(
                                "set-def-access-full",
                                t.full_access,
                                self.prefs.default_full_access,
                                p,
                                cx.listener(|this, _, _, cx| {
                                    this.set_default_full_access(true, cx)
                                }),
                            )),
                    )),
            )
            .children(PROVIDERS.into_iter().enumerate().map(|(idx, kind)| {
                let ready = is_binary_available(&self.binaries, kind);
                let ap = self.prefs.agent(kind);
                let has_override = !ap.bin_override.trim().is_empty();
                let catalog_count = self.provider_catalog_for(kind).len();
                let updated_at = self
                    .core
                    .as_ref()
                    .and_then(|c| c.provider_model_catalog_updated_at(kind));
                let can_hide = ap.hidden || visible_count > 1;
                let has_effort = !self.settings_effort_levels[idx].is_empty();

                v_flex()
                    .w_full()
                    .p_4()
                    .gap_2p5()
                    .rounded(RADIUS_LG)
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.border_subtle)
                    .shadow(p.card_shadow())
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(provider_icon(kind, px(16.), p.is_dark, ready))
                                    .child(
                                        div()
                                            .text_size(px(13.))
                                            .font_semibold()
                                            .text_color(p.text_primary)
                                            .child(provider_display_name(kind)),
                                    )
                                    .child(
                                        div()
                                            .px_1p5()
                                            .py(px(1.))
                                            .rounded(RADIUS_SM)
                                            .bg(if ready {
                                                p.success.opacity(0.12)
                                            } else {
                                                p.surface_recessed
                                            })
                                            .text_size(px(10.5))
                                            .text_color(if ready {
                                                p.success
                                            } else {
                                                p.text_muted
                                            })
                                            .child(if ready {
                                                t.ready_short
                                            } else {
                                                t.missing_short
                                            }),
                                    )
                                    .when(ap.hidden, |el| {
                                        el.child(
                                            div()
                                                .px_1p5()
                                                .py(px(1.))
                                                .rounded(RADIUS_SM)
                                                .bg(p.warning.opacity(0.12))
                                                .text_size(px(10.5))
                                                .text_color(p.warning)
                                                .child(t.settings_agent_hidden_badge),
                                        )
                                    })
                                    .child(
                                        div()
                                            .font_family(mono.clone())
                                            .text_size(px(10.5))
                                            .text_color(p.text_muted)
                                            .child(match updated_at {
                                                Some(ts) => format!(
                                                    "{catalog_count} {} · {}",
                                                    t.settings_models_count_unit,
                                                    format_age(self.lang, Some(ts))
                                                ),
                                                None => format!(
                                                    "{catalog_count} {}",
                                                    t.settings_models_count_unit
                                                ),
                                            }),
                                    ),
                            )
                            .child(
                                h_flex().items_center().gap_2().child(
                                    Switch::new(SharedString::from(format!(
                                        "set-agent-vis-{}",
                                        kind.as_str()
                                    )))
                                    .small()
                                    .checked(!ap.hidden)
                                    .disabled(!can_hide)
                                    .label(t.settings_agent_visible_label)
                                    .on_click(cx.listener(
                                        move |this, checked: &bool, window, cx| {
                                            this.set_agent_hidden(kind, !*checked, window, cx);
                                        },
                                    )),
                                ),
                            ),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .w(px(64.))
                                    .flex_shrink_0()
                                    .text_size(px(11.5))
                                    .text_color(p.text_muted)
                                    .child(t.settings_cli_path_label),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(Input::new(&self.settings_bin_inputs[idx]).small()),
                            )
                            .child(
                                Button::new(SharedString::from(format!(
                                    "set-bin-browse-{}",
                                    kind.as_str()
                                )))
                                .secondary()
                                .small()
                                .h(px(26.))
                                .px_2()
                                .label(t.settings_cli_browse)
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.browse_agent_binary(kind, window, cx);
                                    },
                                )),
                            )
                            .child(
                                Button::new(SharedString::from(format!(
                                    "set-bin-apply-{}",
                                    kind.as_str()
                                )))
                                .primary()
                                .small()
                                .h(px(26.))
                                .px_2()
                                .label(t.settings_apply)
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        let val = this.settings_bin_inputs[idx]
                                            .read(cx)
                                            .value()
                                            .to_string();
                                        this.apply_agent_bin_override(kind, val, window, cx);
                                    },
                                )),
                            )
                            .when(has_override, |el| {
                                el.child(
                                    Button::new(SharedString::from(format!(
                                        "set-bin-reset-{}",
                                        kind.as_str()
                                    )))
                                    .ghost()
                                    .small()
                                    .h(px(26.))
                                    .px_2()
                                    .label(t.settings_reset)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.apply_agent_bin_override(
                                            kind,
                                            String::new(),
                                            window,
                                            cx,
                                        );
                                    })),
                                )
                            }),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap_3()
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .w(px(64.))
                                            .flex_shrink_0()
                                            .text_size(px(11.5))
                                            .text_color(p.text_muted)
                                            .child(t.settings_default_model_label),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .rounded(RADIUS_MD)
                                            .overflow_hidden()
                                            .bg(p.surface_recessed)
                                            .border_1()
                                            .border_color(p.border_subtle)
                                            .hover(|s| {
                                                s.bg(p.surface_hover.opacity(0.9))
                                                    .border_color(p.border_strong)
                                            })
                                            .child(
                                                Select::new(&self.settings_model_selects[idx])
                                                    .id(SharedString::from(format!(
                                                        "set-model-{}",
                                                        kind.as_str()
                                                    )))
                                                    .with_size(Size::Size(px(14.)))
                                                    .menu_width(px(276.))
                                                    .placeholder(t.model_placeholder)
                                                    .search_placeholder(t.model_search_placeholder)
                                                    .highlight_matches(true)
                                                    .icon(Icon::new(AssetIcon::ChevronDown))
                                                    .h(px(26.))
                                                    .appearance(false),
                                            ),
                                    ),
                            )
                            .when(has_effort, |el| {
                                el.child(
                                    h_flex()
                                        .w(px(244.))
                                        .flex_shrink_0()
                                        .items_center()
                                        .gap_1p5()
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .text_size(px(11.5))
                                                .text_color(p.text_muted)
                                                .child(t.settings_default_effort_label),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .rounded(RADIUS_MD)
                                                .overflow_hidden()
                                                .bg(p.surface_recessed)
                                                .border_1()
                                                .border_color(p.border_subtle)
                                                .hover(|s| {
                                                    s.bg(p.surface_hover.opacity(0.9))
                                                        .border_color(p.border_strong)
                                                })
                                                .child(
                                                    Select::new(&self.settings_effort_selects[idx])
                                                        .id(SharedString::from(format!(
                                                            "set-effort-{}",
                                                            kind.as_str()
                                                        )))
                                                        .with_size(Size::Size(px(14.)))
                                                        .menu_width(px(188.))
                                                        .icon(Icon::new(AssetIcon::ChevronDown))
                                                        .h(px(26.))
                                                        .appearance(false),
                                                ),
                                        ),
                                )
                            }),
                    )
            }))
    }

    fn render_settings_network(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.lang.t();
        let p = self.palette();
        let mono = cx.theme().mono_font_family.clone();
        let mode = self.prefs.network.mode;
        let mode_desc = match mode {
            ProxyMode::Auto => t.settings_proxy_auto_desc,
            ProxyMode::Custom => t.settings_proxy_custom_desc,
            ProxyMode::Direct => t.settings_proxy_direct_desc,
            ProxyMode::Offline => t.settings_proxy_offline_desc,
        };
        let is_testing = matches!(self.connectivity_state, ConnectivityState::Testing);

        v_flex()
            .w_full()
            .gap(px(16.))
            .child(section_header(
                p,
                t.settings_nav_network,
                t.settings_network_desc,
            ))
            .child(
                settings_card(p, t.settings_card_proxy)
                    .child(
                        v_flex()
                            .gap_2()
                            .child(settings_row(
                                p,
                                t.settings_proxy_mode_label,
                                mode_desc,
                                h_flex()
                                    .gap_1()
                                    .child(seg_btn(
                                        "set-proxy-auto",
                                        t.settings_proxy_auto,
                                        mode == ProxyMode::Auto,
                                        p,
                                        cx.listener(|this, _, window, cx| {
                                            this.set_proxy_mode(ProxyMode::Auto, window, cx)
                                        }),
                                    ))
                                    .child(seg_btn(
                                        "set-proxy-custom",
                                        t.settings_proxy_custom,
                                        mode == ProxyMode::Custom,
                                        p,
                                        cx.listener(|this, _, window, cx| {
                                            this.set_proxy_mode(ProxyMode::Custom, window, cx)
                                        }),
                                    ))
                                    .child(seg_btn(
                                        "set-proxy-direct",
                                        t.settings_proxy_direct,
                                        mode == ProxyMode::Direct,
                                        p,
                                        cx.listener(|this, _, window, cx| {
                                            this.set_proxy_mode(ProxyMode::Direct, window, cx)
                                        }),
                                    ))
                                    .child(seg_btn(
                                        "set-proxy-offline",
                                        t.settings_proxy_offline,
                                        mode == ProxyMode::Offline,
                                        p,
                                        cx.listener(|this, _, window, cx| {
                                            this.set_proxy_mode(ProxyMode::Offline, window, cx)
                                        }),
                                    )),
                            ))
                            .when(mode == ProxyMode::Custom, |el| {
                                el.child(
                                    h_flex()
                                        .w_full()
                                        .items_center()
                                        .gap_2()
                                        .pt_1()
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .text_size(px(11.5))
                                                .text_color(p.text_muted)
                                                .child(t.settings_proxy_url_label),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .child(Input::new(&self.proxy_input).small()),
                                        )
                                        .child(
                                            Button::new("set-proxy-save")
                                                .primary()
                                                .small()
                                                .h(px(26.))
                                                .px_3()
                                                .label(t.settings_save)
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.save_custom_proxy(window, cx);
                                                })),
                                        ),
                                )
                            }),
                    )
                    .child(row_divider(p))
                    .child(settings_row(
                        p,
                        t.settings_inject_proxy_label,
                        t.settings_inject_proxy_desc,
                        Switch::new("set-inject-cli-proxy")
                            .small()
                            .checked(self.prefs.network.inject_cli_proxy)
                            .disabled(matches!(mode, ProxyMode::Direct | ProxyMode::Offline))
                            .on_click(cx.listener(|this, checked: &bool, window, cx| {
                                this.set_inject_cli_proxy(*checked, window, cx);
                            })),
                    )),
            )
            .child(
                settings_card(p, t.settings_card_connectivity).child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            Button::new("set-test-connectivity")
                                .secondary()
                                .small()
                                .h(px(28.))
                                .px_3()
                                .disabled(is_testing)
                                .icon(if mode == ProxyMode::Offline {
                                    AssetIcon::WifiOff
                                } else {
                                    AssetIcon::Wifi
                                })
                                .label(if is_testing {
                                    t.settings_testing_connectivity
                                } else {
                                    t.settings_test_connectivity
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.run_connectivity_test(cx);
                                })),
                        )
                        .child(match &self.connectivity_state {
                            ConnectivityState::Idle => div().into_any_element(),
                            ConnectivityState::Testing => div()
                                .text_size(px(11.5))
                                .text_color(p.text_muted)
                                .child(t.settings_testing_connectivity)
                                .into_any_element(),
                            ConnectivityState::Ok(route) => h_flex()
                                .items_center()
                                .gap_1p5()
                                .px_2p5()
                                .py_1()
                                .rounded(RADIUS_MD)
                                .bg(p.success.opacity(0.12))
                                .border_1()
                                .border_color(p.success.opacity(0.3))
                                .text_size(px(11.5))
                                .text_color(p.success)
                                .child(Icon::new(AssetIcon::Check).size(px(12.)))
                                .child(format!("{} ·", t.settings_conn_ok))
                                .child(div().font_family(mono).child(route.clone()))
                                .into_any_element(),
                            ConnectivityState::Err(code) => {
                                let msg = if code == "offline" {
                                    t.settings_conn_offline
                                } else {
                                    t.settings_conn_fail
                                };
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .px_2p5()
                                    .py_1()
                                    .rounded(RADIUS_MD)
                                    .bg(p.warning.opacity(0.12))
                                    .border_1()
                                    .border_color(p.warning.opacity(0.3))
                                    .text_size(px(11.5))
                                    .text_color(p.warning)
                                    .child(msg)
                                    .into_any_element()
                            }
                        }),
                ),
            )
    }

    fn render_settings_pricing(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.lang.t();
        let p = self.palette();
        let mono = cx.theme().mono_font_family.clone();
        let overrides_path = self
            .core
            .as_ref()
            .map(|c| c.pricing_overrides_path().display().to_string())
            .unwrap_or_default();
        let source_label = if self.pricing_status.source.is_empty() {
            "—".to_string()
        } else {
            self.pricing_status.source.clone()
        };

        v_flex()
            .w_full()
            .gap(px(16.))
            .child(section_header(
                p,
                t.settings_nav_pricing,
                t.settings_pricing_desc,
            ))
            .child(
                settings_card(p, t.settings_card_dynamic_pricing)
                    .child(
                        h_flex()
                            .w_full()
                            .gap_2p5()
                            .child(stat_tile(
                                p,
                                &mono,
                                t.settings_pricing_models,
                                format!("{}", self.pricing_status.model_count),
                            ))
                            .child(stat_tile(p, &mono, t.settings_pricing_source, source_label))
                            .child(stat_tile(
                                p,
                                &mono,
                                t.settings_pricing_updated,
                                format_age(self.lang, self.pricing_status.fetched_at),
                            )),
                    )
                    .child(
                        h_flex().w_full().justify_end().child(
                            Button::new("set-pricing-sync")
                                .primary()
                                .small()
                                .h(px(28.))
                                .px_3()
                                .icon(AssetIcon::RefreshCw)
                                .label(t.settings_pricing_sync_now)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.sync_pricing_now(window, cx);
                                })),
                        ),
                    ),
            )
            .child(
                settings_card(p, t.settings_card_price_overrides).child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            v_flex()
                                .gap_0p5()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .font_medium()
                                        .text_color(p.text_primary)
                                        .child(format!(
                                            "{}: {}",
                                            t.settings_overrides_loaded,
                                            self.pricing_overrides_count
                                        )),
                                )
                                .child(
                                    div()
                                        .font_family(mono)
                                        .text_size(px(11.))
                                        .text_color(p.text_muted)
                                        .truncate()
                                        .child(format!(
                                            "{}: {overrides_path}",
                                            t.settings_overrides_path
                                        )),
                                ),
                        )
                        .child(
                            h_flex()
                                .flex_shrink_0()
                                .gap_1p5()
                                .child(
                                    Button::new("set-open-overrides")
                                        .secondary()
                                        .small()
                                        .h(px(26.))
                                        .px_2p5()
                                        .icon(AssetIcon::FileCode)
                                        .label(t.settings_open_file)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.open_pricing_overrides_file(window, cx);
                                        })),
                                )
                                .child(
                                    Button::new("set-reload-overrides")
                                        .secondary()
                                        .small()
                                        .h(px(26.))
                                        .px_2p5()
                                        .icon(AssetIcon::RotateCcw)
                                        .label(t.settings_reload_overrides)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.reload_pricing_overrides(window, cx);
                                        })),
                                ),
                        ),
                ),
            )
            .child(
                settings_card(p, t.settings_card_usage_prefs)
                    .child(
                        v_flex()
                            .gap_2()
                            .child(
                                v_flex()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_medium()
                                            .text_color(p.text_primary)
                                            .child(t.settings_default_period_label),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(p.text_muted)
                                            .child(t.settings_default_period_desc),
                                    ),
                            )
                            .child(h_flex().flex_wrap().gap_1().children(
                                UsagePeriod::ALL.into_iter().map(|period| {
                                    seg_btn(
                                        SharedString::from(format!(
                                            "set-period-{}",
                                            period.as_str()
                                        )),
                                        self.lang.usage_period_label(period),
                                        self.usage_period == period,
                                        p,
                                        cx.listener(move |this, _, _, cx| {
                                            this.set_usage_period(period, cx);
                                        }),
                                    )
                                }),
                            )),
                    )
                    .child(row_divider(p))
                    .child(settings_row(
                        p,
                        t.settings_auto_probe_label,
                        t.settings_auto_probe_desc,
                        Switch::new("set-auto-probe-limits")
                            .small()
                            .checked(self.prefs.auto_probe_limits)
                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                this.set_auto_probe_limits(*checked, cx);
                            })),
                    )),
            )
    }

    fn render_settings_storage(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.lang.t();
        let p = self.palette();
        let mono = cx.theme().mono_font_family.clone();
        let home_str = self
            .core
            .as_ref()
            .map(|c| c.home().display().to_string())
            .unwrap_or_default();
        let stats = &self.storage_stats;
        let send_key_display = match self.prefs.send_shortcut {
            SendShortcut::Enter => "Enter",
            SendShortcut::CtrlEnter => "Ctrl+Enter",
        };
        let shortcuts: [(&str, &str); 5] = [
            (t.settings_shortcut_new_thread, "Ctrl+N"),
            (t.settings_shortcut_sidebar, "Ctrl+B"),
            (t.settings_shortcut_settings, "Ctrl+,"),
            (t.settings_shortcut_send, send_key_display),
            (t.settings_shortcut_quit, "Ctrl+Q"),
        ];
        let latest_launches: Vec<_> = self.recent_launches.iter().rev().take(6).cloned().collect();

        v_flex()
            .w_full()
            .gap(px(16.))
            .child(section_header(
                p,
                t.settings_nav_storage,
                t.settings_storage_desc,
            ))
            .child(
                settings_card(p, t.settings_card_data_dir)
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .px_3()
                                    .py_1p5()
                                    .rounded(RADIUS_MD)
                                    .bg(p.surface_recessed)
                                    .border_1()
                                    .border_color(p.border_subtle)
                                    .font_family(mono.clone())
                                    .text_size(px(11.5))
                                    .text_color(p.text_secondary)
                                    .truncate()
                                    .child(home_str),
                            )
                            .child(
                                Button::new("set-open-home")
                                    .secondary()
                                    .small()
                                    .h(px(26.))
                                    .px_2p5()
                                    .icon(AssetIcon::FolderOpen)
                                    .label(t.settings_open_folder)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_data_folder(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("set-refresh-stats")
                                    .ghost()
                                    .small()
                                    .h(px(26.))
                                    .px_2()
                                    .icon(AssetIcon::RefreshCw)
                                    .label(t.settings_refresh_stats)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.refresh_settings_diagnostics(cx);
                                    })),
                            ),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .gap_2()
                            .child(stat_tile(
                                p,
                                &mono,
                                t.settings_stat_db,
                                format_bytes(stats.db_bytes),
                            ))
                            .child(stat_tile(
                                p,
                                &mono,
                                t.settings_stat_worktrees,
                                format!(
                                    "{} · {}",
                                    stats.worktree_count,
                                    format_bytes(stats.worktree_bytes)
                                ),
                            ))
                            .child(stat_tile(
                                p,
                                &mono,
                                t.settings_stat_orphans,
                                format!("{}", stats.orphan_worktree_count),
                            ))
                            .child(stat_tile(
                                p,
                                &mono,
                                t.settings_stat_iolog,
                                format_bytes(stats.io_log_bytes),
                            )),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("set-prune-worktrees")
                                    .secondary()
                                    .small()
                                    .h(px(26.))
                                    .px_2p5()
                                    .disabled(stats.orphan_worktree_count == 0)
                                    .icon(AssetIcon::Trash)
                                    .label(t.settings_prune_worktrees)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.prune_orphan_worktrees(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("set-clear-caches")
                                    .secondary()
                                    .small()
                                    .h(px(26.))
                                    .px_2p5()
                                    .icon(AssetIcon::RotateCcw)
                                    .label(t.settings_clear_caches)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.clear_local_caches(window, cx);
                                    })),
                            ),
                    ),
            )
            .child(
                settings_card(p, t.settings_card_diagnostics)
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_medium()
                                    .text_color(p.text_secondary)
                                    .child(t.settings_recent_launches),
                            )
                            .child(
                                Button::new("set-open-iolog")
                                    .secondary()
                                    .small()
                                    .h(px(26.))
                                    .px_2p5()
                                    .icon(AssetIcon::Terminal)
                                    .label(t.settings_open_iolog)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_io_log_file(window, cx);
                                    })),
                            ),
                    )
                    .child(if latest_launches.is_empty() {
                        div()
                            .px_3()
                            .py_2p5()
                            .rounded(RADIUS_MD)
                            .bg(p.surface_recessed)
                            .border_1()
                            .border_color(p.border_subtle)
                            .text_size(px(11.5))
                            .text_color(p.text_muted)
                            .child(t.settings_no_launches)
                            .into_any_element()
                    } else {
                        v_flex()
                            .w_full()
                            .gap_1p5()
                            .children(latest_launches.into_iter().enumerate().map(|(i, rec)| {
                                let badge = ProviderKind::parse(&rec.provider)
                                    .map(provider_short_badge)
                                    .unwrap_or("AG");
                                let display = rec.display.clone();
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .gap_2()
                                    .px_2p5()
                                    .py_1p5()
                                    .rounded(RADIUS_MD)
                                    .bg(p.surface_recessed)
                                    .border_1()
                                    .border_color(p.border_subtle)
                                    .child(
                                        div()
                                            .px_1p5()
                                            .py(px(0.5))
                                            .rounded(RADIUS_SM)
                                            .bg(p.surface)
                                            .border_1()
                                            .border_color(p.border_subtle)
                                            .font_family(mono.clone())
                                            .text_size(px(10.))
                                            .text_color(p.accent_brand)
                                            .child(badge),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .font_family(mono.clone())
                                            .text_size(px(11.))
                                            .text_color(p.text_secondary)
                                            .child(display.clone()),
                                    )
                                    .child(
                                        Clipboard::new(SharedString::from(format!(
                                            "copy-launch-{i}"
                                        )))
                                        .value(display)
                                        .tooltip(t.copy),
                                    )
                            }))
                            .into_any_element()
                    }),
            )
            .child(
                settings_card(p, t.settings_card_shortcuts)
                    .child(
                        v_flex()
                            .w_full()
                            .gap_1p5()
                            .children(shortcuts.into_iter().map(|(label, key)| {
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .justify_between()
                                    .py_0p5()
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(p.text_secondary)
                                            .child(label),
                                    )
                                    .child(
                                        div()
                                            .px_2()
                                            .py(px(2.))
                                            .rounded(RADIUS_SM)
                                            .bg(p.surface_recessed)
                                            .border_1()
                                            .border_b_2()
                                            .border_color(p.border_strong)
                                            .font_family(mono.clone())
                                            .text_size(px(10.5))
                                            .text_color(p.text_primary)
                                            .child(key),
                                    )
                            })),
                    )
                    .child(row_divider(p))
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .text_size(px(11.5))
                            .text_color(p.text_muted)
                            .child(format!(
                                "{} v{} · {}",
                                niubia_core::product_name(),
                                env!("CARGO_PKG_VERSION"),
                                t.app_tagline
                            ))
                            .child(t.zero_telemetry),
                    ),
            )
    }
}

fn section_header(p: Palette, title: &'static str, desc: &'static str) -> impl IntoElement {
    v_flex()
        .gap_1()
        .child(
            div()
                .text_size(px(18.))
                .line_height(px(26.))
                .font_semibold()
                .text_color(p.text_primary)
                .child(title),
        )
        .child(
            div()
                .text_size(px(12.))
                .line_height(px(18.))
                .text_color(p.text_muted)
                .child(desc),
        )
}

fn settings_card(p: Palette, heading: &'static str) -> gpui_kit::Div {
    v_flex()
        .w_full()
        .p_4()
        .gap_3p5()
        .rounded(RADIUS_LG)
        .bg(p.surface)
        .border_1()
        .border_color(p.border_subtle)
        .shadow(p.card_shadow())
        .child(
            div()
                .text_size(px(11.5))
                .font_semibold()
                .text_color(p.text_muted)
                .child(heading),
        )
}

fn row_divider(p: Palette) -> impl IntoElement {
    div().w_full().h(px(1.)).bg(p.border_subtle)
}

fn settings_row(
    p: Palette,
    label: &'static str,
    desc: &'static str,
    control: impl IntoElement,
) -> impl IntoElement {
    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap_4()
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_medium()
                        .text_color(p.text_primary)
                        .child(label),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .line_height(px(16.5))
                        .text_color(p.text_muted)
                        .child(desc),
                ),
        )
        .child(div().flex_shrink_0().child(control))
}

fn seg_btn(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
    p: Palette,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id.into())
        .px_2p5()
        .h(px(28.))
        .rounded(RADIUS_MD)
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .border_1()
        .border_color(if active {
            p.accent_brand.opacity(0.72)
        } else {
            p.border_subtle
        })
        .bg(if active {
            p.accent_brand.opacity(0.13)
        } else {
            p.surface_recessed
        })
        .text_size(px(11.5))
        .line_height(px(14.))
        .font_medium()
        .text_color(if active {
            p.text_primary
        } else {
            p.text_secondary
        })
        .hover(|s| {
            s.border_color(if active {
                p.accent_brand.opacity(0.85)
            } else {
                p.border_strong
            })
            .bg(if active {
                p.accent_brand.opacity(0.16)
            } else {
                p.surface_hover
            })
            .text_color(p.text_primary)
        })
        .on_click(on_click)
        .child(label.into())
}

fn seg_btn_with_icon(
    id: impl Into<ElementId>,
    icon: impl IntoElement,
    label: impl Into<SharedString>,
    active: bool,
    p: Palette,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    h_flex()
        .id(id.into())
        .px_2p5()
        .h(px(28.))
        .rounded(RADIUS_MD)
        .gap_1p5()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .border_1()
        .border_color(if active {
            p.accent_brand.opacity(0.72)
        } else {
            p.border_subtle
        })
        .bg(if active {
            p.accent_brand.opacity(0.13)
        } else {
            p.surface_recessed
        })
        .text_size(px(11.5))
        .line_height(px(14.))
        .font_medium()
        .text_color(if active {
            p.text_primary
        } else {
            p.text_secondary
        })
        .hover(|s| {
            s.border_color(if active {
                p.accent_brand.opacity(0.85)
            } else {
                p.border_strong
            })
            .bg(if active {
                p.accent_brand.opacity(0.16)
            } else {
                p.surface_hover
            })
            .text_color(p.text_primary)
        })
        .on_click(on_click)
        .child(icon)
        .child(label.into())
}

fn stat_tile(
    p: Palette,
    mono: &SharedString,
    label: &'static str,
    value: String,
) -> impl IntoElement {
    v_flex()
        .flex_1()
        .min_w_0()
        .px_3()
        .py_2p5()
        .rounded(RADIUS_MD)
        .gap_1()
        .bg(p.surface_recessed)
        .border_1()
        .border_color(p.border_subtle)
        .child(
            div()
                .text_size(px(10.5))
                .text_color(p.text_muted)
                .truncate()
                .child(label),
        )
        .child(
            div()
                .font_family(mono.clone())
                .text_size(px(12.5))
                .font_semibold()
                .text_color(p.text_primary)
                .truncate()
                .child(value),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn send_shortcut_and_bytes_formatting_work() {
        assert_eq!(SendShortcut::from_kv(None), SendShortcut::Enter);
        assert_eq!(
            SendShortcut::from_kv(Some("ctrl_enter")),
            SendShortcut::CtrlEnter
        );
        assert!(SendShortcut::Enter.submit_on_enter());
        assert!(!SendShortcut::CtrlEnter.submit_on_enter());
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2.0 KB");
        assert_eq!(format_bytes(3 * 1024 * 1024), "3.0 MB");
    }

    #[test]
    fn visible_providers_never_returns_empty() {
        let mut prefs = AppPrefs::default();
        for kind in PROVIDERS {
            prefs.agents.entry(kind).or_default().hidden = true;
        }
        assert_eq!(prefs.visible_providers().len(), PROVIDERS.len());
    }
}
