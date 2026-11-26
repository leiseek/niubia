#![cfg_attr(windows, windows_subsystem = "windows")]

mod i18n;
mod providers;
mod shell;
mod theme;
mod workspace_mark;

use gpui_kit::{
    actions,
    assets::AllAssets,
    component::{ThemeMode, TitleBar},
    px, size, AppContext as _, Bounds, KeyBinding, WindowBounds, WindowOptions,
};

actions!(niubia, [Quit, NewThread, ToggleSidebar]);

fn main() {
    let app = gpui_kit::application().with_assets(AllAssets);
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

        cx.activate(true);
    });
}
