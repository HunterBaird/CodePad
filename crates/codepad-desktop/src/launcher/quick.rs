use super::*;
use gpui_kit::{App, ClipboardItem, Focusable, Keystroke, ScrollHandle, rgba};
use std::cmp::Reverse;

pub(super) struct Palette {
    input: Entity<InputState>,
    index: usize,
    project: Option<String>,
    scroll: ScrollHandle,
    _changes: Subscription,
}

enum KeyOutcome {
    Ignored,
    Handled,
    Close,
    Execute(Action),
    StopSet(String),
}

impl Palette {
    fn new(window: &mut Window, cx: &mut Context<Launcher>) -> Self {
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search, or > for commands…"));
        let changes = cx.subscribe(&input, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                if let Some(palette) = this.quick.as_mut() {
                    palette.reset_selection();
                }
                cx.notify();
            }
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        Self {
            input,
            index: 0,
            project: None,
            scroll: ScrollHandle::new(),
            _changes: changes,
        }
    }

    fn reset_selection(&mut self) {
        self.index = 0;
        self.scroll.scroll_to_item(0);
    }

    fn drill(&mut self, id: Option<String>, window: &mut Window, cx: &mut App) {
        self.project = id;
        self.reset_selection();
        self.input.update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.focus(window, cx);
        });
    }

    fn step(&mut self, up: bool, count: usize) {
        if count == 0 {
            return;
        }
        let current = self.index.min(count.saturating_sub(1));
        self.index = if up {
            (current + count - 1) % count
        } else {
            (current + 1) % count
        };
        self.scroll.scroll_to_item(self.index);
    }

    fn handle_key(
        &mut self,
        key: &Keystroke,
        items: Vec<Item>,
        can_stop_set: impl Fn(&str) -> bool,
        window: &mut Window,
        cx: &mut App,
    ) -> KeyOutcome {
        let modifiers = key.modifiers;
        match key.key.as_str() {
            "escape" if self.project.is_none() => KeyOutcome::Close,
            "escape" => {
                self.drill(None, window, cx);
                KeyOutcome::Handled
            }
            "backspace" if self.project.is_some() && self.input.read(cx).value().is_empty() => {
                self.drill(None, window, cx);
                KeyOutcome::Handled
            }
            "up" | "down" | "tab" | "enter" => {
                let count = items.len();
                let index = self.index.min(count.saturating_sub(1));
                let Some(item) = items.into_iter().nth(index) else {
                    return KeyOutcome::Handled;
                };
                match (key.key.as_str(), item.action) {
                    ("tab", Action::Project(id) | Action::Repair(id)) => {
                        self.drill(Some(id), window, cx);
                        KeyOutcome::Handled
                    }
                    ("enter", Action::Project(id)) if modifiers.shift => {
                        KeyOutcome::Execute(Action::Tool(id))
                    }
                    ("enter", Action::Project(id)) if modifiers.alt => {
                        KeyOutcome::Execute(Action::Folder(id))
                    }
                    ("enter", Action::Set(id)) if modifiers.shift && can_stop_set(&id) => {
                        KeyOutcome::StopSet(id)
                    }
                    ("enter", action) if !modifiers.shift && !modifiers.alt => {
                        KeyOutcome::Execute(action)
                    }
                    ("up" | "down", _) => {
                        self.step(key.key == "up", count);
                        KeyOutcome::Handled
                    }
                    _ => KeyOutcome::Handled,
                }
            }
            _ => KeyOutcome::Ignored,
        }
    }
}

#[derive(Clone)]
enum Action {
    Project(String),
    Repair(String),
    Locate(String, String),
    Profile(String, String),
    Restart(String, String),
    Stop(String),
    Folder(String),
    Tool(String),
    Tools(String),
    Copy(String),
    Url(String),
    Inspect(String),
    Edit(Option<String>),
    Git(String),
    Repository(String),
    Set(String),
    Page(Page),
    Theme(&'static str),
    CycleTheme,
    Refresh,
    GitAll,
    StopAll,
}

struct Item {
    id: String,
    title: String,
    detail: String,
    keywords: &'static str,
    icon: Glyph,
    action: Action,
}

impl Item {
    fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        detail: impl Into<String>,
        icon: Glyph,
        action: Action,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            detail: detail.into(),
            keywords: "",
            icon,
            action,
        }
    }

    fn command(
        id: impl Into<String>,
        title: impl Into<String>,
        keywords: &'static str,
        icon: Glyph,
        action: Action,
    ) -> Self {
        Self {
            keywords,
            ..Self::new(id, title, "", icon, action)
        }
    }
}

