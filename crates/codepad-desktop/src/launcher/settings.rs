use super::*;
use gpui_kit::{ClipboardItem, component::WindowExt};
use std::path::PathBuf;

fn shortcuts() -> [(&'static str, &'static str); 11] {
    let mac = cfg!(target_os = "macos");
    [
        ("1", "Projects"),
        ("2", "Activity"),
        ("3", "Launch sets"),
        ("/", "Search"),
        ("N", "New project"),
        ("Shift+S", "Scan workspace"),
        ("R", "Refresh"),
        ("?", "Shortcuts"),
        (if mac { "⌘K" } else { "Ctrl+K" }, "Quick launch"),
        (if mac { "⌘S" } else { "Ctrl+S" }, "Save project"),
        ("Esc", "Back"),
    ]
}

const QUICK_SHORTCUTS: [(&str, &str); 5] = [
    (">", "Commands"),
    ("Tab", "Project actions"),
    ("Esc", "Back"),
    ("Shift+Enter", "Open in tool / Stop set"),
    ("Alt+Enter", "Open folder"),
];

fn key_grid(keys: &[(&'static str, &'static str)]) -> Div {
    div()
        .grid()
        .grid_cols(2)
        .gap_x_4()
        .gap_y_2()
        .children(keys.iter().map(|&(key, action)| {
            row()
                .gap_2()
                .min_w_0()
                .child(row().w(px(84.)).flex_shrink_0().child(keycap(key)))
                .child(
                    div()
                        .min_w_0()
                        .text_size(px(13.))
                        .text_color(rgb(SOFT))
                        .truncate()
                        .child(action),
                )
        }))
}

fn shortcut_sheet() -> Div {
    column()
        .gap_3()
        .pb_2()
        .child(caption("GENERAL"))
        .child(key_grid(&shortcuts()))
        .child(caption("QUICK LAUNCH").mt_3())
        .child(key_grid(&QUICK_SHORTCUTS))
}

fn card_title(title: &'static str) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .text_size(px(13.5))
        .font_weight(FontWeight::MEDIUM)
        .truncate()
        .child(title)
}

impl Launcher {
    pub(super) fn show_shortcuts(&self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        window.open_dialog(cx, |dialog, _, _| {
            dialog
                .title("Keyboard shortcuts")
                .w(px(660.))
                .child(shortcut_sheet())
        });
    }

