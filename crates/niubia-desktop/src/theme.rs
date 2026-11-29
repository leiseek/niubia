use gpui_kit::{
    component::{Theme, ThemeMode},
    point, px, rgb, App, BoxShadow, Hsla, Pixels, SharedString, Window,
};

// Balanced micro-radius scale: softens 0px edges without becoming bubbly.
pub const RADIUS_XS: Pixels = px(3.);
pub const RADIUS_SM: Pixels = px(4.);
pub const RADIUS_MD: Pixels = px(6.);
pub const RADIUS_LG: Pixels = px(8.);
pub const RADIUS_COMPOSER: Pixels = px(10.);

#[derive(Clone, Copy)]
pub struct Palette {
    pub is_dark: bool,
    pub canvas: Hsla,
    pub sidebar: Hsla,
    pub status_bar: Hsla,
    pub diff_bg: Hsla,
    pub surface: Hsla,
    pub surface_hover: Hsla,
    pub surface_recessed: Hsla,
    pub user_bubble: Hsla,
    pub border_subtle: Hsla,
    pub border_strong: Hsla,
    pub text_primary: Hsla,
    pub text_secondary: Hsla,
    pub text_muted: Hsla,
    pub accent_brand: Hsla,
    pub diff_add: Hsla,
    pub diff_del: Hsla,
    pub success: Hsla,
    pub warning: Hsla,
    pub danger: Hsla,
    pub info: Hsla,
}

impl Palette {
    pub fn of(is_dark: bool) -> Self {
        if is_dark {
            Self {
                is_dark: true,
                canvas: hex(0x0B0C0F),
                sidebar: hex(0x08090B),
                status_bar: hex(0x07080A),
                diff_bg: hex(0x0A0B0E),
                surface: hex(0x121419),
                surface_hover: hex(0x171A21),
                surface_recessed: hex(0x0E1014),
                user_bubble: hex(0x14161B),
                border_subtle: hexa(0xFFFFFF, 0.055),
                border_strong: hexa(0xFFFFFF, 0.105),
                text_primary: hex(0xECEEF3),
                text_secondary: hex(0xA6ACB9),
                text_muted: hex(0x666C7B),
                accent_brand: hex(0xD9A05B),
                diff_add: hex(0x7FDCA8),
                diff_del: hex(0xF2A8A8),
                success: hex(0x55D9A5),
                warning: hex(0xD9A05B),
                danger: hex(0xF27474),
                info: hex(0x5EC4F7),
            }
        } else {
            Self {
                is_dark: false,
                canvas: hex(0xF8F8F6),
                sidebar: hex(0xF1F1EE),
                status_bar: hex(0xECECE8),
                diff_bg: hex(0xF5F5F2),
                surface: hex(0xFFFFFF),
                surface_hover: hex(0xE9E9E4),
                surface_recessed: hex(0xF0F0EC),
                user_bubble: hex(0xEFEFE9),
                border_subtle: hexa(0x14151A, 0.075),
                border_strong: hexa(0x14151A, 0.145),
                text_primary: hex(0x14151A),
                text_secondary: hex(0x4B505C),
                text_muted: hex(0x767C89),
                accent_brand: hex(0xA86E28),
                diff_add: hex(0x128A5B),
                diff_del: hex(0xC9364B),
                success: hex(0x0E9F6E),
                warning: hex(0xB46914),
                danger: hex(0xD62845),
                info: hex(0x2563EB),
            }
        }
    }

    pub fn card_shadow(&self) -> Vec<BoxShadow> {
        if self.is_dark {
            vec![
                BoxShadow {
                    color: hexa(0xFFFFFF, 0.035),
                    offset: point(px(0.), px(1.)),
                    blur_radius: px(0.),
                    spread_radius: px(0.),
                    inset: true,
                },
                BoxShadow {
                    color: hexa(0x000000, 0.24),
                    offset: point(px(0.), px(3.)),
                    blur_radius: px(10.),
                    spread_radius: px(-4.),
                    inset: false,
                },
            ]
        } else {
            vec![
                BoxShadow {
                    color: hexa(0x14151A, 0.045),
                    offset: point(px(0.), px(2.)),
                    blur_radius: px(8.),
                    spread_radius: px(-3.),
                    inset: false,
                },
                BoxShadow {
                    color: hexa(0x14151A, 0.03),
                    offset: point(px(0.), px(1.)),
                    blur_radius: px(2.),
                    spread_radius: px(0.),
                    inset: false,
                },
            ]
        }
    }

