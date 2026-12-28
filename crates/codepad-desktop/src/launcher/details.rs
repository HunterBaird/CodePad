use super::{activity::render_output, tools::project_tools_available, *};
use gpui_kit::{
    ClipboardItem,
    component::input::{Textarea, TextareaState},
};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub(super) struct NotesDraft {
    id: String,
    input: Entity<TextareaState>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn relative_age(timestamp: u64) -> String {
    let seconds = now().saturating_sub(timestamp);
    match seconds {
        0..=59 => "just now".into(),
        60..=3599 => format!("{}m ago", seconds / 60),
        3600..=86399 => format!("{}h ago", seconds / 3600),
        _ => format!("{}d ago", seconds / 86400),
    }
}

impl Launcher {
    pub(super) fn inspect(&mut self, id: String, cx: &mut Context<Self>) {
        if self.selected.as_ref() != Some(&id) {
            self.notes_draft = None;
            self.activity.inspector_scroll.scroll_to_bottom();
        }
        self.selected = Some(id.clone());
        cx.notify();
        if self
            .projects
            .iter()
            .find(|item| item.project.id == id)
            .is_none_or(|item| !project_tools_available(item))
        {
            return;
        }
        self.ensure_tools(cx);
    }

    pub(super) fn check_remote(&mut self, id: String, cx: &mut Context<Self>) {
        self.update_git(id, |core, id| commands::git_status(core, id, true), cx);
    }

    fn pull(&mut self, id: String, cx: &mut Context<Self>) {
        self.update_git(id, commands::git_pull, cx);
    }

    fn update_git(
        &mut self,
        id: String,
        command: fn(&Core, String) -> Result<GitInfo, String>,
        cx: &mut Context<Self>,
    ) {
        if self.refreshing
            || self.busy.modal
            || self.busy.git(&id)
            || !self
                .projects
                .iter()
                .any(|item| item.project.id == id && project_tools_available(item))
        {
            return;
        }
        self.error = None;
        self.busy.git.insert(id.clone());
        let project = id.clone();
        let core = self.core.clone();
        let task = cx.background_spawn(async move { command(&core, id) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.busy.git.remove(&project);
                match result {
                    Ok(info) => {
                        this.filters.git.insert(project.clone(), Ok(info));
                        this.filters.checked_at.insert(project, Instant::now());
                    }
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn restart_profile(
        &mut self,
        project_id: String,
        profile_id: String,
        cx: &mut Context<Self>,
    ) {
        if self.refreshing
            || self.busy.project(&project_id)
            || !self
                .projects
                .iter()
                .any(|entry| entry.project.id == project_id && project_tools_available(entry))
        {
            return;
        }
        let sessions = self
            .sessions
            .iter()
            .filter(|session| {
                session.project_id == project_id
                    && session.profile_id == profile_id
                    && session.can_stop
                    && session.status.is_active()
                    && session.status != SessionStatus::Stopping
            })
            .map(|session| session.id.clone())
            .collect::<Vec<_>>();
        let key = project_id.clone();
        self.perform_project(
            key,
            move |core| {
                let mut stopping = Vec::new();
                for id in sessions {
                    let session = commands::stop_session(core, id)?;
                    if session.status.is_active() {
                        stopping.push(session.id);
                    }
                }
                Ok(stopping)
            },
            move |this, stopping, cx| {
                this.relaunch_when_stopped(project_id, profile_id, stopping, cx);
            },
            cx,
        );
    }

    fn relaunch_when_stopped(
        &mut self,
        project: String,
        profile: String,
        stopping: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        let all_stopped = move |sessions: &[SessionInfo]| {
            !sessions
                .iter()
                .any(|item| item.status.is_active() && stopping.contains(&item.id))
        };
        if all_stopped(&self.sessions) {
            self.launch_now(project, Some(profile), cx);
            return;
        }
        self.busy.projects.insert(project.clone());
        let (signal, updates) = async_channel::bounded(1);
        let timeout_signal = signal.clone();
        let observer = cx.observe_self(move |this, _| {
            if all_stopped(&this.sessions) {
                let _ = signal.try_send(true);
            }
        });
        let timeout = cx.spawn(async move |_, cx| {
            cx.background_executor()
                .timer(Duration::from_secs(20))
                .await;
            let _ = timeout_signal.try_send(false);
        });
        cx.spawn(async move |view, cx| {
            let stopped = matches!(updates.recv().await, Ok(true));
            drop((observer, timeout));
            let _ = view.update(cx, |this, cx| {
                this.busy.projects.remove(&project);
                if stopped {
                    this.launch_now(project, Some(profile), cx);
                } else {
                    this.error = Some("The previous session is still stopping.".into());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn copy_button(
        &self,
        id: impl Into<SharedString>,
        title: &'static str,
        text: String,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(id.into())
            .small()
            .ghost()
            .icon(Glyph::Copy)
            .tooltip(title)
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                this.notice = Some(format!("{} copied", title.trim_start_matches("Copy ")));
                cx.notify();
            }))
    }

    pub(super) fn locate_project(
        &mut self,
        id: String,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.projects.iter().find(|entry| entry.project.id == id) else {
            return;
        };
        let previous = display_path(&entry.project.path);
        self.pick_action_path(format!("Locate folder for {name}"), true, window, cx,
            move |this, path, window, cx| {
                let path = path.to_string_lossy().into_owned();
                let selected = display_path(&path);
                this.confirm(
                    format!("Use this folder for {name}?"),
                    format!("Current folder\n{previous}\n\nSelected folder\n{selected}"),
                    window, cx,
                    move |this, cx| this.perform(
                        move |core| commands::relocate_project(core, id, path),
                        |this, adjusted, cx| {
                            this.refresh(cx);
                            this.notice = Some(if adjusted == 0 {
                                "Project folder updated".into()
                            } else {
                                format!("Project folder updated · {adjusted} launch profiles adjusted")
                            });
                        },
                        cx,
                    ),
                );
            },
        );
    }

    pub(super) fn duplicate_project(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.projects.iter().find(|entry| entry.project.id == id) else {
            return;
        };
        self.confirm(
            format!("Duplicate {}?", entry.project.name),
            "The copy uses the same folder.".into(),
            window,
            cx,
            move |this, cx| {
                this.perform(
                    move |core| commands::duplicate_project(core, id),
                    |this, project, cx| {
                        this.selected = Some(project.id);
                        this.notes_draft = None;
                        this.refresh(cx);
                        this.notice = Some(format!("Created {}", project.name));
                    },
                    cx,
                )
            },
        );
    }

    fn project_actions(&self, entry: &LibraryProject, cx: &mut Context<Self>) -> Div {
        let project = &entry.project;
        let id = project.id.clone();
        let edit_id = id.clone();
        let favorite_id = id.clone();
        let favorite = project.favorite;
        let available = entry.folder_status.state == "available";
        let busy = self.busy.project(&id) || self.refreshing;
        row()
            .flex_wrap()
            .gap_1()
            .child(
                Button::new("edit-project")
                    .small()
                    .secondary()
                    .icon(Glyph::Pencil)
                    .label(if project.needs_review {
                        "Review"
                    } else {
                        "Edit"
                    })
                    .disabled(busy)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.edit(Some(&edit_id), window, cx)
                    })),
            )
            .child(
                Button::new("inspector-favorite")
                    .small()
                    .ghost()
                    .icon(glyph(
                        if favorite {
                            Glyph::StarFill
                        } else {
                            Glyph::Star
                        },
                        15.,
                        if favorite { AMBER } else { MUTED },
                    ))
                    .tooltip(if favorite {
                        "Remove favorite"
                    } else {
                        "Favorite"
                    })
                    .disabled(busy)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.favorite(favorite_id.clone(), !favorite, cx)
                    })),
            )
            .when(available, |actions| {
                let id = id.clone();
                actions.child(
                    Button::new("open-folder")
                        .small()
                        .ghost()
                        .label("Open folder")
                        .icon(Glyph::FolderOpen)
                        .disabled(busy)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let id = id.clone();
                            this.spawn_command(
                                move |core| commands::open_project_folder(core, id),
                                |_, (), _| {},
                                cx,
                            );
                        })),
                )
            })
            .when(!available, |actions| {
                let name = project.name.clone();
                actions.child(
                    Button::new("locate-folder")
                        .small()
                        .ghost()
                        .icon(Glyph::FolderSearch)
                        .label("Locate folder…")
                        .disabled(busy)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.locate_project(id.clone(), name.clone(), window, cx);
                        })),
                )
            })
            .child(self.project_menu("inspector-menu", entry, cx))
    }

    fn inspector_git(&self, project: &Project, cx: &mut Context<Self>) -> Option<Div> {
        let details = column().gap_2().mt_3();
        let info = match self.filters.git.get(&project.id) {
            None => {
                return Some(details.child(heading("Git")).child(label("Loading…")));
            }
            Some(Err(error)) => {
                return Some(
                    details.child(heading("Git")).child(
                        div()
                            .text_size(px(13.))
                            .text_color(rgb(AMBER))
                            .child(error.clone()),
                    ),
                );
            }
            Some(Ok(info)) if info.kind == "notRepository" => return None,
            Some(Ok(info)) => info,
        };
        let mut actions = row().flex_wrap().gap_2().child(heading("Git").flex_1());
        if info.remote.is_some() {
            let id = project.id.clone();
            let checking = self.busy.git(&id);
            actions = actions.child(
                Button::new("git-check-remote")
                    .small()
                    .label(if checking {
                        "Checking…"
                    } else {
                        "Check updates"
                    })
                    .disabled(self.busy.modal || checking || self.refreshing)
                    .on_click(cx.listener(move |this, _, _, cx| this.check_remote(id.clone(), cx))),
            );
        }
        if info.can_pull() {
            let id = project.id.clone();
            let behind = info.behind.unwrap_or_default();
            actions = actions.child(
                Button::new("git-pull")
                    .small()
                    .icon(Glyph::ArrowDown)
                    .label(format!("Pull {behind}"))
                    .tooltip("Bring this branch up to date. Uncommitted work is never overwritten.")
                    .disabled(self.busy.modal || self.busy.git(&project.id) || self.refreshing)
                    .on_click(cx.listener(move |this, _, _, cx| this.pull(id.clone(), cx))),
            );
        }
        if info.repository_url.is_some() {
            let id = project.id.clone();
            actions = actions.child(
                Button::new("git-open-repository")
                    .small()
                    .ghost()
                    .icon(Glyph::ExternalLink)
                    .tooltip("Open remote repository")
                    .disabled(self.busy.modal || self.refreshing)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let id = id.clone();
                        this.spawn_command(
                            move |core| commands::open_repository(core, id),
                            |_, (), _| {},
                            cx,
                        );
                    })),
            );
        }
        let mut details = details.child(actions);
        if info.kind == "repository" {
            let changed = match info.changed_files {
                Some(0) => "No changes".into(),
                Some(1) => "1 changed file".into(),
                Some(count) => format!("{count} changed files"),
                None => "Status unknown".into(),
            };
            details = details
                .child(
                    row()
                        .gap_2()
                        .child(glyph(Glyph::GitBranch, 16., BLUE))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .text_size(px(13.))
                                .font_family(
                                    gpui_kit::component::Theme::global(cx)
                                        .mono_font_family
                                        .clone(),
                                )
                                .child(info.branch.as_deref().unwrap_or("No branch").to_owned()),
                        ),
                )
                .child(label(changed));
        }
        if let Some(subject) = &info.last_commit_subject {
            let mut commit = String::new();
            if let Some(hash) = &info.last_commit_hash {
                commit.push_str(hash);
                commit.push_str(" · ");
            }
            commit.push_str(subject);
            if let Some(timestamp) = info.last_commit_time {
                commit.push_str(" · ");
                commit.push_str(&relative_age(timestamp));
            }
            details = details.child(div().text_size(px(12.)).text_color(rgb(SOFT)).child(commit));
        }
        if info.comparison == "compared" {
            let ahead = info.ahead.unwrap_or(0);
            let behind = info.behind.unwrap_or(0);
            let target = info.target_branch.as_deref().unwrap_or("remote branch");
            let summary = if ahead == 0 && behind == 0 {
                format!("Up to date with {target}")
            } else {
                format!("{ahead} ahead · {behind} behind {target}")
            };
            details = details.child(
                div()
                    .text_size(px(13.))
                    .text_color(rgb(if behind > 0 { AMBER } else { GREEN }))
                    .child(summary),
            );
            if let (Some(base), Some(ahead), Some(behind)) =
                (&info.base_branch, info.base_ahead, info.base_behind)
            {
                details = details.child(label(if ahead == 0 && behind == 0 {
                    format!("Same commits as {base}")
                } else {
                    format!("{ahead} ahead · {behind} behind {base}")
                }));
            }
        } else if info.comparison == "noTarget" {
            details = details.child(label("The remote has no branch to compare with yet."));
        } else if info.comparison == "shallow" {
            details = details.child(label("Shallow clone"));
        } else if info.comparison == "unrelated" {
            details = details.child(label("Unrelated to the remote branch"));
        } else if info.comparison == "unborn" {
            details = details.child(label("No commits yet"));
        }
        if let Some(error) = &info.error {
            details = details.child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(AMBER))
                    .child(error.clone()),
            );
        }
        Some(details)
    }

    fn inspector_session(&self, session: &SessionInfo, cx: &mut Context<Self>) -> Div {
        let elapsed = session
            .finished_at
            .unwrap_or_else(now)
            .saturating_sub(session.started_at);
        let mut details = column()
            .gap_2()
            .mt_3()
            .border_t_1()
            .border_color(rgb(BORDER))
            .pt_3()
            .child(row().child(heading("Latest session").flex_1()).when(
                !session.output.is_empty(),
                |head| {
                    head.child(self.copy_button(
                        "copy-inspector-output",
                        "Copy output",
                        activity::plain_output(&session.output),
                        cx,
                    ))
                },
            ))
            .child(
                row()
                    .gap_2()
                    .child(
                        label(session.profile_name.clone())
                            .text_color(rgb(SOFT))
                            .min_w_0()
                            .flex_1(),
                    )
                    .child(status(session.status))
                    .when(session.started_at > 0, |item| {
                        item.child(label(duration_text(elapsed)))
                    }),
            )
            .when_some(activity::reason_text(session), |item, message| {
                item.child(div().text_color(rgb(SOFT)).child(message))
            });
        if session.output.is_empty() {
            details = details.child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(MUTED))
                    .child(activity::output_hint(session)),
            );
        } else {
            details = details.child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .max_h(px(160.))
                    .rounded_md()
                    .bg(rgb(BG))
                    .child(
                        div()
                            .id(SharedString::from(format!(
                                "inspector-output-{}",
                                session.id
                            )))
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.activity.inspector_scroll)
                            .p_2()
                            .text_size(px(12.))
                            .font_family(
                                gpui_kit::component::Theme::global(cx)
                                    .mono_font_family
                                    .clone(),
                            )
                            .child(render_output(&session.output, "")),
                    )
                    .vertical_scrollbar(&self.activity.inspector_scroll),
            );
        }
        if !session.status.is_active() {
            let id = session.id.clone();
            details = details.child(
                Button::new("inspector-session-details")
                    .small()
                    .ghost()
                    .label("View in Activity")
                    .disabled(self.busy.modal)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.show_session(id.clone(), window, cx);
                    })),
            );
        }
        details
    }

    fn inspector_notes(&self, project: &Project, cx: &mut Context<Self>) -> Div {
        let notes = column().gap_2().mt_3().child(heading("Notes"));
        if let Some(draft) = self
            .notes_draft
            .as_ref()
            .filter(|draft| draft.id == project.id)
        {
            let id = project.id.clone();
            let busy = self.busy.project(&id) || self.refreshing;
            return notes
                .child(
                    Textarea::new(&draft.input)
                        .aria_label("Project notes")
                        .disabled(busy),
                )
                .child(
                    row()
                        .gap_2()
                        .child(
                            Button::new("save-inspector-notes")
                                .small()
                                .primary()
                                .label("Save notes")
                                .disabled(busy)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.save_inspector_notes(&id, cx)
                                })),
                        )
                        .child(
                            Button::new("cancel-inspector-notes")
                                .small()
                                .label("Cancel")
                                .disabled(self.busy.project(&project.id))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.notes_draft = None;
                                    cx.notify();
                                })),
                        ),
                );
        }
        let id = project.id.clone();
        let current = project.notes.clone();
        notes
            .child(div().text_color(rgb(SOFT)).child(if current.is_empty() {
                "No notes yet".to_owned()
            } else {
                current.clone()
            }))
            .child(
                Button::new("edit-inspector-notes")
                    .small()
                    .label("Edit notes")
                    .disabled(self.busy.project(&id) || self.refreshing || project.needs_review)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let input = cx.new(|cx| {
                            TextareaState::new(window, cx)
                                .placeholder("Add notes…")
                                .default_value(current.clone())
                        });
                        input.update(cx, |state, cx| state.focus(window, cx));
                        this.notes_draft = Some(NotesDraft {
                            id: id.clone(),
                            input,
                        });
                        cx.notify();
                    })),
            )
    }

    fn save_inspector_notes(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(draft) = self.notes_draft.as_ref().filter(|draft| draft.id == id) else {
            return;
        };
        let Some(entry) = self.projects.iter().find(|entry| entry.project.id == id) else {
            return;
        };
        if entry.project.needs_review || self.refreshing {
            return;
        }
        let mut project = entry.project.clone();
        project.notes = draft.input.read(cx).value().to_string();
        if project.notes.chars().count() > 10_000 {
            self.error = Some("Project notes must be 10,000 characters or fewer.".into());
            cx.notify();
            return;
        }
        self.perform_project(
            id.to_owned(),
            move |core| commands::save_project(core, project),
            |this, _, cx| {
                this.notes_draft = None;
                this.refresh_library(false, cx);
                this.notice = Some("Notes saved".into());
            },
            cx,
        );
    }
    pub(super) fn inspector(
        &self,
        entry: &LibraryProject,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let project = &entry.project;
        let metadata = [project.category.as_str(), project.group.as_str()]
            .into_iter()
            .filter(|name| !name.is_empty())
            .collect::<Vec<_>>()
            .join("  ·  ");
        let mut details = column()
            .gap_3()
            .px_4()
            .pb_5()
            .pt_3()
            .child(
                row()
                    .gap_2()
                    .child(glyph(Glyph::Folder, 14., MUTED))
                    .child(wrapped_path(&display_path(&project.path), cx))
                    .child(self.copy_button(
                        "copy-project-path",
                        "Copy path",
                        display_path(&project.path),
                        cx,
                    )),
            )
            .child(self.project_actions(entry, cx));
        let available = project_tools_available(entry);
        if let Some(reason) = blocked(entry) {
            details = details.child(div().text_color(rgb(AMBER)).child(if project.needs_review {
                "Imported project. Review it to enable launching."
            } else {
                reason
            }));
        }
        details = details.child(
            row()
                .flex_wrap()
                .gap_2()
                .mt_1()
                .child(heading("Launch profiles"))
                .child(count_label(project.profiles.len()))
                .when_some(project.last_launched, |item, timestamp| {
                    item.child(label(format!("Last run {}", relative_age(timestamp))))
                }),
        );
        for profile in &project.profiles {
            let project_id = project.id.clone();
            let profile_id = profile.id.clone();
            let active = self.sessions.iter().find(|session| {
                session.project_id == project.id
                    && session.profile_id == profile.id
                    && session.status.is_active()
            });
            let mut title = row()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(profile.name.clone()),
                )
                .when(profile.id == project.default_profile_id, |row| {
                    row.child(label("Default").text_color(rgb(BLUE)))
                });
            let mut actions = row().gap_1();
            if let Some(session) = active {
                title = title.child(status(session.status));
                actions = actions.child(self.stop_button(session, false, cx));
                if session.can_stop && session.status != SessionStatus::Stopping {
                    actions = actions.child(
                        Button::new(SharedString::from(format!("restart-{profile_id}")))
                            .small()
                            .ghost()
                            .icon(Glyph::RotateCw)
                            .tooltip("Restart profile")
                            .disabled(
                                self.busy.project(&project_id) || self.refreshing || !available,
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.restart_profile(project_id.clone(), profile_id.clone(), cx)
                            })),
                    );
                }
            } else {
                actions = actions.child(
                    Button::new(SharedString::from(format!("profile-{profile_id}")))
                        .icon(Glyph::Play)
                        .small()
                        .ghost()
                        .text_color(rgb(BLUE))
                        .tooltip(format!("Launch {}", profile.name))
                        .disabled(self.busy.project(&project_id) || self.refreshing || !available)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.launch(project_id.clone(), Some(profile_id.clone()), cx)
                        })),
                );
            }
            let command = [profile.command.as_str(), profile.args.as_str()]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            let command = display_project_text(&command, &project.path);
            actions = actions.child(self.copy_button(
                SharedString::from(format!("copy-command-{}", profile.id)),
                "Copy command",
                command.clone(),
                cx,
            ));
            let url = active
                .and_then(|session| session.url.clone())
                .or_else(|| Some(profile.browser_url.clone()).filter(|url| !url.is_empty()));
            if let Some(url) = url {
                actions = actions.child(
                    self.site_button(format!("open-url-{}", profile.id), url, cx)
                        .disabled(self.busy.modal || project.needs_review),
                );
            }
            let (idle, running) = if active.is_none() {
                (Some(actions), None)
            } else {
                (None, Some(actions))
            };
            details = details.child(
                column()
                    .gap_1()
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .pt_2()
                    .child(row().gap_1().child(title.min_w_0().flex_1()).children(idle))
                    .when(!profile.build_command.is_empty(), |item| {
                        item.child(label(display_project_text(
                            &format!("Build: {} {}", profile.build_command, profile.build_args),
                            &project.path,
                        )))
                    })
                    .child(
                        div()
                            .font_family(
                                gpui_kit::component::Theme::global(cx)
                                    .mono_font_family
                                    .clone(),
                            )
                            .text_size(px(12.))
                            .text_color(rgb(SOFT))
                            .child(command),
                    )
                    .when(profile.terminal, |tile| {
                        tile.child(label("External terminal"))
                    })
                    .children(running),
            );
        }
        if let Some(session) = self.active(&project.id).or_else(|| {
            self.sessions
                .iter()
                .find(|session| session.project_id == project.id)
        }) {
            details = details.child(self.inspector_session(session, cx));
        }
        if available {
            if let Some(git) = self.inspector_git(project, cx) {
                details = details.child(git);
            }
            details = details.child(self.inspector_tools(entry, cx));
        }
        details = details.child(self.inspector_notes(project, cx));
        column()
            .w(px(width))
            .flex_shrink_0()
            .h_full()
            .border_l_1()
            .border_color(rgb(BORDER))
            .bg(rgb(RAIL))
            .child(
                row()
                    .px_4()
                    .py_3()
                    .gap_2()
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .flex_shrink_0()
                    .child(badge(project, true))
                    .child(
                        column()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_size(px(17.))
                                    .line_clamp(2)
                                    .child(project.name.clone()),
                            )
                            .when(!metadata.is_empty(), |col| col.child(label(metadata))),
                    )
                    .child(
                        Button::new("close-inspector")
                            .small()
                            .ghost()
                            .icon(Glyph::X)
                            .tooltip("Close details")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.selected = None;
                                this.notes_draft = None;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .overflow_y_scrollbar()
                    .id(SharedString::from(format!("details-scroll-{}", project.id)))
                    .min_h_0()
                    .flex_1()
                    .child(details),
            )
    }
}
