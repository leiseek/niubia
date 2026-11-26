use crate::theme::hex;
use gpui_kit::Hsla;
use niubia_core::ProviderKind;
use std::collections::HashMap;
use std::path::PathBuf;

pub const PROVIDERS: [ProviderKind; 5] = [
    ProviderKind::Codex,
    ProviderKind::Grok,
    ProviderKind::Kiro,
    ProviderKind::Antigravity,
    ProviderKind::Zcode,
];

pub fn provider_display_name(kind: ProviderKind) -> &'static str {
    match kind {
        ProviderKind::Codex => "Codex",
        ProviderKind::Grok => "Grok",
        ProviderKind::Kiro => "Kiro",
        ProviderKind::Antigravity => "Antigravity",
        ProviderKind::Zcode => "ZCode",
    }
}

pub fn provider_short_badge(kind: ProviderKind) -> &'static str {
    match kind {
        ProviderKind::Codex => "CX",
        ProviderKind::Grok => "GK",
        ProviderKind::Kiro => "KR",
        ProviderKind::Antigravity => "AG",
        ProviderKind::Zcode => "ZC",
    }
}

pub fn provider_accent(kind: ProviderKind, is_dark: bool) -> Hsla {
    if is_dark {
        match kind {
            ProviderKind::Codex => hex(0x34D399),
            ProviderKind::Grok => hex(0x60A5FA),
            ProviderKind::Kiro => hex(0xA78BFA),
            ProviderKind::Antigravity => hex(0x38BDF8),
            ProviderKind::Zcode => hex(0xFBBF24),
        }
    } else {
        match kind {
            ProviderKind::Codex => hex(0x059669),
            ProviderKind::Grok => hex(0x2563EB),
            ProviderKind::Kiro => hex(0x7C3AED),
            ProviderKind::Antigravity => hex(0x0284C7),
            ProviderKind::Zcode => hex(0xD97706),
        }
    }
}

pub fn full_access_mechanism(kind: ProviderKind) -> &'static str {
    match kind {
        ProviderKind::Codex => "danger-full-access",
        ProviderKind::Grok => "--always-approve",
        ProviderKind::Kiro => "Autopilot",
        ProviderKind::Antigravity => "--dangerously-skip-permissions",
        ProviderKind::Zcode => "yolo",
    }
}

pub fn provider_index(kind: ProviderKind) -> usize {
    PROVIDERS.iter().position(|item| *item == kind).unwrap_or(0)
}

pub fn resolve_binaries() -> HashMap<ProviderKind, PathBuf> {
    PROVIDERS
        .into_iter()
        .map(|kind| {
            let name = kind.command_name();
            let path = find_on_path(name).unwrap_or_else(|| PathBuf::from(format!("{name}.exe")));
            (kind, path)
        })
        .collect()
}

pub fn is_binary_available(binaries: &HashMap<ProviderKind, PathBuf>, kind: ProviderKind) -> bool {
    binaries
        .get(&kind)
        .map(|path| path.is_file())
        .unwrap_or(false)
}

fn find_on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let candidates = [
        format!("{name}.exe"),
        format!("{name}.cmd"),
        format!("{name}.bat"),
        name.to_string(),
    ];
    for dir in std::env::split_paths(&path) {
        for file in &candidates {
            let candidate = dir.join(file);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}
