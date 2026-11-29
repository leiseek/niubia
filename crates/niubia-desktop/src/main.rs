#![cfg_attr(windows, windows_subsystem = "windows")]

mod i18n;
mod logos;
mod providers;
mod settings;
mod shell;
mod theme;
mod workspace_mark;

use gpui_kit::{
    actions,
    component::{ThemeMode, TitleBar},
    px, size, AppContext as _, Bounds, KeyBinding, WindowBounds, WindowOptions,
};

actions!(niubia, [Quit, NewThread, ToggleSidebar, OpenSettings]);

fn main() {
    let app = gpui_kit::application().with_assets(logos::NiubiaAssets);
    app.run(|cx| {
        gpui_kit::init(cx);

        cx.on_action(|_: &Quit, cx| {
            cx.quit();
        });
        cx.bind_keys([
            KeyBinding::new("alt-f4", Quit, None),
            KeyBinding::new("ctrl-q", Quit, None),
            KeyBinding::new("ctrl-n", NewThread, None),
            KeyBinding::new("ctrl-b", ToggleSidebar, None),
            KeyBinding::new("ctrl-,", OpenSettings, None),
        ]);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        theme::apply_theme(ThemeMode::Dark, None, cx);

        let bounds = Bounds::centered(None, size(px(1280.), px(820.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(900.), px(600.))),
            ..TitleBar::window_options()
        };

        gpui_kit::open_window(options, cx, |window, cx| {
            window.set_window_title(niubia_core::product_name());
            cx.new(|cx| shell::NiubiaShell::new(window, cx))
        })
        .expect("failed to open Niubia window");

        apply_windows_app_icon();
        apply_windows_chrome(true);
        cx.spawn(async |cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(60))
                .await;
            apply_windows_app_icon();
            let is_dark = cx.update(|cx| gpui_kit::component::Theme::global(cx).mode.is_dark());
            apply_windows_chrome(is_dark);
        })
        .detach();

        cx.activate(true);
    });
}

#[cfg(windows)]
fn apply_windows_app_icon() {
    use std::ffi::c_void;

    const IMAGE_ICON: u32 = 1;
    const LR_SHARED: u32 = 0x0000_8000;
    const SM_CXICON: i32 = 11;
    const SM_CYICON: i32 = 12;
    const SM_CXSMICON: i32 = 49;
    const SM_CYSMICON: i32 = 50;
    const WM_SETICON: u32 = 0x0080;
    const ICON_SMALL: usize = 0;
    const ICON_BIG: usize = 1;
    const GCLP_HICON: i32 = -14;
    const GCLP_HICONSM: i32 = -34;

    type Handle = *mut c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(module_name: *const u16) -> Handle;
        fn GetCurrentProcessId() -> u32;
    }

    #[link(name = "user32")]
    extern "system" {
        fn GetSystemMetrics(index: i32) -> i32;
        fn LoadImageW(
            hinst: Handle,
            name: *const u16,
            img_type: u32,
            cx: i32,
            cy: i32,
            load: u32,
        ) -> Handle;
        fn EnumWindows(cb: unsafe extern "system" fn(Handle, isize) -> i32, lparam: isize) -> i32;
        fn GetWindowThreadProcessId(hwnd: Handle, pid: *mut u32) -> u32;
        fn SendMessageW(hwnd: Handle, msg: u32, wparam: usize, lparam: isize) -> isize;
        #[cfg(target_pointer_width = "64")]
        fn SetClassLongPtrW(hwnd: Handle, index: i32, new_long: isize) -> isize;
    }

    struct Icons {
        pid: u32,
        big: Handle,
        small: Handle,
    }

    unsafe extern "system" fn apply_to_window(hwnd: Handle, lparam: isize) -> i32 {
        let icons = &*(lparam as *const Icons);
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == icons.pid {
            if !icons.big.is_null() {
                SendMessageW(hwnd, WM_SETICON, ICON_BIG, icons.big as isize);
                #[cfg(target_pointer_width = "64")]
                SetClassLongPtrW(hwnd, GCLP_HICON, icons.big as isize);
            }
            if !icons.small.is_null() {
                SendMessageW(hwnd, WM_SETICON, ICON_SMALL, icons.small as isize);
                #[cfg(target_pointer_width = "64")]
                SetClassLongPtrW(hwnd, GCLP_HICONSM, icons.small as isize);
            }
        }
        1
    }

    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        if hinst.is_null() {
            return;
        }
        let resource_id = 1usize as *const u16;
        let big = LoadImageW(
            hinst,
            resource_id,
            IMAGE_ICON,
            GetSystemMetrics(SM_CXICON),
            GetSystemMetrics(SM_CYICON),
            LR_SHARED,
        );
        let small = LoadImageW(
            hinst,
            resource_id,
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_SHARED,
        );
        if big.is_null() && small.is_null() {
            return;
        }
        let icons = Icons {
            pid: GetCurrentProcessId(),
            big,
            small,
        };
        EnumWindows(apply_to_window, &icons as *const Icons as isize);
    }
}

#[cfg(not(windows))]
fn apply_windows_app_icon() {}

#[cfg(windows)]
pub(crate) fn apply_windows_chrome(is_dark: bool) {
    use std::ffi::c_void;

    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    const DWMWA_BORDER_COLOR: u32 = 34;
    const DWMWCP_ROUND: u32 = 2;

    type Handle = *mut c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcessId() -> u32;
    }

    #[link(name = "user32")]
    extern "system" {
        fn EnumWindows(cb: unsafe extern "system" fn(Handle, isize) -> i32, lparam: isize) -> i32;
        fn GetWindowThreadProcessId(hwnd: Handle, pid: *mut u32) -> u32;
    }

    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: Handle,
            attribute: u32,
            value: *const c_void,
            size: u32,
        ) -> i32;
    }

    struct ChromeCfg {
        pid: u32,
        dark: u32,
        border_bgr: u32,
    }

    unsafe extern "system" fn apply_to_window(hwnd: Handle, lparam: isize) -> i32 {
        let cfg = &*(lparam as *const ChromeCfg);
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == cfg.pid {
            let corner = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &cfg.dark as *const u32 as *const c_void,
                std::mem::size_of::<u32>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &corner as *const u32 as *const c_void,
                std::mem::size_of::<u32>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                &cfg.border_bgr as *const u32 as *const c_void,
                std::mem::size_of::<u32>() as u32,
            );
        }
        1
    }

    // COLORREF is 0x00BBGGRR. Match subtle border tokens for dark obsidian and warm paper.
    let cfg = ChromeCfg {
        pid: unsafe { GetCurrentProcessId() },
        dark: u32::from(is_dark),
        border_bgr: if is_dark { 0x002B_2522 } else { 0x00CE_D4D6 },
    };
    unsafe {
        EnumWindows(apply_to_window, &cfg as *const ChromeCfg as isize);
    }
}

#[cfg(not(windows))]
pub(crate) fn apply_windows_chrome(_is_dark: bool) {}