    pub(super) fn load_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.location = None;
        self.terminal = None;
        let handle = window.window_handle();
        self.perform(
            |core| {
                Ok((
                    commands::library_location(core)?,
                    commands::get_terminal_preference(core),
                ))
            },
            move |this, (location, preference), cx| {
                this.location = Some(location);
                match preference {
                    Ok(value) => {
                        let _ = handle.update(cx, |_, window, cx| {
                            this.terminal = Some(terminal::Terminal::new(Some(value), window, cx))
                        });
                    }
                    Err(error) => this.error = Some(error),
                }
            },
            cx,
        );
    }
    pub(super) fn save_default_terminal(&mut self, cx: &mut Context<Self>) {
        if let Some(value) = self
            .terminal
            .as_ref()
            .and_then(|terminal| terminal.read(cx))
        {
            self.perform(
                move |core| commands::save_terminal_preference(core, value),
                |this, _, _| this.notice = Some("Default terminal saved.".into()),
                cx,
            );
        }
    }

    pub(super) fn choose_theme(&mut self, name: &str, cx: &mut Context<Self>) {
        self.preferences.theme = scheme(name).name.into();
        self.preferences.match_system = false;
        apply_theme(name, cx);
        self.remember();
        cx.notify();
    }
    pub(super) fn cycle_theme(&mut self, cx: &mut Context<Self>) {
        let current = scheme(&self.preferences.theme).name;
        let index = SCHEMES
            .iter()
            .position(|item| item.name == current)
            .unwrap_or_default();
        self.choose_theme(SCHEMES[(index + 1) % SCHEMES.len()].name, cx);
    }
    pub(super) fn backup_dialog(
        &mut self,
        export: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.modal {
            return;
        }
        if !export {
            self.pick_action_path(
                "Import CodePad backup".into(),
                false,
                window,
                cx,
                |this, path, _, cx| this.backup(path, false, cx),
            );
            return;
        }
        self.busy.modal = true;
        let folder = dirs::document_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_default();
        let prompt = cx.prompt_for_new_path(&folder, Some("codepad-library.json"));
        cx.spawn(async move |view, cx| {
            let result = prompt.await;
            let _ = view.update(cx, |this, cx| {
                this.busy.modal = false;
                match result {
                    Ok(Ok(Some(path))) => this.backup(path, true, cx),
                    Ok(Err(error)) => this.error = Some(error.to_string()),
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn backup(&mut self, path: PathBuf, export: bool, cx: &mut Context<Self>) {
        let Some(path) = path.to_str().map(str::to_owned) else {
            self.error = Some("Choose a path with a valid Unicode name.".into());
            return;
        };
        if export {
            self.perform(
                move |core| commands::export_library(core, path),
                |this, count, _| this.notice = Some(format!("Exported {count} projects")),
                cx,
            );
        } else {
            self.perform(
                move |core| {
                    let result = commands::import_library(core, path)?;
                    Ok((result, commands::library_location(core)?))
                },
                |this, (report, location), cx| {
                    this.location = Some(location);
                    let mut notice = format!(
                        "Imported {} projects and {} launch sets",
                        report.imported, report.sets_imported
                    );
                    let skipped = report.skipped + report.sets_skipped;
                    if skipped > 0 {
                        notice.push_str(&format!(" · {skipped} skipped"));
                    }
                    this.notice = Some(notice);
                    this.refresh(cx);
                    this.load_sets(cx);
                },
                cx,
            );
        }
    }

    fn appearance_section(&self, cx: &mut Context<Self>) -> Div {
        let current = scheme(&self.preferences.theme);
        let themes = div()
            .grid()
            .grid_cols(3)
            .gap_2()
            .children(SCHEMES.map(|item| {
                Button::new(item.name)
                    .h(px(50.))
                    .when(item.name == current.name, |button| {
                        button.bg(rgb(SELECTED)).border_color(rgb(BLUE))
                    })
                    .child(
                        row()
                            .w_full()
                            .gap_2()
                            .child(item.swatch())
                            .child(label(item.name).flex_1().text_color(rgb(TEXT)))
                            .when(item.name == current.name, |r| {
                                r.child(glyph(Glyph::Check, 15., BLUE))
                            }),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.choose_theme(item.name, cx)))
            }));
        let system = row()
            .gap_2()
            .child(label("Use Daylight while the system is in light mode").flex_1())
            .children([(true, "On"), (false, "Off")].map(|(on, name)| {
                Button::new(SharedString::from(format!("match-system-{name}")))
                    .small()
                    .label(name)
                    .when(self.preferences.match_system == on, |button| {
                        button.primary()
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.preferences.match_system = on;
                        apply_theme(shown_theme(&this.preferences, window), cx);
                        this.remember();
                        cx.notify();
                    }))
            }));
        section()
            .gap_3()
            .child(heading("Appearance"))
            .child(themes)
            .child(system)
            .child(
                row()
                    .gap_2()
                    .child(label("Project spacing").flex_1())
                    .children(
                        [(false, "Comfortable"), (true, "Compact")].map(|(dense, name)| {
                            Button::new(name)
                                .small()
                                .label(name)
                                .when(self.preferences.dense == dense, |btn| btn.primary())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.preferences.dense = dense;
                                    this.remember();
                                    cx.notify();
                                }))
                        }),
                    ),
            )
    }

    fn terminal_section(&self, cx: &mut Context<Self>) -> Div {
        section()
            .gap_3()
            .child(heading("Default terminal"))
            .when_some(self.terminal.as_ref(), |section, terminal| {
                section.child(self.terminal_fields(terminal, cx))
            })
    }

    fn notifications_section(&self, cx: &mut Context<Self>) -> Div {
        section()
            .gap_3()
            .child(heading("Notifications"))
            .child(
                row()
                    .gap_2()
                    .child(label("Failed sessions").flex_1())
                    .children([(true, "On"), (false, "Off")].map(|(on, name)| {
                        Button::new(SharedString::from(format!("notify-failures-{name}")))
                            .small()
                            .label(name)
                            .when(on, |btn| btn.tooltip("When CodePad is in the background"))
                            .when(self.preferences.notify_failures == on, |btn| btn.primary())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.preferences.notify_failures = on;
                                this.remember();
                                cx.notify();
                            }))
                    })),
            )
            .child(
                row()
                    .gap_2()
                    .child(label("Finished runs of 10 seconds or more").flex_1())
                    .children([(true, "On"), (false, "Off")].map(|(on, name)| {
                        Button::new(SharedString::from(format!("notify-finished-{name}")))
                            .small()
                            .label(name)
                            .when(on, |btn| btn.tooltip("When CodePad is in the background"))
                            .when(self.preferences.notify_finished == on, |btn| btn.primary())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.preferences.notify_finished = on;
                                this.remember();
                                cx.notify();
                            }))
                    })),
            )
    }

    fn shortcut_section(&self, cx: &mut Context<Self>) -> Div {
        let choices = std::iter::once(("", "Off"))
            .chain(crate::hotkey::CHOICES.map(|shortcut| (shortcut, shortcut)));
        section()
            .gap_3()
            .child(
                column()
                    .gap_1()
                    .child(heading("Global shortcut"))
                    .child(label(
                        "Opens Quick launch from any program while CodePad is running.",
                    )),
            )
            .child(
                row()
                    .gap_2()
                    .flex_wrap()
                    .children(choices.map(|(shortcut, name)| {
                        Button::new(SharedString::from(format!("global-shortcut-{name}")))
                            .small()
                            .label(name)
                            .when(self.preferences.global_shortcut == shortcut, |button| {
                                button.primary()
                            })
                            .on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.choose_shortcut(shortcut, cx)
                                }),
                            )
                    })),
            )
    }

    fn backup_section(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let status = self.location.as_ref().map(|info| {
            let (color, text) = match &info.error {
                Some(error) => (RED, error.clone()),
                None if !info.exists => (MUTED, "No library file yet".into()),
                None => match info.project_count.unwrap_or_default() {
                    1 => (GREEN, "1 project saved".into()),
                    count => (GREEN, format!("{count} projects saved")),
                },
            };
            row()
                .gap_2()
                .flex_shrink_0()
                .max_w(px(360.))
                .px_2p5()
                .py(px(3.))
                .rounded_full()
                .border_1()
                .border_color(rgb(BORDER))
                .child(dot(color))
                .child(label(text).text_color(rgb(SOFT)))
        });
        let busy = self.busy.modal || self.refreshing;
        let transfer = [
            (
                true,
                "export-library",
                Glyph::Upload,
                "Export library",
                "Includes environment variables in plain text",
                "Export…",
            ),
            (
                false,
                "import-library",
                Glyph::Download,
                "Import library",
                "Existing projects aren't replaced",
                "Import…",
            ),
        ]
        .into_iter()
        .enumerate()
        .map(|(index, (export, id, icon, title, tooltip, action))| {
            row()
                .gap_3()
                .px_4()
                .py_3()
                .when(index > 0, |line| {
                    line.border_t_1().border_color(rgb(BORDER))
                })
                .child(icon_box(icon, BLUE, 30.))
                .child(card_title(title))
                .child(
                    Button::new(id)
                        .small()
                        .label(action)
                        .tooltip(tooltip)
                        .disabled(busy)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.backup_dialog(export, window, cx)
                        })),
                )
        });
        let transfer = tile().overflow_hidden().children(transfer);

        let inner = (width.min(930.) - 48.).max(320.);
        let columns = ((inner - 170.) / 7.6).max(18.) as usize;
        let mut storage = tile().overflow_hidden().child(
            row()
                .gap_3()
                .px_4()
                .py_3()
                .child(card_title("Storage"))
                .child(
                    Button::new("open-settings")
                        .small()
                        .label("Open folder")
                        .icon(Glyph::FolderOpen)
                        .disabled(self.busy.modal)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.spawn_command(commands::open_settings_folder, |_, _, _| {}, cx)
                        })),
                ),
        );
        if let Some(info) = &self.location {
            for (name, path) in [
                ("Library", &info.library_path),
                ("Tools", &info.tools_path),
                ("App", &info.executable_path),
            ] {
                let path = display_path(path);
                storage = storage.child(
                    row()
                        .gap_3()
                        .px_4()
                        .py_2()
                        .border_t_1()
                        .border_color(rgb(BORDER))
                        .child(label(name).w(px(64.)).flex_shrink_0())
                        .child(
                            mono_label(path_text(&path, columns), cx)
                                .flex_1()
                                .min_w_0()
                                .text_color(rgb(SOFT)),
                        )
                        .child(
                            Button::new(SharedString::from(format!("copy-{name}")))
                                .xsmall()
                                .ghost()
                                .tooltip(format!("Copy {path}"))
                                .icon(Glyph::Copy)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(path.clone()));
                                    this.notice = Some("Path copied.".into());
                                    cx.notify();
                                })),
                        ),
                );
            }
        }
        section()
            .gap_3()
            .child(
                row()
                    .gap_3()
                    .child(heading("Library").flex_1())
                    .children(status),
            )
            .child(transfer)
            .child(storage)
    }

    fn shortcuts_row(&self, cx: &mut Context<Self>) -> Div {
        tile()
            .flex_row()
            .items_center()
            .px_4()
            .py_3()
            .gap_3()
            .child(icon_box(Glyph::Keyboard, BLUE, 30.))
            .child(card_title("Keyboard shortcuts"))
            .child(keycap("?"))
            .child(
                Button::new("show-shortcuts")
                    .small()
                    .label("View")
                    .on_click(cx.listener(|this, _, window, cx| this.show_shortcuts(window, cx))),
            )
    }

    fn about_section(&self, cx: &mut Context<Self>) -> Div {
        const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
        let links = [
            ("about-source", "Source code", ""),
            ("about-report", "Report a problem", "/issues"),
            ("about-license", "GPL-3.0 license", "/blob/main/LICENSE"),
            (
                "about-notices",
                "Third-party licenses",
                "/blob/main/THIRD-PARTY-NOTICES.txt",
            ),
        ]
        .map(|(id, name, page)| {
            let url = format!("{REPOSITORY}{page}");
            Button::new(id)
                .small()
                .label(name)
                .tooltip(url.clone())
                .on_click(cx.listener(move |this, _, _, cx| {
                    let url = url.clone();
                    this.spawn_command(move |_| commands::open_url(url), |_, (), _| {}, cx);
                }))
        });
        tile()
            .px_4()
            .py_3()
            .gap_3()
            .child(
                row()
                    .gap_3()
                    .child(icon_box(Glyph::Info, BLUE, 30.))
                    .child(card_title(concat!("CodePad ", env!("CARGO_PKG_VERSION")))),
            )
            .child(row().flex_wrap().gap_2().children(links))
    }

    pub(super) fn settings_view(&self, width: f32, cx: &mut Context<Self>) -> Div {
        column().flex_1().min_h_0().child(
            div()
                .overflow_y_scrollbar()
                .id("settings-scroll")
                .flex_1()
                .min_h_0()
                .child(
                    column()
                        .p_6()
                        .gap_5()
                        .max_w(px(930.))
                        .child(self.appearance_section(cx))
                        .child(self.terminal_section(cx))
                        .child(self.notifications_section(cx))
                        .when(cfg!(windows), |page| page.child(self.shortcut_section(cx)))
                        .child(self.backup_section(width, cx))
                        .child(self.shortcuts_row(cx))
                        .child(self.about_section(cx)),
                ),
        )
    }
}
