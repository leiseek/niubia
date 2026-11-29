use crate::theme::hex;
use gpui_kit::{
    assets::AllAssets,
    component::{h_flex, label::Label, select::SelectItem},
    div, px, svg, AnyElement, App, AssetSource, Hsla, IntoElement, ParentElement, Pixels, Result,
    SharedString, Styled, Window,
};
use niubia_core::ProviderKind;
use std::borrow::Cow;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BrandLogo {
    OpenAi,
    Claude,
    Grok,
    Kiro,
    Antigravity,
    Gemini,
    Zhipu,
    DeepSeek,
    Kimi,
    Qwen,
    MiniMax,
}

const SVG_OPENAI: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="100 100 411 411"><path fill="#000" fill-rule="evenodd" clip-rule="evenodd" d="M252.794 108.802C289.191 99.0484 326.265 110.305 351.148 135.135C385.113 126.072 422.85 134.862 449.492 161.505C476.136 188.149 484.925 225.888 475.862 259.85V259.854C500.696 284.735 511.95 321.81 502.198 358.207C492.447 394.602 464.161 421.084 430.215 430.217C421.083 464.162 394.603 492.448 358.206 502.199C321.812 511.951 284.734 500.693 259.852 475.864C225.887 484.927 188.15 476.137 161.507 449.495C134.864 422.851 126.073 385.111 135.136 351.149C110.304 326.266 99.0496 289.192 108.801 252.795C118.552 216.4 146.84 189.918 180.784 180.785C189.917 146.841 216.396 118.553 252.794 108.802ZM374.292 407.145C374.292 411.271 372.092 415.086 368.517 417.148L283.723 466.102C302.487 480.585 327.555 486.459 352.217 479.852C386.997 470.532 410.068 439.312 410.555 405.006V317.717C410.555 315.08 409.125 312.621 406.843 311.303L374.292 292.509V407.145ZM251.868 415.897C248.296 417.959 243.893 417.959 240.317 415.897L155.526 366.942C152.366 390.436 159.811 415.08 177.866 433.136H177.863C203.325 458.594 241.896 462.962 271.85 446.232L347.449 402.586C349.735 401.268 351.148 398.8 351.148 396.163V358.579L251.868 415.897ZM368.602 220.628C366.319 219.309 363.474 219.318 361.191 220.637L328.641 239.431L427.921 296.749C431.496 298.811 433.697 302.627 433.697 306.752V404.661C455.622 395.654 473.244 376.881 479.851 352.218C489.169 317.442 473.668 281.85 444.201 264.274L368.602 220.628ZM177.303 206.34C155.377 215.348 137.756 234.122 131.148 258.783C121.832 293.561 137.331 329.153 166.799 346.727L242.398 390.373C244.68 391.692 247.525 391.684 249.807 390.366L282.357 371.572L183.078 314.253C179.504 312.189 177.303 308.375 177.303 304.251V206.34ZM259.849 279.145V331.858L305.5 358.213L351.15 331.858V279.145L305.5 252.789L259.849 279.145ZM327.276 144.9C308.512 130.418 283.445 124.543 258.782 131.15C224.002 140.471 200.931 171.691 200.445 205.995V293.286C200.445 295.923 201.875 298.381 204.158 299.7L236.707 318.493V203.856C236.707 199.731 238.909 195.916 242.483 193.853L327.276 144.9ZM433.137 177.867C407.675 152.407 369.103 148.038 339.149 164.769L263.55 208.415C261.265 209.734 259.852 212.202 259.852 214.838V252.423L359.132 195.105C362.703 193.041 367.108 193.041 370.682 195.105L455.473 244.06C458.635 220.567 451.189 195.922 433.135 177.867H433.137Z"/></svg>"##;

