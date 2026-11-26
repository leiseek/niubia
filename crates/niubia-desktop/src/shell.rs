use crate::i18n::Lang;
use crate::providers::{
    is_binary_available, provider_accent, provider_display_name, provider_index,
    provider_short_badge, resolve_binaries, PROVIDERS,
};
use crate::theme::{apply_theme, Palette};
use crate::{NewThread, ToggleSidebar};
use gpui_kit::{
    assets::IconName as AssetIcon,
    component::{
        alert::Alert,
        button::{Button, ButtonVariants as _},
        clipboard::Clipboard,
        diff::{Diff, DiffFile, DiffMode, DiffState},
        empty::{Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle},
        h_flex,
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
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
    InteractiveElement as _, IntoElement, ParentElement, PathPromptOptions, Render, ScrollHandle,
    SharedString, StatefulInteractiveElement as _, Styled, Subscription, Window,
};
use niubia_core::{Command, Core, ProviderKind, ThreadSnapshot};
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
    core: Option<Core>,
    open_error: Option<String>,
    binaries: HashMap<ProviderKind, PathBuf>,
    threads: Vec<ThreadSnapshot>,
    selected_id: Option<String>,
    active_snap: Option<ThreadSnapshot>,
    workspace: String,
    workspace_is_git: bool,

    draft_provider: ProviderKind,
    draft_full_access: bool,

    lang: Lang,
    dark_mode: bool,
    sidebar_open: bool,
    agents_expanded: bool,
    diff_open: bool,
    diff_mode: DiffMode,

    status_notice: Option<String>,
    diff_source_signature: String,
    diff_file_count: usize,
    diff_files: Vec<DiffFileSummary>,
    diff_additions: usize,
    diff_deletions: usize,
    selected_diff_file: Option<String>,
    diff_fallback_note: Option<String>,
    syncing_select: bool,
    last_message_count: usize,

    focus_handle: FocusHandle,
    transcript_scroll: ScrollHandle,
    composer_input: Entity<TextareaState>,
    model_input: Entity<InputState>,
    commit_input: Entity<TextareaState>,
    provider_select: Entity<SelectState<SearchableVec<SharedString>>>,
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
        let binaries = resolve_binaries();
        let (core, open_error) = match Core::open(home_dir(), binaries.clone()) {
            Ok(core) => (Some(core), None),
            Err(err) => (None, Some(err)),
        };

        let saved_lang = core.as_ref().and_then(|c| c.get_kv("ui.lang"));
        let lang = Lang::from_kv(saved_lang.as_deref());

        let saved_theme = core.as_ref().and_then(|c| c.get_kv("ui.theme"));
        let dark_mode = saved_theme.as_deref() != Some("light");
        if !dark_mode {
            apply_theme(ThemeMode::Light, Some(window), cx);
        }

        let mut workspace = core
            .as_ref()
            .and_then(|c| c.get_kv("workspace"))
            .unwrap_or_default();
        if workspace.is_empty() {
            workspace = default_workspace();
        }
        let workspace_is_git = check_is_git(&workspace);

        let default_provider = PROVIDERS
            .iter()
            .copied()
            .find(|kind| is_binary_available(&binaries, *kind))
            .unwrap_or(ProviderKind::Codex);

        let strings = lang.t();
        let composer_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 7)
                .submit_on_enter(true)
                .placeholder(strings.welcome_composer_placeholder)
        });
        let model_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(strings.model_placeholder));
        let commit_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 6)
                .submit_on_enter(true)
                .placeholder(strings.commit_placeholder)
        });

        let provider_items: Vec<SharedString> = PROVIDERS
            .iter()
            .map(|kind| SharedString::from(provider_display_name(*kind)))
            .collect();
        let provider_select = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(provider_items),
                Some(IndexPath::new(provider_index(default_provider))),
                window,
                cx,
            )
        });

        let diff_state = cx.new(|cx| DiffState::new(Vec::<DiffFile>::new(), cx));

        let mut subscriptions = Vec::new();
        subscriptions.push(cx.subscribe_in(
            &composer_input,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { shift: false, .. } => this.submit_composer(window, cx),
                InputEvent::Focus | InputEvent::Blur => cx.notify(),
                _ => {}
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &model_input,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.apply_model(window, cx),
                InputEvent::Change if this.selected_id.is_some() => cx.notify(),
                _ => {}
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
            |this, _, event: &SelectEvent<SearchableVec<SharedString>>, window, cx| {
                if this.syncing_select {
                    return;
                }
                if let SelectEvent::Confirm(Some(value)) = event {
                    if let Some(kind) = PROVIDERS
                        .iter()
                        .copied()
                        .find(|k| provider_display_name(*k) == value.as_ref())
                    {
                        this.on_select_provider(kind, window, cx);
                    }
                }
            },
        ));

        let threads = core.as_ref().map(|c| c.list_threads()).unwrap_or_default();

        let shell = Self {
            core,
            open_error,
            binaries,
            threads,
            selected_id: None,
            active_snap: None,
            workspace,
            workspace_is_git,
            draft_provider: default_provider,
            draft_full_access: false,
            lang,
            dark_mode,
            sidebar_open: true,
            agents_expanded: false,
            diff_open: false,
            diff_mode: DiffMode::Unified,
            status_notice: None,
            diff_source_signature: String::new(),
            diff_file_count: 0,
            diff_files: Vec::new(),
            diff_additions: 0,
            diff_deletions: 0,
            selected_diff_file: None,
            diff_fallback_note: None,
            syncing_select: false,
            last_message_count: 0,
            focus_handle: cx.focus_handle(),
            transcript_scroll: ScrollHandle::new(),
            composer_input,
            model_input,
            commit_input,
            provider_select,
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

    fn palette(&self) -> Palette {
        Palette::of(self.dark_mode)
    }

    fn poll_core(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core.as_ref() else {
            return;
        };

        let next_threads = core.list_threads();
        let threads_changed = threads_signature(&self.threads) != threads_signature(&next_threads);
        if threads_changed {
            self.threads = next_threads;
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

        if threads_changed || snap_changed {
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

    fn notify_toast(
        &mut self,
        kind: NotificationType,
        message: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = message.into();
        self.status_notice = Some(text.clone());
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

    fn sync_provider_select(
        &mut self,
        kind: ProviderKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.syncing_select = true;
        self.provider_select.update(cx, |state, cx| {
            state.set_selected_index(Some(IndexPath::new(provider_index(kind))), window, cx);
        });
        self.syncing_select = false;
    }

    fn sync_controls_for_thread(
        &mut self,
        snap: &ThreadSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(kind) = ProviderKind::parse(&snap.provider) {
            self.sync_provider_select(kind, window, cx);
        }
        let model = snap.model.clone().unwrap_or_default();
        self.model_input.update(cx, |state, cx| {
            state.set_value(model, window, cx);
        });
        self.sync_composer_placeholder(window, cx);
    }

    fn open_new_thread_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_id.is_none() {
            self.composer_input.update(cx, |state, cx| {
                state.focus(window, cx);
            });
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
        self.model_input.update(cx, |state, cx| {
            state.set_value("", window, cx);
        });
        self.sync_provider_select(self.draft_provider, window, cx);
        self.sync_composer_placeholder(window, cx);
        self.composer_input.update(cx, |state, cx| {
            state.focus(window, cx);
        });
        cx.notify();
    }

    fn select_thread(&mut self, thread_id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.status_notice = None;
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

    fn browse_workspace(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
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

    fn rescan_binaries(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let binaries = resolve_binaries();
        self.binaries = binaries.clone();
        if let Ok(core) = Core::open(home_dir(), binaries) {
            self.core = Some(core);
            self.open_error = None;
        }
        self.notify_toast(
            NotificationType::Info,
            self.lang.t().status_path_rescanned,
            window,
            cx,
        );
    }

    fn toggle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dark_mode = !self.dark_mode;
        let mode = if self.dark_mode {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        apply_theme(mode, Some(window), cx);
        if let Some(core) = &self.core {
            core.set_kv("ui.theme", if self.dark_mode { "dark" } else { "light" });
        }
        cx.notify();
    }

    fn toggle_lang(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.lang = self.lang.toggle();
        if let Some(core) = &self.core {
            core.set_kv("ui.lang", self.lang.as_kv());
        }
        let strings = self.lang.t();
        self.model_input.update(cx, |state, cx| {
            state.set_placeholder(strings.model_placeholder, window, cx);
        });
        self.commit_input.update(cx, |state, cx| {
            state.set_placeholder(strings.commit_placeholder, window, cx);
        });
        self.sync_composer_placeholder(window, cx);
        cx.notify();
    }

    fn create_thread(
        &mut self,
        initial_prompt: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(core) = self.core.as_ref() else {
            self.notify_toast(
                NotificationType::Error,
                self.lang.t().db_open_error_title,
                window,
                cx,
            );
            return;
        };
        let workspace = self.workspace.trim().to_string();
        if workspace.is_empty() || !self.workspace_is_git {
            self.notify_toast(
                NotificationType::Warning,
                self.lang.t().repo_required_hint,
                window,
                cx,
            );
            return;
        }
        core.set_kv("workspace", &workspace);

        let model = optional_text(self.model_input.read(cx).value().as_ref());
        let receipt = core.submit(Command::CreateThread {
            command_id: command_id("create"),
            workspace_path: workspace,
            provider: self.draft_provider,
            model,
            full_access: self.draft_full_access,
        });

        if !receipt.accepted {
            let msg = self.lang.reason_text(receipt.reason.as_deref());
            self.notify_toast(NotificationType::Warning, msg, window, cx);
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
        self.status_notice = Some(self.lang.t().status_creating.to_string());
        cx.notify();
    }

    fn submit_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.composer_input.read(cx).value().to_string();
        if text.trim().is_empty() {
            self.notify_toast(
                NotificationType::Warning,
                self.lang.reason_text(Some("empty_text")),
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
            self.status_notice = Some(self.lang.t().status_sent.to_string());
            self.active_snap = core.snapshot(&thread_id);
            self.last_message_count = self
                .active_snap
                .as_ref()
                .map(|s| s.messages.len())
                .unwrap_or(0);
            self.transcript_scroll.scroll_to_bottom();
            cx.notify();
        } else {
            let msg = self.lang.reason_text(receipt.reason.as_deref());
            self.notify_toast(NotificationType::Warning, msg, window, cx);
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
            self.notify_toast(
                NotificationType::Info,
                self.lang.t().status_cancel_sent,
                window,
                cx,
            );
        } else {
            let msg = self.lang.reason_text(receipt.reason.as_deref());
            self.notify_toast(NotificationType::Warning, msg, window, cx);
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
                self.lang.reason_text(Some("no_pending_approval")),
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
            self.notify_toast(
                NotificationType::Success,
                self.lang.t().status_approval_sent,
                window,
                cx,
            );
        } else {
            let msg = self.lang.reason_text(receipt.reason.as_deref());
            self.notify_toast(NotificationType::Warning, msg, window, cx);
        }
    }

    fn on_select_provider(
        &mut self,
        provider: ProviderKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.selected_id.clone() else {
            self.draft_provider = provider;
            self.sync_provider_select(provider, window, cx);
            cx.notify();
            return;
        };
        let Some(core) = self.core.as_ref() else {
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
        let model = optional_text(self.model_input.read(cx).value().as_ref());
        let receipt = core.submit(Command::SwitchProvider {
            command_id: command_id("switch"),
            thread_id: id.clone(),
            provider,
            model,
        });
        if receipt.accepted {
            self.active_snap = core.snapshot(&id);
            self.threads = core.list_threads();
            self.sync_provider_select(provider, window, cx);
            self.notify_toast(
                NotificationType::Info,
                self.lang.t().status_switching,
                window,
                cx,
            );
        } else {
            if let Some(prev) = self
                .active_snap
                .as_ref()
                .and_then(|s| ProviderKind::parse(&s.provider))
            {
                self.sync_provider_select(prev, window, cx);
            }
            let msg = self.lang.reason_text(receipt.reason.as_deref());
            self.notify_toast(NotificationType::Warning, msg, window, cx);
        }
    }

    fn apply_model(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected_id.clone() else {
            return;
        };
        let Some(core) = self.core.as_ref() else {
            return;
        };
        let Some(model) = optional_text(self.model_input.read(cx).value().as_ref()) else {
            self.notify_toast(
                NotificationType::Warning,
                self.lang.t().status_model_empty,
                window,
                cx,
            );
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
        let receipt = core.submit(Command::SetModel {
            command_id: command_id("model"),
            thread_id: id.clone(),
            model,
        });
        if receipt.accepted {
            self.active_snap = core.snapshot(&id);
            self.threads = core.list_threads();
            self.notify_toast(
                NotificationType::Success,
                self.lang.t().status_model_updated,
                window,
                cx,
            );
        } else {
            let msg = self.lang.reason_text(receipt.reason.as_deref());
            self.notify_toast(NotificationType::Warning, msg, window, cx);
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
            let msg = self.lang.reason_text(receipt.reason.as_deref());
            self.notify_toast(NotificationType::Warning, msg, window, cx);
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
            let msg = self.lang.reason_text(receipt.reason.as_deref());
            self.notify_toast(NotificationType::Warning, msg, window, cx);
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
            self.notify_toast(
                NotificationType::Warning,
                self.lang.t().status_commit_empty,
                window,
                cx,
            );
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
            self.notify_toast(
                NotificationType::Info,
                self.lang.t().status_commit_sent,
                window,
                cx,
            );
        } else {
            let msg = self.lang.reason_text(receipt.reason.as_deref());
            self.notify_toast(NotificationType::Warning, msg, window, cx);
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
            self.notify_toast(
                NotificationType::Info,
                self.lang.t().status_push_sent,
                window,
                cx,
            );
        } else {
            let msg = self.lang.reason_text(receipt.reason.as_deref());
            self.notify_toast(NotificationType::Warning, msg, window, cx);
        }
    }

    fn restore_checkpoint(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(core), Some(snap)) = (self.core.as_ref(), self.active_snap.clone()) else {
            return;
        };
        let Some(checkpoint_id) = snap.checkpoint_id else {
            self.notify_toast(
                NotificationType::Warning,
                self.lang.t().restore_unavailable,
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
            self.notify_toast(
                NotificationType::Info,
                self.lang.t().status_restore_sent,
                window,
                cx,
            );
        } else {
            let msg = self.lang.reason_text(receipt.reason.as_deref());
            self.notify_toast(NotificationType::Warning, msg, window, cx);
        }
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

        let center_tabs = active.map(|_| {
            let chat_active = !self.diff_open;
            let changes_active = self.diff_open;
            h_flex()
                .h_full()
                .flex_shrink_0()
                .items_stretch()
                .gap_1()
                .child(
                    h_flex()
                        .id("title-tab-chat")
                        .h_full()
                        .px_3p5()
                        .items_center()
                        .cursor_pointer()
                        .border_b_2()
                        .border_color(if chat_active {
                            p.accent_brand
                        } else {
                            p.canvas.opacity(0.)
                        })
                        .text_size(px(12.))
                        .font_medium()
                        .text_color(if chat_active {
                            p.text_primary
                        } else {
                            p.text_muted
                        })
                        .hover(|s| s.text_color(p.text_primary))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.set_diff_open(false, window, cx);
                        }))
                        .child(t.tab_chat),
                )
                .child(
                    h_flex()
                        .id("title-tab-changes")
                        .h_full()
                        .px_3p5()
                        .gap_1p5()
                        .items_center()
                        .cursor_pointer()
                        .border_b_2()
                        .border_color(if changes_active {
                            p.accent_brand
                        } else {
                            p.canvas.opacity(0.)
                        })
                        .text_size(px(12.))
                        .font_medium()
                        .text_color(if changes_active {
                            p.text_primary
                        } else {
                            p.text_muted
                        })
                        .hover(|s| s.text_color(p.text_primary))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.toggle_diff_drawer(window, cx);
                        }))
                        .child(t.tab_changes)
                        .when(self.diff_file_count > 0, |el| {
                            el.child(
                                div()
                                    .px_1p5()
                                    .py(px(0.5))
                                    .bg(p.accent_brand.opacity(0.14))
                                    .font_family(mono.clone())
                                    .text_size(px(10.))
                                    .text_color(p.accent_brand)
                                    .child(format!("{}", self.diff_file_count)),
                            )
                        }),
                )
        });

        TitleBar::new()
            .h(px(38.))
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
                                SidebarToggleButton::new()
                                    .collapsed(!self.sidebar_open)
                                    .accessibility_label(t.toggle_sidebar)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.sidebar_open = !this.sidebar_open;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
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
                                            .size(px(18.))
                                            .bg(p.surface)
                                            .border_1()
                                            .border_color(p.accent_brand.opacity(0.42))
                                            .child(crate::workspace_mark::brand_mark(p, 16.)),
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
                            .when_some(
                                active_branch.filter(|_| show_branch_chip),
                                |this, branch| {
                                    this.child(
                                        h_flex()
                                            .h(px(22.))
                                            .px_2()
                                            .gap_1()
                                            .mr_0p5()
                                            .items_center()
                                            .bg(p.accent_brand.opacity(0.08))
                                            .border_1()
                                            .border_color(p.accent_brand.opacity(0.24))
                                            .font_family(mono.clone())
                                            .text_size(px(10.5))
                                            .text_color(p.accent_brand)
                                            .child(Icon::new(AssetIcon::GitBranch).size(px(10.)))
                                            .child(branch),
                                    )
                                },
                            )
                            .when(active.is_some(), |this| {
                                this.child(
                                    Button::new("title-restore")
                                        .ghost()
                                        .xsmall()
                                        .h(px(24.))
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
                                    .h(px(24.))
                                    .px_1p5()
                                    .icon(AssetIcon::Languages)
                                    .label(self.lang.toggle_label())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.toggle_lang(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("theme-toggle")
                                    .ghost()
                                    .xsmall()
                                    .h(px(24.))
                                    .w(px(24.))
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
                            .child(div().w(px(1.)).h(px(12.)).mx_1().bg(p.border_subtle)),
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
                            .h(px(28.))
                            .px_2p5()
                            .items_center()
                            .justify_between()
                            .bg(p.surface_hover.opacity(0.75))
                            .border_t_1()
                            .border_color(p.top_highlight)
                            .cursor_pointer()
                            .hover(|s| s.bg(p.surface_hover))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_new_thread_screen(window, cx);
                            }))
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        Icon::new(AssetIcon::Plus)
                                            .size(px(12.))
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
                                    .font_family(mono.clone())
                                    .text_size(px(10.))
                                    .text_color(p.text_muted)
                                    .child("Ctrl+N"),
                            ),
                    )
                    .child(
                        h_flex()
                            .id("sidebar-workspace-row")
                            .h(px(26.))
                            .px_2p5()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .cursor_pointer()
                            .hover(|s| s.bg(p.surface_hover.opacity(0.6)))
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
                                            .size(px(12.5))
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
                                    .cursor_pointer()
                                    .when(is_selected, |this| this.bg(p.surface_hover))
                                    .when(!is_selected, |this| {
                                        this.hover(|s| s.bg(p.surface_hover.opacity(0.5)))
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.select_thread(thread_id.clone(), window, cx);
                                    }))
                                    .when(is_selected, |this| {
                                        this.child(
                                            div()
                                                .absolute()
                                                .left_0()
                                                .top_0()
                                                .bottom_0()
                                                .w(px(2.))
                                                .bg(p.accent_brand),
                                        )
                                    })
                                    .child(
                                        v_flex()
                                            .w_full()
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
                                                                    .size(px(5.))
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
                                    let dot = if available {
                                        provider_accent(kind, p.is_dark)
                                    } else {
                                        p.text_muted.opacity(0.35)
                                    };
                                    h_flex()
                                        .id(SharedString::from(format!(
                                            "agent-dock-{}",
                                            kind.as_str()
                                        )))
                                        .relative()
                                        .w_full()
                                        .h(px(23.))
                                        .px_2p5()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .cursor_pointer()
                                        .when(selected, |el| el.bg(p.surface_hover.opacity(0.85)))
                                        .when(!selected, |el| {
                                            el.hover(|s| s.bg(p.surface_hover.opacity(0.45)))
                                        })
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.on_select_provider(kind, window, cx);
                                        }))
                                        .when(selected, |el| {
                                            el.child(
                                                div()
                                                    .absolute()
                                                    .left_0()
                                                    .top_0()
                                                    .bottom_0()
                                                    .w(px(2.))
                                                    .bg(p.accent_brand),
                                            )
                                        })
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .gap_2()
                                                .min_w_0()
                                                .child(div().size(px(5.)).flex_shrink_0().bg(dot))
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
                                        .when(available && selected, |el| {
                                            el.child(
                                                Icon::new(AssetIcon::Check)
                                                    .size(px(11.))
                                                    .flex_shrink_0()
                                                    .text_color(p.accent_brand),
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
                                    .child(div().size(px(5.)).flex_shrink_0().bg(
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
                                            .size(px(10.5))
                                            .text_color(p.text_muted.opacity(0.7)),
                                    ),
                            )
                            .child(
                                Button::new("rescan-path")
                                    .ghost()
                                    .xsmall()
                                    .h(px(20.))
                                    .w(px(20.))
                                    .icon(AssetIcon::RefreshCw)
                                    .tooltip(t.rescan_path)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.rescan_binaries(window, cx);
                                    })),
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
                            .max_w(px(680.))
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
                                                    .items_center()
                                                    .min_w_0()
                                                    .cursor_pointer()
                                                    .text_color(p.text_muted)
                                                    .hover(|el| el.text_color(p.accent_brand))
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        this.browse_workspace(window, cx)
                                                    }))
                                                    .child(
                                                        Icon::new(AssetIcon::FolderGit)
                                                            .size(px(12.5))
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
                                                                    .child(div().size(px(4.)).bg(
                                                                        p.accent_brand.opacity(0.8),
                                                                    ))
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
                                            .child(t.keyboard_hint),
                                    ),
                            ),
                    ),
            )
    }

    fn render_top_glow(&self, p: Palette) -> impl IntoElement {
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
        let header_meta = match snap.model.as_deref() {
            Some(m) if !m.is_empty() => format!("{} · {}", provider_display_name(kind), m),
            _ => provider_display_name(kind).to_string(),
        };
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
                            .gap_4()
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
                                                        .child("CKPT"),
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
                                                .bg(p.surface)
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
                                                    .bg(p.user_bubble)
                                                    .border_t_1()
                                                    .border_color(p.top_highlight)
                                                    .text_size(px(13.))
                                                    .line_height(px(20.))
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
                                                                    .size(px(18.))
                                                                    .bg(accent.opacity(0.13))
                                                                    .font_family(mono.clone())
                                                                    .text_size(px(9.5))
                                                                    .font_semibold()
                                                                    .text_color(accent)
                                                                    .child(provider_short_badge(
                                                                        kind,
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
                                        .bg(p.surface_recessed)
                                        .border_1()
                                        .border_color(p.border_subtle)
                                        .border_t_1()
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
                                        .bg(p.surface)
                                        .border_t_1()
                                        .border_color(p.top_highlight)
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
                                let alert = if result == "restored" {
                                    Alert::success("restore-res", result)
                                } else {
                                    Alert::warning("restore-res", result)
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
                    .pl_3p5()
                    .pr_2p5()
                    .py_2()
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
                    .border_color(p.border_subtle)
                    .border_t_1()
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top_0()
                            .bottom_0()
                            .w(px(2.))
                            .bg(p.accent_brand),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .child(
                                Icon::new(AssetIcon::ShieldAlert)
                                    .size(px(14.))
                                    .flex_shrink_0()
                                    .text_color(p.accent_brand),
                            )
                            .child(
                                v_flex()
                                    .gap(px(1.))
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
                                                    .py(px(0.5))
                                                    .bg(p.accent_brand.opacity(0.14))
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
                            .h(px(25.))
                            .px_2p5()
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
        let model_value = self.model_input.read(cx).value();
        let model = model_value.trim();
        let dirty = thread.is_some_and(|s| !model.is_empty() && s.model.as_deref() != Some(model));

        v_flex()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .when(!welcome, |el| el.max_w(px(720.)).mx_auto().px_5().pb_3p5())
            .child(
                v_flex()
                    .w_full()
                    .bg(p.surface)
                    .border_1()
                    .border_color(if focused {
                        p.accent_brand.opacity(0.65)
                    } else {
                        p.border_subtle
                    })
                    .shadow(p.composer_shadow())
                    .child(
                        div()
                            .px_3()
                            .when(welcome, |el| el.pt_2p5().pb_2())
                            .when(!welcome, |el| el.pt_2().pb_1())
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
                            .border_t_1()
                            .border_color(p.border_subtle)
                            .px_2()
                            .py_1p5()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .flex_wrap()
                                    .child(
                                        div().w(px(116.)).bg(p.surface_recessed).child(
                                            Select::new(&self.provider_select)
                                                .id("composer-provider")
                                                .with_size(Size::Size(px(15.)))
                                                .menu_width(px(168.))
                                                .icon(Icon::new(AssetIcon::ChevronDown))
                                                .h(px(28.))
                                                .appearance(false),
                                        ),
                                    )
                                    .child(
                                        h_flex()
                                            .h(px(28.))
                                            .items_center()
                                            .bg(p.surface_recessed)
                                            .child(
                                                Input::new(&self.model_input)
                                                    .id("composer-model")
                                                    .with_size(Size::Size(px(15.)))
                                                    .h(px(28.))
                                                    .appearance(false)
                                                    .bordered(false)
                                                    .w(px(148.)),
                                            ),
                                    )
                                    .when(dirty, |el| {
                                        el.child(
                                            Button::new("apply-model")
                                                .ghost()
                                                .small()
                                                .h(px(28.))
                                                .w(px(28.))
                                                .icon(AssetIcon::Check)
                                                .tooltip(t.apply_model)
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.apply_model(window, cx)
                                                })),
                                        )
                                    })
                                    .child(
                                        Button::new("full-access")
                                            .ghost()
                                            .small()
                                            .h(px(28.))
                                            .px_2()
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
                                                    .text_color(p.accent_brand)
                                            })
                                            .when(!full_access, |el| el.bg(p.surface_recessed))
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
                                                .h(px(28.))
                                                .px_2p5()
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
                                            .h(px(28.))
                                            .px_2p5()
                                            .icon(AssetIcon::Square)
                                            .label(t.stop)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.cancel_turn(window, cx)
                                            }))
                                    } else {
                                        Button::new("send")
                                            .primary()
                                            .small()
                                            .h(px(28.))
                                            .px_2p5()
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
                                    .gap_2()
                                    .px_1()
                                    .child(
                                        div()
                                            .id("diff-mode-unified")
                                            .cursor_pointer()
                                            .text_size(px(11.))
                                            .when(is_unified, |el| {
                                                el.font_medium().text_color(p.text_primary)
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
                                            .cursor_pointer()
                                            .text_size(px(11.))
                                            .when(!is_unified, |el| {
                                                el.font_medium().text_color(p.text_primary)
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
                                    .h(px(22.))
                                    .w(px(22.))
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
                                    .h(px(22.))
                                    .w(px(22.))
                                    .icon(AssetIcon::X)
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
                                    .bg(p.surface)
                                    .border_1()
                                    .border_color(p.border_subtle)
                                    .font_family(mono.clone())
                                    .text_size(px(11.5))
                                    .text_color(p.text_secondary)
                                    .child(note.clone()),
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
                            .bg(p.surface)
                            .border_1()
                            .border_color(if commit_focused {
                                p.accent_brand.opacity(0.65)
                            } else {
                                p.border_subtle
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

    fn render_status_bar(&self, snap: &ThreadSnapshot, cx: &Context<Self>) -> impl IntoElement {
        let t = self.lang.t();
        let p = self.palette();
        let mono = cx.theme().mono_font_family.clone();
        let full_access_label = snap
            .full_access
            .then(|| ProviderKind::parse(&snap.provider).map(|k| self.lang.full_access_desc(k)))
            .flatten();

        h_flex()
            .w_full()
            .h(px(24.))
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
                    .when_some(self.status_notice.clone(), |el, notice| {
                        el.child(div().text_color(p.text_secondary).child(notice))
                    })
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
        let p = self.palette();
        let active_snap = self.active_snap.as_ref();
        let show_diff = self.diff_open && active_snap.is_some();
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
                    .when(!show_diff || !single_pane, |el| {
                        el.child(match active_snap {
                            Some(snap) => self
                                .render_active_thread(snap, window, cx)
                                .into_any_element(),
                            None => self.render_welcome(window, cx).into_any_element(),
                        })
                    })
                    .when(show_diff, |this| {
                        this.child(self.render_diff_drawer(single_pane, window, cx))
                    }),
            )
            .when_some(active_snap, |el, snap| {
                el.child(self.render_status_bar(snap, cx))
            })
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

fn optional_text(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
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
                "{}|{}|{}|{}|{}|{}|{}",
                t.id,
                t.provider,
                t.model.as_deref().unwrap_or(""),
                t.phase,
                t.full_access,
                t.messages.len(),
                t.approval_option_id.is_some(),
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
        "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
        s.id,
        s.provider,
        s.model.as_deref().unwrap_or(""),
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
    )
}
