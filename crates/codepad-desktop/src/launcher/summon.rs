use super::*;
use crate::instance::{Instance, POLL};
use codepad_core::WindowPlacement;
use gpui_kit::{App, Bounds, DisplayId, Pixels, WindowBounds, component::WindowExt, point, size};

const VISIBLE_TITLE: (f32, f32) = (120., 20.);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Summon {
    Show,
    #[cfg_attr(not(windows), allow(dead_code))]
    QuickLaunch,
}

impl Launcher {
    pub(crate) fn listen(
        &mut self,
        instance: Instance,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (summons, requests) = async_channel::unbounded();
        let show = summons.clone();
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(POLL);
                if instance.take_request() && show.try_send(Summon::Show).is_err() {
                    break;
                }
            }
        });
        cx.spawn_in(window, async move |view, cx| {
            while let Ok(summon) = requests.recv().await {
                if view
                    .update_in(cx, |this, window, cx| this.summon(summon, window, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        self.summons = Some(summons);
        let shortcut = self.preferences.global_shortcut.clone();
        if let Err(error) = self.register_shortcut(&shortcut) {
            self.error = Some(error);
        }
    }

    pub(super) fn summon(&mut self, summon: Summon, window: &mut Window, cx: &mut Context<Self>) {
        cx.activate(true);
        window.activate_window();
        if summon == Summon::QuickLaunch {
            self.open_quick(window, cx);
        }
    }

    fn register_shortcut(&mut self, shortcut: &str) -> Result<(), String> {
        #[cfg(windows)]
        {
            self.hotkey = match self.summons.clone() {
                Some(summons) if !shortcut.is_empty() => {
                    Some(crate::hotkey::Hotkey::register(shortcut, move || {
                        let _ = summons.try_send(Summon::QuickLaunch);
                    })?)
                }
                _ => None,
            };
        }
        #[cfg(not(windows))]
        let _ = shortcut;
        Ok(())
    }

    pub(super) fn choose_shortcut(&mut self, shortcut: &str, cx: &mut Context<Self>) {
        if self.preferences.global_shortcut == shortcut {
            return;
        }
        self.error = None;
        match self.register_shortcut(shortcut) {
            Ok(()) => {
                self.preferences.global_shortcut = shortcut.into();
                self.remember();
            }
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }

    pub(super) fn window_moved(&mut self, window: &Window) {
        if let Some(placement) = placement(window.window_bounds())
            && self.preferences.window != Some(placement)
        {
            self.preferences.window = Some(placement);
            self.placement_unsaved = true;
        }
    }

    pub(super) fn save_placement(&mut self) {
        if std::mem::take(&mut self.placement_unsaved) {
            self.remember();
        }
    }

    pub(super) fn save_before_close(&mut self) {
        if std::mem::take(&mut self.placement_unsaved) {
            let _ = self.core.save_desktop_preferences(&self.preferences);
        }
    }

    pub(super) fn close_dialogs(&self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            window.close_all_dialogs(cx);
        }
    }
}

fn placement(bounds: WindowBounds) -> Option<WindowPlacement> {
    let area = bounds.get_bounds();
    let placement = WindowPlacement {
        x: area.origin.x.into(),
        y: area.origin.y.into(),
        width: area.size.width.into(),
        height: area.size.height.into(),
        maximized: matches!(bounds, WindowBounds::Maximized(_)),
    };
    (placement.width >= 100. && placement.height >= 100. && placement.x > -30000.)
        .then_some(placement)
}

pub(crate) fn saved_window(
    saved: Option<WindowPlacement>,
    cx: &App,
) -> Option<(WindowBounds, DisplayId)> {
    let saved = saved?;
    let bounds = Bounds::new(
        point(px(saved.x), px(saved.y)),
        size(px(saved.width), px(saved.height)),
    );
    let display = cx
        .displays()
        .into_iter()
        .find(|display| title_visible(bounds, display.visible_bounds()))?;
    let bounds = if saved.maximized {
        WindowBounds::Maximized(bounds)
    } else {
        WindowBounds::Windowed(bounds)
    };
    Some((bounds, display.id()))
}

fn title_visible(window: Bounds<Pixels>, display: Bounds<Pixels>) -> bool {
    let title = Bounds::new(window.origin, size(window.size.width, px(32.)));
    let shown = title.intersect(&display).size;
    shown.width >= px(VISIBLE_TITLE.0) && shown.height >= px(VISIBLE_TITLE.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    }

    #[test]
    fn a_window_is_only_restored_where_its_title_bar_can_be_reached() {
        let display = area(0., 0., 1920., 1040.);
        for (window, expected) in [
            (area(100., 100., 900., 700.), true),
            (area(-600., 0., 900., 700.), true),
            (area(-850., 0., 900., 700.), false),
            (area(100., -700., 900., 760.), false),
            (area(100., 1035., 900., 700.), false),
            (area(2500., 100., 900., 700.), false),
        ] {
            assert_eq!(title_visible(window, display), expected, "{window:?}");
        }
    }

    #[test]
    fn minimized_windows_are_not_remembered() {
        assert!(placement(WindowBounds::Windowed(area(-32000., -32000., 160., 120.))).is_none());
        let saved = placement(WindowBounds::Maximized(area(-1800., 20., 900., 700.))).unwrap();
        assert!(saved.maximized);
        assert_eq!((saved.x, saved.width), (-1800., 900.));
    }
}
