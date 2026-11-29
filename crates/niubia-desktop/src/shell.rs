use crate::i18n::{Lang, Notice};
use crate::logos::{provider_icon, ModelSelectItem, ProviderSelectItem};
use crate::providers::{
    auto_detect_binary, is_binary_available, provider_accent, provider_display_name,
    resolve_binaries_with_overrides, PROVIDERS,
};
use crate::settings::{AppPrefs, ConnectivityState, SendShortcut, SettingsSection};
use crate::theme::{
    apply_theme_with_typography, Palette, RADIUS_COMPOSER, RADIUS_LG, RADIUS_MD, RADIUS_SM,
    RADIUS_XS,
};
use crate::{NewThread, OpenSettings, ToggleSidebar};
use gpui_kit::{
    assets::IconName as AssetIcon,
    component::{
        alert::Alert,
        button::{Button, ButtonVariants as _},
        clipboard::Clipboard,
        diff::{Diff, DiffFile, DiffMode, DiffState},
        empty::{Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle},
        h_flex,
        input::{InputEvent, InputState, Textarea, TextareaState},
        notification::{Notification, NotificationType},
        progress::ProgressCircle,
        scroll::ScrollableElement as _,
        select::{SearchableVec, Select, SelectEvent, SelectState},
        sidebar::SidebarToggleButton,
        text::TextView,
        tooltip::Tooltip,
        v_flex, ActiveTheme as _, Disableable as _, Icon, IndexPath, Sizable as _, Size,
        StyledExt as _, ThemeMode, TitleBar, WindowExt as _,
    },
    div, linear_color_stop, linear_gradient,
    prelude::FluentBuilder as _,
    px, relative, App, AppContext as _, Context, Entity, FocusHandle, Focusable, Hsla,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement, PathPromptOptions, Render,
    ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled, Subscription, Window,
};
use niubia_core::{
    provider_model_catalog_fallback, Command, Core, LaunchRecord, ModelInfo, PricingStatus,
    ProviderKind, ProviderUsageSummary, RateLimitWindow, StorageStats, ThreadSnapshot, ThreadUsage,
    UsagePeriod,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug)]
struct DiffFileSummary {
    path: String,
    name: String,
    additions: usize,
    deletions: usize,
}

pub struct NiubiaShell {
    pub(crate) core: Option<Core>,
    open_error: Option<String>,
    pub(crate) binaries: HashMap<ProviderKind, PathBuf>,
    threads: Vec<ThreadSnapshot>,
    pub(crate) provider_usages: Vec<ProviderUsageSummary>,
    pub(crate) period_thread_usages: HashMap<String, ThreadUsage>,
    pub(crate) usage_period: UsagePeriod,
    pub(crate) pricing_status: PricingStatus,
    pub(crate) pricing_overrides_count: usize,
    pub(crate) selected_id: Option<String>,
    pub(crate) active_snap: Option<ThreadSnapshot>,
    pub(crate) workspace: String,
    pub(crate) workspace_is_git: bool,

    pub(crate) prefs: AppPrefs,
    pub(crate) visible_provider_list: Vec<ProviderKind>,
    pub(crate) draft_provider: ProviderKind,
    pub(crate) draft_model: Option<String>,
    pub(crate) draft_effort: Option<String>,
    pub(crate) draft_full_access: bool,
    model_options_provider: ProviderKind,
    model_catalog: Vec<ModelInfo>,
    effort_levels: Vec<String>,
    pub(crate) pending_models_refresh: bool,

    pub(crate) lang: Lang,
    pub(crate) dark_mode: bool,
    sidebar_open: bool,
    agents_expanded: bool,
    pub(crate) usage_open: bool,
    pub(crate) settings_open: bool,
    pub(crate) settings_section: SettingsSection,
    pub(crate) connectivity_state: ConnectivityState,
    pub(crate) storage_stats: StorageStats,
    pub(crate) recent_launches: Vec<LaunchRecord>,
    pub(crate) diff_open: bool,
    pub(crate) diff_mode: DiffMode,

    status_notice: Option<Notice>,
    diff_source_signature: String,
    diff_file_count: usize,
    diff_files: Vec<DiffFileSummary>,
    diff_additions: usize,
    diff_deletions: usize,
    selected_diff_file: Option<String>,
    diff_fallback_note: Option<String>,
    syncing_select: bool,
    syncing_model_select: bool,
    syncing_effort_select: bool,
    pub(crate) syncing_settings_selects: bool,
    last_message_count: usize,
    last_polled_revision: u64,

