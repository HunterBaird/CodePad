use super::*;
use codepad_core::{LaunchSet, SetEntry, SetLaunchResult};
use gpui_kit::{
    EventEmitter, PromptLevel,
    component::{
        checkbox::Checkbox,
        menu::{DropdownMenu, PopupMenuItem},
    },
};
use std::collections::HashSet;

struct SetDraft {
    id: String,
    name: Entity<InputState>,
    rows: Vec<DraftRow>,
}

struct DraftRow {
    entry: SetEntry,
    included: bool,
}

pub(super) enum SetsEvent {
    Loaded(Vec<LaunchSet>),
    Launch(String),
    Stop(String),
    Notice(String),
    Error(Option<String>),
}

impl EventEmitter<SetsEvent> for SetsView {}

pub(super) struct SetsView {
    core: Arc<Core>,
    items: Vec<LaunchSet>,
    projects: Vec<Project>,
    sessions: Vec<SessionInfo>,
    draft: Option<SetDraft>,
    load_request: u64,
    loading: bool,
    pending: bool,
    launching: Option<String>,
}

impl SetsView {
    pub(super) fn new(
        core: Arc<Core>,
        items: Vec<LaunchSet>,
        projects: Vec<Project>,
        sessions: Vec<SessionInfo>,
    ) -> Self {
        Self {
            core,
            items,
            projects,
            sessions,
            draft: None,
            load_request: 0,
            loading: false,
            pending: false,
            launching: None,
        }
    }

    pub(super) fn sync_data(
        &mut self,
        projects: Vec<Project>,
        sessions: Vec<SessionInfo>,
        cx: &mut Context<Self>,
    ) {
        self.projects = projects;
        self.sessions = sessions;
        cx.notify();
    }

    pub(super) fn set_launching(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        self.launching = id;
        cx.notify();
    }