const SVG_CLAUDE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 257"><path fill="#000" d="m50.228 170.321 50.357-28.257.843-2.463-.843-1.361h-2.462l-8.426-.518-28.775-.778-24.952-1.037-24.175-1.296-6.092-1.297L0 125.796l.583-3.759 5.12-3.434 7.324.648 16.202 1.101 24.304 1.685 17.629 1.037 26.118 2.722h4.148l.583-1.685-1.426-1.037-1.101-1.037-25.147-17.045-27.22-18.017-14.258-10.37-7.713-5.25-3.888-4.925-1.685-10.758 7-7.713 9.397.649 2.398.648 9.527 7.323 20.35 15.75L94.817 91.9l3.889 3.24 1.555-1.102.195-.777-1.75-2.917-14.453-26.118-15.425-26.572-6.87-11.018-1.814-6.61c-.648-2.723-1.102-4.991-1.102-7.778l7.972-10.823L71.42 0 82.05 1.426l4.472 3.888 6.61 15.101 10.694 23.786 16.591 32.34 4.861 9.592 2.592 8.879.973 2.722h1.685v-1.556l1.36-18.211 2.528-22.36 2.463-28.776.843-8.1 4.018-9.722 7.971-5.25 6.222 2.981 5.12 7.324-.713 4.73-3.046 19.768-5.962 30.98-3.889 20.739h2.268l2.593-2.593 10.499-13.934 17.628-22.036 7.778-8.749 9.073-9.657 5.833-4.601h11.018l8.1 12.055-3.628 12.443-11.342 14.388-9.398 12.184-13.48 18.147-8.426 14.518.778 1.166 2.01-.194 30.46-6.481 16.462-2.982 19.637-3.37 8.88 4.148.971 4.213-3.5 8.62-20.998 5.184-24.628 4.926-36.682 8.685-.454.324.519.648 16.526 1.555 7.065.389h17.304l32.21 2.398 8.426 5.574 5.055 6.805-.843 5.184-12.962 6.611-17.498-4.148-40.83-9.721-14-3.5h-1.944v1.167l11.666 11.406 21.387 19.314 26.767 24.887 1.36 6.157-3.434 4.86-3.63-.518-23.526-17.693-9.073-7.972-20.545-17.304h-1.36v1.814l4.73 6.935 25.017 37.59 1.296 11.536-1.814 3.76-6.481 2.268-7.13-1.297-14.647-20.544-15.1-23.138-12.185-20.739-1.49.843-7.194 77.448-3.37 3.953-7.778 2.981-6.48-4.925-3.436-7.972 3.435-15.749 4.148-20.544 3.37-16.333 3.046-20.285 1.815-6.74-.13-.454-1.49.194-15.295 20.999-23.267 31.433-18.406 19.702-4.407 1.75-7.648-3.954.713-7.064 4.277-6.286 25.47-32.405 15.36-20.092 9.917-11.6-.065-1.686h-.583L44.07 198.125l-12.055 1.555-5.185-4.86.648-7.972 2.463-2.593 20.35-13.999-.064.065Z"/></svg>"##;

const SVG_GROK: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="#000" d="M9.26905 15.284L17.2479 9.36086C17.6391 9.07047 18.1981 9.18374 18.3845 9.63478C19.3655 12.0135 18.9272 14.8721 16.9755 16.8349C15.0238 18.7976 12.3082 19.228 9.8261 18.2477L7.1146 19.5102C11.0037 22.1834 15.7263 21.5223 18.6774 18.5525C21.0182 16.1985 21.7432 12.9897 21.0653 10.0961L21.0714 10.1023C20.0884 5.85143 21.3131 4.15233 23.8218 0.677913C23.8812 0.595532 23.9406 0.513151 24 0.428711L20.6987 3.74866V3.73836L9.267 15.2861"/><path fill="#000" d="M7.62249 16.7237C4.83113 14.0422 5.3124 9.89222 7.69417 7.49905C9.45541 5.72786 12.341 5.00497 14.86 6.06768L17.5653 4.81138C17.0779 4.45714 16.4533 4.07613 15.7365 3.80839C12.4966 2.46764 8.6178 3.13492 5.98413 5.78141C3.45081 8.32904 2.65415 12.2463 4.02219 15.5889C5.04412 18.0871 3.36889 19.8541 1.68137 21.6377C1.08337 22.2699 0.483318 22.9022 0 23.5716L7.62045 16.7257"/></svg>"##;