    focus_handle: FocusHandle,
    transcript_scroll: ScrollHandle,
    pub(crate) composer_input: Entity<TextareaState>,
    model_select: Entity<SelectState<SearchableVec<ModelSelectItem>>>,
    effort_select: Entity<SelectState<SearchableVec<SharedString>>>,
    commit_input: Entity<TextareaState>,
    provider_select: Entity<SelectState<SearchableVec<ProviderSelectItem>>>,
    pub(crate) proxy_input: Entity<InputState>,
    pub(crate) settings_bin_inputs: Vec<Entity<InputState>>,
    pub(crate) settings_model_selects: Vec<Entity<SelectState<SearchableVec<ModelSelectItem>>>>,
    pub(crate) settings_effort_selects: Vec<Entity<SelectState<SearchableVec<SharedString>>>>,
    pub(crate) settings_effort_levels: Vec<Vec<String>>,
    diff_state: Entity<DiffState>,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for NiubiaShell {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl NiubiaShell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let initial_binaries = resolve_binaries_with_overrides(&HashMap::new());
        let (core, open_error) = match Core::open(home_dir(), initial_binaries.clone()) {
            Ok(core) => (Some(core), None),
            Err(err) => (None, Some(err)),
        };

        let prefs = AppPrefs::load(core.as_ref());
        let binaries = resolve_binaries_with_overrides(&prefs.binary_overrides());
        if let Some(core) = core.as_ref() {
            core.set_binaries(binaries.clone());
        }

        let saved_lang = core.as_ref().and_then(|c| c.get_kv("ui.lang"));
        let lang = Lang::from_kv(saved_lang.as_deref());
        gpui_kit::component::set_locale(lang.component_locale());

        let saved_theme = core.as_ref().and_then(|c| c.get_kv("ui.theme"));
        let dark_mode = saved_theme.as_deref() != Some("light");
        let theme_mode = if dark_mode {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        apply_theme_with_typography(theme_mode, &prefs.typography, Some(window), cx);

        let mut workspace = core
            .as_ref()
            .and_then(|c| c.get_kv("workspace"))
            .unwrap_or_default();
        if workspace.is_empty() {
            workspace = default_workspace();
        }
        let workspace_is_git = check_is_git(&workspace);

        let visible_provider_list = prefs.visible_providers();
        let default_provider = prefs.preferred_draft_provider(&binaries);
        let default_agent_prefs = prefs.agent(default_provider);

        let strings = lang.t();
        let composer_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 7)
                .submit_on_enter(prefs.send_shortcut.submit_on_enter())
                .placeholder(strings.welcome_composer_placeholder)
        });
        let initial_catalog: Vec<ModelInfo> = core
            .as_ref()
            .map(|c| c.provider_model_catalog(default_provider))
            .unwrap_or_else(|| provider_model_catalog_fallback(default_provider));
        let draft_model = default_agent_prefs
            .default_model
            .clone()
            .filter(|m| initial_catalog.iter().any(|x| x.id.eq_ignore_ascii_case(m)));
        let model_items = build_model_select_items(
            default_provider,
            strings.model_placeholder,
            &initial_catalog,
            draft_model.as_deref(),
            dark_mode,
        );
        let initial_model_ix = draft_model
            .as_deref()
            .and_then(|sel| {
                model_items
                    .iter()
                    .position(|item| item.value.as_ref().eq_ignore_ascii_case(sel))
            })
            .unwrap_or(0);
        let model_select = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(model_items),
                Some(IndexPath::new(initial_model_ix)),
                window,
                cx,
            )
            .searchable(true)
        });
        let (initial_effort_levels, initial_effort_default) =
            resolve_effort_for_model(&initial_catalog, draft_model.as_deref());
        let draft_effort = default_agent_prefs.default_effort.clone().and_then(|e| {
            initial_effort_levels
                .iter()
                .find(|l| l.eq_ignore_ascii_case(&e))
                .cloned()
        });
        let effort_items = build_effort_select_items(
            lang,
            &initial_effort_levels,
            initial_effort_default.as_deref(),
        );
        let initial_effort_ix = draft_effort
            .as_deref()
            .and_then(|e| {
                initial_effort_levels
                    .iter()
                    .position(|l| l.eq_ignore_ascii_case(e))
            })
            .map(|i| i + 1)
            .unwrap_or(0);
        let effort_select = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(effort_items),
                Some(IndexPath::new(initial_effort_ix)),
                window,
                cx,
            )
        });
        let commit_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 6)
                .submit_on_enter(true)
                .placeholder(strings.commit_placeholder)
        });

        let provider_items: Vec<ProviderSelectItem> = visible_provider_list
            .iter()
            .map(|kind| {
                ProviderSelectItem::new(
                    *kind,
                    provider_display_name(*kind),
                    dark_mode,
                    is_binary_available(&binaries, *kind),
                )
            })
            .collect();
        let initial_prov_ix = visible_provider_list
            .iter()
            .position(|k| *k == default_provider)
            .unwrap_or(0);
        let provider_select = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(provider_items),
                Some(IndexPath::new(initial_prov_ix)),
                window,
                cx,
            )
        });

        let proxy_initial = prefs.network.custom_proxy.clone();
        let proxy_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(strings.settings_proxy_url_placeholder)
                .default_value(proxy_initial)
        });

        let mut settings_bin_inputs = Vec::with_capacity(PROVIDERS.len());
        let mut settings_model_selects = Vec::with_capacity(PROVIDERS.len());
        let mut settings_effort_selects = Vec::with_capacity(PROVIDERS.len());
        let mut settings_effort_levels = Vec::with_capacity(PROVIDERS.len());
        for kind in PROVIDERS {
            let ap = prefs.agent(kind);
            let ph = auto_detect_binary(kind)
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| format!("{}.exe", kind.command_name()));
            let bin_val = ap.bin_override.clone();
            settings_bin_inputs.push(cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(ph)
                    .default_value(bin_val)
            }));

            let catalog: Vec<ModelInfo> = core
                .as_ref()
                .map(|c| c.provider_model_catalog(kind))
                .unwrap_or_else(|| provider_model_catalog_fallback(kind));
            let m_items = build_model_select_items(
                kind,
                strings.model_placeholder,
                &catalog,
                ap.default_model.as_deref(),
                dark_mode,
            );
            let m_ix = ap
                .default_model
                .as_deref()
                .and_then(|sel| {
                    m_items
                        .iter()
                        .position(|item| item.value.as_ref().eq_ignore_ascii_case(sel))
                })
                .unwrap_or(0);
            settings_model_selects.push(cx.new(|cx| {
                SelectState::new(
                    SearchableVec::new(m_items),
                    Some(IndexPath::new(m_ix)),
                    window,
                    cx,
                )
                .searchable(true)
            }));

            let (levels, def_lvl) = resolve_effort_for_model(&catalog, ap.default_model.as_deref());
            let e_items = build_effort_select_items(lang, &levels, def_lvl.as_deref());
            let e_ix = ap
                .default_effort
                .as_deref()
                .and_then(|e| levels.iter().position(|l| l.eq_ignore_ascii_case(e)))
                .map(|i| i + 1)
                .unwrap_or(0);
            settings_effort_levels.push(levels);
            settings_effort_selects.push(cx.new(|cx| {
                SelectState::new(
                    SearchableVec::new(e_items),
                    Some(IndexPath::new(e_ix)),
                    window,
                    cx,
                )
            }));
        }

        let diff_state = cx.new(|cx| DiffState::new(Vec::<DiffFile>::new(), cx));

        let mut subscriptions = Vec::new();
        subscriptions.push(cx.subscribe_in(
            &composer_input,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { secondary, shift } => {
                    let should_submit = match this.prefs.send_shortcut {
                        SendShortcut::Enter => !shift || *secondary,
                        SendShortcut::CtrlEnter => *secondary,
                    };
                    if should_submit {
                        this.submit_composer(window, cx);
                    }
                }
                InputEvent::Focus | InputEvent::Blur => cx.notify(),
                _ => {}
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &proxy_input,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.save_custom_proxy(window, cx);
                }
            },
        ));
        for (idx, kind) in PROVIDERS.into_iter().enumerate() {
            let bin_entity = settings_bin_inputs[idx].clone();
            subscriptions.push(cx.subscribe_in(
                &bin_entity,
                window,
                move |this, state, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        let val = state.read(cx).value().to_string();
                        this.apply_agent_bin_override(kind, val, window, cx);
                    }
                },
            ));
            let model_entity = settings_model_selects[idx].clone();
            subscriptions.push(cx.subscribe_in(
                &model_entity,
                window,
                move |this, _, event: &SelectEvent<SearchableVec<ModelSelectItem>>, window, cx| {
                    if this.syncing_settings_selects {
                        return;
                    }
                    let SelectEvent::Confirm(value) = event;
                    let chosen = value
                        .as_ref()
                        .map(|v| v.as_ref().trim())
                        .filter(|v| !v.is_empty())
                        .map(str::to_string);
                    this.set_agent_default_model(kind, chosen, window, cx);
                },
            ));
            let effort_entity = settings_effort_selects[idx].clone();
            subscriptions.push(cx.subscribe_in(
                &effort_entity,
                window,
                move |this, state, event: &SelectEvent<SearchableVec<SharedString>>, window, cx| {
                    if this.syncing_settings_selects {
                        return;
                    }
                    let SelectEvent::Confirm(_) = event;
                    let row = state
                        .read(cx)
                        .selected_index(cx)
                        .map(|ix| ix.row)
                        .unwrap_or(0);
                    let chosen = if row == 0 {
                        None
                    } else {
                        this.settings_effort_levels[idx].get(row - 1).cloned()
                    };
                    this.set_agent_default_effort(kind, chosen, window, cx);
                },
            ));
        }
        subscriptions.push(cx.subscribe_in(
            &model_select,
            window,
            |this, _, event: &SelectEvent<SearchableVec<ModelSelectItem>>, window, cx| {
                if this.syncing_model_select {
                    return;
                }
                let SelectEvent::Confirm(value) = event;
                let chosen = value
                    .as_ref()
                    .map(|v| v.as_ref().trim())
                    .filter(|v| !v.is_empty())
                    .map(str::to_string);
                this.on_select_model(chosen, window, cx);
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &effort_select,
            window,
            |this, state, event: &SelectEvent<SearchableVec<SharedString>>, window, cx| {
                if this.syncing_effort_select {
                    return;
                }
                let SelectEvent::Confirm(_) = event;
                let row = state
                    .read(cx)
                    .selected_index(cx)
                    .map(|ix| ix.row)
                    .unwrap_or(0);
                let chosen = if row == 0 {
                    None
                } else {
                    this.effort_levels.get(row - 1).cloned()
                };
                this.on_select_effort(chosen, window, cx);
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &commit_input,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { shift: false, .. } => this.commit_changes(window, cx),
                InputEvent::Focus | InputEvent::Blur => cx.notify(),
                _ => {}
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &provider_select,
            window,
            |this, _, event: &SelectEvent<SearchableVec<ProviderSelectItem>>, window, cx| {
                if this.syncing_select {
                    return;
                }
                if let SelectEvent::Confirm(Some(kind)) = event {
                    this.on_select_provider(*kind, window, cx);
                }
            },
        ));

        let saved_period = core.as_ref().and_then(|c| c.get_kv("ui.usage_period"));
        let usage_period = saved_period
            .as_deref()
            .and_then(UsagePeriod::parse)
            .unwrap_or(UsagePeriod::Today);

        let threads = core.as_ref().map(|c| c.list_threads()).unwrap_or_default();
        let provider_usages = core
            .as_ref()
            .map(|c| c.provider_usage_summaries_for(usage_period))
            .unwrap_or_else(|| {
                PROVIDERS
                    .iter()
                    .copied()
                    .map(ProviderUsageSummary::empty)
                    .collect()
            });
        let period_thread_usages = core
            .as_ref()
            .map(|c| c.period_thread_usages(usage_period))
            .unwrap_or_default();
        let pricing_status = core
            .as_ref()
            .map(|c| c.pricing_status())
            .unwrap_or_default();
        let pricing_overrides_count = core
            .as_ref()
            .map(|c| c.pricing_overrides_count())
            .unwrap_or(0);
        let storage_stats = core.as_ref().map(|c| c.storage_stats()).unwrap_or_default();
        let recent_launches = core.as_ref().map(|c| c.launches()).unwrap_or_default();
        let initial_diff_mode = prefs.default_diff_mode;
        let initial_full_access = prefs.default_full_access;
        let initial_revision = core.as_ref().map(|c| c.revision()).unwrap_or(0);

        let shell = Self {
            core,
            open_error,
            binaries,
            threads,
            provider_usages,
            period_thread_usages,
            usage_period,
            pricing_status,
            pricing_overrides_count,
            selected_id: None,
            active_snap: None,
            workspace,
            workspace_is_git,
            prefs,
            visible_provider_list,
            draft_provider: default_provider,
            draft_model,
            draft_effort,
            draft_full_access: initial_full_access,
            model_options_provider: default_provider,
            model_catalog: initial_catalog,
            effort_levels: initial_effort_levels,
            pending_models_refresh: false,
            lang,
            dark_mode,
            sidebar_open: true,
            agents_expanded: false,
            usage_open: false,
            settings_open: false,
            settings_section: SettingsSection::General,
            connectivity_state: ConnectivityState::Idle,
            storage_stats,
            recent_launches,
            diff_open: false,
            diff_mode: initial_diff_mode,
            status_notice: None,
            diff_source_signature: String::new(),
            diff_file_count: 0,
            diff_files: Vec::new(),
            diff_additions: 0,
            diff_deletions: 0,
            selected_diff_file: None,
            diff_fallback_note: None,
            syncing_select: false,
            syncing_model_select: false,
            syncing_effort_select: false,
            syncing_settings_selects: false,
            last_message_count: 0,
            last_polled_revision: initial_revision,
            focus_handle: cx.focus_handle(),
            transcript_scroll: ScrollHandle::new(),
            composer_input,
            model_select,
            effort_select,
            commit_input,
            provider_select,
            proxy_input,
            settings_bin_inputs,
            settings_model_selects,
            settings_effort_selects,
            settings_effort_levels,
            diff_state,
            _subscriptions: subscriptions,
        };

        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let alive = this.update(cx, |shell, cx| {
                shell.poll_core(cx);
            });
            if alive.is_err() {
                break;
            }
        })
        .detach();

        shell
    }

    pub(crate) fn palette(&self) -> Palette {
        Palette::of(self.dark_mode)
    }

    fn poll_core(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core.as_ref() else {
            return;
        };

        let active_prov = self
            .active_snap
            .as_ref()
            .and_then(|s| ProviderKind::parse(&s.provider))
            .unwrap_or(self.draft_provider);
        let rev = core.revision();
        if rev == self.last_polled_revision && active_prov == self.model_options_provider {
            return;
        }
        self.last_polled_revision = rev;

        let next_threads = core.list_threads();
        let threads_changed = threads_signature(&self.threads) != threads_signature(&next_threads);
        if threads_changed {
            self.threads = next_threads;
        }

        let next_usages = core.provider_usage_summaries_for(self.usage_period);
        let usages_changed =
            usages_signature(&self.provider_usages) != usages_signature(&next_usages);
        if usages_changed {
            self.provider_usages = next_usages;
        }
        if threads_changed || usages_changed {
            self.period_thread_usages = core.period_thread_usages(self.usage_period);
        }
        let next_pricing = core.pricing_status();
        let pricing_changed = next_pricing != self.pricing_status;
        if pricing_changed {
            self.pricing_status = next_pricing;
        }

        let next_catalog = core.provider_model_catalog(active_prov);
        let models_changed =
            active_prov != self.model_options_provider || next_catalog != self.model_catalog;
        if models_changed {
            self.pending_models_refresh = true;
        }

        let next_snap = self.selected_id.as_deref().and_then(|id| core.snapshot(id));

        let snap_changed =
            snapshot_signature(self.active_snap.as_ref()) != snapshot_signature(next_snap.as_ref());

        if snap_changed {
            let next_msg_count = next_snap.as_ref().map(|s| s.messages.len()).unwrap_or(0);
            if next_msg_count > self.last_message_count {
                self.transcript_scroll.scroll_to_bottom();
            }
            if matches!(
                next_snap.as_ref().map(|s| s.phase.as_str()),
                Some("ready" | "completed" | "error")
            ) {
                self.status_notice = None;
            }
            self.last_message_count = next_msg_count;
            self.active_snap = next_snap;
            self.sync_diff_from_snapshot(cx);
        }

        if threads_changed || usages_changed || pricing_changed || models_changed || snap_changed {
            cx.notify();
        }
    }

    fn sync_diff_from_snapshot(&mut self, cx: &mut Context<Self>) {
        let note = self
            .active_snap
            .as_ref()
            .and_then(|snap| snap.note.clone())
            .unwrap_or_default();
        let sig = format!("{}:{}", self.selected_id.as_deref().unwrap_or(""), note);
        if sig == self.diff_source_signature {
            return;
        }
        self.diff_source_signature = sig;

        let trimmed = note.trim();
        if trimmed.is_empty() {
            self.diff_file_count = 0;
            self.diff_files.clear();
            self.diff_additions = 0;
            self.diff_deletions = 0;
            self.selected_diff_file = None;
            self.diff_fallback_note = None;
            self.diff_state.update(cx, |state, cx| {
                state.set_files(Vec::<DiffFile>::new(), cx);
            });
            return;
        }

        match DiffFile::parse(trimmed) {
            Ok(files) if !files.is_empty() => {
                let summaries: Vec<DiffFileSummary> = files
                    .iter()
                    .map(|f| {
                        let path = f.path().to_string();
                        DiffFileSummary {
                            name: file_basename(&path),
                            path,
                            additions: f.additions(),
                            deletions: f.deletions(),
                        }
                    })
                    .collect();
                self.diff_additions = summaries.iter().map(|f| f.additions).sum();
                self.diff_deletions = summaries.iter().map(|f| f.deletions).sum();
                self.diff_file_count = summaries.len();
                let keep_selected = self
                    .selected_diff_file
                    .as_ref()
                    .is_some_and(|p| summaries.iter().any(|f| &f.path == p));
                if !keep_selected {
                    self.selected_diff_file = summaries.first().map(|f| f.path.clone());
                }
                self.diff_files = summaries;
                self.diff_fallback_note = None;
                self.diff_state.update(cx, |state, cx| {
                    state.set_files(files, cx);
                });
            }
            _ => {
                self.diff_file_count = 0;
                self.diff_files.clear();
                self.diff_additions = 0;
                self.diff_deletions = 0;
                self.selected_diff_file = None;
                self.diff_fallback_note = Some(trimmed.to_string());
                self.diff_state.update(cx, |state, cx| {
                    state.set_files(Vec::<DiffFile>::new(), cx);
                });
            }
        }
    }

    fn focus_diff_file(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        self.selected_diff_file = Some(path.clone());
        if !self.diff_open {
            self.diff_open = true;
            self.refresh_diff(window, cx);
        }
        self.diff_state.update(cx, |state, cx| {
            state.scroll_to_file(&path, cx);
        });
        cx.notify();
    }

    pub(crate) fn notify_toast(
        &mut self,
        kind: NotificationType,
        notice: Notice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = notice.text(self.lang);
        self.status_notice = Some(notice);
        window.push_notification(Notification::new().with_type(kind).message(text), cx);
        cx.notify();
    }

    fn sync_composer_placeholder(&self, window: &mut Window, cx: &mut Context<Self>) {
        let placeholder = if self.selected_id.is_some() {
            self.lang.t().composer_placeholder
        } else {
            self.lang.t().welcome_composer_placeholder
        };
        self.composer_input.update(cx, |state, cx| {
            state.set_auto_grow(if self.selected_id.is_some() { 1 } else { 3 }, 6, cx);
            state.set_placeholder(placeholder, window, cx);
        });
    }

    pub(crate) fn sync_provider_select(
        &mut self,
        kind: ProviderKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut list = self.prefs.visible_providers();
        if !list.contains(&kind) {
            list.push(kind);
        }
        let items: Vec<ProviderSelectItem> = list
            .iter()
            .map(|k| {
                ProviderSelectItem::new(
                    *k,
                    provider_display_name(*k),
                    self.dark_mode,
                    is_binary_available(&self.binaries, *k),
                )
            })
            .collect();
        let target_ix = list.iter().position(|k| *k == kind).unwrap_or(0);
        let list_changed = list != self.visible_provider_list;
        self.visible_provider_list = list;
        self.syncing_select = true;
        self.provider_select.update(cx, |state, cx| {
            if list_changed {
                state.set_items(SearchableVec::new(items), window, cx);
            }
            state.set_selected_index(Some(IndexPath::new(target_ix)), window, cx);
        });
        self.syncing_select = false;
    }

    pub(crate) fn rebuild_provider_select_items(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self
            .active_snap
            .as_ref()
            .and_then(|s| ProviderKind::parse(&s.provider))
            .unwrap_or(self.draft_provider);
        self.visible_provider_list.clear();
        self.sync_provider_select(current, window, cx);
    }

    pub(crate) fn apply_draft_provider(
        &mut self,
        provider: ProviderKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.draft_provider = provider;
        let catalog = self.provider_catalog_for(provider);
        let ap = self.prefs.agent(provider);
        self.draft_model = ap
            .default_model
            .filter(|m| catalog.iter().any(|x| x.id.eq_ignore_ascii_case(m)));
        let draft_model = self.draft_model.clone();
        self.sync_provider_select(provider, window, cx);
        self.sync_model_select(provider, draft_model.as_deref(), window, cx);
        self.draft_effort = self.sync_effort_select(
            draft_model.as_deref(),
            ap.default_effort.as_deref(),
            window,
            cx,
        );
    }

    pub(crate) fn provider_catalog_for(&self, provider: ProviderKind) -> Vec<ModelInfo> {
        self.core
            .as_ref()
            .map(|c| c.provider_model_catalog(provider))
            .unwrap_or_else(|| provider_model_catalog_fallback(provider))
    }

    pub(crate) fn sync_model_select(
        &mut self,
        provider: ProviderKind,
        selected_model: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let catalog = self.provider_catalog_for(provider);
        let default_label = self.lang.t().model_placeholder;
        let selected_clean = selected_model.map(str::trim).filter(|s| !s.is_empty());
        let items = build_model_select_items(
            provider,
            default_label,
            &catalog,
            selected_clean,
            self.dark_mode,
        );
        let target_ix = selected_clean
            .and_then(|sel| {
                items
                    .iter()
                    .position(|item| item.value.as_ref().eq_ignore_ascii_case(sel))
            })
            .unwrap_or(0);

        self.model_options_provider = provider;
        self.model_catalog = catalog;
        self.pending_models_refresh = false;
        self.syncing_model_select = true;
        self.model_select.update(cx, |state, cx| {
            state.set_items(SearchableVec::new(items), window, cx);
            state.set_selected_index(Some(IndexPath::new(target_ix)), window, cx);
        });
        self.syncing_model_select = false;
    }

    pub(crate) fn sync_effort_select(
        &mut self,
        selected_model: Option<&str>,
        selected_effort: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let (levels, default_lvl) = resolve_effort_for_model(&self.model_catalog, selected_model);
        let valid_effort = selected_effort
            .map(str::trim)
            .filter(|e| !e.is_empty())
            .and_then(|e| levels.iter().find(|l| l.eq_ignore_ascii_case(e)).cloned());
        let items = build_effort_select_items(self.lang, &levels, default_lvl.as_deref());
        let target_ix = valid_effort
            .as_deref()
            .and_then(|e| levels.iter().position(|l| l.eq_ignore_ascii_case(e)))
            .map(|i| i + 1)
            .unwrap_or(0);

        self.effort_levels = levels;
        self.syncing_effort_select = true;
        self.effort_select.update(cx, |state, cx| {
            state.set_items(SearchableVec::new(items), window, cx);
            state.set_selected_index(Some(IndexPath::new(target_ix)), window, cx);
        });
        self.syncing_effort_select = false;
        valid_effort
    }

    fn sync_controls_for_thread(
        &mut self,
        snap: &ThreadSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kind = ProviderKind::parse(&snap.provider).unwrap_or(self.draft_provider);
        self.sync_provider_select(kind, window, cx);
        self.sync_model_select(kind, snap.model.as_deref(), window, cx);
        self.sync_effort_select(
            snap.model.as_deref(),
            snap.reasoning_effort.as_deref(),
            window,
            cx,
        );
        self.sync_composer_placeholder(window, cx);
    }

    fn open_new_thread_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.usage_open = false;
        self.settings_open = false;
        if self.selected_id.is_none() {
            self.composer_input.update(cx, |state, cx| {
                state.focus(window, cx);
            });
            cx.notify();
            return;
        }
        self.selected_id = None;
        self.active_snap = None;
        self.last_message_count = 0;
        self.diff_open = false;
        self.diff_source_signature.clear();
        self.diff_file_count = 0;
        self.diff_files.clear();
        self.diff_additions = 0;
        self.diff_deletions = 0;
        self.selected_diff_file = None;
        self.sync_provider_select(self.draft_provider, window, cx);
        let draft_model = self.draft_model.clone();
        let draft_effort = self.draft_effort.clone();
        self.sync_model_select(self.draft_provider, draft_model.as_deref(), window, cx);
        self.draft_effort =
            self.sync_effort_select(draft_model.as_deref(), draft_effort.as_deref(), window, cx);
        self.sync_composer_placeholder(window, cx);
        self.composer_input.update(cx, |state, cx| {
            state.focus(window, cx);
        });
        cx.notify();
    }

    fn select_thread(&mut self, thread_id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.status_notice = None;
        self.usage_open = false;
        self.settings_open = false;
        self.selected_id = Some(thread_id.clone());
        self.active_snap = self.core.as_ref().and_then(|c| c.snapshot(&thread_id));
        self.last_message_count = self
            .active_snap
            .as_ref()
            .map(|s| s.messages.len())
            .unwrap_or(0);
        if let Some(snap) = self.active_snap.clone() {
            self.sync_controls_for_thread(&snap, window, cx);
        }
        self.sync_diff_from_snapshot(cx);
        self.transcript_scroll.scroll_to_bottom();
        self.composer_input.update(cx, |state, cx| {
            state.focus(window, cx);
        });
        cx.notify();
    }

    pub(crate) fn browse_workspace(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let prompt = SharedString::from(self.lang.t().choose_repo);
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(prompt),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = receiver.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let path_str = path.to_string_lossy().to_string();
            let is_git = check_is_git(&path_str);
            let _ = this.update(cx, |shell, cx| {
                shell.workspace = path_str.clone();
                shell.workspace_is_git = is_git;
                if let Some(core) = &shell.core {
                    core.set_kv("workspace", &path_str);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn rescan_binaries(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let binaries = resolve_binaries_with_overrides(&self.prefs.binary_overrides());
        self.binaries = binaries.clone();
        if let Some(core) = &self.core {
            core.set_binaries(binaries);
        } else if let Ok(core) = Core::open(home_dir(), binaries) {
            self.core = Some(core);
            self.open_error = None;
        }
        self.sync_settings_inputs_lang(window, cx);
        self.notify_toast(NotificationType::Info, Notice::PathRescanned, window, cx);
    }

    fn toggle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_theme_mode(!self.dark_mode, window, cx);
    }

    pub(crate) fn toggle_lang(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.lang = self.lang.toggle();
        gpui_kit::component::set_locale(self.lang.component_locale());
        if let Some(core) = &self.core {
            core.set_kv("ui.lang", self.lang.as_kv());
        }
        let strings = self.lang.t();
        self.commit_input.update(cx, |state, cx| {
            state.set_placeholder(strings.commit_placeholder, window, cx);
        });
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
        let cur_effort = self
            .active_snap
            .as_ref()
            .map(|s| s.reasoning_effort.clone())
            .unwrap_or_else(|| self.draft_effort.clone());
        self.sync_model_select(active_prov, cur_model.as_deref(), window, cx);
        self.sync_effort_select(cur_model.as_deref(), cur_effort.as_deref(), window, cx);
        self.sync_composer_placeholder(window, cx);
        self.sync_settings_inputs_lang(window, cx);
        cx.notify();
    }

    fn create_thread(
        &mut self,
        initial_prompt: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(core) = self.core.as_ref() else {
            self.notify_toast(NotificationType::Error, Notice::DbOpenError, window, cx);
            return;
        };
        let workspace = self.workspace.trim().to_string();
        if workspace.is_empty() || !self.workspace_is_git {
            self.notify_toast(NotificationType::Warning, Notice::RepoRequired, window, cx);
            return;
        }
        core.set_kv("workspace", &workspace);

        let model = self.draft_model.clone();
        let reasoning_effort = self.draft_effort.clone();
        let receipt = core.submit(Command::CreateThread {
            command_id: command_id("create"),
            workspace_path: workspace,
            provider: self.draft_provider,
            model,
            reasoning_effort,
            full_access: self.draft_full_access,
        });

        if !receipt.accepted {
            self.notify_toast(
                NotificationType::Warning,
                Notice::Reason(receipt.reason),
                window,
                cx,
            );
            return;
        }

        let Some(thread_id) = receipt.thread_id else {
            return;
        };

        if let Some(prompt) = initial_prompt {
            if !prompt.trim().is_empty() {
                let turn_receipt = core.submit(Command::SendTurn {
                    command_id: command_id("turn"),
                    thread_id: thread_id.clone(),
                    text: prompt,
                });
                if turn_receipt.accepted {
                    self.composer_input.update(cx, |state, cx| {
                        state.set_value("", window, cx);
                    });
                }
            }
        }

        self.threads = core.list_threads();
        self.selected_id = Some(thread_id.clone());
        self.active_snap = core.snapshot(&thread_id);
        self.last_message_count = self
            .active_snap
            .as_ref()
            .map(|s| s.messages.len())
            .unwrap_or(0);
        if let Some(snap) = self.active_snap.clone() {
            self.sync_controls_for_thread(&snap, window, cx);
        }
        self.sync_diff_from_snapshot(cx);
        self.transcript_scroll.scroll_to_bottom();
        self.composer_input.update(cx, |state, cx| {
            state.focus(window, cx);
        });
        self.status_notice = Some(Notice::Creating);
        cx.notify();
    }

    fn submit_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.composer_input.read(cx).value().to_string();
        if text.trim().is_empty() {
            self.notify_toast(
                NotificationType::Warning,
                Notice::Reason(Some("empty_text".into())),
                window,
                cx,
            );
            return;
        }

        let Some(thread_id) = self.selected_id.clone() else {
            self.create_thread(Some(text), window, cx);
            return;
        };

        let Some(core) = self.core.as_ref() else {
            return;
        };
        let receipt = core.submit(Command::SendTurn {
            command_id: command_id("turn"),
            thread_id: thread_id.clone(),
            text,
        });
        if receipt.accepted {
            self.composer_input.update(cx, |state, cx| {
                state.set_value("", window, cx);
            });
            self.status_notice = Some(Notice::Sent);
            self.active_snap = core.snapshot(&thread_id);
            self.last_message_count = self
                .active_snap
                .as_ref()
                .map(|s| s.messages.len())
                .unwrap_or(0);
            self.transcript_scroll.scroll_to_bottom();
            cx.notify();
        } else {
            self.notify_toast(
                NotificationType::Warning,
                Notice::Reason(receipt.reason),
                window,
                cx,
            );
        }
    }

    fn cancel_turn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(core), Some(id)) = (self.core.as_ref(), self.selected_id.clone()) else {
            return;
        };
        let receipt = core.submit(Command::CancelTurn {
            command_id: command_id("cancel"),
            thread_id: id,
        });
        if receipt.accepted {
            self.notify_toast(NotificationType::Info, Notice::CancelSent, window, cx);
        } else {
            self.notify_toast(
                NotificationType::Warning,
                Notice::Reason(receipt.reason),
                window,
                cx,
            );
        }
    }

    fn allow_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(core), Some(id)) = (self.core.as_ref(), self.selected_id.clone()) else {
            return;
        };
        let Some(snap) = core.snapshot(&id) else {
            return;
        };
        let (Some(request), Some(option)) = (snap.approval_request_id, snap.approval_option_id)
        else {
            self.notify_toast(
                NotificationType::Warning,
                Notice::Reason(Some("no_pending_approval".into())),
                window,
                cx,
            );
            return;
        };
        let receipt = core.submit(Command::AnswerApproval {
            command_id: command_id("allow"),
            thread_id: id.clone(),
            provider_request_id: request,
            option_id: option,
        });
        if receipt.accepted {
            self.active_snap = core.snapshot(&id);
            self.notify_toast(NotificationType::Success, Notice::ApprovalSent, window, cx);
        } else {
            self.notify_toast(
                NotificationType::Warning,
                Notice::Reason(receipt.reason),
                window,
                cx,
            );
        }
    }

    fn on_select_provider(
        &mut self,
        provider: ProviderKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.selected_id.clone() else {
            self.apply_draft_provider(provider, window, cx);
            cx.notify();
            return;
        };
        if self
            .active_snap
            .as_ref()
            .and_then(|s| ProviderKind::parse(&s.provider))
            == Some(provider)
        {
            return;
        }
        let next_catalog = self.provider_catalog_for(provider);
        let cur_model = self.active_snap.as_ref().and_then(|s| s.model.clone());
        let carried_model =
            cur_model.filter(|m| next_catalog.iter().any(|x| x.id.eq_ignore_ascii_case(m)));
        let (next_levels, _) = resolve_effort_for_model(&next_catalog, carried_model.as_deref());
        let cur_effort = self
            .active_snap
            .as_ref()
            .and_then(|s| s.reasoning_effort.clone());
        let carried_effort =
            cur_effort.filter(|e| next_levels.iter().any(|l| l.eq_ignore_ascii_case(e)));
        let Some(core) = self.core.as_ref() else {
            return;
        };
        let receipt = core.submit(Command::SwitchProvider {
            command_id: command_id("switch"),
            thread_id: id.clone(),
            provider,
            model: carried_model.clone(),
            reasoning_effort: carried_effort.clone(),
        });
        if receipt.accepted {
            self.active_snap = core.snapshot(&id);
            self.threads = core.list_threads();
            self.sync_provider_select(provider, window, cx);
            let updated_model = self
                .active_snap
                .as_ref()
                .and_then(|s| s.model.clone())
                .or(carried_model);
            let updated_effort = self
                .active_snap
                .as_ref()
                .and_then(|s| s.reasoning_effort.clone())
                .or(carried_effort);
            self.sync_model_select(provider, updated_model.as_deref(), window, cx);
            self.sync_effort_select(
                updated_model.as_deref(),
                updated_effort.as_deref(),
                window,
                cx,
            );
            self.notify_toast(NotificationType::Info, Notice::Switching, window, cx);
        } else {
            if let Some(prev) = self
                .active_snap
                .as_ref()
                .and_then(|s| ProviderKind::parse(&s.provider))
            {
                self.sync_provider_select(prev, window, cx);
            }
            self.notify_toast(
                NotificationType::Warning,
                Notice::Reason(receipt.reason),
                window,
                cx,
            );
        }
    }

    fn on_select_model(
        &mut self,
        model: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.selected_id.clone() else {
            self.draft_model = model.clone();
            let cur_effort = self.draft_effort.clone();
            self.draft_effort =
                self.sync_effort_select(model.as_deref(), cur_effort.as_deref(), window, cx);
            cx.notify();
            return;
        };
        let Some(model) = model else {
            // Existing threads cannot unset their model back to blank via SetModel;
            // keep the currently active model selected in the dropdown.
            if let Some(snap) = self.active_snap.clone() {
                let kind = ProviderKind::parse(&snap.provider).unwrap_or(self.draft_provider);
                self.sync_model_select(kind, snap.model.as_deref(), window, cx);
                self.sync_effort_select(
                    snap.model.as_deref(),
                    snap.reasoning_effort.as_deref(),
                    window,
                    cx,
                );
            }
            return;
        };
        if self
            .active_snap
            .as_ref()
            .and_then(|snap| snap.model.as_deref())
            == Some(model.as_str())
        {
            return;
        }
        let Some(core) = self.core.as_ref() else {
            return;
        };
        let receipt = core.submit(Command::SetModel {
            command_id: command_id("model"),
            thread_id: id.clone(),
            model: model.clone(),
        });
        if receipt.accepted {
            let prev_effort = self
                .active_snap
                .as_ref()
                .and_then(|s| s.reasoning_effort.clone());
            let (next_levels, _) = resolve_effort_for_model(&self.model_catalog, Some(&model));
            let effort_still_valid = prev_effort
                .as_deref()
                .is_some_and(|e| next_levels.iter().any(|l| l.eq_ignore_ascii_case(e)));
            if prev_effort.is_some() && !effort_still_valid {
                let _ = core.submit(Command::SetReasoningEffort {
                    command_id: command_id("effort-clamp"),
                    thread_id: id.clone(),
                    effort: None,
                });
            }
            self.active_snap = core.snapshot(&id);
            self.threads = core.list_threads();
            let cur_effort = self
                .active_snap
                .as_ref()
                .and_then(|s| s.reasoning_effort.clone());
            self.sync_effort_select(Some(&model), cur_effort.as_deref(), window, cx);
            self.notify_toast(NotificationType::Success, Notice::ModelUpdated, window, cx);
        } else {
            if let Some(snap) = self.active_snap.clone() {
                let kind = ProviderKind::parse(&snap.provider).unwrap_or(self.draft_provider);
                self.sync_model_select(kind, snap.model.as_deref(), window, cx);
                self.sync_effort_select(
                    snap.model.as_deref(),
                    snap.reasoning_effort.as_deref(),
                    window,
                    cx,
                );
            }
            self.notify_toast(
                NotificationType::Warning,
                Notice::Reason(receipt.reason),
                window,
                cx,
            );
        }
    }

    fn on_select_effort(
        &mut self,
        effort: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.selected_id.clone() else {
            self.draft_effort = effort;
            cx.notify();
            return;
        };
        if self
            .active_snap
            .as_ref()
            .and_then(|s| s.reasoning_effort.as_deref())
            == effort.as_deref()
        {
            return;
        }
        let Some(core) = self.core.as_ref() else {
            return;
        };
        let receipt = core.submit(Command::SetReasoningEffort {
            command_id: command_id("effort"),
            thread_id: id.clone(),
            effort,
        });
        if receipt.accepted {
            self.active_snap = core.snapshot(&id);
            self.threads = core.list_threads();
            self.notify_toast(NotificationType::Success, Notice::EffortUpdated, window, cx);
        } else {
            if let Some(snap) = self.active_snap.clone() {
                self.sync_effort_select(
                    snap.model.as_deref(),
                    snap.reasoning_effort.as_deref(),
                    window,
                    cx,
                );
            }
            self.notify_toast(
                NotificationType::Warning,
                Notice::Reason(receipt.reason),
                window,
                cx,
            );
        }
    }

    fn toggle_full_access(&mut self, enabled: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected_id.clone() else {
            self.draft_full_access = enabled;
            cx.notify();
            return;
        };
        let Some(core) = self.core.as_ref() else {
            return;
        };
        if self.active_snap.as_ref().map(|s| s.full_access) == Some(enabled) {
            return;
        }
        let receipt = core.submit(Command::SetFullAccess {
            command_id: command_id("full"),
            thread_id: id.clone(),
            enabled,
        });
        if receipt.accepted {
            self.active_snap = core.snapshot(&id);
            self.threads = core.list_threads();
            cx.notify();
        } else {
            self.notify_toast(
                NotificationType::Warning,
                Notice::Reason(receipt.reason),
                window,
                cx,
            );
        }
    }

    fn set_diff_open(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.diff_open == open {
            if !open {
                self.composer_input.update(cx, |s, cx| s.focus(window, cx));
            }
            return;
        }
        self.diff_open = open;
        self.transcript_scroll.scroll_to_bottom();
        if self.diff_open {
            self.refresh_diff(window, cx);
        } else {
            cx.notify();
        }
    }

    fn toggle_diff_drawer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_diff_open(!self.diff_open, window, cx);
    }

    fn refresh_diff(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(core), Some(id)) = (self.core.as_ref(), self.selected_id.clone()) else {
            return;
        };
        let receipt = core.submit(Command::GitDiff {
            command_id: command_id("diff"),
            thread_id: id,
        });
        if receipt.accepted {
            self.status_notice = None;
            cx.notify();
        } else {
            self.notify_toast(
                NotificationType::Warning,
                Notice::Reason(receipt.reason),
                window,
                cx,
            );
        }
    }

    fn set_diff_mode(&mut self, mode: DiffMode, cx: &mut Context<Self>) {
        self.diff_mode = mode;
        self.diff_state.update(cx, |state, cx| {
            state.set_mode(mode, cx);
        });
        cx.notify();
    }

    fn commit_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(core), Some(id)) = (self.core.as_ref(), self.selected_id.clone()) else {
            return;
        };
        let message = self.commit_input.read(cx).value().trim().to_string();
        if message.is_empty() {
            self.notify_toast(NotificationType::Warning, Notice::CommitEmpty, window, cx);
            return;
        }
        let receipt = core.submit(Command::GitCommit {
            command_id: command_id("commit"),
            thread_id: id,
            message,
        });
        if receipt.accepted {
            self.commit_input.update(cx, |state, cx| {
                state.set_value("", window, cx);
            });
            self.notify_toast(NotificationType::Info, Notice::CommitSent, window, cx);
        } else {
            self.notify_toast(
                NotificationType::Warning,
                Notice::Reason(receipt.reason),
                window,
                cx,
            );
        }
    }

    fn push_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(core), Some(id)) = (self.core.as_ref(), self.selected_id.clone()) else {
            return;
        };
        let receipt = core.submit(Command::GitPush {
            command_id: command_id("push"),
            thread_id: id,
        });
        if receipt.accepted {
            self.notify_toast(NotificationType::Info, Notice::PushSent, window, cx);
        } else {
            self.notify_toast(
                NotificationType::Warning,
                Notice::Reason(receipt.reason),
                window,
                cx,
            );
        }
    }

    fn restore_checkpoint(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(core), Some(snap)) = (self.core.as_ref(), self.active_snap.clone()) else {
            return;
        };
        let Some(checkpoint_id) = snap.checkpoint_id else {
            self.notify_toast(
                NotificationType::Warning,
                Notice::RestoreUnavailable,
                window,
                cx,
            );
            return;
        };
        let receipt = core.submit(Command::RestoreCheckpoint {
            command_id: command_id("restore"),
            thread_id: snap.id.clone(),
            checkpoint_id,
        });
        if receipt.accepted {
            self.active_snap = core.snapshot(&snap.id);
            self.notify_toast(NotificationType::Info, Notice::RestoreSent, window, cx);
        } else {
            self.notify_toast(
                NotificationType::Warning,
                Notice::Reason(receipt.reason),
                window,
                cx,
            );
        }
    }

    fn open_usage_view(&mut self, cx: &mut Context<Self>) {
        self.usage_open = true;
        self.settings_open = false;
        self.diff_open = false;
        if let Some(core) = self.core.as_ref() {
            self.provider_usages = core.provider_usage_summaries_for(self.usage_period);
            self.period_thread_usages = core.period_thread_usages(self.usage_period);
            self.pricing_status = core.pricing_status();
            if self.prefs.auto_probe_limits {
                // Auto-probe providers with no cached windows or stale readings (>2m).
                let now_secs = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                for kind in PROVIDERS {
                    let needs_probe = self.provider_usage_of(kind).is_some_and(|u| {
                        u.rate_limits.is_empty()
                            || u.limits_updated_at
                                .is_none_or(|ts| now_secs.saturating_sub(ts) > 120)
                    });
                    if needs_probe && is_binary_available(&self.binaries, kind) {
                        let _ = core.submit(Command::ProbeUsage {
                            command_id: command_id("auto-probe"),
                            provider: kind,
                        });
                    }
                }
            }
        }
        cx.notify();
    }

    pub(crate) fn set_usage_period(&mut self, period: UsagePeriod, cx: &mut Context<Self>) {
        if self.usage_period == period {
            return;
        }
        self.usage_period = period;
        if let Some(core) = self.core.as_ref() {
            core.set_kv("ui.usage_period", period.as_str());
            self.provider_usages = core.provider_usage_summaries_for(period);
            self.period_thread_usages = core.period_thread_usages(period);
        }
        cx.notify();
    }

    fn refresh_usage_limits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(core) = self.core.as_ref() {
            core.refresh_pricing();
            for kind in PROVIDERS {
                if is_binary_available(&self.binaries, kind) {
                    let _ = core.submit(Command::ProbeUsage {
                        command_id: command_id("probe-usage"),
                        provider: kind,
                    });
                }
            }
            self.provider_usages = core.provider_usage_summaries_for(self.usage_period);
            self.period_thread_usages = core.period_thread_usages(self.usage_period);
            self.pricing_status = core.pricing_status();
        }
        self.notify_toast(NotificationType::Info, Notice::LimitsRefreshed, window, cx);
    }

    fn provider_usage_of(&self, kind: ProviderKind) -> Option<&ProviderUsageSummary> {
        self.provider_usages.iter().find(|u| u.provider == kind)
    }

    fn render_title_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.lang.t();
        let p = self.palette();
        let mono = cx.theme().mono_font_family.clone();
        let active = self.active_snap.as_ref();
        let show_branch_chip = window.viewport_size().width >= px(980.);

        let is_working = active
            .map(|s| matches!(s.phase.as_str(), "bootstrapping" | "running" | "restoring"))
            .unwrap_or(false);
        let can_restore = active
            .map(|s| s.can_rollback && s.checkpoint_id.is_some() && !is_working)
            .unwrap_or(false);
        let active_branch = active.map(|s| branch_name(&s.id));

        let total_cost: f64 = self
            .provider_usages
            .iter()
            .filter(|u| u.has_cost)
            .map(|u| u.cost_usd)
            .sum();
        let any_estimated = self
            .provider_usages
            .iter()
            .any(|u| u.has_cost && u.cost_estimated);
        let peak_limit_pct = self
            .provider_usages
            .iter()
            .filter_map(|u| u.max_limit_percent())
            .reduce(f64::max);

        let chat_active = !self.usage_open && !self.settings_open && !self.diff_open;
        let changes_active =
            !self.usage_open && !self.settings_open && self.diff_open && active.is_some();
        let usage_active = self.usage_open && !self.settings_open;

        let center_tabs = Some(
            h_flex()
                .h_full()
                .flex_shrink_0()
                .items_center()
                .gap_1()
                .child(
                    h_flex()
                        .id("title-tab-chat")
                        .relative()
                        .h(px(28.))
                        .px_3()
                        .rounded(RADIUS_MD)
                        .items_center()
                        .cursor_pointer()
                        .when(chat_active, |el| el.bg(p.surface_hover.opacity(0.65)))
                        .text_size(px(12.))
                        .font_medium()
                        .text_color(if chat_active {
                            p.text_primary
                        } else {
                            p.text_muted
                        })
                        .hover(|s| {
                            s.bg(p.surface_hover.opacity(0.55))
                                .text_color(p.text_primary)
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                window.prevent_default();
                                cx.stop_propagation();
                                this.usage_open = false;
                                this.settings_open = false;
                                this.set_diff_open(false, window, cx);
                                cx.notify();
                            }),
                        )
                        .child(t.tab_chat)
                        .when(chat_active, |el| {
                            el.child(
                                div()
                                    .absolute()
                                    .left_2p5()
                                    .right_2p5()
                                    .bottom(px(-6.))
                                    .h(px(2.))
                                    .rounded_full()
                                    .bg(p.accent_brand),
                            )
                        }),
                )
                .when(active.is_some(), |el| {
                    el.child(
                        h_flex()
                            .id("title-tab-changes")
                            .relative()
                            .h(px(28.))
                            .px_3()
                            .gap_1p5()
                            .rounded(RADIUS_MD)
                            .items_center()
                            .cursor_pointer()
                            .when(changes_active, |el| el.bg(p.surface_hover.opacity(0.65)))
                            .text_size(px(12.))
                            .font_medium()
                            .text_color(if changes_active {
                                p.text_primary
                            } else {
                                p.text_muted
                            })
                            .hover(|s| {
                                s.bg(p.surface_hover.opacity(0.55))
                                    .text_color(p.text_primary)
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    window.prevent_default();
                                    cx.stop_propagation();
                                    this.usage_open = false;
                                    this.settings_open = false;
                                    this.toggle_diff_drawer(window, cx);
                                    cx.notify();
                                }),
                            )
                            .child(t.tab_changes)
                            .when(self.diff_file_count > 0, |el| {
                                el.child(
                                    div()
                                        .px_1p5()
                                        .py(px(1.))
                                        .rounded(RADIUS_SM)
                                        .bg(p.accent_brand.opacity(0.14))
                                        .font_family(mono.clone())
                                        .text_size(px(10.))
                                        .text_color(p.accent_brand)
                                        .child(format!("{}", self.diff_file_count)),
                                )
                            })
                            .when(changes_active, |el| {
                                el.child(
                                    div()
                                        .absolute()
                                        .left_2p5()
                                        .right_2p5()
                                        .bottom(px(-6.))
                                        .h(px(2.))
                                        .rounded_full()
                                        .bg(p.accent_brand),
                                )
                            }),
                    )
                })
                .child(
                    h_flex()
                        .id("title-tab-usage")
                        .relative()
                        .h(px(28.))
                        .px_3()
                        .gap_1p5()
                        .rounded(RADIUS_MD)
                        .items_center()
                        .cursor_pointer()
                        .when(usage_active, |el| el.bg(p.surface_hover.opacity(0.65)))
                        .text_size(px(12.))
                        .font_medium()
                        .text_color(if usage_active {
                            p.text_primary
                        } else {
                            p.text_muted
                        })
                        .hover(|s| {
                            s.bg(p.surface_hover.opacity(0.55))
                                .text_color(p.text_primary)
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                window.prevent_default();
                                cx.stop_propagation();
                                this.open_usage_view(cx);
                            }),
                        )
                        .child(t.tab_usage)
                        .when(total_cost > 0.0 || peak_limit_pct.is_some(), |el| {
                            let badge = if total_cost > 0.0 {
                                format_usd(total_cost, any_estimated)
                            } else {
                                format!("{}%", peak_limit_pct.unwrap_or(0.0).round() as u64)
                            };
                            let badge_color = peak_limit_pct
                                .filter(|&v| v >= 85.0)
                                .map(|_| p.danger)
                                .unwrap_or(p.text_muted);
                            el.child(
                                div()
                                    .px_1p5()
                                    .py(px(1.))
                                    .rounded(RADIUS_SM)
                                    .bg(p.surface)
                                    .border_1()
                                    .border_color(p.border_subtle)
                                    .font_family(mono.clone())
                                    .text_size(px(10.))
                                    .text_color(if usage_active {
                                        p.accent_brand
                                    } else {
                                        badge_color
                                    })
                                    .child(badge),
                            )
                        })
                        .when(usage_active, |el| {
                            el.child(
                                div()
                                    .absolute()
                                    .left_2p5()
                                    .right_2p5()
                                    .bottom(px(-6.))
                                    .h(px(2.))
                                    .rounded_full()
                                    .bg(p.accent_brand),
                            )
                        }),
                ),
        );

        TitleBar::new()
            .h(px(40.))
            .bg(p.sidebar)
            .border_b_1()
            .border_color(p.border_subtle)
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .h_full()
                    .overflow_hidden()
                    .items_center()
                    .justify_between()
                    .pr_1p5()
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .on_mouse_down(MouseButton::Left, |_, window, cx| {
                                        window.prevent_default();
                                        cx.stop_propagation();
                                    })
                                    .child(
                                        SidebarToggleButton::new()
                                            .collapsed(!self.sidebar_open)
                                            .accessibility_label(t.toggle_sidebar)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.sidebar_open = !this.sidebar_open;
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .id("brand-mark")
                                            .tooltip(move |window, cx| {
                                                Tooltip::new(format!(
                                                    "{} · {}",
                                                    t.app_tagline, t.zero_telemetry
                                                ))
                                                .build(window, cx)
                                            })
                                            .size(px(20.))
                                            .rounded(RADIUS_SM)
                                            .bg(p.surface)
                                            .border_1()
                                            .border_color(p.accent_brand.opacity(0.45))
                                            .child(crate::workspace_mark::brand_mark(p, 14.)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_semibold()
                                            .text_color(p.text_primary)
                                            .child(niubia_core::product_name()),
                                    ),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .items_center()
                            .justify_center()
                            .children(center_tabs),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1()
                            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                                window.prevent_default();
                                cx.stop_propagation();
                            })
                            .when_some(
                                active_branch.filter(|_| show_branch_chip),
                                |this, branch| {
                                    this.child(
                                        h_flex()
                                            .h(px(24.))
                                            .px_2()
                                            .gap_1()
                                            .mr_0p5()
                                            .rounded(RADIUS_SM)
                                            .items_center()
                                            .bg(p.accent_brand.opacity(0.09))
                                            .border_1()
                                            .border_color(p.accent_brand.opacity(0.26))
                                            .font_family(mono.clone())
                                            .text_size(px(10.5))
                                            .text_color(p.accent_brand)
                                            .child(Icon::new(AssetIcon::GitBranch).size(px(11.)))
                                            .child(branch),
                                    )
                                },
                            )
                            .when(active.is_some(), |this| {
                                this.child(
                                    Button::new("title-restore")
                                        .ghost()
                                        .xsmall()
                                        .h(px(26.))
                                        .px_2()
                                        .disabled(!can_restore)
                                        .icon(AssetIcon::RotateCcw)
                                        .label(t.restore)
                                        .tooltip(if can_restore {
                                            t.restore
                                        } else {
                                            t.restore_unavailable
                                        })
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.restore_checkpoint(window, cx);
                                        })),
                                )
                            })
                            .child(
                                Button::new("lang-toggle")
                                    .ghost()
                                    .xsmall()
                                    .h(px(26.))
                                    .px_2()
                                    .icon(AssetIcon::Languages)
                                    .label(self.lang.toggle_label())
                                    .tooltip(t.switch_lang_tooltip)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.toggle_lang(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("theme-toggle")
                                    .ghost()
                                    .xsmall()
                                    .h(px(26.))
                                    .w(px(26.))
                                    .icon(if self.dark_mode {
                                        AssetIcon::Sun
                                    } else {
                                        AssetIcon::Moon
                                    })
                                    .tooltip(if self.dark_mode {
                                        t.theme_to_light
                                    } else {
                                        t.theme_to_dark
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.toggle_theme(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("settings-toggle")
                                    .ghost()
                                    .xsmall()
                                    .h(px(26.))
                                    .w(px(26.))
                                    .icon(AssetIcon::Settings)
                                    .tooltip(t.settings_tooltip)
                                    .when(self.settings_open, |el| {
                                        el.bg(p.accent_brand.opacity(0.16))
                                            .text_color(p.accent_brand)
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.toggle_settings_view(window, cx);
                                    })),
                            )
                            .child(div().w(px(1.)).h(px(14.)).mx_1().bg(p.border_subtle)),
                    ),
            )
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.lang.t();
        let p = self.palette();
        let mono = cx.theme().mono_font_family.clone();
        let ready_count = PROVIDERS
            .iter()
            .filter(|k| is_binary_available(&self.binaries, **k))
            .count();
        let active_provider = self
            .active_snap
            .as_ref()
            .and_then(|s| ProviderKind::parse(&s.provider))
            .unwrap_or(self.draft_provider);
        let agents_tip: String = PROVIDERS
            .iter()
            .map(|kind| {
                format!(
                    "{} {}",
                    if is_binary_available(&self.binaries, *kind) {
                        "✓"
                    } else {
                        "–"
                    },
                    provider_display_name(*kind)
                )
            })
            .collect::<Vec<_>>()
            .join("   ");

        v_flex()
            .id("sidebar")
            .w(px(224.))
            .h_full()
            .flex_shrink_0()
            .bg(p.sidebar)
            .text_color(p.text_primary)
            .border_r_1()
            .border_color(p.border_subtle)
            .child(
                v_flex()
                    .px_2p5()
                    .pt_2p5()
                    .pb_1p5()
                    .gap_1()
                    .child(
                        h_flex()
                            .id("sidebar-new-thread")
                            .h(px(30.))
                            .px_2p5()
                            .rounded(RADIUS_MD)
                            .items_center()
                            .justify_between()
                            .bg(p.surface)
                            .border_1()
                            .border_color(p.border_subtle)
                            .cursor_pointer()
                            .hover(|s| s.bg(p.surface_hover).border_color(p.border_strong))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_new_thread_screen(window, cx);
                            }))
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        Icon::new(AssetIcon::Plus)
                                            .size(px(12.5))
                                            .text_color(p.accent_brand),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .font_medium()
                                            .text_color(p.text_primary)
                                            .child(t.new_thread),
                                    ),
                            )
                            .child(
                                div()
                                    .px_1p5()
                                    .py(px(1.))
                                    .rounded(RADIUS_XS)
                                    .bg(p.surface_recessed)
                                    .border_1()
                                    .border_color(p.border_subtle)
                                    .font_family(mono.clone())
                                    .text_size(px(9.5))
                                    .text_color(p.text_muted)
                                    .child("Ctrl+N"),
                            ),
                    )
                    .child(
                        h_flex()
                            .id("sidebar-workspace-row")
                            .h(px(28.))
                            .px_2p5()
                            .rounded(RADIUS_MD)
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .cursor_pointer()
                            .hover(|s| s.bg(p.surface_hover.opacity(0.65)))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.browse_workspace(window, cx);
                            }))
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .min_w_0()
                                    .child(
                                        Icon::new(AssetIcon::FolderGit)
                                            .size(px(13.))
                                            .flex_shrink_0()
                                            .text_color(if self.workspace_is_git {
                                                p.text_muted
                                            } else {
                                                p.warning
                                            }),
                                    )
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(12.))
                                            .text_color(p.text_secondary)
                                            .child(t.switch_repo),
                                    ),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .px_3p5()
                    .pt_3()
                    .pb_1()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(10.))
                            .font_medium()
                            .text_color(p.text_muted)
                            .child(t.threads_section),
                    )
                    .when(!self.threads.is_empty(), |this| {
                        this.child(
                            div()
                                .text_size(px(10.))
                                .font_family(mono.clone())
                                .text_color(p.text_muted)
                                .child(format!("{}", self.threads.len())),
                        )
                    }),
            )
            .child(
                div()
                    .id("thread-list-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .px_1p5()
                    .pb_3()
                    .child(if self.threads.is_empty() {
                        div()
                            .px_2p5()
                            .pt_2()
                            .text_size(px(12.))
                            .text_color(p.text_muted)
                            .child(t.no_threads)
                            .into_any_element()
                    } else {
                        v_flex()
                            .gap_0p5()
                            .children(self.threads.iter().rev().map(|thread| {
                                let is_selected =
                                    self.selected_id.as_deref() == Some(thread.id.as_str());
                                let kind = ProviderKind::parse(&thread.provider)
                                    .unwrap_or(ProviderKind::Codex);
                                let dot_color = if thread.approval_option_id.is_some() {
                                    p.warning
                                } else {
                                    match thread.phase.as_str() {
                                        "running" | "bootstrapping" | "restoring" => p.info,
                                        "error" => p.danger,
                                        "completed" => p.success,
                                        _ => p.text_muted,
                                    }
                                };
                                let status_label = if thread.approval_option_id.is_some() {
                                    self.lang.pending_approval_label()
                                } else {
                                    self.lang.phase_label(&thread.phase)
                                };
                                let title = thread_title(thread);
                                let thread_id = thread.id.clone();
                                let sub =
                                    format!("{} · {}", provider_display_name(kind), status_label);
                                let active_delta = (is_selected && self.diff_additions > 0)
                                    .then(|| format!("+{}", self.diff_additions));

                                div()
                                    .id(SharedString::from(format!("thread-{}", thread.id)))
                                    .relative()
                                    .w_full()
                                    .px_2p5()
                                    .py_2()
                                    .rounded(RADIUS_MD)
                                    .cursor_pointer()
                                    .when(is_selected, |this| this.bg(p.surface_hover))
                                    .when(!is_selected, |this| {
                                        this.hover(|s| s.bg(p.surface_hover.opacity(0.55)))
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.select_thread(thread_id.clone(), window, cx);
                                    }))
                                    .when(is_selected, |this| {
                                        this.child(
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
                                    .child(
                                        v_flex()
                                            .w_full()
                                            .pl_1()
                                            .gap(px(3.))
                                            .child(
                                                div()
                                                    .text_size(px(12.5))
                                                    .font_medium()
                                                    .text_color(if is_selected {
                                                        p.text_primary
                                                    } else {
                                                        p.text_secondary
                                                    })
                                                    .truncate()
                                                    .child(title),
                                            )
                                            .child(
                                                h_flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .gap_1p5()
                                                    .child(
                                                        h_flex()
                                                            .items_center()
                                                            .gap_1p5()
                                                            .min_w_0()
                                                            .child(
                                                                div()
                                                                    .size(px(5.5))
                                                                    .rounded_full()
                                                                    .flex_shrink_0()
                                                                    .bg(dot_color),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_size(px(11.))
                                                                    .text_color(p.text_muted)
                                                                    .truncate()
                                                                    .child(sub),
                                                            ),
                                                    )
                                                    .child(
                                                        h_flex()
                                                            .flex_shrink_0()
                                                            .items_center()
                                                            .gap_1()
                                                            .when_some(active_delta, |el, delta| {
                                                                el.child(
                                                                    div()
                                                                        .font_family(mono.clone())
                                                                        .text_size(px(10.))
                                                                        .text_color(p.diff_add)
                                                                        .child(delta),
                                                                )
                                                            })
                                                            .when(thread.full_access, |el| {
                                                                el.child(
                                                                    Icon::new(AssetIcon::Zap)
                                                                        .size(px(9.5))
                                                                        .text_color(p.warning),
                                                                )
                                                            }),
                                                    ),
                                            ),
                                    )
                            }))
                            .into_any_element()
                    }),
            )
            .child(
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(p.border_subtle)
                    .when(self.agents_expanded, |el| {
                        el.child(
                            v_flex()
                                .px_1p5()
                                .pt_1p5()
                                .pb_1()
                                .gap(px(1.))
                                .border_b_1()
                                .border_color(p.border_subtle)
                                .children(PROVIDERS.into_iter().map(|kind| {
                                    let available = is_binary_available(&self.binaries, kind);
                                    let selected = active_provider == kind;
                                    h_flex()
                                        .id(SharedString::from(format!(
                                            "agent-dock-{}",
                                            kind.as_str()
                                        )))
                                        .relative()
                                        .w_full()
                                        .h(px(25.))
                                        .px_2p5()
                                        .rounded(RADIUS_MD)
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .cursor_pointer()
                                        .when(selected, |el| el.bg(p.surface_hover.opacity(0.85)))
                                        .when(!selected, |el| {
                                            el.hover(|s| s.bg(p.surface_hover.opacity(0.5)))
                                        })
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.on_select_provider(kind, window, cx);
                                        }))
                                        .when(selected, |el| {
                                            el.child(
                                                div()
                                                    .absolute()
                                                    .left(px(3.))
                                                    .top(px(5.))
                                                    .bottom(px(5.))
                                                    .w(px(2.5))
                                                    .rounded_full()
                                                    .bg(p.accent_brand),
                                            )
                                        })
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .pl_1()
                                                .gap_2()
                                                .min_w_0()
                                                .child(provider_icon(
                                                    kind,
                                                    px(13.5),
                                                    p.is_dark,
                                                    available,
                                                ))
                                                .child(
                                                    div()
                                                        .text_size(px(11.5))
                                                        .truncate()
                                                        .when(selected, |el| {
                                                            el.font_medium()
                                                                .text_color(p.text_primary)
                                                        })
                                                        .when(!selected, |el| {
                                                            el.text_color(if available {
                                                                p.text_secondary
                                                            } else {
                                                                p.text_muted.opacity(0.6)
                                                            })
                                                        })
                                                        .child(provider_display_name(kind)),
                                                ),
                                        )
                                        .when(!available, |el| {
                                            el.child(
                                                div()
                                                    .flex_shrink_0()
                                                    .text_size(px(10.))
                                                    .text_color(p.text_muted.opacity(0.7))
                                                    .child(t.missing_short),
                                            )
                                        })
                                        .when(available, |el| {
                                            let summary = self.provider_usage_of(kind);
                                            let metric = summary.and_then(|u| {
                                                if let Some(pct) = u.max_limit_percent() {
                                                    if u.total_tokens > 0 {
                                                        Some(format!(
                                                            "{} · {}%",
                                                            format_tokens(u.total_tokens),
                                                            pct.round() as u64
                                                        ))
                                                    } else {
                                                        Some(format!("{}%", pct.round() as u64))
                                                    }
                                                } else if u.total_tokens > 0 {
                                                    Some(format_tokens(u.total_tokens))
                                                } else {
                                                    None
                                                }
                                            });
                                            el.child(
                                                h_flex()
                                                    .flex_shrink_0()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .when_some(metric, |row, label| {
                                                        row.child(
                                                            div()
                                                                .font_family(mono.clone())
                                                                .text_size(px(10.))
                                                                .text_color(p.text_muted)
                                                                .child(label),
                                                        )
                                                    })
                                                    .when(selected, |row| {
                                                        row.child(
                                                            Icon::new(AssetIcon::Check)
                                                                .size(px(11.))
                                                                .flex_shrink_0()
                                                                .text_color(p.accent_brand),
                                                        )
                                                    }),
                                            )
                                        })
                                })),
                        )
                    })
                    .child(
                        h_flex()
                            .h(px(32.))
                            .px_2p5()
                            .items_center()
                            .justify_between()
                            .gap_1()
                            .child(
                                h_flex()
                                    .id("agents-footer-toggle")
                                    .flex_1()
                                    .h_full()
                                    .items_center()
                                    .gap_1p5()
                                    .cursor_pointer()
                                    .text_color(p.text_muted)
                                    .hover(|s| s.text_color(p.text_secondary))
                                    .tooltip(move |w, cx| {
                                        Tooltip::new(agents_tip.clone()).build(w, cx)
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.agents_expanded = !this.agents_expanded;
                                        cx.notify();
                                    }))
                                    .child(div().size(px(6.)).rounded_full().flex_shrink_0().bg(
                                        if ready_count > 0 {
                                            p.success
                                        } else {
                                            p.warning
                                        },
                                    ))
                                    .child(div().text_size(px(11.)).child(t.local_agents_label))
                                    .child(
                                        div()
                                            .font_family(mono.clone())
                                            .text_size(px(10.5))
                                            .text_color(p.text_muted)
                                            .child(format!(
                                                "{}/{} {}",
                                                ready_count,
                                                PROVIDERS.len(),
                                                t.ready_short
                                            )),
                                    )
                                    .child(
                                        Icon::new(AssetIcon::ChevronsUpDown)
                                            .size(px(11.))
                                            .text_color(p.text_muted.opacity(0.75)),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_0p5()
                                    .child(
                                        Button::new("rescan-path")
                                            .ghost()
                                            .xsmall()
                                            .h(px(22.))
                                            .w(px(22.))
                                            .icon(AssetIcon::RefreshCw)
                                            .tooltip(t.rescan_path)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.rescan_binaries(window, cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("sidebar-settings")
                                            .ghost()
                                            .xsmall()
                                            .h(px(22.))
                                            .w(px(22.))
                                            .icon(AssetIcon::Settings)
                                            .tooltip(t.settings_tooltip)
                                            .when(self.settings_open, |el| {
                                                el.text_color(p.accent_brand)
                                            })
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.open_settings_view(
                                                    Some(SettingsSection::Agents),
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    ),
                            ),
                    ),
            )
    }

    fn render_welcome(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.lang.t();
        let p = self.palette();
        let mono = cx.theme().mono_font_family.clone();
        let missing = !is_binary_available(&self.binaries, self.draft_provider);
        let warning = if !self.workspace_is_git {
            Some(t.repo_required_hint.to_string())
        } else if missing {
            Some(format!(
                "{} · {}",
                provider_display_name(self.draft_provider),
                self.lang.reason_text(Some("binary_missing"))
            ))
        } else {
            None
        };

        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(p.canvas)
            .overflow_hidden()
            .child(self.render_top_glow(p))
            .child(
                v_flex()
                    .id("welcome-scroll")
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .px(px(32.))
                    .py(px(28.))
                    .child(
                        v_flex()
                            .w_full()
                            .max_w(px(740.))
                            .mx_auto()
                            .my_auto()
                            .flex_shrink_0()
                            .gap(px(16.))
                            .when_some(self.open_error.clone(), |el, err| {
                                el.child(Alert::error("db-error", err).title(t.db_open_error_title))
                            })
                            .child(
                                h_flex()
                                    .justify_between()
                                    .items_end()
                                    .gap_4()
                                    .child(
                                        v_flex()
                                            .gap_2()
                                            .min_w_0()
                                            .pb_0p5()
                                            .child(
                                                h_flex()
                                                    .id("welcome-repository")
                                                    .gap_1p5()
                                                    .px_2()
                                                    .py_0p5()
                                                    .ml(px(-8.))
                                                    .rounded(RADIUS_SM)
                                                    .items_center()
                                                    .min_w_0()
                                                    .cursor_pointer()
                                                    .text_color(p.text_muted)
                                                    .hover(|el| {
                                                        el.bg(p.surface_hover.opacity(0.7))
                                                            .text_color(p.accent_brand)
                                                    })
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        this.browse_workspace(window, cx)
                                                    }))
                                                    .child(
                                                        Icon::new(AssetIcon::FolderGit)
                                                            .size(px(13.))
                                                            .flex_shrink_0(),
                                                    )
                                                    .child(
                                                        div()
                                                            .font_family(mono.clone())
                                                            .text_size(px(11.5))
                                                            .truncate()
                                                            .child(self.workspace.clone()),
                                                    )
                                                    .child(
                                                        Icon::new(AssetIcon::ChevronDown)
                                                            .size(px(11.))
                                                            .flex_shrink_0(),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(26.))
                                                    .line_height(px(34.))
                                                    .font_semibold()
                                                    .text_color(p.text_primary)
                                                    .child(t.hero_title),
                                            )
                                            .child(
                                                h_flex()
                                                    .items_center()
                                                    .gap_2()
                                                    .text_size(px(11.))
                                                    .text_color(p.text_muted)
                                                    .children(
                                                        t.welcome_steps
                                                            .into_iter()
                                                            .enumerate()
                                                            .map(|(idx, step)| {
                                                                h_flex()
                                                                    .items_center()
                                                                    .gap_1p5()
                                                                    .when(idx > 0, |el| {
                                                                        el.child(
                                                                            div()
                                                                                .text_color(
                                                                                    p.border_strong,
                                                                                )
                                                                                .child("→"),
                                                                        )
                                                                    })
                                                                    .child(
                                                                        div()
                                                                            .size(px(4.5))
                                                                            .rounded_full()
                                                                            .bg(p
                                                                                .accent_brand
                                                                                .opacity(0.82)),
                                                                    )
                                                                    .child(step)
                                                            }),
                                                    ),
                                            ),
                                    )
                                    .child(crate::workspace_mark::workspace_mark(p)),
                            )
                            .child(self.render_composer(None, window, cx))
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .justify_between()
                                    .gap_3()
                                    .text_size(px(11.))
                                    .child(if let Some(warning) = warning {
                                        h_flex()
                                            .gap_1p5()
                                            .items_center()
                                            .min_w_0()
                                            .text_color(p.warning)
                                            .child(
                                                Icon::new(AssetIcon::TriangleAlert)
                                                    .size(px(12.))
                                                    .flex_shrink_0(),
                                            )
                                            .child(div().truncate().child(warning))
                                            .into_any_element()
                                    } else {
                                        h_flex()
                                            .gap_1p5()
                                            .items_center()
                                            .min_w_0()
                                            .text_color(p.text_muted)
                                            .child(
                                                Icon::new(AssetIcon::GitBranch)
                                                    .size(px(11.))
                                                    .flex_shrink_0(),
                                            )
                                            .child(div().truncate().child(t.worktree_hint))
                                            .into_any_element()
                                    })
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_color(p.text_muted.opacity(0.85))
                                            .child(match self.prefs.send_shortcut {
                                                SendShortcut::Enter => t.keyboard_hint,
                                                SendShortcut::CtrlEnter => {
                                                    t.keyboard_hint_ctrl_enter
                                                }
                                            }),
                                    ),
                            ),
                    ),
            )
    }

    pub(crate) fn render_top_glow(&self, p: Palette) -> impl IntoElement {
        let top_alpha = if p.is_dark { 0.045 } else { 0.035 };
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(120.))
            .bg(linear_gradient(
                180.,
                linear_color_stop(p.accent_brand.opacity(top_alpha), 0.),
                linear_color_stop(p.accent_brand.opacity(0.), 1.),
            ))
    }

    fn render_active_thread(
        &self,
        snap: &ThreadSnapshot,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette();
        let kind = ProviderKind::parse(&snap.provider).unwrap_or(ProviderKind::Codex);
        let accent = provider_accent(kind, p.is_dark);
        let is_working = matches!(
            snap.phase.as_str(),
            "bootstrapping" | "running" | "restoring"
        );

        v_flex()
            .relative()
            .flex_1()
            .h_full()
            .min_w_0()
            .min_h_0()
            .bg(p.canvas)
            .overflow_hidden()
            .child(self.render_top_glow(p))
            .child(self.render_transcript(snap, kind, accent, is_working, cx))
            .when(
                snap.approval_request_id.is_some() && snap.approval_option_id.is_some(),
                |this| this.child(self.render_approval_banner(snap, cx)),
            )
            .child(self.render_composer(Some(snap), window, cx))
    }

    fn render_transcript(
        &self,
        snap: &ThreadSnapshot,
        kind: ProviderKind,
        accent: Hsla,
        is_working: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.lang.t();
        let p = self.palette();
        let mono = cx.theme().mono_font_family.clone();
        let branch = branch_name(&snap.id);
        let mut header_meta = match snap.model.as_deref() {
            Some(m) if !m.is_empty() => format!("{} · {}", provider_display_name(kind), m),
            _ => provider_display_name(kind).to_string(),
        };
        if let Some(eff) = snap
            .reasoning_effort
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            header_meta.push_str(&format!(" · {}", self.lang.effort_level_short(eff)));
        }
        let show_activity_card =
            !snap.messages.is_empty() && (snap.worktree.is_some() || !self.diff_files.is_empty());

        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .child(
                div()
                    .id("transcript-scroll")
                    .size_full()
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .track_scroll(&self.transcript_scroll)
                    .px_6()
                    .pt_4()
                    .pb_2()
                    .child(
                        v_flex()
                            .w_full()
                            .max_w(px(720.))
                            .mx_auto()
                            .pb_4()
                            .gap_5()
                            .child(
                                h_flex()
                                    .w_full()
                                    .pb_2p5()
                                    .gap_3()
                                    .items_center()
                                    .justify_between()
                                    .border_b_1()
                                    .border_color(p.border_subtle)
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(14.))
                                            .font_semibold()
                                            .text_color(p.text_primary)
                                            .child(thread_title(snap)),
                                    )
                                    .child(
                                        h_flex()
                                            .flex_shrink_0()
                                            .items_center()
                                            .gap_2()
                                            .font_family(mono.clone())
                                            .text_size(px(11.))
                                            .text_color(p.text_muted)
                                            .child(header_meta)
                                            .when(snap.checkpoint_id.is_some(), |el| {
                                                el.child(
                                                    div()
                                                        .text_color(p.border_strong)
                                                        .child("·"),
                                                )
                                                .child(
                                                    div()
                                                        .text_color(p.accent_brand)
                                                        .child(t.checkpoint_badge),
                                                )
                                            }),
                                    ),
                            )
                            .when(snap.messages.is_empty() && !is_working, |this| {
                                let detail = snap
                                    .worktree
                                    .as_deref()
                                    .unwrap_or(snap.workspace.as_str())
                                    .to_string();
                                this.child(
                                    Empty::new()
                                        .mt_8()
                                        .rounded(RADIUS_LG)
                                        .border_1()
                                        .border_color(p.border_subtle)
                                        .bg(p.surface_recessed)
                                        .header(
                                            EmptyHeader::new()
                                                .media(
                                                    EmptyMedia::new()
                                                        .with_variant(EmptyMediaVariant::Icon)
                                                        .child(
                                                            Icon::new(AssetIcon::Sparkles)
                                                                .text_color(p.accent_brand),
                                                        ),
                                                )
                                                .title(
                                                    EmptyTitle::new().child(t.thread_ready_title),
                                                )
                                                .description(
                                                    EmptyDescription::new()
                                                        .child(t.thread_ready_desc),
                                                ),
                                        )
                                        .child(
                                            h_flex()
                                                .px_2p5()
                                                .py_1()
                                                .rounded(RADIUS_SM)
                                                .bg(p.surface)
                                                .border_1()
                                                .border_color(p.border_subtle)
                                                .font_family(mono.clone())
                                                .text_size(px(11.))
                                                .text_color(p.text_muted)
                                                .child(detail),
                                        ),
                                )
                            })
                            .children(snap.messages.iter().enumerate().map(
                                |(idx, (role, body))| {
                                    let is_user = role == "user";
                                    if is_user {
                                        v_flex()
                                            .w_full()
                                            .items_end()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .max_w(relative(0.86))
                                                    .px_3p5()
                                                    .py_2p5()
                                                    .rounded(RADIUS_LG)
                                                    .bg(p.user_bubble)
                                                    .border_1()
                                                    .border_color(p.border_subtle)
                                                    .text_size(px(13.))
                                                    .line_height(px(21.))
                                                    .text_color(p.text_primary)
                                                    .child(body.clone()),
                                            )
                                            .child(
                                                h_flex()
                                                    .items_center()
                                                    .gap_1()
                                                    .pr_0p5()
                                                    .text_size(px(10.5))
                                                    .text_color(p.text_muted)
                                                    .child(t.you)
                                                    .child(
                                                        Clipboard::new(SharedString::from(
                                                            format!("copy-u-{}-{idx}", snap.id),
                                                        ))
                                                        .value(body.clone())
                                                        .tooltip(t.copy),
                                                    ),
                                            )
                                            .into_any_element()
                                    } else {
                                        let md_id = SharedString::from(format!(
                                            "md-{}-{idx}-{}",
                                            snap.id,
                                            body.len()
                                        ));
                                        v_flex()
                                            .w_full()
                                            .gap_2()
                                            .child(
                                                h_flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .child(
                                                        h_flex()
                                                            .items_center()
                                                            .gap_2()
                                                            .child(
                                                                div()
                                                                    .flex()
                                                                    .items_center()
                                                                    .justify_center()
                                                                    .size(px(22.))
                                                                    .rounded(RADIUS_MD)
                                                                    .bg(accent.opacity(0.12))
                                                                    .border_1()
                                                                    .border_color(
                                                                        accent.opacity(0.24),
                                                                    )
                                                                    .child(provider_icon(
                                                                        kind,
                                                                        px(13.5),
                                                                        p.is_dark,
                                                                        true,
                                                                    )),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_size(px(12.))
                                                                    .font_medium()
                                                                    .text_color(p.text_primary)
                                                                    .child(provider_display_name(
                                                                        kind,
                                                                    )),
                                                            )
                                                            .when_some(
                                                                snap.model.clone(),
                                                                |this, m| {
                                                                    this.child(
                                                                        div()
                                                                            .text_size(px(11.))
                                                                            .font_family(
                                                                                mono.clone(),
                                                                            )
                                                                            .text_color(
                                                                                p.text_muted,
                                                                            )
                                                                            .child(m),
                                                                    )
                                                                },
                                                            ),
                                                    )
                                                    .child(
                                                        Clipboard::new(SharedString::from(
                                                            format!("copy-a-{}-{idx}", snap.id),
                                                        ))
                                                        .value(body.clone())
                                                        .tooltip(t.copy),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .w_full()
                                                    .min_w_0()
                                                    .text_color(p.text_primary)
                                                    .child(
                                                        TextView::markdown(md_id, body.clone())
                                                            .selectable(true)
                                                            .text_size(px(13.5)),
                                                    ),
                                            )
                                            .into_any_element()
                                    }
                                },
                            ))
                            .when(show_activity_card, |this| {
                                let has_files = !self.diff_files.is_empty();
                                let edited_title =
                                    self.lang.edited_files_summary(self.diff_file_count);
                                this.child(
                                    v_flex()
                                        .w_full()
                                        .rounded(RADIUS_LG)
                                        .overflow_hidden()
                                        .bg(p.surface_recessed)
                                        .border_1()
                                        .border_color(p.border_subtle)
                                        .shadow(p.card_shadow())
                                        .child(
                                            h_flex()
                                                .px_3()
                                                .py_1p5()
                                                .items_center()
                                                .justify_between()
                                                .gap_2()
                                                .when(has_files, |el| {
                                                    el.border_b_1().border_color(p.border_subtle)
                                                })
                                                .child(
                                                    h_flex()
                                                        .items_center()
                                                        .gap_2()
                                                        .text_size(px(11.5))
                                                        .text_color(p.text_secondary)
                                                        .child(
                                                            Icon::new(AssetIcon::Check)
                                                                .size(px(12.))
                                                                .text_color(p.success),
                                                        )
                                                        .child(if snap.checkpoint_id.is_some() {
                                                            t.worktree_verified
                                                        } else {
                                                            t.checkpoint_ready
                                                        }),
                                                )
                                                .child(
                                                    div()
                                                        .font_family(mono.clone())
                                                        .text_size(px(10.5))
                                                        .text_color(p.text_muted)
                                                        .child(branch.clone()),
                                                ),
                                        )
                                        .when(has_files, |el| {
                                            el.child(
                                                h_flex()
                                                    .id("kern-edited-files-row")
                                                    .px_3()
                                                    .py_1p5()
                                                    .items_center()
                                                    .justify_between()
                                                    .gap_2()
                                                    .cursor_pointer()
                                                    .border_b_1()
                                                    .border_color(p.border_subtle)
                                                    .hover(|s| s.bg(p.surface_hover.opacity(0.6)))
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        this.set_diff_open(true, window, cx);
                                                    }))
                                                    .child(
                                                        h_flex()
                                                            .items_center()
                                                            .gap_2()
                                                            .text_size(px(11.5))
                                                            .text_color(p.text_primary)
                                                            .child(
                                                                Icon::new(AssetIcon::FileDiff)
                                                                    .size(px(12.))
                                                                    .text_color(p.accent_brand),
                                                            )
                                                            .child(edited_title),
                                                    )
                                                    .child(
                                                        h_flex()
                                                            .items_center()
                                                            .gap_2()
                                                            .font_family(mono.clone())
                                                            .text_size(px(11.))
                                                            .child(
                                                                div()
                                                                    .text_color(p.diff_add)
                                                                    .child(format!(
                                                                        "+{}",
                                                                        self.diff_additions
                                                                    )),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_color(p.diff_del)
                                                                    .child(format!(
                                                                        "-{}",
                                                                        self.diff_deletions
                                                                    )),
                                                            )
                                                            .child(
                                                                div()
                                                                    .pl_1()
                                                                    .text_color(p.accent_brand)
                                                                    .child(t.view_diff_cta),
                                                            ),
                                                    ),
                                            )
                                            .child(
                                                v_flex()
                                                    .px_3()
                                                    .py_1p5()
                                                    .pl(px(28.))
                                                    .gap_1()
                                                    .bg(p.canvas.opacity(0.45))
                                                    .children(
                                                        self.diff_files
                                                            .iter()
                                                            .take(4)
                                                            .enumerate()
                                                            .map(|(fidx, file)| {
                                                                let path = file.path.clone();
                                                                h_flex()
                                                                    .id(SharedString::from(format!(
                                                                        "kern-file-{fidx}"
                                                                    )))
                                                                    .w_full()
                                                                    .items_center()
                                                                    .justify_between()
                                                                    .gap_2()
                                                                    .cursor_pointer()
                                                                    .font_family(mono.clone())
                                                                    .text_size(px(11.))
                                                                    .text_color(p.text_secondary)
                                                                    .hover(|s| {
                                                                        s.text_color(p.text_primary)
                                                                    })
                                                                    .on_click(cx.listener(
                                                                        move |this, _, window, cx| {
                                                                            this.focus_diff_file(
                                                                                path.clone(),
                                                                                window,
                                                                                cx,
                                                                            );
                                                                        },
                                                                    ))
                                                                    .child(
                                                                        div()
                                                                            .min_w_0()
                                                                            .truncate()
                                                                            .child(
                                                                                file.path.clone(),
                                                                            ),
                                                                    )
                                                                    .child(
                                                                        h_flex()
                                                                            .flex_shrink_0()
                                                                            .gap_1p5()
                                                                            .child(
                                                                                div()
                                                                                    .text_color(
                                                                                        p.diff_add,
                                                                                    )
                                                                                    .child(format!(
                                                                                        "+{}",
                                                                                        file.additions
                                                                                    )),
                                                                            )
                                                                            .child(
                                                                                div()
                                                                                    .text_color(
                                                                                        p.diff_del,
                                                                                    )
                                                                                    .child(format!(
                                                                                        "-{}",
                                                                                        file.deletions
                                                                                    )),
                                                                            ),
                                                                    )
                                                            }),
                                                    ),
                                            )
                                        }),
                                )
                            })
                            .when(is_working, |this| {
                                let label = match snap.phase.as_str() {
                                    "bootstrapping" => t.working_bootstrap,
                                    "restoring" => t.working_restore,
                                    _ => t.working_turn,
                                };
                                this.child(
                                    h_flex()
                                        .items_center()
                                        .gap_2()
                                        .px_3()
                                        .py_2()
                                        .rounded(RADIUS_MD)
                                        .bg(p.surface)
                                        .border_1()
                                        .border_color(p.border_subtle)
                                        .child(
                                            ProgressCircle::new("working-progress")
                                                .loading(true)
                                                .xsmall(),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12.))
                                                .font_medium()
                                                .text_color(p.text_secondary)
                                                .child(label),
                                        ),
                                )
                            })
                            .when_some(snap.last_error.clone(), |this, err| {
                                this.child(Alert::error("thread-error", err))
                            })
                            .when_some(snap.restore_result.clone(), |this, result| {
                                let text = self.lang.restore_result_text(&result);
                                let alert = if result == "restored" {
                                    Alert::success("restore-res", text)
                                } else {
                                    Alert::warning("restore-res", text)
                                };
                                this.child(alert)
                            }),
                    ),
            )
            .vertical_scrollbar(&self.transcript_scroll)
    }

    fn render_approval_banner(
        &self,
        snap: &ThreadSnapshot,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.lang.t();
        let p = self.palette();
        let mono = cx.theme().mono_font_family.clone();
        let option = snap.approval_option_id.clone().unwrap_or_default();

        div()
            .w_full()
            .flex_shrink_0()
            .max_w(px(720.))
            .mx_auto()
            .px_5()
            .pb_2()
            .child(
                h_flex()
                    .relative()
                    .w_full()
                    .pl_4()
                    .pr_3()
                    .py_2p5()
                    .rounded(RADIUS_LG)
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .overflow_hidden()
                    .bg(linear_gradient(
                        90.,
                        linear_color_stop(
                            p.accent_brand.opacity(if p.is_dark { 0.11 } else { 0.09 }),
                            0.,
                        ),
                        linear_color_stop(p.surface, 1.),
                    ))
                    .border_1()
                    .border_color(p.accent_brand.opacity(0.32))
                    .shadow(p.card_shadow())
                    .child(
                        div()
                            .absolute()
                            .left(px(4.))
                            .top(px(7.))
                            .bottom(px(7.))
                            .w(px(2.5))
                            .rounded_full()
                            .bg(p.accent_brand),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .child(
                                Icon::new(AssetIcon::ShieldAlert)
                                    .size(px(15.))
                                    .flex_shrink_0()
                                    .text_color(p.accent_brand),
                            )
                            .child(
                                v_flex()
                                    .gap(px(1.5))
                                    .min_w_0()
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .text_size(px(12.))
                                                    .font_medium()
                                                    .text_color(p.text_primary)
                                                    .child(t.approval_title),
                                            )
                                            .child(
                                                div()
                                                    .px_1p5()
                                                    .py(px(1.))
                                                    .rounded(RADIUS_SM)
                                                    .bg(p.accent_brand.opacity(0.14))
                                                    .border_1()
                                                    .border_color(p.accent_brand.opacity(0.28))
                                                    .font_family(mono)
                                                    .text_size(px(10.5))
                                                    .text_color(p.accent_brand)
                                                    .child(option),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(p.text_muted)
                                            .child(t.approval_subtitle),
                                    ),
                            ),
                    )
                    .child(
                        Button::new("approval-allow")
                            .primary()
                            .xsmall()
                            .h(px(26.))
                            .px_3()
                            .icon(AssetIcon::Check)
                            .label(t.allow)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.allow_pending(window, cx);
                            })),
                    ),
            )
    }

    fn render_composer(
        &self,
        thread: Option<&ThreadSnapshot>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette();
        let t = self.lang.t();
        let welcome = thread.is_none();
        let focused = self
            .composer_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        let kind = thread
            .and_then(|s| ProviderKind::parse(&s.provider))
            .unwrap_or(self.draft_provider);
        let full_access = thread.map_or(self.draft_full_access, |s| s.full_access);
        let busy = thread
            .is_some_and(|s| matches!(s.phase.as_str(), "bootstrapping" | "running" | "restoring"));
        let can_create = self.core.is_some()
            && self.workspace_is_git
            && is_binary_available(&self.binaries, kind);

        v_flex()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .when(!welcome, |el| el.max_w(px(740.)).mx_auto().px_5().pb_3p5())
            .child(
                v_flex()
                    .w_full()
                    .rounded(RADIUS_COMPOSER)
                    .overflow_hidden()
                    .bg(p.surface)
                    .border_1()
                    .border_color(if focused {
                        p.accent_brand.opacity(0.68)
                    } else {
                        p.border_strong
                    })
                    .shadow(p.composer_shadow())
                    .child(
                        div()
                            .px_3p5()
                            .when(welcome, |el| el.pt_3().pb_2())
                            .when(!welcome, |el| el.pt_2p5().pb_1p5())
                            .child(
                                Textarea::new(&self.composer_input)
                                    .appearance(false)
                                    .bordered(false)
                                    .text_size(px(13.5))
                                    .w_full(),
                            ),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .flex_wrap()
                            .bg(p.surface_recessed.opacity(0.32))
                            .border_t_1()
                            .border_color(p.border_subtle)
                            .px_2p5()
                            .py_2()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .flex_wrap()
                                    .child(
                                        div()
                                            .w(px(116.))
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
                                                Select::new(&self.provider_select)
                                                    .id("composer-provider")
                                                    .with_size(Size::Size(px(15.)))
                                                    .menu_width(px(184.))
                                                    .icon(Icon::new(AssetIcon::ChevronDown))
                                                    .h(px(28.))
                                                    .appearance(false),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .w(px(164.))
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
                                                Select::new(&self.model_select)
                                                    .id("composer-model")
                                                    .with_size(Size::Size(px(15.)))
                                                    .menu_width(px(292.))
                                                    .placeholder(t.model_placeholder)
                                                    .search_placeholder(t.model_search_placeholder)
                                                    .highlight_matches(true)
                                                    .icon(Icon::new(AssetIcon::ChevronDown))
                                                    .h(px(28.))
                                                    .appearance(false),
                                            ),
                                    )
                                    .when(!self.effort_levels.is_empty(), |el| {
                                        el.child(
                                            div()
                                                .w(px(136.))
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
                                                    Select::new(&self.effort_select)
                                                        .id("composer-effort")
                                                        .with_size(Size::Size(px(15.)))
                                                        .menu_width(px(188.))
                                                        .icon(Icon::new(AssetIcon::ChevronDown))
                                                        .h(px(28.))
                                                        .appearance(false),
                                                ),
                                        )
                                    })
                                    .child(
                                        Button::new("full-access")
                                            .ghost()
                                            .small()
                                            .h(px(30.))
                                            .px_2()
                                            .border_1()
                                            .icon(if full_access {
                                                AssetIcon::Zap
                                            } else {
                                                AssetIcon::ShieldCheck
                                            })
                                            .label(if full_access {
                                                t.full_access
                                            } else {
                                                t.standard_access
                                            })
                                            .tooltip(if full_access {
                                                t.standard_access.to_string()
                                            } else {
                                                self.lang.full_access_desc(kind)
                                            })
                                            .when(full_access, |el| {
                                                el.bg(p.accent_brand.opacity(0.13))
                                                    .border_color(p.accent_brand.opacity(0.36))
                                                    .text_color(p.accent_brand)
                                            })
                                            .when(!full_access, |el| {
                                                el.bg(p.surface_recessed)
                                                    .border_color(p.border_subtle)
                                            })
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.toggle_full_access(!full_access, window, cx)
                                            })),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .ml_auto()
                                    .gap_1p5()
                                    .items_center()
                                    .when(welcome, |el| {
                                        el.child(
                                            Button::new("blank")
                                                .secondary()
                                                .small()
                                                .h(px(30.))
                                                .px_3()
                                                .label(t.create_empty_thread)
                                                .disabled(!can_create)
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.create_thread(None, window, cx)
                                                })),
                                        )
                                    })
                                    .child(if busy {
                                        Button::new("stop")
                                            .danger()
                                            .small()
                                            .h(px(30.))
                                            .px_3()
                                            .icon(AssetIcon::Square)
                                            .label(t.stop)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.cancel_turn(window, cx)
                                            }))
                                    } else {
                                        Button::new("send")
                                            .primary()
                                            .small()
                                            .h(px(30.))
                                            .px_3()
                                            .icon(AssetIcon::ArrowUp)
                                            .label(t.send)
                                            .disabled(welcome && !can_create)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.submit_composer(window, cx)
                                            }))
                                    }),
                            ),
                    ),
            )
    }

    fn render_diff_drawer(
        &self,
        single_pane: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.lang.t();
        let p = self.palette();
        let mono = cx.theme().mono_font_family.clone();
        let is_unified = self.diff_mode == DiffMode::Unified;
        let active_file = self
            .selected_diff_file
            .as_deref()
            .and_then(|path| self.diff_files.iter().find(|f| f.path == path))
            .or_else(|| self.diff_files.first())
            .cloned();

        v_flex()
            .id("diff-drawer")
            .when(single_pane, |el| el.flex_1().min_w_0())
            .when(!single_pane, |el| {
                el.w(relative(0.36)).max_w(px(468.)).min_w(px(336.))
            })
            .h_full()
            .flex_shrink_0()
            .bg(p.diff_bg)
            .border_l_1()
            .border_color(p.border_subtle)
            .child(
                h_flex()
                    .h(px(34.))
                    .flex_shrink_0()
                    .items_stretch()
                    .justify_between()
                    .bg(p.sidebar)
                    .border_b_1()
                    .border_color(p.border_subtle)
                    .pr_1p5()
                    .child(if self.diff_files.is_empty() {
                        h_flex()
                            .px_3()
                            .items_center()
                            .gap_1p5()
                            .child(
                                Icon::new(AssetIcon::FileDiff)
                                    .size(px(12.5))
                                    .text_color(p.accent_brand),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_medium()
                                    .text_color(p.text_primary)
                                    .child(t.changes_title),
                            )
                            .into_any_element()
                    } else {
                        let extra = self.diff_files.len().saturating_sub(3);
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .items_stretch()
                            .children(self.diff_files.iter().take(3).enumerate().map(
                                |(idx, file)| {
                                    let selected =
                                        active_file.as_ref().is_some_and(|a| a.path == file.path);
                                    let path = file.path.clone();
                                    h_flex()
                                        .id(SharedString::from(format!("diff-tab-{idx}")))
                                        .h_full()
                                        .px_2p5()
                                        .gap_1p5()
                                        .items_center()
                                        .cursor_pointer()
                                        .border_r_1()
                                        .border_color(p.border_subtle)
                                        .border_b_2()
                                        .when(selected, |el| {
                                            el.bg(p.diff_bg)
                                                .border_color(p.accent_brand)
                                                .text_color(p.text_primary)
                                        })
                                        .when(!selected, |el| {
                                            el.border_color(p.sidebar.opacity(0.))
                                                .text_color(p.text_muted)
                                                .hover(|s| s.text_color(p.text_secondary))
                                        })
                                        .font_family(mono.clone())
                                        .text_size(px(11.))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.focus_diff_file(path.clone(), window, cx);
                                        }))
                                        .child(
                                            div()
                                                .max_w(px(110.))
                                                .truncate()
                                                .child(file.name.clone()),
                                        )
                                        .when(file.additions > 0, |el| {
                                            el.child(
                                                div()
                                                    .text_size(px(10.))
                                                    .text_color(p.diff_add)
                                                    .child(format!("+{}", file.additions)),
                                            )
                                        })
                                },
                            ))
                            .when(extra > 0, |el| {
                                el.child(
                                    h_flex()
                                        .px_2()
                                        .items_center()
                                        .font_family(mono.clone())
                                        .text_size(px(10.))
                                        .text_color(p.text_muted)
                                        .child(format!("+{extra}")),
                                )
                            })
                            .into_any_element()
                    })
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1p5()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_0p5()
                                    .p(px(2.))
                                    .rounded(RADIUS_MD)
                                    .bg(p.surface_recessed)
                                    .border_1()
                                    .border_color(p.border_subtle)
                                    .child(
                                        div()
                                            .id("diff-mode-unified")
                                            .px_2()
                                            .py(px(2.))
                                            .rounded(RADIUS_SM)
                                            .cursor_pointer()
                                            .text_size(px(11.))
                                            .line_height(px(14.))
                                            .when(is_unified, |el| {
                                                el.bg(p.surface)
                                                    .font_medium()
                                                    .text_color(p.text_primary)
                                            })
                                            .when(!is_unified, |el| {
                                                el.text_color(p.text_muted)
                                                    .hover(|s| s.text_color(p.text_secondary))
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.set_diff_mode(DiffMode::Unified, cx);
                                            }))
                                            .child(t.unified),
                                    )
                                    .child(
                                        div()
                                            .id("diff-mode-split")
                                            .px_2()
                                            .py(px(2.))
                                            .rounded(RADIUS_SM)
                                            .cursor_pointer()
                                            .text_size(px(11.))
                                            .line_height(px(14.))
                                            .when(!is_unified, |el| {
                                                el.bg(p.surface)
                                                    .font_medium()
                                                    .text_color(p.text_primary)
                                            })
                                            .when(is_unified, |el| {
                                                el.text_color(p.text_muted)
                                                    .hover(|s| s.text_color(p.text_secondary))
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.set_diff_mode(DiffMode::Split, cx);
                                            }))
                                            .child(t.split),
                                    ),
                            )
                            .child(
                                Button::new("diff-refresh")
                                    .ghost()
                                    .xsmall()
                                    .h(px(24.))
                                    .w(px(24.))
                                    .icon(AssetIcon::RefreshCw)
                                    .tooltip(t.refresh_diff)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.refresh_diff(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("diff-close")
                                    .ghost()
                                    .xsmall()
                                    .h(px(24.))
                                    .w(px(24.))
                                    .icon(AssetIcon::X)
                                    .tooltip(t.close)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.diff_open = false;
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .when_some(active_file, |el, file| {
                let spaced_path = file.path.replace('/', " / ");
                el.child(
                    h_flex()
                        .h(px(26.))
                        .px_3()
                        .flex_shrink_0()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .border_b_1()
                        .border_color(p.border_subtle)
                        .font_family(mono.clone())
                        .text_size(px(10.5))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_color(p.text_muted)
                                .child(spaced_path),
                        )
                        .child(
                            h_flex()
                                .flex_shrink_0()
                                .gap_1p5()
                                .child(
                                    div()
                                        .text_color(p.diff_add)
                                        .child(format!("+{}", file.additions)),
                                )
                                .child(
                                    div()
                                        .text_color(p.diff_del)
                                        .child(format!("-{}", file.deletions)),
                                ),
                        ),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .bg(p.diff_bg)
                    .child(if self.diff_file_count > 0 {
                        Diff::new(&self.diff_state)
                            .size_full()
                            .soft_wrap(true)
                            .into_any_element()
                    } else if let Some(note) = &self.diff_fallback_note {
                        div()
                            .id("diff-note-scroll")
                            .size_full()
                            .overflow_y_scrollbar()
                            .p_3()
                            .child(
                                div()
                                    .p_2p5()
                                    .rounded(RADIUS_MD)
                                    .bg(p.surface)
                                    .border_1()
                                    .border_color(p.border_subtle)
                                    .font_family(mono.clone())
                                    .text_size(px(11.5))
                                    .text_color(p.text_secondary)
                                    .child(self.lang.git_note_text(note)),
                            )
                            .into_any_element()
                    } else {
                        Empty::new()
                            .size_full()
                            .header(
                                EmptyHeader::new()
                                    .media(
                                        EmptyMedia::new()
                                            .with_variant(EmptyMediaVariant::Icon)
                                            .child(Icon::new(AssetIcon::CircleCheck)),
                                    )
                                    .title(EmptyTitle::new().child(t.clean_worktree_title))
                                    .description(
                                        EmptyDescription::new().child(t.clean_worktree_desc),
                                    ),
                            )
                            .into_any_element()
                    }),
            )
            .child({
                let commit_focused = self
                    .commit_input
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window);
                v_flex()
                    .p_2p5()
                    .gap_2()
                    .bg(p.sidebar)
                    .border_t_1()
                    .border_color(p.border_subtle)
                    .child(
                        div()
                            .w_full()
                            .rounded(RADIUS_MD)
                            .overflow_hidden()
                            .bg(p.surface)
                            .border_1()
                            .border_color(if commit_focused {
                                p.accent_brand.opacity(0.68)
                            } else {
                                p.border_strong
                            })
                            .px_2p5()
                            .py_1p5()
                            .child(
                                Textarea::new(&self.commit_input)
                                    .appearance(false)
                                    .bordered(false)
                                    .text_size(px(13.))
                                    .w_full(),
                            ),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(if self.diff_file_count > 0 {
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .font_family(mono.clone())
                                    .text_size(px(10.5))
                                    .text_color(p.text_muted)
                                    .child(self.lang.files_count_label(self.diff_file_count))
                                    .child("·")
                                    .child(
                                        div()
                                            .text_color(p.diff_add)
                                            .child(format!("+{}", self.diff_additions)),
                                    )
                                    .child(
                                        div()
                                            .text_color(p.diff_del)
                                            .child(format!("-{}", self.diff_deletions)),
                                    )
                                    .into_any_element()
                            } else {
                                div()
                                    .font_family(mono.clone())
                                    .text_size(px(10.5))
                                    .text_color(p.text_muted)
                                    .child(t.clean_worktree_title)
                                    .into_any_element()
                            })
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .child(
                                        Button::new("git-push")
                                            .secondary()
                                            .small()
                                            .h(px(27.))
                                            .px_2p5()
                                            .icon(AssetIcon::Upload)
                                            .label(t.push)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.push_changes(window, cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("git-commit")
                                            .primary()
                                            .small()
                                            .h(px(27.))
                                            .px_3()
                                            .icon(AssetIcon::GitCommitHorizontal)
                                            .label(t.commit)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.commit_changes(window, cx);
                                            })),
                                    ),
                            ),
                    )
            })
    }

    fn render_usage_view(&self, _window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.lang.t();
        let p = self.palette();
        let mono = cx.theme().mono_font_family.clone();
        let lang = self.lang;

        let total_tokens: u64 = self.provider_usages.iter().map(|u| u.total_tokens).sum();
        let total_in: u64 = self.provider_usages.iter().map(|u| u.input_tokens).sum();
        let total_cached: u64 = self
            .provider_usages
            .iter()
            .map(|u| u.cached_input_tokens)
            .sum();
        let total_out: u64 = self.provider_usages.iter().map(|u| u.output_tokens).sum();
        let total_cost: f64 = self
            .provider_usages
            .iter()
            .filter(|u| u.has_cost)
            .map(|u| u.cost_usd)
            .sum();
        let has_any_cost = self.provider_usages.iter().any(|u| u.has_cost);
        let any_estimated = self
            .provider_usages
            .iter()
            .any(|u| u.has_cost && u.cost_estimated);
        let total_turns: u64 = self.provider_usages.iter().map(|u| u.turns).sum();
        let ready_count = PROVIDERS
            .iter()
            .filter(|k| is_binary_available(&self.binaries, **k))
            .count();

        let mut peak_pct: f64 = 0.0;
        let mut peak_label = String::from("—");
        for u in &self.provider_usages {
            for win in &u.rate_limits {
                if win.used_percent >= peak_pct {
                    peak_pct = win.used_percent;
                    peak_label = format!(
                        "{} · {}",
                        provider_display_name(u.provider),
                        localize_limit_label(&win.label, lang)
                    );
                }
            }
        }

        let token_sub = if total_in > 0 || total_out > 0 {
            let (in_lbl, cache_lbl, out_lbl) = match lang {
                Lang::Zh => ("入", "缓", "出"),
                Lang::En => ("In", "Cache", "Out"),
            };
            if total_cached > 0 {
                format!(
                    "{in_lbl} {} · {cache_lbl} {} · {out_lbl} {}",
                    format_tokens(total_in),
                    format_tokens(total_cached),
                    format_tokens(total_out),
                )
            } else {
                format!(
                    "{in_lbl} {} · {out_lbl} {}",
                    format_tokens(total_in),
                    format_tokens(total_out),
                )
            }
        } else {
            format!("{} {}", format_tokens(total_tokens), t.usage_tokens_unit)
        };

        let period_label = self.lang.usage_period_label(self.usage_period);
        let active_period_threads = if self.usage_period == UsagePeriod::All {
            self.threads.len()
        } else {
            self.period_thread_usages.len()
        };

        let mut ranked_threads: Vec<(&ThreadSnapshot, ThreadUsage)> = self
            .threads
            .iter()
            .filter_map(|snap| {
                if self.usage_period == UsagePeriod::All {
                    let usage = self
                        .period_thread_usages
                        .get(&snap.id)
                        .cloned()
                        .unwrap_or_else(|| snap.usage.clone());
                    Some((snap, usage))
                } else {
                    self.period_thread_usages
                        .get(&snap.id)
                        .cloned()
                        .map(|u| (snap, u))
                }
            })
            .collect();
        ranked_threads.sort_by(|a, b| {
            b.1.effective_total_tokens()
                .cmp(&a.1.effective_total_tokens())
        });

        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(p.canvas)
            .overflow_hidden()
            .child(self.render_top_glow(p))
            .child(
                v_flex()
                    .id("usage-scroll")
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .px(px(28.))
                    .py(px(20.))
                    .child(
                        v_flex()
                            .w_full()
                            .max_w(px(880.))
                            .mx_auto()
                            .gap(px(14.))
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_end()
                                    .justify_between()
                                    .gap_4()
                                    .child(
                                        v_flex()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .text_size(px(18.))
                                                    .font_semibold()
                                                    .text_color(p.text_primary)
                                                    .child(t.usage_title),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.))
                                                    .text_color(p.text_muted)
                                                    .child(t.usage_subtitle),
                                            ),
                                    )
                                    .child(
                                        Button::new("usage-refresh-limits")
                                            .secondary()
                                            .small()
                                            .h(px(28.))
                                            .px_2p5()
                                            .icon(AssetIcon::RefreshCw)
                                            .label(t.refresh_limits)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.refresh_usage_limits(window, cx);
                                            })),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .justify_between()
                                    .gap_3()
                                    .child(h_flex().items_center().gap_1p5().children(
                                        UsagePeriod::ALL.into_iter().map(|period| {
                                            let selected = self.usage_period == period;
                                            let lbl = self.lang.usage_period_label(period);
                                            div()
                                                .id(SharedString::from(format!(
                                                    "usage-period-{}",
                                                    period.as_str()
                                                )))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .h(px(28.))
                                                .px_3()
                                                .rounded(RADIUS_MD)
                                                .cursor_pointer()
                                                .border_1()
                                                .text_size(px(11.5))
                                                .line_height(px(14.))
                                                .when(selected, |el| {
                                                    el.bg(p.accent_brand.opacity(0.12))
                                                        .border_color(p.accent_brand.opacity(0.72))
                                                        .font_medium()
                                                        .text_color(p.text_primary)
                                                })
                                                .when(!selected, |el| {
                                                    el.bg(p.surface_recessed)
                                                        .border_color(p.border_subtle)
                                                        .text_color(p.text_muted)
                                                        .hover(|s| {
                                                            s.bg(p.surface_hover)
                                                                .border_color(p.border_strong)
                                                                .text_color(p.text_primary)
                                                        })
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.set_usage_period(period, cx);
                                                }))
                                                .child(lbl)
                                        }),
                                    ))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(10.5))
                                            .text_color(p.text_muted.opacity(0.85))
                                            .child(t.usage_period_live_hint),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .w_full()
                                    .rounded(RADIUS_LG)
                                    .overflow_hidden()
                                    .bg(p.surface)
                                    .border_1()
                                    .border_color(p.border_subtle)
                                    .shadow(p.card_shadow())
                                    .child(self.render_kpi_cell(
                                        format!("{} · {period_label}", t.kpi_total_tokens),
                                        format_tokens(total_tokens),
                                        token_sub,
                                        None,
                                        true,
                                        cx,
                                    ))
                                    .child(self.render_kpi_cell(
                                        format!("{} · {period_label}", t.kpi_total_cost),
                                        if has_any_cost {
                                            format_usd(total_cost, any_estimated)
                                        } else {
                                            "$0.00".into()
                                        },
                                        if self.pricing_status.model_count > 0 {
                                            self.lang.usage_live_pricing_sub(
                                                self.pricing_status.model_count,
                                            )
                                        } else {
                                            t.usage_cost_sub.into()
                                        },
                                        None,
                                        true,
                                        cx,
                                    ))
                                    .child(self.render_kpi_cell(
                                        t.kpi_peak_limit.into(),
                                        if peak_label == "—" {
                                            "—".into()
                                        } else {
                                            format!("{}%", peak_pct.round() as u64)
                                        },
                                        peak_label,
                                        (peak_pct > 0.0).then_some(peak_pct),
                                        true,
                                        cx,
                                    ))
                                    .child(self.render_kpi_cell(
                                        format!("{} · {period_label}", t.kpi_activity),
                                        format!(
                                            "{} {} · {} {}",
                                            active_period_threads,
                                            t.usage_threads_unit,
                                            total_turns,
                                            t.usage_turns_unit
                                        ),
                                        format!(
                                            "{}/{} {}",
                                            ready_count,
                                            PROVIDERS.len(),
                                            t.ready_short
                                        ),
                                        None,
                                        false,
                                        cx,
                                    )),
                            )
                            .child(
                                v_flex()
                                    .w_full()
                                    .gap_2()
                                    .child(
                                        div()
                                            .font_family(mono.clone())
                                            .text_size(px(10.5))
                                            .font_medium()
                                            .text_color(p.text_muted)
                                            .child(format!(
                                                "{} · {period_label}",
                                                t.usage_agents_section
                                            )),
                                    )
                                    .children(
                                        self.provider_usages
                                            .iter()
                                            .filter(|summary| {
                                                !self.prefs.agent(summary.provider).hidden
                                                    || summary.total_tokens > 0
                                                    || summary.turns > 0
                                            })
                                            .map(|summary| {
                                                self.render_agent_usage_card(summary, cx)
                                            }),
                                    ),
                            )
                            .child(
                                v_flex()
                                    .w_full()
                                    .gap_2()
                                    .pb_4()
                                    .child(
                                        div()
                                            .font_family(mono.clone())
                                            .text_size(px(10.5))
                                            .font_medium()
                                            .text_color(p.text_muted)
                                            .child(format!(
                                                "{} · {period_label}",
                                                t.usage_threads_section
                                            )),
                                    )
                                    .child(if ranked_threads.is_empty() {
                                        div()
                                            .w_full()
                                            .rounded(RADIUS_LG)
                                            .bg(p.surface)
                                            .border_1()
                                            .border_color(p.border_subtle)
                                            .shadow(p.card_shadow())
                                            .px_4()
                                            .py_3()
                                            .text_size(px(12.))
                                            .text_color(p.text_muted)
                                            .child(if self.threads.is_empty() {
                                                t.usage_no_threads
                                            } else {
                                                t.usage_no_period_threads
                                            })
                                            .into_any_element()
                                    } else {
                                        v_flex()
                                            .w_full()
                                            .rounded(RADIUS_LG)
                                            .overflow_hidden()
                                            .bg(p.surface)
                                            .border_1()
                                            .border_color(p.border_subtle)
                                            .shadow(p.card_shadow())
                                            .children(ranked_threads.into_iter().enumerate().map(
                                                |(idx, (snap, period_usage))| {
                                                    let kind = ProviderKind::parse(&snap.provider)
                                                        .unwrap_or(ProviderKind::Codex);
                                                    let tid = snap.id.clone();
                                                    let used =
                                                        period_usage.effective_total_tokens();
                                                    let ctx_text =
                                                        if self.usage_period == UsagePeriod::All {
                                                            match snap.usage.context_limit {
                                                                Some(lim) if lim > 0 => {
                                                                    let pct = snap
                                                                        .usage
                                                                        .context_percent()
                                                                        .unwrap_or(0.0);
                                                                    format!(
                                                                        "{} / {} ({}%)",
                                                                        format_tokens(used),
                                                                        format_tokens(lim),
                                                                        pct.round() as u64
                                                                    )
                                                                }
                                                                _ => format_tokens(used),
                                                            }
                                                        } else {
                                                            match snap.usage.context_percent() {
                                                                Some(pct) => format!(
                                                                    "{} tok · {} {}%",
                                                                    format_tokens(used),
                                                                    t.usage_context_short,
                                                                    pct.round() as u64
                                                                ),
                                                                None => format!(
                                                                    "{} tok",
                                                                    format_tokens(used)
                                                                ),
                                                            }
                                                        };
                                                    let cost_text = period_usage
                                                        .cost_usd
                                                        .map(|c| {
                                                            format_usd(
                                                                c,
                                                                period_usage.cost_estimated,
                                                            )
                                                        })
                                                        .unwrap_or_else(|| "—".into());
                                                    h_flex()
                                                        .id(("usage-thread-row", idx))
                                                        .w_full()
                                                        .px_3p5()
                                                        .py_2()
                                                        .items_center()
                                                        .justify_between()
                                                        .gap_3()
                                                        .cursor_pointer()
                                                        .when(idx > 0, |el| {
                                                            el.border_t_1()
                                                                .border_color(p.border_subtle)
                                                        })
                                                        .hover(|s| s.bg(p.surface_hover))
                                                        .on_click(cx.listener(
                                                            move |this, _, window, cx| {
                                                                this.select_thread(
                                                                    tid.clone(),
                                                                    window,
                                                                    cx,
                                                                );
                                                            },
                                                        ))
                                                        .child(
                                                            h_flex()
                                                                .flex_1()
                                                                .min_w_0()
                                                                .items_center()
                                                                .gap_2()
                                                                .child(provider_icon(
                                                                    kind,
                                                                    px(13.),
                                                                    p.is_dark,
                                                                    true,
                                                                ))
                                                                .child(
                                                                    div()
                                                                        .flex_1()
                                                                        .min_w_0()
                                                                        .truncate()
                                                                        .text_size(px(12.))
                                                                        .text_color(p.text_primary)
                                                                        .child(thread_title(snap)),
                                                                )
                                                                .when_some(
                                                                    snap.model.clone(),
                                                                    |el, m| {
                                                                        el.child(
                                                                            div()
                                                                                .flex_shrink_0()
                                                                                .font_family(
                                                                                    mono.clone(),
                                                                                )
                                                                                .text_size(px(10.5))
                                                                                .text_color(
                                                                                    p.text_muted,
                                                                                )
                                                                                .child(m),
                                                                        )
                                                                    },
                                                                ),
                                                        )
                                                        .child(
                                                            h_flex()
                                                                .flex_shrink_0()
                                                                .items_center()
                                                                .gap_3()
                                                                .font_family(mono.clone())
                                                                .text_size(px(11.))
                                                                .child(
                                                                    div()
                                                                        .text_color(
                                                                            p.text_secondary,
                                                                        )
                                                                        .child(ctx_text),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .min_w(px(54.))
                                                                        .text_right()
                                                                        .text_color(p.accent_brand)
                                                                        .child(cost_text),
                                                                ),
                                                        )
                                                },
                                            ))
                                            .into_any_element()
                                    }),
                            ),
                    ),
            )
    }

    fn render_kpi_cell(
        &self,
        label: String,
        value: String,
        sub: String,
        bar_pct: Option<f64>,
        border_right: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette();
        let mono = cx.theme().mono_font_family.clone();
        v_flex()
            .flex_1()
            .min_w_0()
            .px_3p5()
            .py_3()
            .gap_1()
            .when(border_right, |el| {
                el.border_r_1().border_color(p.border_subtle)
            })
            .child(
                div()
                    .font_family(mono.clone())
                    .text_size(px(10.))
                    .text_color(p.text_muted)
                    .child(label),
            )
            .child(
                div()
                    .font_family(mono.clone())
                    .text_size(px(17.))
                    .font_semibold()
                    .text_color(p.text_primary)
                    .truncate()
                    .child(value),
            )
            .when_some(bar_pct, |el, pct| {
                el.child(self.render_meter_bar(pct, px(3.)))
            })
            .child(
                div()
                    .font_family(mono)
                    .text_size(px(10.5))
                    .text_color(p.text_muted)
                    .truncate()
                    .child(sub),
            )
    }

    fn render_agent_usage_card(
        &self,
        summary: &ProviderUsageSummary,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let t = self.lang.t();
        let p = self.palette();
        let mono = cx.theme().mono_font_family.clone();
        let kind = summary.provider;
        let available = is_binary_available(&self.binaries, kind);

        let cost_label = if summary.has_cost {
            format_usd(summary.cost_usd, summary.cost_estimated)
        } else {
            "—".to_string()
        };
        let cost_tag = if !summary.has_cost {
            None
        } else if summary.cost_estimated {
            Some(t.usage_estimated)
        } else {
            Some(t.usage_reported)
        };

        let breakdown_line = if summary.input_tokens > 0 || summary.output_tokens > 0 {
            let mut parts = vec![
                format!("{} {}", t.usage_input, format_tokens(summary.input_tokens)),
                format!(
                    "{} {}",
                    t.usage_output,
                    format_tokens(summary.output_tokens)
                ),
            ];
            if summary.cached_input_tokens > 0 {
                parts.insert(
                    1,
                    format!(
                        "{} {}",
                        t.usage_cached,
                        format_tokens(summary.cached_input_tokens)
                    ),
                );
            }
            if summary.reasoning_tokens > 0 {
                parts.push(format!(
                    "{} {}",
                    t.usage_reasoning,
                    format_tokens(summary.reasoning_tokens)
                ));
            }
            Some(parts.join(" · "))
        } else if summary.total_tokens > 0 {
            Some(t.usage_combined_tokens.to_string())
        } else {
            None
        };

        v_flex()
            .w_full()
            .rounded(RADIUS_LG)
            .bg(p.surface)
            .border_1()
            .border_color(p.border_subtle)
            .shadow(p.card_shadow())
            .px_4()
            .py_3()
            .gap_2()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .child(provider_icon(kind, px(16.), p.is_dark, available))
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
                                    .bg(p.surface_recessed)
                                    .font_family(mono.clone())
                                    .text_size(px(10.))
                                    .text_color(if available { p.success } else { p.text_muted })
                                    .child(if available {
                                        t.ready_short
                                    } else {
                                        t.missing_short
                                    }),
                            )
                            .when_some(summary.plan.clone(), |el, plan| {
                                el.child(
                                    div()
                                        .px_1p5()
                                        .py(px(1.))
                                        .rounded(RADIUS_SM)
                                        .bg(p.accent_brand.opacity(0.14))
                                        .border_1()
                                        .border_color(p.accent_brand.opacity(0.30))
                                        .font_family(mono.clone())
                                        .text_size(px(10.))
                                        .text_color(p.accent_brand)
                                        .child(plan.to_ascii_uppercase()),
                                )
                            })
                            .child(
                                div()
                                    .font_family(mono.clone())
                                    .text_size(px(10.5))
                                    .text_color(p.text_muted)
                                    .child(format!(
                                        "{} {} · {} {}",
                                        summary.threads,
                                        t.usage_threads_unit,
                                        summary.turns,
                                        t.usage_turns_unit
                                    )),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_2p5()
                            .font_family(mono.clone())
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_semibold()
                                    .text_color(p.text_primary)
                                    .child(format!("{} tok", format_tokens(summary.total_tokens))),
                            )
                            .child(div().text_color(p.border_strong).child("·"))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_semibold()
                                    .text_color(if summary.has_cost {
                                        p.accent_brand
                                    } else {
                                        p.text_muted
                                    })
                                    .child(cost_label),
                            )
                            .when_some(cost_tag, |el, tag| {
                                el.child(
                                    div()
                                        .px_1p5()
                                        .py(px(0.5))
                                        .rounded(RADIUS_SM)
                                        .bg(p.surface_recessed)
                                        .text_size(px(9.5))
                                        .text_color(p.text_muted)
                                        .child(tag),
                                )
                            }),
                    ),
            )
            .when_some(breakdown_line, |el, line| {
                el.child(
                    div()
                        .font_family(mono.clone())
                        .text_size(px(10.5))
                        .text_color(p.text_secondary)
                        .child(line),
                )
            })
            .child(
                v_flex()
                    .w_full()
                    .gap_2()
                    .pt_1p5()
                    .border_t_1()
                    .border_color(p.border_subtle)
                    .when(summary.rate_limits.len() == 1, |el| {
                        let win = &summary.rate_limits[0];
                        el.child(self.render_limit_window_item(win, cx))
                    })
                    .when(summary.rate_limits.len() >= 2, |el| {
                        el.children(summary.rate_limits.chunks(2).map(|pair| {
                            h_flex()
                                .w_full()
                                .gap_4()
                                .items_start()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(self.render_limit_window_item(&pair[0], cx)),
                                )
                                .child(if let Some(second) = pair.get(1) {
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(self.render_limit_window_item(second, cx))
                                } else {
                                    div().flex_1().min_w_0()
                                })
                        }))
                    })
                    .when(summary.rate_limits.is_empty(), |el| {
                        let note = if available {
                            t.usage_probe_codex_note
                        } else {
                            t.usage_no_quota_note
                        };
                        el.child(
                            div()
                                .text_size(px(10.5))
                                .text_color(p.text_muted.opacity(0.85))
                                .child(note),
                        )
                    }),
            )
    }

    fn render_limit_window_item(
        &self,
        win: &RateLimitWindow,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let reset = win
            .resets_at
            .map(|ts| format_reset_countdown(ts, self.lang));
        self.render_limit_row(
            localize_limit_label(&win.label, self.lang),
            win.used_percent,
            reset,
            cx,
        )
    }

    fn render_limit_row(
        &self,
        label: String,
        pct: f64,
        reset: Option<String>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette();
        let mono = cx.theme().mono_font_family.clone();
        let pct_color = if pct >= 85.0 {
            p.danger
        } else if pct >= 65.0 {
            p.warning
        } else {
            p.text_primary
        };
        v_flex()
            .w_full()
            .gap_1()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(11.))
                            .text_color(p.text_secondary)
                            .child(label),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1()
                            .font_family(mono)
                            .text_size(px(10.5))
                            .child(
                                div()
                                    .font_semibold()
                                    .text_color(pct_color)
                                    .child(format!("{}%", pct.round() as u64)),
                            )
                            .when_some(reset, |el, r| {
                                el.child(div().text_color(p.border_strong).child("·"))
                                    .child(div().text_color(p.text_muted).child(r))
                            }),
                    ),
            )
            .child(self.render_meter_bar(pct, px(4.)))
    }

    fn render_meter_bar(&self, pct: f64, height: gpui_kit::Pixels) -> impl IntoElement {
        let p = self.palette();
        let clamped = pct.clamp(0.0, 100.0);
        let fill = meter_color(p, clamped);
        div()
            .w_full()
            .h(height)
            .rounded_full()
            .bg(p.surface_recessed)
            .overflow_hidden()
            .when(clamped > 0.0, |el| {
                el.child(
                    div()
                        .h_full()
                        .rounded_full()
                        .w(relative((clamped / 100.0) as f32))
                        .bg(fill),
                )
            })
    }

    fn render_status_bar(&self, snap: &ThreadSnapshot, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.lang.t();
        let p = self.palette();
        let mono = cx.theme().mono_font_family.clone();
        let provider_kind = ProviderKind::parse(&snap.provider);
        let full_access_label = snap
            .full_access
            .then(|| provider_kind.map(|k| self.lang.full_access_desc(k)))
            .flatten();

        let used_toks = snap.usage.effective_total_tokens();
        let ctx_pct = snap.usage.context_percent().unwrap_or(0.0);
        let tok_text = match snap.usage.context_limit {
            Some(lim) if lim > 0 => format!(
                "{} / {} ({}%)",
                format_tokens(used_toks),
                format_tokens(lim),
                ctx_pct.round() as u64
            ),
            _ => format!("{} tok", format_tokens(used_toks)),
        };
        let cost_text = snap
            .usage
            .cost_usd
            .filter(|&c| c > 0.0)
            .map(|c| format_usd(c, snap.usage.cost_estimated));
        let top_rate_limit: Option<&RateLimitWindow> = provider_kind
            .and_then(|k| self.provider_usage_of(k))
            .and_then(|u| {
                let want_gemini = provider_kind == Some(ProviderKind::Antigravity)
                    && snap
                        .model
                        .as_deref()
                        .map(|m| {
                            let lower = m.to_ascii_lowercase();
                            !lower.contains("claude") && !lower.contains("gpt")
                        })
                        .unwrap_or(true);
                let preferred = if want_gemini {
                    u.rate_limits
                        .iter()
                        .filter(|w| w.id.to_ascii_lowercase().starts_with("gemini"))
                        .max_by(|a, b| {
                            a.used_percent
                                .partial_cmp(&b.used_percent)
                                .unwrap_or(std::cmp::Ordering::Equal)
                        })
                } else {
                    None
                };
                preferred.or_else(|| {
                    u.rate_limits.iter().max_by(|a, b| {
                        a.used_percent
                            .partial_cmp(&b.used_percent)
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                })
            });
        let rate_text = top_rate_limit.map(|w| {
            format!(
                "{} {}%",
                short_limit_label(&w.label, self.lang),
                w.used_percent.round() as u64
            )
        });
        let rate_pct = top_rate_limit.map(|w| w.used_percent).unwrap_or(0.0);
        let usage_tip = t.usage_view_tooltip;

        h_flex()
            .w_full()
            .h(px(26.))
            .px_3()
            .gap_4()
            .flex_shrink_0()
            .bg(p.status_bar)
            .border_t_1()
            .border_color(p.border_subtle)
            .items_center()
            .justify_between()
            .font_family(mono.clone())
            .text_color(p.text_muted)
            .text_size(px(10.5))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2p5()
                    .items_center()
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .gap_1()
                            .items_center()
                            .child(Icon::new(AssetIcon::GitBranch).size(px(10.5)))
                            .child(branch_name(&snap.id)),
                    )
                    .when(self.diff_file_count > 0, |el| {
                        el.child(
                            div()
                                .flex_shrink_0()
                                .child(self.lang.files_count_label(self.diff_file_count)),
                        )
                    })
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(p.text_muted.opacity(0.75))
                            .child(
                                snap.worktree
                                    .clone()
                                    .unwrap_or_else(|| snap.workspace.clone()),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap_3()
                    .items_center()
                    .when_some(self.status_notice.as_ref(), |el, notice| {
                        el.child(
                            div()
                                .text_color(p.text_secondary)
                                .child(notice.text(self.lang)),
                        )
                    })
                    .child(
                        h_flex()
                            .id("status-usage-jump")
                            .px_1p5()
                            .py(px(1.))
                            .rounded(RADIUS_SM)
                            .gap_1p5()
                            .items_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(p.surface_hover).text_color(p.text_primary))
                            .tooltip(move |w, cx| Tooltip::new(usage_tip).build(w, cx))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_usage_view(cx);
                            }))
                            .child(
                                div()
                                    .text_color(if ctx_pct >= 85.0 {
                                        p.danger
                                    } else if ctx_pct >= 65.0 {
                                        p.warning
                                    } else {
                                        p.text_secondary
                                    })
                                    .child(tok_text),
                            )
                            .when_some(cost_text, |el, cost| {
                                el.child("·")
                                    .child(div().text_color(p.accent_brand).child(cost))
                            })
                            .when_some(rate_text, |el, rate| {
                                el.child("·").child(
                                    div()
                                        .text_color(if rate_pct >= 85.0 {
                                            p.danger
                                        } else if rate_pct >= 65.0 {
                                            p.warning
                                        } else {
                                            p.text_secondary
                                        })
                                        .child(rate),
                                )
                            }),
                    )
                    .when_some(full_access_label, |el, desc| {
                        el.child(
                            h_flex()
                                .gap_1()
                                .items_center()
                                .text_color(p.accent_brand)
                                .child(Icon::new(AssetIcon::Zap).size(px(10.)))
                                .child(desc),
                        )
                    })
                    .child(
                        div()
                            .text_color(p.text_muted.opacity(0.8))
                            .child(t.zero_telemetry),
                    ),
            )
    }
}

