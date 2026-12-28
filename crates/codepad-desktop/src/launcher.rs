mod activity;
mod details;
mod editor;
mod filters;
mod library;
mod quick;
mod scanner;
mod sets;
mod settings;
pub(crate) mod style;
pub(crate) mod summon;
mod terminal;
#[cfg(test)]
mod tests;
mod tools;
#[cfg(all(test, windows))]
mod visual;

use async_channel::Receiver;
use codepad_core::{
    Core, GitInfo, LibraryProject, Project, SessionInfo, SessionStatus, commands, display_path,
    external_path, folder_key,
};
use editor::EditorView;
use gpui_kit::{
    AppContext, Context, Div, Entity, FontWeight, SharedString, Subscription, Task, Window,
    assets::IconName as Glyph,
    component::{
        Disableable, Sizable,
        button::{Button, ButtonVariants},
        input::{Input, InputEvent, InputState},
        scroll::ScrollableElement,
    },
    div,
    prelude::*,
    px,
};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};
use style::*;

const FOCUS_REFRESH_COOLDOWN: Duration = Duration::from_secs(3);

#[derive(Default)]
pub(super) struct Busy {
    pub(super) modal: bool,
    pub(super) projects: HashSet<String>,
    pub(super) sessions: HashSet<String>,
    pub(super) git: HashSet<String>,
}

impl Busy {
    pub(super) fn project(&self, id: &str) -> bool {
        self.modal || self.projects.contains(id)
    }

    pub(super) fn session(&self, id: &str) -> bool {
        self.modal || self.sessions.contains(id)
    }

    pub(super) fn git(&self, id: &str) -> bool {
        self.git.contains(id)
    }

    pub(super) fn any(&self) -> bool {
        self.modal || !self.projects.is_empty() || !self.sessions.is_empty() || !self.git.is_empty()
    }
}

#[derive(Clone, PartialEq, Eq, Default)]
enum Page {
    #[default]
    Library,
    Activity,
    Sets,
    Tools,
    Scan,
    Settings,
}

impl Page {
    fn is_library(&self) -> bool {
        *self == Self::Library
    }
    fn title(&self) -> &str {
        match self {
            Self::Library => "Projects",
            Self::Activity => "Activity",
            Self::Settings => "Settings",
            Self::Tools => "External tools",
            Self::Sets => "Launch sets",
            Self::Scan => "Scan workspace",
        }
    }
}

pub struct Launcher {
    core: Arc<Core>,
    window: gpui_kit::AnyWindowHandle,
    window_active: bool,
    #[cfg(test)]
    delivered: Vec<crate::notifications::Alert>,
    projects: Vec<LibraryProject>,
    sessions: Vec<SessionInfo>,
    search: Entity<InputState>,
    page: Page,
    preferences: codepad_core::DesktopPreferences,
    writes: async_channel::Sender<codepad_core::DesktopPreferences>,
    placement_unsaved: bool,
    summons: Option<async_channel::Sender<summon::Summon>>,
    #[cfg(windows)]
    hotkey: Option<crate::hotkey::Hotkey>,
    terminal: Option<terminal::Terminal>,
    location: Option<codepad_core::LibraryLocation>,
    sets_items: Vec<codepad_core::LaunchSet>,
    sets_view: Option<Entity<sets::SetsView>>,
    launching_set: Option<String>,
    _sets_events: Option<Subscription>,
    scanner: Option<Entity<scanner::ScannerView>>,
    _scanner_events: Option<Subscription>,
    tools_catalog: Option<codepad_core::ToolList>,
    tools_scanning: bool,
    tools_view: Option<Entity<tools::ToolsView>>,
    _tools_events: Option<Subscription>,
    filters: filters::Filters,
    activity: activity::ActivityState,
    notice: Option<String>,
    _focus: Subscription,
    _bounds: Subscription,
    _appearance: Subscription,
    _timer: Task<()>,
    selected: Option<String>,
    notes_draft: Option<details::NotesDraft>,
    editor: Option<Entity<EditorView>>,
    _editor_events: Option<Subscription>,
    quick: Option<quick::Palette>,
    refreshing: bool,
    last_refresh: Option<Instant>,
    busy: Busy,
    error: Option<String>,
    history_warning: Option<String>,
    _search_events: Subscription,
    _watch: Task<()>,
    _keys: Subscription,
}