const SVG_KIRO: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="230 185 740 845"><path fill="#000" fill-rule="evenodd" clip-rule="evenodd" d="M398.554 818.914C316.315 1001.03 491.477 1046.74 620.672 940.156C658.687 1059.66 801.052 970.473 852.234 877.795C964.787 673.567 919.318 465.357 907.64 422.374C827.637 129.443 427.623 128.946 358.8 423.865C342.651 475.544 342.402 534.18 333.458 595.051C328.986 625.86 325.507 645.488 313.83 677.785C306.873 696.424 297.68 712.819 282.773 740.645C259.915 783.881 269.604 867.113 387.87 823.883L399.051 818.914H398.554ZM636.123 549.353C603.328 549.353 598.359 510.097 598.359 486.742C598.359 465.623 602.086 448.977 609.293 438.293C615.504 428.852 624.697 424.131 636.123 424.131C647.555 424.131 657.492 428.852 664.447 438.541C672.398 449.474 676.623 466.12 676.623 486.742C676.623 525.998 661.471 549.353 636.375 549.353H636.123ZM771.24 549.353C738.445 549.353 733.477 510.097 733.477 486.742C733.477 465.623 737.203 448.977 744.41 438.293C750.621 428.852 759.814 424.131 771.24 424.131C782.672 424.131 792.609 428.852 799.564 438.541C807.516 449.474 811.74 466.12 811.74 486.742C811.74 525.998 796.588 549.353 771.492 549.353H771.24Z"/></svg>"##;

const SVG_ANTIGRAVITY: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="#000" d="M21.751 22.607c1.34 1.005 3.35.335 1.508-1.508C17.73 15.74 18.904 1 12.037 1 5.17 1 6.342 15.74.815 21.1c-2.01 2.009.167 2.511 1.507 1.506 5.192-3.517 4.857-9.714 9.715-9.714 4.857 0 4.522 6.197 9.714 9.715z"/></svg>"##;

const SVG_GEMINI: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="#000" d="M12 1C12 7.075 16.925 12 23 12C16.925 12 12 16.925 12 23C12 16.925 7.075 12 1 12C7.075 12 12 7.075 12 1Z"/></svg>"##;

const SVG_ZHIPU: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="#000" d="M3 4.2H15.2L12.6 7.8H3V4.2ZM21 4.2L9.2 19.8H21V16.2H14.1L21 7.1V4.2ZM3 16.2H7.6L5 19.8H3V16.2Z"/></svg>"##;

const SVG_DEEPSEEK: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="#000" fill-rule="evenodd" clip-rule="evenodd" d="M19.8 6.4C18.5 6.8 17.5 7.7 16.9 8.8C15.5 6.8 13.1 5.6 10.3 5.6C5.6 5.6 2 9.1 2 13.4C2 17.4 5.5 20.4 10.7 20.4C15.4 20.4 18.9 17.8 20.1 13.6C21.1 12.8 22 11.5 22.3 9.7C21.3 10.2 20.3 10.3 19.4 10.1C20.4 9.1 21 7.8 21.1 6.2C20.6 6.2 20.2 6.3 19.8 6.4ZM8.6 11.4C9.4 11.4 10 12 10 12.8C10 13.6 9.4 14.2 8.6 14.2C7.8 14.2 7.2 13.6 7.2 12.8C7.2 12 7.8 11.4 8.6 11.4Z"/></svg>"##;

const SVG_KIMI: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="#000" d="M14.2 3.1C9.1 2.3 4.3 5.8 3.5 10.9C2.7 16 6.2 20.8 11.3 21.6C14.7 22.1 17.9 20.7 19.9 18.1C16.2 18.6 12.7 16.2 12 12.4C11.3 8.8 13.4 5.2 16.8 3.9C15.9 3.5 15.1 3.2 14.2 3.1Z"/><path fill="#000" d="M18.6 4.2L19.4 6.4L21.6 7.2L19.4 8L18.6 10.2L17.8 8L15.6 7.2L17.8 6.4L18.6 4.2Z"/></svg>"##;

const SVG_QWEN: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="#000" fill-rule="evenodd" clip-rule="evenodd" d="M12 1.8L15.1 5.6L19.9 5.5L20 10.3L23.2 13.9L19.4 17L19.5 21.8L14.7 21.9L11.1 23.2L8.9 19.4L4.1 19.5L4 14.7L0.8 11.1L4.6 8L4.5 3.2L9.3 3.1L12 1.8ZM12 8.2C9.9 8.2 8.2 9.9 8.2 12C8.2 14.1 9.9 15.8 12 15.8C14.1 15.8 15.8 14.1 15.8 12C15.8 9.9 14.1 8.2 12 8.2Z"/></svg>"##;