    pub(super) fn load(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        self.load_request += 1;
        let request = self.load_request;
        let core = self.core.clone();
        let task = cx.background_spawn(async move { commands::list_launch_sets(&core) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                if this.load_request != request {
                    return;
                }
                this.loading = false;
                match result {
                    Ok(items) => {
                        this.items = items.clone();
                        cx.emit(SetsEvent::Loaded(items));
                    }
                    Err(error) => cx.emit(SetsEvent::Error(Some(error))),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn perform<T: Send + 'static>(
        &mut self,
        action: impl FnOnce(&Core) -> Result<T, String> + Send + 'static,
        success: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.pending {
            return;
        }
        self.pending = true;
        cx.emit(SetsEvent::Error(None));
        let core = self.core.clone();
        let task = cx.background_spawn(async move { action(&core) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.pending = false;
                match result {
                    Ok(value) => success(this, value, cx),
                    Err(error) => cx.emit(SetsEvent::Error(Some(error))),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn edit_set(
        &mut self,
        id: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pending || self.loading {
            return;
        }
        let set = id.and_then(|id| self.items.iter().find(|set| set.id == id));
        let name = set.map_or("", |set| set.name.as_str());
        let rows = draft_rows(set, self.projects.iter());
        self.draft = Some(SetDraft {
            id: set.map_or_else(String::new, |set| set.id.clone()),
            name: editor::input(name, "Launch set name", window, cx),
            rows,
        });
        cx.emit(SetsEvent::Error(None));
        cx.notify();
    }

    fn save_set(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = &self.draft else {
            return;
        };
        let set = LaunchSet {
            id: draft.id.clone(),
            name: editor::value(&draft.name, cx).trim().to_owned(),
            entries: draft
                .rows
                .iter()
                .filter(|row| row.included)
                .map(|row| row.entry.clone())
                .collect(),
        };
        self.perform(
            move |core| commands::save_launch_set(core, set),
            |this, (), cx| {
                this.draft = None;
                cx.emit(SetsEvent::Notice("Launch set saved".into()));
                this.load(cx);
            },
            cx,
        );
    }

    fn remove_set(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = &self.draft else {
            return;
        };
        let id = draft.id.clone();
        if id.is_empty() || self.pending {
            return;
        }
        self.pending = true;
        let prompt = window.prompt(
            PromptLevel::Warning,
            "Remove launch set?",
            Some("Its projects stay in your library."),
            &["Cancel", "Continue"],
            cx,
        );
        cx.spawn(async move |view, cx| {
            let accepted = matches!(prompt.await, Ok(1));
            let _ = view.update(cx, |this, cx| {
                this.pending = false;
                if accepted {
                    this.perform(
                        move |core| commands::delete_launch_set(core, id),
                        |this, (), cx| {
                            this.draft = None;
                            cx.emit(SetsEvent::Notice("Launch set removed".into()));
                            this.load(cx);
                        },
                        cx,
                    );
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn find_project(&self, id: &str) -> Option<&Project> {
        self.projects.iter().find(|project| project.id == id)
    }

    fn set_card(&self, set: &LaunchSet, cx: &mut Context<Self>) -> Div {
        let live: Vec<_> = active_sessions(set, &self.sessions).collect();
        let stoppable = live.iter().filter(|session| can_stop(session)).count();
        let busy = self.pending || self.loading;
        let launching = self.launching.as_deref() == Some(set.id.as_str());
        let launch_id = set.id.clone();
        let stop_id = set.id.clone();
        let edit_id = set.id.clone();
        let count = set.entries.len();
        let noun = if count == 1 { "profile" } else { "profiles" };
        let top = row()
            .gap_2()
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(heading(set.name.clone()))
                    .child(label(format!("{count} {noun}"))),
            )
            .when(!live.is_empty(), |top| {
                top.child(
                    row()
                        .gap_2()
                        .child(dot(GREEN))
                        .child(label(format!("{} active", live.len())).text_color(rgb(GREEN))),
                )
            });
        let last = set.entries.len().saturating_sub(1);
        let entries = column().children(set.entries.iter().enumerate().map(|(index, entry)| {
            let project = self.find_project(&entry.project_id);
            let project_name = project.map_or("Removed project", |project| project.name.as_str());
            let profile = find_profile(project, entry);
            let profile_name = profile.map_or("Removed profile", |profile| profile.name.as_str());
            let wait = profile
                .filter(|_| entry.wait && index < last)
                .map(
                    |profile| match codepad_core::url_port(&profile.browser_url) {
                        Some(port) => format!("Waits for port {port}"),
                        None => "Waits until finished".to_owned(),
                    },
                );
            let color = if profile_active(entry, &live) {
                GREEN
            } else {
                MUTED
            };
            row()
                .border_t_1()
                .border_color(rgb(BORDER))
                .px_1()
                .py_2()
                .gap_2()
                .child(dot(color))
                .when_some(project, |row, project| row.child(badge(project, false)))
                .child(
                    label(project_name.to_owned())
                        .flex_1()
                        .text_color(rgb(SOFT)),
                )
                .when(project.is_some_and(|project| project.needs_review), |row| {
                    row.child(label("Review required").text_color(rgb(AMBER)))
                })
                .children(wait.map(|wait| label(wait).text_color(rgb(BLUE))))
                .child(label(profile_name.to_owned()).max_w(px(200.)))
        }));
        let actions = row()
            .gap_2()
            .child(
                Button::new(SharedString::from(format!("set-start-{}", set.id)))
                    .small()
                    .primary()
                    .icon(Glyph::Play)
                    .label(if launching {
                        "Launching…"
                    } else {
                        "Launch set"
                    })
                    .disabled(busy || self.launching.is_some() || set.entries.is_empty())
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(SetsEvent::Launch(launch_id.clone()));
                    })),
            )
            .when(stoppable > 0, |actions| {
                actions.child(
                    Button::new(SharedString::from(format!("set-stop-{}", set.id)))
                        .small()
                        .danger()
                        .icon(Glyph::Square)
                        .label(format!("Stop ({stoppable})"))
                        .disabled(self.pending)
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(SetsEvent::Stop(stop_id.clone()));
                        })),
                )
            })
            .child(
                Button::new(SharedString::from(format!("set-edit-{}", set.id)))
                    .small()
                    .label("Edit")
                    .disabled(busy)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.edit_set(Some(&edit_id), window, cx)
                    })),
            );
        tile()
            .gap_3()
            .p_4()
            .child(top.child(actions))
            .child(entries)
    }

    fn set_editor(&self, draft: &SetDraft, cx: &mut Context<Self>) -> Div {
        tile()
            .p_4()
            .gap_4()
            .child(heading(if draft.id.is_empty() {
                "New launch set"
            } else {
                "Edit launch set"
            }))
            .child(editor::field(
                "Set name",
                "set-name",
                &draft.name,
                self.pending,
            ))
            .child(
                column()
                    .gap_2()
                    .child(heading("Projects"))
                    .when(draft.rows.is_empty(), |rows| {
                        rows.child(label("No projects yet"))
                    })
                    .children(
                        draft
                            .rows
                            .iter()
                            .enumerate()
                            .map(|(index, row)| self.set_project_row(index, row, draft, cx)),
                    ),
            )
            .child(
                row()
                    .gap_2()
                    .child(
                        Button::new("set-save")
                            .primary()
                            .label("Save launch set")
                            .disabled(self.pending || !draft.rows.iter().any(|row| row.included))
                            .on_click(cx.listener(|this, _, _, cx| this.save_set(cx))),
                    )
                    .child(
                        Button::new("set-cancel")
                            .label("Cancel")
                            .disabled(self.pending)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.draft = None;
                                cx.emit(SetsEvent::Error(None));
                                cx.notify();
                            })),
                    )
                    .when(!draft.id.is_empty(), |actions| {
                        actions.child(
                            Button::new("set-delete")
                                .danger()
                                .label("Remove set")
                                .disabled(self.pending)
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.remove_set(window, cx)),
                                ),
                        )
                    }),
            )
    }

    fn set_project_row(
        &self,
        index: usize,
        draft_row: &DraftRow,
        draft: &SetDraft,
        cx: &mut Context<Self>,
    ) -> Div {
        let entry = &draft_row.entry;
        let project = self.find_project(&entry.project_id);
        let name = project.map_or("Removed project", |project| project.name.as_str());
        let choices: Vec<_> = project
            .into_iter()
            .flat_map(|project| &project.profiles)
            .map(|profile| (profile.id.clone(), profile.name.clone()))
            .collect();
        let profile = choices
            .iter()
            .find(|(id, _)| id == &entry.profile_id)
            .map(|(_, name)| name.as_str())
            .unwrap_or("Removed profile");
        let selected = entry.profile_id.clone();
        let used = used_profiles(draft, index);
        let another = project
            .filter(|_| draft_row.included)
            .and_then(|project| unused_profile(project, draft));
        let has_next = draft.rows[index + 1..].iter().any(|row| row.included);
        let wait_label = match find_profile(project, entry)
            .and_then(|profile| codepad_core::url_port(&profile.browser_url))
        {
            Some(port) => format!("Wait for port {port} before starting the next"),
            None => "Wait until it finishes before starting the next".to_owned(),
        };
        let entity = cx.weak_entity();
        let controls = row()
            .flex_wrap()
            .gap_2()
            .child(
                Button::new(("set-profile", index))
                    .small()
                    .label(profile.to_owned())
                    .tooltip(format!("Profile for {name}"))
                    .icon(Glyph::ChevronDown)
                    .disabled(self.pending || !draft_row.included || choices.is_empty())
                    .dropdown_menu(move |menu, _, _| {
                        choices.iter().fold(menu, |menu, (id, name)| {
                            let entity = entity.clone();
                            let profile = id.clone();
                            menu.item(
                                PopupMenuItem::new(name.clone())
                                    .checked(id == &selected)
                                    .disabled(used.contains(id))
                                    .on_click(move |_, _, cx| {
                                        let _ = entity.update(cx, |this, cx| {
                                            if let Some(draft) = this.draft.as_mut()
                                                && let Some(row) = draft.rows.get_mut(index)
                                            {
                                                row.entry.profile_id.clone_from(&profile);
                                                cx.notify();
                                            }
                                        });
                                    }),
                            )
                        })
                    }),
            )
            .children(another.map(|profile| {
                Button::new(("set-another", index))
                    .small()
                    .ghost()
                    .icon(Glyph::Plus)
                    .tooltip(format!("Add another {name} profile"))
                    .disabled(self.pending)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(draft) = this.draft.as_mut()
                            && let Some(row) = draft.rows.get(index)
                        {
                            let entry = SetEntry {
                                project_id: row.entry.project_id.clone(),
                                profile_id: profile.clone(),
                                wait: false,
                            };
                            let row = DraftRow {
                                entry,
                                included: true,
                            };
                            draft.rows.insert(index + 1, row);
                            cx.notify();
                        }
                    }))
            }))
            .child(move_button(index, true, draft, self.pending, cx))
            .child(move_button(index, false, draft, self.pending, cx));
        row()
            .flex_wrap()
            .gap_3()
            .bg(rgb(BG))
            .rounded_md()
            .px_3()
            .py_2()
            .when_some(project, |row, project| row.child(badge(project, false)))
            .child(
                column()
                    .gap_1()
                    .flex_1()
                    .min_w_0()
                    .child(
                        Checkbox::new(("set-include", index))
                            .label(name.to_owned())
                            .checked(draft_row.included)
                            .disabled(self.pending || (project.is_none() && !draft_row.included))
                            .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                                if let Some(row) = this
                                    .draft
                                    .as_mut()
                                    .and_then(|draft| draft.rows.get_mut(index))
                                {
                                    row.included = *checked;
                                    cx.notify();
                                }
                            })),
                    )
                    .when(project.is_some_and(|project| project.needs_review), |row| {
                        row.child(label("Needs review").text_color(rgb(AMBER)))
                    })
                    .when(draft_row.included && has_next, |row| {
                        row.child(
                            Checkbox::new(("set-wait", index))
                                .label(wait_label)
                                .checked(entry.wait)
                                .disabled(self.pending)
                                .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                                    if let Some(row) = this
                                        .draft
                                        .as_mut()
                                        .and_then(|draft| draft.rows.get_mut(index))
                                    {
                                        row.entry.wait = *checked;
                                        cx.notify();
                                    }
                                })),
                        )
                    }),
            )
            .child(controls)
    }
}