fn rank(name: &str, more: &str, query: &str) -> Option<usize> {
    let name = name.to_lowercase();
    if name.starts_with(query) {
        return Some(0);
    }
    if name.contains(query) {
        return Some(1);
    }
    if format!("{name} {}", more.to_lowercase()).contains(query) {
        return Some(2);
    }
    let mut chars = name.chars();
    let mut gaps = 0;
    for letter in query.chars() {
        gaps += chars.position(|candidate| candidate == letter)?;
    }
    Some(3 + gaps)
}

impl Launcher {
    pub(super) fn open_quick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.is_some() || self.notes_draft.is_some() || self.busy.modal {
            return;
        }
        self.close_dialogs(window, cx);
        self.load_sets(cx);
        self.ensure_tools(cx);
        self.quick = Some(Palette::new(window, cx));
        cx.notify();
    }

    fn project_actions_for_palette(&self, entry: &LibraryProject) -> Vec<Item> {
        let project = &entry.project;
        let id = &project.id;
        let mut items = Vec::new();
        let path = display_path(&project.path);
        let copy = Item::new(
            "copy",
            "Copy project path",
            &path,
            Glyph::Copy,
            Action::Copy(path.clone()),
        );
        let inspect = Item::command(
            "inspect",
            "Open project details",
            "profiles notes git",
            Glyph::Activity,
            Action::Inspect(id.clone()),
        );
        let edit = Item::command(
            "edit",
            if project.needs_review {
                "Review project"
            } else {
                "Edit project settings"
            },
            "commands environment terminal",
            Glyph::Pencil,
            Action::Edit(Some(id.clone())),
        );
        if blocked(entry).is_some() {
            if entry.folder_status.state != "available" {
                items.push(Item::new(
                    "locate",
                    "Locate folder…",
                    &path,
                    Glyph::FolderSearch,
                    Action::Locate(id.clone(), project.name.clone()),
                ));
            }
            items.extend([edit, inspect, copy]);
            return items;
        }
        for profile in &project.profiles {
            let session = self.sessions.iter().find(|session| {
                session.project_id == *id
                    && session.profile_id == profile.id
                    && session.status.is_active()
            });
            if let Some(session) = session {
                if let Some(url) = &session.url {
                    items.push(Item::new(
                        format!("site-{}", profile.id),
                        format!("Open in browser · {}", profile.name),
                        url,
                        Glyph::Globe,
                        Action::Url(url.clone()),
                    ));
                }
                if session.can_stop && session.status != SessionStatus::Stopping {
                    items.push(Item::new(
                        format!("stop-{}", profile.id),
                        format!("Stop · {}", profile.name),
                        &project.name,
                        Glyph::Square,
                        Action::Stop(session.id.clone()),
                    ));
                    items.push(Item::new(
                        format!("restart-{}", profile.id),
                        format!("Restart · {}", profile.name),
                        &project.name,
                        Glyph::RefreshCw,
                        Action::Restart(id.clone(), profile.id.clone()),
                    ));
                }
            } else {
                items.push(Item::new(
                    format!("profile-{}", profile.id),
                    format!("Launch · {}", profile.name),
                    display_project_text(
                        &format!("{} {}", profile.command, profile.args),
                        &project.path,
                    ),
                    Glyph::Play,
                    Action::Profile(id.clone(), profile.id.clone()),
                ));
            }
        }
        if let Some(tool) = self.preferred_tool() {
            items.push(Item::command(
                "preferred",
                format!("Open in {}", tool.name),
                "preferred",
                Glyph::Wrench,
                Action::Tool(id.clone()),
            ));
        }
        items.extend([
            Item::command(
                "tools",
                "Open with…",
                "editor tool",
                Glyph::Wrench,
                Action::Tools(id.clone()),
            ),
            Item::new(
                "folder",
                "Open project folder",
                &path,
                Glyph::FolderOpen,
                Action::Folder(id.clone()),
            ),
            copy,
            inspect,
            edit,
            Item::new(
                "locate",
                "Change folder…",
                &path,
                Glyph::FolderSearch,
                Action::Locate(id.clone(), project.name.clone()),
            ),
        ]);
        if let Some(info) = self.project_git(id) {
            if let Some(remote) = &info.remote {
                items.push(Item::new(
                    "git",
                    "Check Git updates",
                    remote,
                    Glyph::GitBranch,
                    Action::Git(id.clone()),
                ));
            }
            if let Some(url) = &info.repository_url {
                items.push(Item::new(
                    "repository",
                    "Open remote repository",
                    url,
                    Glyph::Globe,
                    Action::Repository(id.clone()),
                ));
            }
        }
        items
    }

    fn quick_items(&self, palette: &Palette, cx: &App) -> Vec<Item> {
        let raw = palette.input.read(cx).value().trim().to_lowercase();
        let mut results = Vec::new();
        let mut actions = Vec::new();
        let query = if let Some(id) = &palette.project {
            if let Some(entry) = self.projects.iter().find(|entry| &entry.project.id == id) {
                actions = self.project_actions_for_palette(entry);
            }
            raw.as_str()
        } else {
            if !raw.starts_with('>') {
                let mut projects = self
                    .projects
                    .iter()
                    .filter_map(|entry| {
                        let project = &entry.project;
                        let branch = self
                            .project_git(&project.id)
                            .and_then(|info| info.branch.as_deref())
                            .unwrap_or_default();
                        let score = rank(
                            &project.name,
                            &format!(
                                "{} {} {} {}",
                                project.category,
                                project.group,
                                branch,
                                display_path(&project.path)
                            ),
                            &raw,
                        )
                        .or_else(|| matches_folder(&project.path, &raw).then_some(1))?;
                        Some((score, entry))
                    })
                    .collect::<Vec<_>>();
                projects.sort_by_key(|(score, entry)| {
                    let project = &entry.project;
                    (
                        *score,
                        blocked(entry).is_some(),
                        !project.favorite,
                        Reverse(project.last_launched),
                    )
                });
                for (_, entry) in projects {
                    let project = &entry.project;
                    let detail = if let Some(reason) = blocked(entry) {
                        format!("{reason} · {}", path_text(&project.path, 46))
                    } else if self.active(&project.id).is_some() {
                        "Running".into()
                    } else {
                        path_text(&project.path, 46)
                    };
                    results.push(Item::new(
                        &project.id,
                        &project.name,
                        detail,
                        Glyph::Folder,
                        if blocked(entry).is_some() {
                            Action::Repair(project.id.clone())
                        } else {
                            Action::Project(project.id.clone())
                        },
                    ));
                }
                for set in &self.sets_items {
                    if rank(&format!("launch set {}", set.name), "", &raw).is_some() {
                        let running = if self.can_stop_set(set) {
                            " · Running"
                        } else {
                            ""
                        };
                        results.push(Item::new(
                            format!("set-{}", set.id),
                            &set.name,
                            format!("Launch set · {} projects{running}", set.entries.len()),
                            Glyph::Layers,
                            Action::Set(set.id.clone()),
                        ));
                    }
                }
            }
            actions.extend([
                Item::command(
                    "add",
                    "Add new project",
                    "folder profile",
                    Glyph::Plus,
                    Action::Edit(None),
                ),
                Item::command(
                    "scan",
                    "Scan workspace",
                    "discover folder",
                    Glyph::Scan,
                    Action::Page(Page::Scan),
                ),
                Item::command(
                    "refresh",
                    "Refresh library",
                    "git status",
                    Glyph::RefreshCw,
                    Action::Refresh,
                ),
                Item::command(
                    "activity",
                    "Go to Activity",
                    "sessions logs history",
                    Glyph::Activity,
                    Action::Page(Page::Activity),
                ),
                Item::command(
                    "sets",
                    "Go to Launch sets",
                    "multiple",
                    Glyph::Layers,
                    Action::Page(Page::Sets),
                ),
                Item::command(
                    "tools",
                    "Manage external tools",
                    "editors",
                    Glyph::Wrench,
                    Action::Page(Page::Tools),
                ),
                Item::command(
                    "settings",
                    "Open Settings",
                    "appearance theme terminal backup export import",
                    Glyph::Settings,
                    Action::Page(Page::Settings),
                ),
                Item::command(
                    "git-all",
                    "Check all Git updates",
                    "fetch remote",
                    Glyph::GitBranch,
                    Action::GitAll,
                ),
            ]);
            if self
                .sessions
                .iter()
                .any(|session| session.can_stop && session.status.is_active())
            {
                actions.push(Item::command(
                    "stop-all",
                    "Stop all sessions",
                    "programs builds",
                    Glyph::Square,
                    Action::StopAll,
                ));
            }
            let current = scheme(&self.preferences.theme).name;
            actions.push(Item::new(
                "theme-cycle",
                "Switch color theme",
                current,
                Glyph::Settings,
                Action::CycleTheme,
            ));
            for theme in SCHEMES {
                actions.push(Item::new(
                    format!("theme-{}", theme.name),
                    format!("Theme · {}", theme.name),
                    if theme.name == current { "Current" } else { "" },
                    Glyph::Settings,
                    Action::Theme(theme.name),
                ));
            }
            raw.strip_prefix('>').unwrap_or(&raw).trim()
        };
        let mut matches = actions
            .into_iter()
            .filter_map(|item| {
                rank(
                    &item.title,
                    &format!("{} {}", item.detail, item.keywords),
                    query,
                )
                .map(|score| (score, item))
            })
            .collect::<Vec<_>>();
        matches.sort_by_key(|(score, _)| *score);
        results.extend(matches.into_iter().map(|(_, item)| item));
        results
    }
    fn drill(&mut self, id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(palette) = &mut self.quick {
            palette.drill(id, window, cx);
        }
        cx.notify();
    }

    fn run_quick(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.modal || self.refreshing {
            return;
        }
        if let Action::Project(id) = &action
            && self.active(id).is_some()
        {
            self.drill(Some(id.clone()), window, cx);
            return;
        }
        match action {
            Action::Repair(id) => return self.drill(Some(id), window, cx),
            Action::Locate(id, name) => self.locate_project(id, name, window, cx),
            Action::Project(id) => self.launch(id, None, cx),
            Action::Profile(id, profile) => self.launch(id, Some(profile), cx),
            Action::Restart(id, profile) => self.restart_profile(id, profile, cx),
            Action::Stop(id) => {
                let target = id.clone();
                self.perform_session(
                    target,
                    move |core| commands::stop_session(core, id),
                    |_, _, _| {},
                    cx,
                );
            }
            Action::Folder(id) => self.spawn_command(
                move |core| commands::open_project_folder(core, id),
                |_, _, _| {},
                cx,
            ),
            Action::Tool(id) => {
                if let Some(tool) = self.preferred_tool() {
                    self.open_with(id, tool.id.clone(), cx)
                } else {
                    self.open_tools_for(id, window, cx)
                }
            }
            Action::Tools(id) => self.open_tools_for(id, window, cx),
            Action::Copy(path) => {
                cx.write_to_clipboard(ClipboardItem::new_string(path));
                self.notice = Some("Path copied.".into());
            }
            Action::Url(url) => {
                self.spawn_command(move |_| commands::open_url(url), |_, (), _| {}, cx)
            }
            Action::Inspect(id) => {
                self.change_page(Page::Library, window, cx);
                self.inspect(id, cx);
            }
            Action::Edit(id) => self.edit(id.as_deref(), window, cx),
            Action::Git(id) => {
                self.change_page(Page::Library, window, cx);
                self.inspect(id.clone(), cx);
                self.check_remote(id, cx);
            }
            Action::Repository(id) => self.spawn_command(
                move |core| commands::open_repository(core, id),
                |_, _, _| {},
                cx,
            ),
            Action::Set(id) => self.start_set(id, cx),
            Action::Page(page) => self.change_page(page, window, cx),
            Action::Theme(name) => self.choose_theme(name, cx),
            Action::CycleTheme => self.cycle_theme(cx),
            Action::Refresh => self.refresh(cx),
            Action::GitAll => self.refresh_git(true, true, cx),
            Action::StopAll => self.stop_all(window, cx),
        }
        self.quick = None;
        cx.notify();
    }

    pub(super) fn on_key(&mut self, key: &Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        let modifiers = key.modifiers;
        let shortcut = if cfg!(target_os = "macos") {
            modifiers.platform
        } else {
            modifiers.control
        } && !modifiers.shift
            && !modifiers.alt;
        if let Some(editor) = self.editor.clone() {
            if shortcut && key.key == "s" {
                cx.stop_propagation();
                editor.update(cx, |editor, cx| editor.save(cx));
            } else if key.key == "escape"
                && !modifiers.control
                && !modifiers.platform
                && !modifiers.alt
            {
                cx.stop_propagation();
                if editor.update(cx, |editor, cx| editor.cancel(window, cx)) {
                    self.close_editor();
                    cx.notify();
                }
            }
            return;
        }
        if shortcut && key.key == "k" {
            cx.stop_propagation();
            self.open_quick(window, cx);
            return;
        }
        if modifiers.control || modifiers.platform {
            return;
        }
        if let Some(mut palette) = self.quick.take() {
            let items = self.quick_items(&palette, cx);
            let outcome = palette.handle_key(
                key,
                items,
                |id| {
                    self.sets_items
                        .iter()
                        .any(|set| set.id == id && self.can_stop_set(set))
                },
                window,
                cx,
            );
            match outcome {
                KeyOutcome::Ignored => {
                    self.quick = Some(palette);
                    return;
                }
                KeyOutcome::Handled => {
                    self.quick = Some(palette);
                }
                KeyOutcome::Close => {}
                KeyOutcome::Execute(action) => {
                    self.quick = Some(palette);
                    self.run_quick(action, window, cx);
                }
                KeyOutcome::StopSet(id) => {
                    self.stop_set(&id, window, cx);
                }
            }
        } else if self.notes_draft.is_none() && !self.busy.modal && !modifiers.alt {
            let searchable = self.page.is_library() || self.page == Page::Activity;
            if window.focused(cx).is_some() {
                if key.key != "escape"
                    || !searchable
                    || !self.search.read(cx).focus_handle(cx).is_focused(window)
                {
                    return;
                }
                window.blur(cx);
            } else {
                match (key.key.as_str(), modifiers.shift) {
                    ("escape", _) if self.selected.is_some() => self.selected = None,
                    ("/", false) => {
                        if !searchable {
                            self.change_page(Page::Library, window, cx);
                        }
                        self.search.update(cx, |input, cx| input.focus(window, cx));
                    }
                    ("1", false) => self.change_page(Page::Library, window, cx),
                    ("2", false) => self.change_page(Page::Activity, window, cx),
                    ("3", false) => self.change_page(Page::Sets, window, cx),
                    ("n", _) => self.edit(None, window, cx),
                    ("s", true) => self.change_page(Page::Scan, window, cx),
                    ("r", _) => self.refresh(cx),
                    ("?", _) | ("/", true) => self.show_shortcuts(window, cx),
                    _ => return,
                }
            }
        } else {
            return;
        }
        cx.stop_propagation();
        cx.notify();
    }
    pub(super) fn palette(
        &self,
        palette: &Palette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let items = self.quick_items(palette, cx);
        let count = items.len();
        let index = palette.index.min(count.saturating_sub(1));
        let repair = matches!(
            items.get(index).map(|item| &item.action),
            Some(Action::Repair(_))
        );
        let max_list_height = if window.viewport_size().height < px(660.) {
            px(270.)
        } else {
            px(372.)
        };
        let project = palette
            .project
            .as_ref()
            .and_then(|id| self.projects.iter().find(|entry| &entry.project.id == id));
        let mut panel = tile()
            .w(px(540.))
            .p_3()
            .gap_1()
            .shadow_lg()
            .occlude()
            .child(
                row()
                    .px_2()
                    .pb_2()
                    .gap_2()
                    .child(glyph(Glyph::Zap, 16., BLUE))
                    .child(
                        heading(project.map_or_else(
                            || "Quick launch".to_string(),
                            |entry| entry.project.name.clone(),
                        ))
                        .flex_1(),
                    )
                    .when(project.is_some(), |bar| {
                        bar.child(
                            Button::new("quick-back")
                                .small()
                                .ghost()
                                .label("Back")
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.drill(None, window, cx)),
                                ),
                        )
                    })
                    .child(
                        Button::new("quick-close")
                            .small()
                            .ghost()
                            .icon(Glyph::X)
                            .tooltip("Close quick launch")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.quick = None;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div().pb_2().child(
                    Input::new(&palette.input)
                        .id("quick-search")
                        .aria_label("Quick launch search")
                        .prefix(glyph(Glyph::Search, 16., MUTED))
                        .cleanable(true),
                ),
            );
        if count == 0 {
            panel = panel.child(label("No matches").p_4());
        } else {
            let mut list = column()
                .id("quick-list")
                .flex_1()
                .min_h_0()
                .gap_1()
                .overflow_y_scroll()
                .track_scroll(&palette.scroll);
            for (position, entry) in items.into_iter().enumerate() {
                let id = entry.id;
                let action = entry.action;
                let icon = match &action {
                    Action::Project(id) | Action::Repair(id) => self
                        .projects
                        .iter()
                        .find(|entry| &entry.project.id == id)
                        .map(|entry| badge(&entry.project, false)),
                    _ => None,
                }
                .unwrap_or_else(|| {
                    div()
                        .size(px(32.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(glyph(entry.icon, 16., BLUE))
                });
                let active = position == index;
                list = list.child(
                    Button::new(SharedString::from(format!("quick-{id}")))
                        .ghost()
                        .w_full()
                        .h(px(51.))
                        .flex_shrink_0()
                        .disabled(self.busy.modal || self.refreshing)
                        .when(active, |btn| btn.bg(rgb(SELECTED)))
                        .child(
                            row()
                                .w_full()
                                .gap_3()
                                .child(icon)
                                .child(
                                    column()
                                        .min_w_0()
                                        .flex_1()
                                        .child(heading(entry.title))
                                        .when(!entry.detail.is_empty(), |text| {
                                            text.child(label(entry.detail))
                                        }),
                                )
                                .when(active, |row| {
                                    row.child(glyph(Glyph::CornerDownLeft, 16., BLUE))
                                }),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.run_quick(action.clone(), window, cx)
                        })),
                );
            }
            panel = panel.child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .max_h(max_list_height)
                    .child(list)
                    .vertical_scrollbar(&palette.scroll),
            );
        }
        panel = panel.child(
            row()
                .mt_2()
                .pt_2()
                .px_2()
                .border_t_1()
                .border_color(rgb(BORDER))
                .child(
                    row().gap_3().flex_1().children(
                        if project.is_some() {
                            vec![("↑ ↓", "Select"), ("Enter", "Run action")]
                        } else if repair {
                            vec![("Enter / Tab", "Repair actions")]
                        } else {
                            vec![
                                ("Tab", "Actions"),
                                ("Shift+Enter", "Tool"),
                                ("Alt+Enter", "Folder"),
                            ]
                        }
                        .into_iter()
                        .map(|(keys, title)| row().gap_1().child(keycap(keys)).child(label(title))),
                    ),
                )
                .child(label(format!("{} / {count}", (index + 1).min(count)))),
        );
        div()
            .absolute()
            .inset_0()
            .flex()
            .justify_center()
            .items_start()
            .pt(px(46.))
            .child(
                div()
                    .id("quick-dismiss")
                    .absolute()
                    .inset_0()
                    .bg(rgba(0x050710b8))
                    .occlude()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.quick = None;
                        cx.notify();
                    })),
            )
            .child(panel)
    }
}

#[cfg(test)]
mod tests {
    use super::rank;

    #[test]
    fn names_match_by_letters_but_paths_only_by_whole_phrase() {
        let path = "/var/folders/lp/x9hqa_l2p0h4a/T/.tmpPHa12/second";
        assert_eq!(rank("Beta", path, "alpha"), None);
        assert_eq!(rank("Alpha", path, "aph"), Some(4));
        assert_eq!(rank("Alpha", path, "alp"), Some(0));
        assert_eq!(rank("My Alpha", path, "alpha"), Some(1));
        assert_eq!(rank("Beta", path, "/t/.tmp"), Some(2));
        assert_eq!(rank("Beta", path, "beta /var"), Some(2));
    }
}