const SVG_MINIMAX: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="#000" d="M2.2 10.2H4.8V16.8H2.2V10.2ZM6.4 6.2H9V18.2H6.4V6.2ZM10.7 3.8H13.3V20.2H10.7V3.8ZM15 6.2H17.6V18.2H15V6.2ZM19.2 10.2H21.8V16.8H19.2V10.2Z"/></svg>"##;

pub fn brand_asset_path(brand: BrandLogo) -> &'static str {
    match brand {
        BrandLogo::OpenAi => "brands/openai.svg",
        BrandLogo::Claude => "brands/claude.svg",
        BrandLogo::Grok => "brands/grok.svg",
        BrandLogo::Kiro => "brands/kiro.svg",
        BrandLogo::Antigravity => "brands/antigravity.svg",
        BrandLogo::Gemini => "brands/gemini.svg",
        BrandLogo::Zhipu => "brands/zhipu.svg",
        BrandLogo::DeepSeek => "brands/deepseek.svg",
        BrandLogo::Kimi => "brands/kimi.svg",
        BrandLogo::Qwen => "brands/qwen.svg",
        BrandLogo::MiniMax => "brands/minimax.svg",
    }
}

const BRAND_ASSET_ENTRIES: &[(&str, &[u8])] = &[
    ("brands/openai.svg", SVG_OPENAI),
    ("brands/claude.svg", SVG_CLAUDE),
    ("brands/grok.svg", SVG_GROK),
    ("brands/kiro.svg", SVG_KIRO),
    ("brands/antigravity.svg", SVG_ANTIGRAVITY),
    ("brands/gemini.svg", SVG_GEMINI),
    ("brands/zhipu.svg", SVG_ZHIPU),
    ("brands/deepseek.svg", SVG_DEEPSEEK),
    ("brands/kimi.svg", SVG_KIMI),
    ("brands/qwen.svg", SVG_QWEN),
    ("brands/minimax.svg", SVG_MINIMAX),
];

/// Zero-allocation static SVG asset source serving bundled brand logos first and
/// delegating all Lucide UI icons to `gpui_kit::assets::AllAssets`.
pub struct NiubiaAssets;

impl AssetSource for NiubiaAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        for &(entry_path, bytes) in BRAND_ASSET_ENTRIES {
            if path == entry_path {
                return Ok(Some(Cow::Borrowed(bytes)));
            }
        }
        AllAssets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut items = AllAssets.list(path)?;
        for &(entry_path, _) in BRAND_ASSET_ENTRIES {
            if entry_path.starts_with(path) {
                items.push(SharedString::from(entry_path));
            }
        }
        Ok(items)
    }
}

pub fn provider_brand(kind: ProviderKind) -> BrandLogo {
    match kind {
        ProviderKind::Codex => BrandLogo::OpenAi,
        ProviderKind::Claude => BrandLogo::Claude,
        ProviderKind::Grok => BrandLogo::Grok,
        ProviderKind::Kiro => BrandLogo::Kiro,
        ProviderKind::Antigravity => BrandLogo::Antigravity,
        ProviderKind::Zcode => BrandLogo::Zhipu,
    }
}

pub fn model_brand(provider: ProviderKind, model_id: &str) -> BrandLogo {
    let m = model_id.trim().to_ascii_lowercase();
    if m.is_empty() || m == "auto" {
        return provider_brand(provider);
    }
    if m.contains("claude")
        || m.contains("anthropic")
        || m.starts_with("opus")
        || m.starts_with("sonnet")
        || m.starts_with("haiku")
        || m.starts_with("fable")
    {
        return BrandLogo::Claude;
    }
    if m.contains("gpt")
        || m.contains("openai")
        || m.contains("codex")
        || m.starts_with("o1")
        || m.starts_with("o3")
        || m.starts_with("o4")
    {
        return BrandLogo::OpenAi;
    }
    if m.contains("gemini") || m.contains("gemma") {
        return BrandLogo::Gemini;
    }
    if m.contains("grok") || m.contains("xai") || m.contains("x-ai") {
        return BrandLogo::Grok;
    }
    if m.contains("glm") || m.contains("zhipu") || m.contains("zcode") || m.contains("codegeex") {
        return BrandLogo::Zhipu;
    }
    if m.contains("deepseek") {
        return BrandLogo::DeepSeek;
    }
    if m.contains("kimi") || m.contains("moonshot") {
        return BrandLogo::Kimi;
    }
    if m.contains("qwen") || m.contains("qwq") {
        return BrandLogo::Qwen;
    }
    if m.contains("minimax") || m.contains("abab") {
        return BrandLogo::MiniMax;
    }
    if m.contains("kiro") {
        return BrandLogo::Kiro;
    }
    provider_brand(provider)
}