impl Render for SetsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = column().p_6().gap_4().max_w(px(960.));
        if let Some(draft) = &self.draft {
            body = body.child(self.set_editor(draft, cx));
        } else {
            let create = Button::new("sets-new")
                .primary()
                .icon(Glyph::Plus)
                .label("New launch set")
                .disabled(self.pending || self.loading)
                .on_click(cx.listener(|this, _, window, cx| this.edit_set(None, window, cx)));
            if self.loading && self.items.is_empty() {
                body = body.child(label("Loading…"));
            } else if self.items.is_empty() {
                body = body.child(
                    column()
                        .items_center()
                        .gap_2()
                        .pt(px(72.))
                        .child(glyph(Glyph::Layers, 30., BLUE))
                        .child(heading("No launch sets yet").text_size(px(20.)).mb_3())
                        .child(create),
                );
            } else {
                body = body.child(
                    row()
                        .child(heading("Saved sets"))
                        .child(count_label(self.items.len()))
                        .child(div().flex_1())
                        .child(create),
                );
            }
            body = body.children(self.items.iter().map(|set| self.set_card(set, cx)));
        }
        column().flex_1().min_h_0().child(
            div()
                .overflow_y_scrollbar()
                .id("sets-scroll")
                .flex_1()
                .min_h_0()
                .child(body),
        )
    }
}