impl Render for NiubiaShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.pending_models_refresh {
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
            let cur_effort = self
                .active_snap
                .as_ref()
                .map(|s| s.reasoning_effort.clone())
                .unwrap_or_else(|| self.draft_effort.clone());
            self.sync_model_select(active_prov, cur_model.as_deref(), window, cx);
            let valid =
                self.sync_effort_select(cur_model.as_deref(), cur_effort.as_deref(), window, cx);
            if self.selected_id.is_none() {
                self.draft_effort = valid;
            }
        }
        let p = self.palette();
        let active_snap = self.active_snap.as_ref();
        let show_diff =
            !self.usage_open && !self.settings_open && self.diff_open && active_snap.is_some();
        let single_pane = self.sidebar_open && window.viewport_size().width < px(1110.);

        v_flex()
            .id("niubia-shell")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &NewThread, window, cx| {
                this.open_new_thread_screen(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| {
                this.sidebar_open = !this.sidebar_open;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| {
                this.toggle_settings_view(window, cx);
            }))
            .size_full()
            .bg(p.canvas)
            .text_color(p.text_primary)
            .overflow_hidden()
            .child(self.render_title_bar(window, cx))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_stretch()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .when(self.sidebar_open, |this| {
                        this.child(self.render_sidebar(cx))
                    })
                    .when(self.settings_open, |el| {
                        el.child(self.render_settings_view(window, cx))
                    })
                    .when(!self.settings_open && self.usage_open, |el| {
                        el.child(self.render_usage_view(window, cx))
                    })
                    .when(
                        !self.settings_open && !self.usage_open && (!show_diff || !single_pane),
                        |el| {
                            el.child(match active_snap {
                                Some(snap) => self
                                    .render_active_thread(snap, window, cx)
                                    .into_any_element(),
                                None => self.render_welcome(window, cx).into_any_element(),
                            })
                        },
                    )
                    .when(show_diff, |this| {
                        this.child(self.render_diff_drawer(single_pane, window, cx))
                    }),
            )
            .when_some(
                active_snap.filter(|_| !self.usage_open && !self.settings_open),
                |el, snap| el.child(self.render_status_bar(snap, cx)),
            )
    }
}