impl Launcher {
    pub fn new(
        core: Arc<Core>,
        events: Receiver<()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search…"));
        let search_events = cx.subscribe(&search, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let monitor = core.clone();
        let watch = cx.spawn(async move |view, cx| {
            loop {
                let core = monitor.clone();
                let result = cx
                    .background_spawn(async move { commands::list_sessions(&core) })
                    .await;
                if view
                    .update(cx, |this, cx| {
                        match result {
                            Ok(page) => {
                                this.apply_sessions(page.sessions, cx);
                                this.history_warning = page.warning;
                            }
                            Err(error) => this.history_warning = Some(error),
                        }
                        cx.notify();
                    })
                    .is_err()
                    || events.recv().await.is_err()
                {
                    break;
                }
            }
        });

        let weak = cx.weak_entity();
        let keys = cx.intercept_keystrokes(move |event, window, cx| {
            let _ = weak.update(cx, |this, cx| this.on_key(&event.keystroke, window, cx));
        });
        let (preferences, error) = match core.desktop_preferences() {
            Ok(saved) => (saved, None),
            Err(error) => (Default::default(), Some(error)),
        };
        apply_theme(shown_theme(&preferences, window), cx);
        let (writes, updates) = async_channel::unbounded();
        let settings = core.clone();
        cx.spawn(async move |view, cx| {
            while let Ok(mut next) = updates.recv().await {
                while let Ok(latest) = updates.try_recv() {
                    next = latest;
                }
                let core = settings.clone();
                if let Err(error) = cx
                    .background_spawn(async move { core.save_desktop_preferences(&next) })
                    .await
                {
                    let _ = view.update(cx, |this, cx| {
                        this.error = Some(error);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
        let focus = cx.observe_window_activation(window, |this, window, cx| {
            this.window_active = window.is_window_active();
            if window.is_window_active()
                && this.can_auto_refresh()
                && this
                    .last_refresh
                    .is_none_or(|last| last.elapsed() >= FOCUS_REFRESH_COOLDOWN)
            {
                this.refresh_library(false, cx);
            }
        });
        let bounds = cx.observe_window_bounds(window, |this, window, _| this.window_moved(window));
        let appearance = cx.observe_window_appearance(window, |this, window, cx| {
            apply_theme(shown_theme(&this.preferences, window), cx);
            cx.notify();
        });
        let closing = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            let _ = closing.update(cx, |this, _| this.save_before_close());
            true
        });
        let timer = cx.spawn_in(window, async move |view, cx| {
            let mut elapsed = 0;
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(1))
                    .await;
                elapsed += 1;
                if view
                    .update_in(cx, |this, window, cx| {
                        this.save_placement();
                        if !window.is_window_active() {
                            return;
                        }
                        if this.sessions.iter().any(|item| {
                            item.status.is_active()
                                && (this.page == Page::Activity
                                    || this.selected.as_deref() == Some(item.project_id.as_str()))
                        }) {
                            cx.notify();
                        }
                        if elapsed >= 30 && this.can_auto_refresh() {
                            elapsed = 0;
                            this.refresh_library(false, cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        let mut view = Self {
            core,
            window: window.window_handle(),
            window_active: window.is_window_active(),
            #[cfg(test)]
            delivered: Vec::new(),
            projects: Vec::new(),
            sessions: Vec::new(),
            search,
            page: Page::Library,
            preferences,
            writes,
            placement_unsaved: false,
            summons: None,
            #[cfg(windows)]
            hotkey: None,
            terminal: None,
            location: None,
            sets_items: Vec::new(),
            sets_view: None,
            launching_set: None,
            _sets_events: None,
            scanner: None,
            _scanner_events: None,
            tools_catalog: None,
            tools_scanning: false,
            tools_view: None,
            _tools_events: None,
            filters: Default::default(),
            activity: Default::default(),
            notice: None,
            _focus: focus,
            _bounds: bounds,
            _appearance: appearance,
            _timer: timer,
            selected: None,
            notes_draft: None,
            editor: None,
            _editor_events: None,
            quick: None,
            refreshing: false,
            last_refresh: None,
            busy: Busy::default(),
            error: None,
            history_warning: None,
            _search_events: search_events,
            _watch: watch,
            _keys: keys,
        };
        view.refresh(cx);
        view.ensure_tools(cx);
        view.error = error;
        view
    }
    fn apply_sessions(&mut self, sessions: Vec<SessionInfo>, cx: &mut Context<Self>) {
        let failed = crate::notifications::newly_failed(&self.sessions, &sessions);
        let finished = crate::notifications::newly_finished(&self.sessions, &sessions);
        if !self.window_active {
            let mut alerts = Vec::new();
            if self.preferences.notify_failures {
                alerts.extend(crate::notifications::alerts(&failed));
            }
            if self.preferences.notify_finished {
                alerts.extend(crate::notifications::finished_alerts(&finished));
            }
            if !alerts.is_empty() {
                self.deliver(alerts, cx);
            }
        }
        self.sessions = sessions;
        self.activity
            .sync_sessions(&self.sessions, self.selected.as_deref());
        self.sync_sets_view(cx);
    }
    fn deliver(&mut self, alerts: Vec<crate::notifications::Alert>, cx: &mut Context<Self>) {
        #[cfg(test)]
        {
            let _ = cx;
            self.delivered.extend(alerts);
        }
        #[cfg(not(test))]
        cx.background_spawn(async move {
            for alert in alerts {
                if let Err(error) = crate::notifications::show(&alert) {
                    eprintln!("CodePad couldn't show a notification: {error}");
                }
            }
        })
        .detach();
    }
    fn can_auto_refresh(&self) -> bool {
        !self.busy.any()
            && !self.refreshing
            && self.editor.is_none()
            && self.quick.is_none()
            && self.notes_draft.is_none()
            && self.error.is_none()
            && self.page.is_library()
    }
    fn remember(&self) {
        let _ = self.writes.try_send(self.preferences.clone());
    }
    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.refresh_library(true, cx);
    }
    fn refresh_library(&mut self, force_git: bool, cx: &mut Context<Self>) {
        if self.refreshing {
            return;
        }
        self.refreshing = true;
        self.last_refresh = Some(Instant::now());
        self.error = None;
        let core = self.core.clone();
        let load = cx.background_spawn(async move {
            let mut projects = commands::list_projects(&core)?;
            projects
                .sort_by_cached_key(|row| (!row.project.favorite, row.project.name.to_lowercase()));
            Ok::<_, String>(projects)
        });
        cx.spawn(async move |view, cx| {
            let result = load.await;
            let _ = view.update(cx, |this, cx| {
                this.refreshing = false;
                this.last_refresh = Some(Instant::now());
                match result {
                    Ok(projects) => {
                        this.projects = projects;
                        this.filters.prune(&this.projects);
                        this.sync_sets_view(cx);
                        if let Some(scanner) = this.scanner.clone() {
                            let existing = this.library_paths();
                            scanner.update(cx, |view, cx| view.sync_existing_paths(existing, cx));
                        }
                        this.refresh_git(false, force_git, cx);
                        if let Some(id) = this.selected.clone() {
                            if this.projects.iter().any(|item| item.project.id == id) {
                                this.inspect(id, cx);
                            } else {
                                this.selected = None;
                                this.notes_draft = None;
                            }
                        }
                    }
                    Err(error) => {
                        this.projects.clear();
                        this.notes_draft = None;
                        this.refresh_git(false, true, cx);
                        this.selected = None;
                        this.error = Some(error);
                    }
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
        if self.busy.modal {
            return;
        }
        self.busy.modal = true;
        self.error = None;
        let core = self.core.clone();
        let task = cx.background_spawn(async move { action(&core) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.busy.modal = false;
                match result {
                    Ok(value) => success(this, value, cx),
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn perform_project<T: Send + 'static>(
        &mut self,
        project_id: String,
        action: impl FnOnce(&Core) -> Result<T, String> + Send + 'static,
        success: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.busy.project(&project_id) {
            return;
        }
        self.busy.projects.insert(project_id.clone());
        self.error = None;
        let core = self.core.clone();
        let task = cx.background_spawn(async move { action(&core) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.busy.projects.remove(&project_id);
                match result {
                    Ok(value) => success(this, value, cx),
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn perform_session<T: Send + 'static>(
        &mut self,
        session_id: String,
        action: impl FnOnce(&Core) -> Result<T, String> + Send + 'static,
        success: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.busy.session(&session_id) {
            return;
        }
        self.busy.sessions.insert(session_id.clone());
        self.error = None;
        let core = self.core.clone();
        let task = cx.background_spawn(async move { action(&core) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.busy.sessions.remove(&session_id);
                match result {
                    Ok(value) => success(this, value, cx),
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn spawn_command<T: Send + 'static>(
        &mut self,
        action: impl FnOnce(&Core) -> Result<T, String> + Send + 'static,
        success: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.busy.modal {
            return;
        }
        self.error = None;
        let core = self.core.clone();
        let task = cx.background_spawn(async move { action(&core) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                match result {
                    Ok(value) => success(this, value, cx),
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn launch(&mut self, id: String, profile: Option<String>, cx: &mut Context<Self>) {
        if self.refreshing || self.busy.project(&id) {
            return;
        }
        let target = id.clone();
        let (check_id, check_profile) = (id.clone(), profile.clone());
        self.perform_project(
            target,
            move |core| commands::port_conflict(core, check_id, check_profile),
            move |this, conflict, cx| match conflict {
                None => this.launch_now(id, profile, cx),
                Some(conflict) => this.confirm_port(id, profile, conflict, cx),
            },
            cx,
        );
    }

    fn confirm_port(
        &mut self,
        id: String,
        profile: Option<String>,
        conflict: codepad_core::PortConflict,
        cx: &mut Context<Self>,
    ) {
        let title = format!("Port {} is already in use", conflict.port);
        let detail = format!(
            "{} The program may not start, and its page won't open automatically.",
            codepad_core::describe_port_conflict(&conflict)
        );
        let handle = self.window;
        cx.spawn(async move |view, cx| {
            let _ = cx.update_window(handle, |_, window, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.confirm_with(
                        title,
                        detail,
                        "Launch anyway",
                        window,
                        cx,
                        move |this, cx| this.launch_now(id, profile, cx),
                    );
                });
            });
        })
        .detach();
    }

    fn launch_now(&mut self, id: String, profile: Option<String>, cx: &mut Context<Self>) {
        if self.refreshing || self.busy.project(&id) {
            return;
        }
        let target = id.clone();
        self.perform_project(
            target,
            move |core| commands::launch_project(core, id, profile),
            |this, session, _| {
                if let Some(item) = this
                    .projects
                    .iter_mut()
                    .find(|entry| entry.project.id == session.project_id)
                {
                    item.project.last_launched = Some(session.started_at);
                }
            },
            cx,
        );
    }
    fn favorite(&mut self, id: String, favorite: bool, cx: &mut Context<Self>) {
        let target = id.clone();
        self.perform_project(
            target,
            move |core| commands::set_favorite(core, id, favorite),
            |this, _, cx| this.refresh_library(false, cx),
            cx,
        );
    }
    fn stop_button(&self, session: &SessionInfo, compact: bool, cx: &mut Context<Self>) -> Button {
        let id = session.id.clone();
        Button::new(SharedString::from(format!("stop-{id}")))
            .small()
            .icon(Glyph::Square)
            .when(!compact, |button| button.label("Stop"))
            .tooltip(format!("Stop {}", session.profile_name))
            .danger()
            .disabled(
                self.busy.session(&id)
                    || !session.can_stop
                    || session.status == SessionStatus::Stopping,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                let id = id.clone();
                let target = id.clone();
                this.perform_session(
                    target,
                    move |core| commands::stop_session(core, id),
                    |_, _, _| {},
                    cx,
                );
            }))
    }
    fn active(&self, id: &str) -> Option<&SessionInfo> {
        self.sessions
            .iter()
            .find(|session| session.project_id == id && session.status.is_active())
    }
    fn change_page(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.modal {
            return;
        }
        self.reset_page(page, window, cx);
        cx.notify();
        match self.page {
            Page::Scan => self.open_scanner(Vec::new(), window, cx),
            Page::Sets => self.open_sets(window, cx),
            Page::Tools => self.open_tools(None, window, cx),
            Page::Settings => self.load_settings(window, cx),
            _ => {}
        }
    }
    fn reset_page(&mut self, page: Page, window: &mut Window, cx: &mut gpui_kit::App) {
        self.page = page;
        self.notice = None;
        self.filters.open = false;
        self.filters.clear_all();
        self.quick = None;
        self.notes_draft = None;
        self.selected = None;
        self.activity.reset();
        self.error = None;
        self.search
            .update(cx, |input, cx| input.set_value("", window, cx));
        window.blur(cx);
    }
    fn confirm(
        &mut self,
        title: String,
        detail: String,
        window: &mut Window,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
    ) {
        self.confirm_with(title, detail, "Continue", window, cx, action);
    }
    fn confirm_with(
        &mut self,
        title: String,
        detail: String,
        accept: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
    ) {
        if self.busy.modal {
            return;
        }
        self.busy.modal = true;
        let prompt = window.prompt(
            gpui_kit::PromptLevel::Warning,
            &title,
            Some(&detail),
            &["Cancel", accept],
            cx,
        );
        cx.spawn(async move |view, cx| {
            let accepted = matches!(prompt.await, Ok(1));
            let _ = view.update(cx, |this, cx| {
                this.busy.modal = false;
                if accepted {
                    action(this, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

fn shown_theme<'a>(preferences: &'a codepad_core::DesktopPreferences, window: &Window) -> &'a str {
    use gpui_kit::WindowAppearance::{Light, VibrantLight};
    if preferences.match_system && matches!(window.appearance(), Light | VibrantLight) {
        LIGHT_SCHEME
    } else {
        &preferences.theme
    }
}

fn folder_input(text: &str) -> &str {
    #[cfg(windows)]
    {
        let trimmed = text.trim();
        if let Some(quoted) = trimmed
            .strip_prefix('"')
            .and_then(|path| path.strip_suffix('"'))
        {
            return quoted;
        }
        if !text.starts_with(r"\\?\") {
            return trimmed;
        }
    }
    text
}

fn matches_folder(path: &str, query: &str) -> bool {
    let needle = folder_key(folder_input(query));
    !needle.is_empty() && folder_key(path).to_lowercase().contains(&needle)
}

fn matches_project(project: &Project, query: &str) -> bool {
    query.is_empty()
        || [
            &project.name,
            &project.category,
            &project.group,
            &project.notes,
        ]
        .iter()
        .any(|text| text.to_lowercase().contains(query))
        || matches_folder(&project.path, query)
}

fn blocked(entry: &LibraryProject) -> Option<&'static str> {
    if entry.project.needs_review {
        Some("Review commands")
    } else if entry.folder_status.state != "available" {
        Some("Folder unavailable")
    } else if !entry
        .project
        .profiles
        .iter()
        .any(|profile| profile.id == entry.project.default_profile_id)
    {
        Some("Missing profile")
    } else {
        None
    }
}

impl Render for Launcher {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_inputs(window, cx);
        let width = f32::from(window.viewport_size().width);
        let root = column()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(rgb(BG))
            .text_color(rgb(TEXT))
            .text_size(px(14.));
        if let Some(editor) = &self.editor {
            return root.child(editor.clone());
        }
        let root = root.on_drop(
            cx.listener(|this, drop: &gpui_kit::ExternalPaths, window, cx| {
                if this.busy.modal
                    || this.refreshing
                    || this.quick.is_some()
                    || !this.page.is_library()
                {
                    return;
                }
                let paths: Vec<_> = drop
                    .paths()
                    .iter()
                    .filter(|path| path.is_dir())
                    .cloned()
                    .collect();
                match paths.as_slice() {
                    [] => {
                        this.error = Some("Drop a project folder, not a file.".into());
                        cx.notify();
                    }
                    [folder] => this.edit_folder(folder.clone(), window, cx),
                    _ => {
                        this.reset_page(Page::Scan, window, cx);
                        this.open_scanner(paths, window, cx);
                    }
                }
            }),
        );
        let small = width < 900. || (self.selected.is_some() && width < 1150.);
        let sidebar = if small { 68. } else { 208. };
        let inspector = if self.selected.is_some() {
            if width < 900. { 294. } else { 332. }
        } else {
            0.
        };
        let content_width = width - sidebar - inspector;
        let mut layout = row()
            .items_stretch()
            .size_full()
            .child(self.sidebar(small, cx));
        let mut body = column().flex_1().min_w_0().h_full();
        if self.page.is_library() || self.page == Page::Activity {
            body = body.child(self.header(content_width, cx));
        } else {
            body = body.child(
                row()
                    .h(px(60.))
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .flex_shrink_0()
                    .px_5()
                    .gap_3()
                    .child(
                        heading(self.page.title().to_owned())
                            .text_size(px(19.))
                            .flex_1(),
                    )
                    .when(self.busy.modal, |bar| bar.child(label("Working…"))),
            );
        }
        let warning = self.error.as_ref().or(self.history_warning.as_ref());
        if let Some(error) = warning.or(self.notice.as_ref()) {
            let color = if warning.is_some() { RED } else { BLUE };
            body = body.child(
                row()
                    .gap_2()
                    .mx_5()
                    .mt_3()
                    .p_3()
                    .rounded_md()
                    .bg(rgb(if warning.is_some() {
                        ERROR_BG
                    } else {
                        SELECTED
                    }))
                    .text_color(rgb(color))
                    .child(glyph(
                        if warning.is_some() {
                            Glyph::CircleAlert
                        } else {
                            Glyph::Check
                        },
                        16.,
                        color,
                    ))
                    .child(div().flex_1().child(error.clone()))
                    .child(
                        Button::new("dismiss")
                            .small()
                            .ghost()
                            .icon(Glyph::Close)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.error = None;
                                this.history_warning = None;
                                this.notice = None;
                                cx.notify();
                            })),
                    ),
            );
        }
        body = match self.page {
            Page::Sets => body.when_some(self.sets_view.clone(), |body, view| body.child(view)),
            Page::Scan => body.when_some(self.scanner.clone(), |body, view| body.child(view)),
            Page::Tools => body.when_some(self.tools_view.clone(), |body, view| body.child(view)),
            Page::Settings => body.child(self.settings_view(content_width, cx)),
            _ => body.child(self.results(content_width, cx)),
        };
        if self.page == Page::Library && !self.projects.is_empty() {
            body = body.child(self.workspace_summary(content_width, cx));
        }
        layout = layout.child(body);
        if let Some(entry) = self
            .projects
            .iter()
            .find(|entry| Some(&entry.project.id) == self.selected.as_ref())
        {
            layout = layout.child(self.inspector(entry, inspector, cx));
        }
        root.child(layout)
            .when_some(self.quick.as_ref(), |root, palette| {
                root.child(self.palette(palette, window, cx))
            })
    }
}
