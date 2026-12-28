#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod hotkey;
mod instance;
mod launcher;
mod notifications;
mod startup;

use codepad_core::Core;
use gpui_kit::{AppContext, Bounds, WindowBounds, WindowOptions, px, size};
use instance::Claim;
use launcher::Launcher;
use std::path::PathBuf;

const APP_FOLDER: &str = "io.github.hunterbaird.codepad";

fn main() {
    if codepad_core::run_from_args() {
        return;
    }
    startup::report_panics();
    #[cfg(target_os = "linux")]
    startup::require_display();
    #[cfg(unix)]
    codepad_core::adopt_login_path();
    let directory = std::env::var_os("CODEPAD_CONFIG_DIR")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .or_else(|| dirs::config_dir().map(|dir| dir.join(APP_FOLDER)))
        .unwrap_or_else(|| startup::fail("Your system's settings folder couldn't be found."));
    let instance = match instance::claim(&directory, instance::ANSWER_TIMEOUT) {
        Claim::First(instance) => instance,
        Claim::Shown => return,
        Claim::Unresponsive => {
            startup::fail("CodePad is already open but isn't responding. Close it, then try again.")
        }
    };
    let (changed, events) = async_channel::bounded(1);
    let core = Core::new(directory, move || {
        let _ = changed.try_send(());
    })
    .unwrap_or_else(|error| startup::fail(&error.to_string()));
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            launcher::style::theme(cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let saved = core.desktop_preferences().ok().and_then(|p| p.window);
            let (bounds, display) = match launcher::summon::saved_window(saved, cx) {
                Some((bounds, display)) => (bounds, Some(display)),
                None => {
                    let bounds = Bounds::centered(None, size(px(1100.), px(760.)), cx);
                    (WindowBounds::Windowed(bounds), None)
                }
            };
            let options = WindowOptions {
                window_bounds: Some(bounds),
                display_id: display,
                window_min_size: Some(size(px(740.), px(540.))),
                ..Default::default()
            };
            let opened = gpui_kit::open_window(options, cx, move |window, cx| {
                window.set_window_title(concat!("CodePad Launcher ", env!("CARGO_PKG_VERSION")));
                cx.new(|cx| {
                    let mut launcher = Launcher::new(core, events, window, cx);
                    launcher.listen(instance, window, cx);
                    launcher
                })
            });
            cx.spawn(async move |_| {
                if let Err(error) = opened.await {
                    startup::fail_window(&format!("{error:#}"));
                }
                startup::window_opened();
            })
            .detach();
            cx.activate(true);
        });
}