    pub fn composer_shadow(&self) -> Vec<BoxShadow> {
        if self.is_dark {
            vec![
                BoxShadow {
                    color: hexa(0xFFFFFF, 0.055),
                    offset: point(px(0.), px(1.)),
                    blur_radius: px(0.),
                    spread_radius: px(0.),
                    inset: true,
                },
                BoxShadow {
                    color: hexa(0x000000, 0.50),
                    offset: point(px(0.), px(12.)),
                    blur_radius: px(28.),
                    spread_radius: px(-8.),
                    inset: false,
                },
            ]
        } else {
            vec![
                BoxShadow {
                    color: hexa(0x14151A, 0.07),
                    offset: point(px(0.), px(8.)),
                    blur_radius: px(20.),
                    spread_radius: px(-6.),
                    inset: false,
                },
                BoxShadow {
                    color: hexa(0x14151A, 0.045),
                    offset: point(px(0.), px(1.)),
                    blur_radius: px(3.),
                    spread_radius: px(0.),
                    inset: false,
                },
            ]
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypographyPrefs {
    pub font_size: u16,
    pub mono_font: Option<String>,
    pub mono_font_size: u16,
}

impl Default for TypographyPrefs {
    fn default() -> Self {
        Self {
            font_size: 13,
            mono_font: None,
            mono_font_size: 12,
        }
    }
}

const CURATED_MONO_FONTS: &[&str] = &[
    "Cascadia Mono",
    "Cascadia Code",
    "JetBrains Mono",
    "Fira Code",
    "Sarasa Mono SC",
    "Source Code Pro",
    "IBM Plex Mono",
    "Consolas",
    "Courier New",
];

pub fn available_mono_fonts(cx: &App) -> Vec<String> {
    let installed = cx.text_system().all_font_names();
    let mut out = Vec::new();
    for candidate in CURATED_MONO_FONTS {
        if let Some(exact) = installed
            .iter()
            .find(|name| name.eq_ignore_ascii_case(candidate))
        {
            out.push(exact.to_string());
        }
    }
    out
}

fn pick_installed_font(cx: &App, preferred: &[&str], fallback: &str) -> SharedString {
    let available = cx.text_system().all_font_names();
    for candidate in preferred {
        if available
            .iter()
            .any(|name| name.eq_ignore_ascii_case(candidate))
        {
            return SharedString::from((*candidate).to_string());
        }
    }
    SharedString::from(fallback.to_string())
}

pub fn apply_theme(mode: ThemeMode, window: Option<&mut Window>, cx: &mut App) {
    apply_theme_with_typography(mode, &TypographyPrefs::default(), window, cx);
}

pub fn apply_theme_with_typography(
    mode: ThemeMode,
    typo: &TypographyPrefs,
    window: Option<&mut Window>,
    cx: &mut App,
) {
    Theme::change(mode, window, cx);
    let is_dark = mode.is_dark();
    let p = Palette::of(is_dark);

    // Microsoft YaHei UI has symmetric DirectWrite OS/2 vertical metrics (+0.06px vs +1.67px
    // downward bias in Noto/Source Han Sans SC), keeping CJK & Latin vertically centered in buttons.
    let sans_font = pick_installed_font(
        cx,
        &[
            "Microsoft YaHei UI",
            "Segoe UI Variable Text",
            "Segoe UI",
            "Noto Sans SC",
            "Source Han Sans SC",
        ],
        "Segoe UI",
    );
    let mono_font = typo
        .mono_font
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| pick_installed_font(cx, &[s], "Consolas"))
        .unwrap_or_else(|| {
            pick_installed_font(
                cx,
                &[
                    "Cascadia Mono",
                    "Cascadia Code",
                    "JetBrains Mono",
                    "Consolas",
                ],
                "Consolas",
            )
        });
    let font_size = typo.font_size.clamp(11, 16) as f32;
    let mono_size = typo.mono_font_size.clamp(10, 15) as f32;

    Theme::update(cx, |theme| {
        theme.font_family = sans_font;
        theme.mono_font_family = mono_font;
        theme.font_size = px(font_size);
        theme.mono_font_size = px(mono_size);
        theme.radius = RADIUS_MD;
        theme.radius_lg = RADIUS_LG;
        theme.window_radius = RADIUS_LG;
        theme.focus_ring = false;
        theme.notification.margins.top = px(48.);
        theme.notification.margins.right = px(14.);
        theme.notification.margins.bottom = px(14.);
        theme.notification.margins.left = px(14.);
        theme.notification.width = px(328.);

        theme.colors.background = p.canvas;
        theme.colors.foreground = p.text_primary;
        theme.colors.sidebar = p.sidebar;
        theme.colors.sidebar_foreground = p.text_primary;
        theme.colors.sidebar_border = p.border_subtle;
        theme.colors.sidebar_accent = p.surface_hover;
        theme.colors.sidebar_accent_foreground = p.text_primary;

        theme.colors.title_bar = p.sidebar;
        theme.colors.title_bar_border = p.border_subtle;
        theme.colors.status_bar = p.status_bar;
        theme.colors.status_bar_border = p.border_subtle;

        theme.colors.border = p.border_strong;
        theme.colors.input = p.border_strong;
        theme.colors.ring = p.accent_brand;
        theme.colors.caret = p.accent_brand;

        theme.colors.muted = p.surface_recessed;
        theme.colors.muted_foreground = p.text_muted;
        theme.colors.accent = p.surface_hover;
        theme.colors.accent_foreground = p.text_primary;

        theme.colors.popover = p.surface;
        theme.colors.popover_foreground = p.text_primary;
        theme.colors.list = p.surface;
        theme.colors.list_hover = p.surface_hover;
        theme.colors.list_active = p.surface_hover;
        theme.colors.list_active_border = p.border_strong;

        if is_dark {
            theme.colors.primary = hex(0xD9A05B);
            theme.colors.primary_foreground = hex(0x0B0C0F);
            theme.colors.primary_hover = hex(0xE5B272);
            theme.colors.primary_active = hex(0xC68D47);

            theme.colors.secondary = hex(0x181B22);
            theme.colors.secondary_foreground = p.text_primary;
            theme.colors.secondary_hover = hex(0x21252F);
            theme.colors.secondary_active = hex(0x282D39);

            theme.colors.scrollbar = hexa(0x000000, 0.);
            theme.colors.scrollbar_thumb = hexa(0xFFFFFF, 0.12);
            theme.colors.scrollbar_thumb_hover = hexa(0xFFFFFF, 0.22);
        } else {
            theme.colors.primary = hex(0x181A20);
            theme.colors.primary_foreground = hex(0xFFFFFF);
            theme.colors.primary_hover = hex(0x2A2D36);
            theme.colors.primary_active = hex(0x0E1014);

            theme.colors.secondary = hex(0xEAEAE5);
            theme.colors.secondary_foreground = p.text_primary;
            theme.colors.secondary_hover = hex(0xDFDFD9);
            theme.colors.secondary_active = hex(0xD4D4CD);

            theme.colors.scrollbar = hexa(0x000000, 0.);
            theme.colors.scrollbar_thumb = hexa(0x14151A, 0.16);
            theme.colors.scrollbar_thumb_hover = hexa(0x14151A, 0.28);
        }

        theme.colors.button_primary = theme.colors.primary;
        theme.colors.button_primary_foreground = theme.colors.primary_foreground;
        theme.colors.button_primary_hover = theme.colors.primary_hover;
        theme.colors.button_primary_active = theme.colors.primary_active;

        theme.colors.button_secondary = theme.colors.secondary;
        theme.colors.button_secondary_foreground = theme.colors.secondary_foreground;
        theme.colors.button_secondary_hover = theme.colors.secondary_hover;
        theme.colors.button_secondary_active = theme.colors.secondary_active;

        theme.colors.success = p.success;
        theme.colors.warning = p.warning;
        theme.colors.danger = p.danger;
        theme.colors.info = p.info;
    });
    crate::apply_windows_chrome(is_dark);
}

#[inline]
pub fn hex(value: u32) -> Hsla {
    rgb(value).into()
}

#[inline]
pub fn hexa(value: u32, alpha: f32) -> Hsla {
    let mut color: Hsla = rgb(value).into();
    color.a = alpha;
    color
}