fn thread_title(thread: &ThreadSnapshot) -> String {
    if let Some((_, body)) = thread.messages.iter().find(|(role, _)| role == "user") {
        let single_line: String = body.split_whitespace().collect::<Vec<_>>().join(" ");
        let truncated: String = single_line.chars().take(96).collect();
        if !truncated.is_empty() {
            return if single_line.chars().count() > 96 {
                format!("{truncated}…")
            } else {
                truncated
            };
        }
    }
    format!(
        "{} · {}",
        folder_basename(&thread.workspace),
        short_id(&thread.id)
    )
}

fn folder_basename(path: &str) -> String {
    Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| path.to_string())
}

fn file_basename(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_string()
}

fn short_id(id: &str) -> &str {
    let end = id.len().min(8);
    id[..end].trim_end_matches('-')
}

fn branch_name(thread_id: &str) -> String {
    format!("niubia/{}", short_id(thread_id))
}

pub(crate) fn build_model_select_items(
    provider: ProviderKind,
    default_label: &str,
    catalog: &[ModelInfo],
    selected: Option<&str>,
    is_dark: bool,
) -> Vec<ModelSelectItem> {
    let mut items = Vec::with_capacity(catalog.len() + 2);
    items.push(ModelSelectItem::default_entry(
        provider,
        default_label.to_string(),
        is_dark,
    ));
    if let Some(sel) = selected.map(str::trim).filter(|s| !s.is_empty()) {
        if !catalog.iter().any(|m| m.id.eq_ignore_ascii_case(sel)) {
            items.push(ModelSelectItem::model_entry(
                provider,
                sel.to_string(),
                is_dark,
            ));
        }
    }
    for m in catalog {
        items.push(ModelSelectItem::model_entry(
            provider,
            m.id.clone(),
            is_dark,
        ));
    }
    items
}