pub fn brand_color(brand: BrandLogo, is_dark: bool) -> Hsla {
    if is_dark {
        match brand {
            BrandLogo::OpenAi => hex(0x34D399),
            BrandLogo::Claude => hex(0xD97757),
            BrandLogo::Grok => hex(0x60A5FA),
            BrandLogo::Kiro => hex(0xA78BFA),
            BrandLogo::Antigravity => hex(0x38BDF8),
            BrandLogo::Gemini => hex(0x60A5FA),
            BrandLogo::Zhipu => hex(0xFBBF24),
            BrandLogo::DeepSeek => hex(0x4D8BFF),
            BrandLogo::Kimi => hex(0x38BDF8),
            BrandLogo::Qwen => hex(0x818CF8),
            BrandLogo::MiniMax => hex(0xF472B6),
        }
    } else {
        match brand {
            BrandLogo::OpenAi => hex(0x059669),
            BrandLogo::Claude => hex(0xC45D3B),
            BrandLogo::Grok => hex(0x2563EB),
            BrandLogo::Kiro => hex(0x7C3AED),
            BrandLogo::Antigravity => hex(0x0284C7),
            BrandLogo::Gemini => hex(0x2563EB),
            BrandLogo::Zhipu => hex(0xD97706),
            BrandLogo::DeepSeek => hex(0x2563EB),
            BrandLogo::Kimi => hex(0x0284C7),
            BrandLogo::Qwen => hex(0x4F46E5),
            BrandLogo::MiniMax => hex(0xDB2777),
        }
    }
}

pub fn brand_icon(brand: BrandLogo, size: Pixels, is_dark: bool, active: bool) -> AnyElement {
    let color = brand_color(brand, is_dark);
    let tint = if active { color } else { color.opacity(0.42) };
    svg()
        .path(brand_asset_path(brand))
        .size(size)
        .flex_shrink_0()
        .text_color(tint)
        .into_any_element()
}