impl Launcher {
    pub(super) fn open_sets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let projects: Vec<_> = self.projects.iter().map(|e| e.project.clone()).collect();
        let sessions = self.sessions.clone();
        let view = if let Some(existing) = self.sets_view.clone() {
            existing.update(cx, |view, cx| {
                view.sync_data(projects, sessions, cx);
                view.load(cx);
            });
            existing
        } else {
            let core = self.core.clone();
            let items = self.sets_items.clone();
            let view = cx.new(|_| SetsView::new(core, items, projects, sessions));
            let sub = cx.subscribe_in(&view, window, |this, _, event, window, cx| match event {
                SetsEvent::Loaded(items) => {
                    this.sets_items = items.clone();
                }
                SetsEvent::Launch(id) => this.start_set(id.clone(), cx),
                SetsEvent::Stop(id) => this.stop_set(id, window, cx),
                SetsEvent::Notice(msg) => {
                    this.notice = Some(msg.clone());
                    cx.notify();
                }
                SetsEvent::Error(err) => {
                    if this.page == Page::Sets {
                        this.error = err.clone();
                        cx.notify();
                    }
                }
            });
            view.update(cx, |view, cx| view.load(cx));
            self.sets_view = Some(view.clone());
            self._sets_events = Some(sub);
            view
        };
        let _ = view;
    }

    pub(super) fn load_sets(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = self.sets_view.clone() {
            view.update(cx, |view, cx| view.load(cx));
            return;
        }
        let core = self.core.clone();
        let task = cx.background_spawn(async move { commands::list_launch_sets(&core) });
        cx.spawn(async move |view, cx| {
            if let Ok(items) = task.await {
                let _ = view.update(cx, |this, cx| {
                    this.sets_items = items;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn sync_sets_view(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = self.sets_view.clone() {
            let projects: Vec<_> = self.projects.iter().map(|e| e.project.clone()).collect();
            let sessions = self.sessions.clone();
            view.update(cx, |view, cx| view.sync_data(projects, sessions, cx));
        }
    }

    pub(super) fn start_set(&mut self, id: String, cx: &mut Context<Self>) {
        if self.busy.modal || self.refreshing {
            return;
        }
        if self.launching_set.is_some() {
            self.error = Some("Another launch set is still starting.".into());
            cx.notify();
            return;
        }
        self.notice = None;
        self.error = None;
        self.launching_set = Some(id.clone());
        if let Some(view) = self.sets_view.clone() {
            view.update(cx, |view, cx| view.set_launching(Some(id.clone()), cx));
        }
        let core = self.core.clone();
        let task = cx.background_spawn(async move { commands::launch_set(&core, id) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.launching_set = None;
                if let Some(view) = this.sets_view.clone() {
                    view.update(cx, |view, cx| view.set_launching(None, cx));
                }
                this.refresh(cx);
                match result {
                    Ok(SetLaunchResult {
                        started,
                        skipped,
                        errors,
                        not_started,
                    }) => {
                        let mut summary = vec![format!("{started} started")];
                        if !skipped.is_empty() {
                            summary.push(format!("{} already active", skipped.len()));
                        }
                        if !errors.is_empty() {
                            summary.push(format!("{} failed", errors.len()));
                            let mut errors = errors.join("\n");
                            if !not_started.is_empty() {
                                let names = not_started.join(", ");
                                errors.push_str(&format!("\nNot started: {names}"));
                            }
                            this.error = Some(errors);
                        }
                        this.notice = Some(summary.join(" · "));
                    }
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn can_stop_set(&self, set: &LaunchSet) -> bool {
        active_sessions(set, &self.sessions).any(can_stop)
    }

    pub(super) fn stop_set(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(set) = self.sets_items.iter().find(|set| set.id == id) else {
            return;
        };
        let targets: Vec<_> = active_sessions(set, &self.sessions)
            .filter(|session| can_stop(session))
            .map(|session| (session.id.clone(), session.project_name.clone()))
            .collect();
        self.confirm_stop_sessions(set.name.clone(), targets, window, cx);
    }

    pub(super) fn confirm_stop_sessions(
        &mut self,
        name: String,
        targets: Vec<(String, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if targets.is_empty() {
            return;
        }
        self.confirm(
            format!("Stop sessions in {name}?"),
            format!(
                "Stop {} active {}?\n\n{}",
                targets.len(),
                if targets.len() == 1 {
                    "session"
                } else {
                    "sessions"
                },
                targets
                    .iter()
                    .map(|(_, label)| label.as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            ),
            window,
            cx,
            move |this, cx| {
                this.notice = None;
                this.perform(
                    move |core| {
                        let mut stopped = 0;
                        let mut errors = Vec::new();
                        for (id, label) in targets {
                            match commands::stop_session(core, id) {
                                Ok(_) => stopped += 1,
                                Err(error) => errors.push(format!("{label}: {error}")),
                            }
                        }
                        Ok((stopped, errors))
                    },
                    move |this, (stopped, errors), _| {
                        if stopped > 0 {
                            let noun = if stopped == 1 { "session" } else { "sessions" };
                            this.notice = Some(format!("Stopped {stopped} {noun} in {name}"));
                        }
                        if !errors.is_empty() {
                            this.error = Some(errors.join("\n"));
                        }
                    },
                    cx,
                );
            },
        );
    }
}

fn move_button(
    index: usize,
    up: bool,
    draft: &SetDraft,
    busy: bool,
    cx: &mut Context<SetsView>,
) -> Button {
    let current = &draft.rows[index];
    let next = if up {
        draft.rows[..index].iter().rposition(|row| row.included)
    } else {
        draft
            .rows
            .iter()
            .enumerate()
            .skip(index + 1)
            .find_map(|(other, row)| row.included.then_some(other))
    };
    let (id, icon, tooltip) = if up {
        (
            "set-move-up",
            Glyph::ArrowUp,
            "Move earlier in launch order",
        )
    } else {
        (
            "set-move-down",
            Glyph::ArrowDown,
            "Move later in launch order",
        )
    };
    Button::new((id, index))
        .small()
        .ghost()
        .icon(icon)
        .tooltip(tooltip)
        .disabled(busy || !current.included || next.is_none())
        .on_click(cx.listener(move |this, _, _, cx| {
            if let Some(draft) = this.draft.as_mut()
                && let Some(other) =
                    next.filter(|&other| index < draft.rows.len() && other < draft.rows.len())
            {
                draft.rows.swap(index, other);
                cx.notify();
            }
        }))
}

fn draft_rows<'a>(
    set: Option<&LaunchSet>,
    projects: impl Iterator<Item = &'a Project>,
) -> Vec<DraftRow> {
    let mut seen = HashSet::new();
    let mut used = HashSet::new();
    let mut rows = Vec::new();
    if let Some(set) = set {
        for entry in &set.entries {
            seen.insert(entry.project_id.as_str());
            if used.insert((&entry.project_id, &entry.profile_id)) {
                rows.push(DraftRow {
                    entry: entry.clone(),
                    included: true,
                });
            }
        }
    }
    for project in projects {
        if seen.insert(project.id.as_str()) {
            let profile_id = project
                .profiles
                .iter()
                .find(|profile| profile.id == project.default_profile_id)
                .or_else(|| project.profiles.first())
                .map_or_else(String::new, |profile| profile.id.clone());
            rows.push(DraftRow {
                entry: SetEntry {
                    project_id: project.id.clone(),
                    profile_id,
                    wait: false,
                },
                included: false,
            });
        }
    }
    rows
}

fn find_profile<'a>(
    project: Option<&'a Project>,
    entry: &SetEntry,
) -> Option<&'a codepad_core::LaunchProfile> {
    project?
        .profiles
        .iter()
        .find(|profile| profile.id == entry.profile_id)
}

fn used_profiles(draft: &SetDraft, index: usize) -> HashSet<String> {
    let project = &draft.rows[index].entry.project_id;
    draft
        .rows
        .iter()
        .enumerate()
        .filter(|(other, row)| *other != index && row.included && row.entry.project_id == *project)
        .map(|(_, row)| row.entry.profile_id.clone())
        .collect()
}

fn unused_profile(project: &Project, draft: &SetDraft) -> Option<String> {
    project
        .profiles
        .iter()
        .map(|profile| &profile.id)
        .find(|id| {
            !draft
                .rows
                .iter()
                .any(|row| row.entry.project_id == project.id && row.entry.profile_id == **id)
        })
        .cloned()
}

fn active_sessions<'a>(
    set: &'a LaunchSet,
    sessions: &'a [SessionInfo],
) -> impl Iterator<Item = &'a SessionInfo> {
    sessions.iter().filter(|session| {
        session.status.is_active()
            && set
                .entries
                .iter()
                .any(|entry| entry.project_id == session.project_id)
    })
}

fn profile_active(entry: &SetEntry, sessions: &[&SessionInfo]) -> bool {
    sessions.iter().any(|session| {
        session.project_id == entry.project_id && session.profile_id == entry.profile_id
    })
}

fn can_stop(session: &SessionInfo) -> bool {
    session.can_stop && session.status != SessionStatus::Stopping
}

#[cfg(test)]
mod tests {
    use super::*;
    use codepad_core::LaunchProfile;

    #[test]
    fn draft_preserves_saved_order_and_removed_profile_ids() {
        let current = Project {
            id: "current".into(),
            default_profile_id: "new".into(),
            profiles: vec![LaunchProfile {
                id: "new".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let additional = Project {
            id: "additional".into(),
            profiles: current.profiles.clone(),
            ..Default::default()
        };
        let set = LaunchSet {
            id: "test".into(),
            name: "Test".into(),
            entries: [
                ("deleted", "gone"),
                ("current", "old"),
                ("current", "new"),
                ("current", "new"),
            ]
            .into_iter()
            .map(|(project_id, profile_id)| SetEntry {
                project_id: project_id.into(),
                profile_id: profile_id.into(),
                wait: false,
            })
            .collect(),
        };
        let rows = draft_rows(Some(&set), [&current, &additional].into_iter());
        let actual: Vec<_> = rows
            .iter()
            .map(|row| {
                (
                    row.entry.project_id.as_str(),
                    row.entry.profile_id.as_str(),
                    row.included,
                )
            })
            .collect();
        assert_eq!(
            actual,
            [
                ("deleted", "gone", true),
                ("current", "old", true),
                ("current", "new", true),
                ("additional", "new", false)
            ]
        );
    }
}