pub(crate) fn resolve_effort_for_model(
    catalog: &[ModelInfo],
    selected_model: Option<&str>,
) -> (Vec<String>, Option<String>) {
    let info = selected_model
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|sel| catalog.iter().find(|m| m.id.eq_ignore_ascii_case(sel)))
        .or_else(|| catalog.first());
    match info {
        Some(m) => (m.reasoning_levels.clone(), m.default_reasoning.clone()),
        None => (Vec::new(), None),
    }
}

pub(crate) fn build_effort_select_items(
    lang: Lang,
    levels: &[String],
    default_level: Option<&str>,
) -> Vec<SharedString> {
    let mut items = Vec::with_capacity(levels.len() + 1);
    items.push(SharedString::from(
        lang.effort_default_option(default_level),
    ));
    for lvl in levels {
        items.push(SharedString::from(lang.effort_option(lvl)));
    }
    items
}

fn command_id(prefix: &str) -> String {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    format!(
        "{prefix}-{}-{nanos}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

fn home_dir() -> PathBuf {
    if let Ok(home) = std::env::var("NIUBIA_HOME") {
        if !home.trim().is_empty() {
            return PathBuf::from(home);
        }
    }
    let local = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".into());
    PathBuf::from(local).join("niubia")
}

fn default_workspace() -> String {
    if let Ok(cwd) = std::env::current_dir() {
        if niubia_core::is_git_repo(&cwd) {
            return cwd.display().to_string();
        }
    }
    std::env::var("USERPROFILE").unwrap_or_else(|_| ".".into())
}

fn check_is_git(path: &str) -> bool {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return false;
    }
    niubia_core::is_git_repo(Path::new(trimmed))
}

fn threads_signature(threads: &[ThreadSnapshot]) -> String {
    threads
        .iter()
        .map(|t| {
            format!(
                "{}|{}|{}|{}|{}|{}|{}|{}|{:.5}",
                t.id,
                t.provider,
                t.model.as_deref().unwrap_or(""),
                t.phase,
                t.full_access,
                t.message_count,
                t.approval_option_id.is_some(),
                t.usage.effective_total_tokens(),
                t.usage.cost_usd.unwrap_or(0.0),
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn usages_signature(usages: &[ProviderUsageSummary]) -> String {
    usages
        .iter()
        .map(|u| {
            let limits = u
                .rate_limits
                .iter()
                .map(|w| format!("{}:{:.1}:{:?}", w.id, w.used_percent, w.resets_at))
                .collect::<Vec<_>>()
                .join(",");
            format!(
                "{}|{}|{:.6}|{}|{:?}|{}",
                u.provider.as_str(),
                u.total_tokens,
                u.cost_usd,
                u.turns,
                u.plan,
                limits
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn snapshot_signature(snap: Option<&ThreadSnapshot>) -> String {
    let Some(s) = snap else {
        return String::new();
    };
    let msg_len: usize = s.messages.iter().map(|(r, b)| r.len() + b.len()).sum();
    format!(
        "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{:.6}",
        s.id,
        s.provider,
        s.model.as_deref().unwrap_or(""),
        s.reasoning_effort.as_deref().unwrap_or(""),
        s.full_access,
        s.phase,
        s.can_rollback,
        s.checkpoint_id.as_deref().unwrap_or(""),
        s.approval_request_id.as_deref().unwrap_or(""),
        s.messages.len(),
        msg_len,
        s.last_error.as_deref().unwrap_or(""),
        s.restore_result.as_deref().unwrap_or(""),
        s.note.as_deref().unwrap_or(""),
        s.usage.effective_total_tokens(),
        s.usage.context_limit.unwrap_or(0),
        s.usage.cost_usd.unwrap_or(0.0),
    )
}

fn format_tokens(n: u64) -> String {
    if n >= 1_000_000 {
        let m = n as f64 / 1_000_000.0;
        if (m - m.round()).abs() < 0.05 {
            format!("{}M", m.round() as u64)
        } else {
            format!("{m:.2}M")
        }
    } else if n >= 100_000 {
        format!("{}K", (n as f64 / 1_000.0).round() as u64)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

fn format_usd(amount: f64, estimated: bool) -> String {
    let prefix = if estimated { "~$" } else { "$" };
    if amount > 0.0 && amount < 0.01 {
        format!("{prefix}{amount:.3}")
    } else {
        format!("{prefix}{amount:.2}")
    }
}

fn format_reset_countdown(resets_at: u64, lang: Lang) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let t = lang.t();
    if resets_at <= now {
        return t.usage_resets_soon.to_string();
    }
    let rem = resets_at - now;
    match lang {
        Lang::Zh => {
            let span = if rem >= 86_400 {
                let days = rem / 86_400;
                let hours = (rem % 86_400) / 3_600;
                format!("{days}天 {hours}小时")
            } else if rem >= 3_600 {
                let hours = rem / 3_600;
                let mins = (rem % 3_600) / 60;
                format!("{hours}小时 {mins}分钟")
            } else {
                let mins = (rem / 60).max(1);
                format!("{mins}分钟")
            };
            format!("{span}{}", t.usage_resets_in)
        }
        Lang::En => {
            let span = if rem >= 86_400 {
                let days = rem / 86_400;
                let hours = (rem % 86_400) / 3_600;
                format!("{days}d {hours}h")
            } else if rem >= 3_600 {
                let hours = rem / 3_600;
                let mins = (rem % 3_600) / 60;
                format!("{hours}h {mins}m")
            } else {
                let mins = (rem / 60).max(1);
                format!("{mins}m")
            };
            format!("Resets in {span}")
        }
    }
}

fn localize_limit_label(raw: &str, lang: Lang) -> String {
    match (lang, raw) {
        (Lang::Zh, "5h Session") => "5小时会话限额".into(),
        (Lang::Zh, "Weekly") => "每周限额".into(),
        (Lang::Zh, "Monthly") => "月度限额".into(),
        (Lang::Zh, "Monthly Credits") => "月度额度".into(),
        (Lang::Zh, "Subscription") => "订阅配额".into(),
        (Lang::Zh, "Rate Limit") => "触发速率限额".into(),
        (Lang::Zh, other) => {
            let mut s = other
                .replace("Claude & GPT (shared)", "Claude & GPT")
                .replace("Coding Plan", "编码套餐")
                .replace("· Weekly", "· 每周额度")
                .replace("· Monthly", "· 月度额度")
                .replace("· 5h", "· 5小时额度")
                .replace("· 5-hour", "· 5小时额度")
                .replace("· Quota", "· 配额");
            if let Some(rest) = s.strip_prefix("Credits · ") {
                s = format!("月度积分 · {rest}");
            } else if let Some(rest) = s.strip_prefix("Trial · ") {
                s = format!("试用积分 · {rest}");
            } else if let Some(rest) = s.strip_prefix("Bonus (") {
                s = format!("赠送积分 ({rest}");
            } else if let Some(rest) = s.strip_prefix("MCP Monthly") {
                s = format!("MCP 月度配额{rest}");
            }
            s
        }
        _ => raw.replace("Claude & GPT (shared)", "Claude & GPT"),
    }
}

fn short_limit_label(raw: &str, lang: Lang) -> &'static str {
    if raw.contains("Weekly") {
        return match lang {
            Lang::Zh => "周",
            Lang::En => "7d",
        };
    }
    if raw.contains("5h") || raw.contains("5-hour") {
        return "5h";
    }
    if raw.starts_with("Bonus") {
        return match lang {
            Lang::Zh => "赠额",
            Lang::En => "bonus",
        };
    }
    if raw.starts_with("Credits") || raw.starts_with("Trial") {
        return match lang {
            Lang::Zh => "积分",
            Lang::En => "cr",
        };
    }
    if raw.starts_with("MCP") {
        return "MCP";
    }
    match (lang, raw) {
        (Lang::Zh, "Monthly" | "Monthly Credits") => "月",
        (Lang::En, "Monthly" | "Monthly Credits") => "30d",
        (Lang::Zh, "Subscription") => "订阅",
        (Lang::En, "Subscription") => "sub",
        _ => "lim",
    }
}

fn meter_color(p: Palette, pct: f64) -> Hsla {
    if pct >= 85.0 {
        p.danger
    } else if pct >= 65.0 {
        p.warning
    } else {
        p.success
    }
}