pub fn provider_icon(kind: ProviderKind, size: Pixels, is_dark: bool, active: bool) -> AnyElement {
    brand_icon(provider_brand(kind), size, is_dark, active)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderSelectItem {
    pub kind: ProviderKind,
    pub label: SharedString,
    pub is_dark: bool,
    pub available: bool,
}

impl ProviderSelectItem {
    pub fn new(
        kind: ProviderKind,
        label: impl Into<SharedString>,
        is_dark: bool,
        available: bool,
    ) -> Self {
        Self {
            kind,
            label: label.into(),
            is_dark,
            available,
        }
    }
}

impl SelectItem for ProviderSelectItem {
    type Value = ProviderKind;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn display_title(&self) -> Option<AnyElement> {
        Some(
            h_flex()
                .items_center()
                .gap_1p5()
                .min_w_0()
                .child(provider_icon(
                    self.kind,
                    px(13.5),
                    self.is_dark,
                    self.available,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(self.label.clone()),
                )
                .into_any_element(),
        )
    }

    fn render(&self, _: &mut Window, _: &mut App) -> impl IntoElement {
        h_flex()
            .items_center()
            .gap_2()
            .min_w_0()
            .w_full()
            .child(provider_icon(
                self.kind,
                px(14.),
                self.is_dark,
                self.available,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(self.label.clone()),
            )
    }

    fn value(&self) -> &Self::Value {
        &self.kind
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelSelectItem {
    pub value: SharedString,
    pub label: SharedString,
    pub brand: BrandLogo,
    pub is_dark: bool,
}

impl ModelSelectItem {
    pub fn default_entry(
        provider: ProviderKind,
        label: impl Into<SharedString>,
        is_dark: bool,
    ) -> Self {
        Self {
            value: SharedString::from(""),
            label: label.into(),
            brand: provider_brand(provider),
            is_dark,
        }
    }

    pub fn model_entry(
        provider: ProviderKind,
        model_id: impl Into<SharedString>,
        is_dark: bool,
    ) -> Self {
        let id: SharedString = model_id.into();
        let brand = model_brand(provider, id.as_ref());
        Self {
            value: id.clone(),
            label: id,
            brand,
            is_dark,
        }
    }
}

impl SelectItem for ModelSelectItem {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn display_title(&self) -> Option<AnyElement> {
        Some(
            h_flex()
                .items_center()
                .gap_1p5()
                .min_w_0()
                .child(brand_icon(self.brand, px(14.), self.is_dark, true))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(self.label.clone()),
                )
                .into_any_element(),
        )
    }

    fn render(&self, _: &mut Window, _: &mut App) -> impl IntoElement {
        h_flex()
            .items_center()
            .gap_2()
            .min_w_0()
            .w_full()
            .child(brand_icon(self.brand, px(14.), self.is_dark, true))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(self.label.clone()),
            )
    }

    fn render_highlighted(&self, query: &str, _: &mut Window, _: &mut App) -> impl IntoElement {
        h_flex()
            .items_center()
            .gap_2()
            .min_w_0()
            .w_full()
            .child(brand_icon(self.brand, px(14.), self.is_dark, true))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .child(Label::new(self.label.clone()).highlights(query.to_string())),
            )
    }

    fn value(&self) -> &Self::Value {
        &self.value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_providers_and_models_to_expected_brands() {
        assert_eq!(provider_brand(ProviderKind::Codex), BrandLogo::OpenAi);
        assert_eq!(provider_brand(ProviderKind::Claude), BrandLogo::Claude);
        assert_eq!(provider_brand(ProviderKind::Grok), BrandLogo::Grok);
        assert_eq!(provider_brand(ProviderKind::Kiro), BrandLogo::Kiro);
        assert_eq!(
            provider_brand(ProviderKind::Antigravity),
            BrandLogo::Antigravity
        );
        assert_eq!(provider_brand(ProviderKind::Zcode), BrandLogo::Zhipu);

        assert_eq!(
            model_brand(ProviderKind::Kiro, "claude-opus-4-6"),
            BrandLogo::Claude
        );
        assert_eq!(
            model_brand(ProviderKind::Kiro, "deepseek-v3.2"),
            BrandLogo::DeepSeek
        );
        assert_eq!(
            model_brand(ProviderKind::Kiro, "kimi-k2.5"),
            BrandLogo::Kimi
        );
        assert_eq!(
            model_brand(ProviderKind::Kiro, "qwen3-coder-next"),
            BrandLogo::Qwen
        );
        assert_eq!(
            model_brand(ProviderKind::Kiro, "minimax-m2.5"),
            BrandLogo::MiniMax
        );
        assert_eq!(
            model_brand(ProviderKind::Zcode, "glm-5.3"),
            BrandLogo::Zhipu
        );
        assert_eq!(
            model_brand(ProviderKind::Zcode, "gpt-6.1-codex"),
            BrandLogo::OpenAi
        );
        assert_eq!(
            model_brand(ProviderKind::Antigravity, "gemini-3.1-pro"),
            BrandLogo::Gemini
        );
        assert_eq!(
            model_brand(ProviderKind::Antigravity, "claude-sonnet-4-6"),
            BrandLogo::Claude
        );
        assert_eq!(
            model_brand(ProviderKind::Grok, "grok-4.20"),
            BrandLogo::Grok
        );
        assert_eq!(model_brand(ProviderKind::Kiro, "auto"), BrandLogo::Kiro);
    }

    #[test]
    fn all_brand_svgs_are_well_formed() {
        for brand in [
            BrandLogo::OpenAi,
            BrandLogo::Claude,
            BrandLogo::Grok,
            BrandLogo::Kiro,
            BrandLogo::Antigravity,
            BrandLogo::Gemini,
            BrandLogo::Zhipu,
            BrandLogo::DeepSeek,
            BrandLogo::Kimi,
            BrandLogo::Qwen,
            BrandLogo::MiniMax,
        ] {
            let bytes = NiubiaAssets
                .load(brand_asset_path(brand))
                .expect("asset load")
                .expect("brand asset exists");
            let text = std::str::from_utf8(bytes.as_ref()).expect("utf8 svg");
            assert!(text.starts_with("<svg ") && text.ends_with("</svg>"));
            assert!(text.contains("viewBox="));
            assert!(text.contains("<path "));
        }
    }
}
