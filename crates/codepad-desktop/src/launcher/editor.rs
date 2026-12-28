use super::terminal::Terminal;
use super::*;
use codepad_core::{LaunchProfile, Suggestion};
use gpui_kit::{
    App, EventEmitter, PathPromptOptions, PromptLevel,
    component::{
        checkbox::Checkbox,
        input::{Textarea, TextareaState},
    },
};
use std::{collections::BTreeMap, path::PathBuf};

pub(super) enum EditorEvent {
    Saved(Box<Project>),
    Removed(String),
    Closed,
}

impl EventEmitter<EditorEvent> for EditorView {}

pub(super) struct EditorView {
    core: Arc<Core>,
    original: Project,
    project_id: String,
    name: Entity<InputState>,
    path: Entity<InputState>,
    picked_path: Option<String>,
    category: Entity<InputState>,
    group: Entity<InputState>,
    icon: Entity<InputState>,
    notes: Entity<TextareaState>,
    profiles: Vec<Profile>,
    current: usize,
    default: usize,
    detected: Option<(String, Vec<Suggestion>)>,
    check: Option<Result<String, String>>,
    pub(super) advanced: bool,
    reviewed: bool,
    folder_warning: Option<&'static str>,
    pending: bool,
    error: Option<String>,
    _path_changes: Subscription,
    _icon_changes: [Subscription; 3],
    initial_detection: Option<Task<()>>,
}

struct Profile {
    id: String,
    name: Entity<InputState>,
    command: Entity<InputState>,
    arguments: Entity<InputState>,
    url: Entity<InputState>,
    build: Entity<InputState>,
    build_args: Entity<InputState>,
    env_file: Entity<InputState>,
    terminal: bool,
    accept_input: bool,
    capture_terminal_errors: bool,
    preference: Terminal,
    environment: Vec<EnvironmentRow>,
    _changes: Vec<Subscription>,
}

struct EnvironmentRow {
    name: Entity<TextareaState>,
    value: Entity<TextareaState>,
    _changes: [Subscription; 2],
}

pub(super) fn input(
    value: &str,
    hint: &'static str,
    window: &mut Window,
    cx: &mut App,
) -> Entity<InputState> {
    cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(hint)
            .default_value(value.to_owned())
    })
}

pub(super) fn field(
    name: &'static str,
    id: &'static str,
    entity: &Entity<InputState>,
    disabled: bool,
) -> Div {
    column()
        .flex_1()
        .min_w_0()
        .gap_1()
        .child(label(name).text_color(rgb(SOFT)))
        .child(
            Input::new(entity)
                .id(id)
                .aria_label(name)
                .disabled(disabled),
        )
}

pub(super) fn value(input: &Entity<InputState>, cx: &App) -> String {
    input.read(cx).value().to_string()
}

fn watch_field(input: &Entity<InputState>, cx: &mut Context<EditorView>) -> Subscription {
    cx.subscribe(input, |this, _, event, cx| clear_check(this, event, cx))
}

fn clear_check(this: &mut EditorView, event: &InputEvent, cx: &mut Context<EditorView>) {
    if matches!(event, InputEvent::Change) {
        this.check = None;
        cx.notify();
    }
}

impl EnvironmentRow {
    fn new(name: String, value: String, window: &mut Window, cx: &mut Context<EditorView>) -> Self {
        let name = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(1)
                .placeholder("Name")
                .default_value(name)
        });
        let value = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(2)
                .placeholder("Value")
                .default_value(value)
        });
        let changes = [&name, &value]
            .map(|input| cx.subscribe(input, |this, _, event, cx| clear_check(this, event, cx)));
        Self {
            name,
            value,
            _changes: changes,
        }
    }

    fn read(&self, cx: &App) -> (String, String) {
        (
            self.name.read(cx).value().to_string(),
            self.value.read(cx).value().to_string(),
        )
    }
}

fn read_environment(
    rows: impl IntoIterator<Item = (String, String)>,
) -> Result<BTreeMap<String, String>, String> {
    let mut environment = BTreeMap::new();
    for (name, value) in rows {
        if name.is_empty() && value.is_empty() {
            continue;
        }
        if name.is_empty() || name.contains(['=', '\0']) || value.contains('\0') {
            return Err("Environment variables need a name without = or null characters. Values cannot contain null characters.".into());
        }
        if environment.insert(name.clone(), value).is_some() {
            return Err(format!(
                "Environment variable {name} appears more than once."
            ));
        }
    }
    Ok(environment)
}

impl Profile {
    fn new(original: LaunchProfile, window: &mut Window, cx: &mut Context<EditorView>) -> Self {
        let mut profile = Self {
            name: input(&original.name, "Launch", window, cx),
            command: input(&original.command, "e.g. cargo", window, cx),
            arguments: input(&original.args, "e.g. run --release", window, cx),
            url: input(&original.browser_url, "https://localhost:3000", window, cx),
            build: input(&original.build_command, "Optional", window, cx),
            build_args: input(&original.build_args, "Optional", window, cx),
            env_file: input(&original.env_file, "e.g. .env", window, cx),
            terminal: original.terminal,
            accept_input: original.accept_input,
            capture_terminal_errors: original.capture_terminal_errors,
            preference: Terminal::new(original.terminal_preference, window, cx),
            environment: original
                .environment
                .into_iter()
                .map(|(name, value)| EnvironmentRow::new(name, value, window, cx))
                .collect(),
            id: original.id,
            _changes: Vec::new(),
        };
        profile._changes = [
            &profile.name,
            &profile.command,
            &profile.arguments,
            &profile.url,
            &profile.build,
            &profile.build_args,
            &profile.env_file,
            &profile.preference.command,
            &profile.preference.arguments,
        ]
        .into_iter()
        .map(|field| watch_field(field, cx))
        .collect();
        profile
    }

    fn read(&self, cx: &App) -> Result<LaunchProfile, String> {
        Ok(LaunchProfile {
            id: self.id.clone(),
            name: value(&self.name, cx),
            command: value(&self.command, cx),
            args: value(&self.arguments, cx),
            browser_url: value(&self.url, cx),
            build_command: value(&self.build, cx),
            build_args: value(&self.build_args, cx),
            env_file: value(&self.env_file, cx),
            terminal: self.terminal,
            accept_input: self.accept_input,
            capture_terminal_errors: self.capture_terminal_errors,
            terminal_preference: self.preference.read(cx),
            environment: read_environment(self.environment.iter().map(|row| row.read(cx)))?,
        })
    }

    fn apply(&mut self, suggestion: &Suggestion, window: &mut Window, cx: &mut App) {
        for (input, text) in [
            (&self.command, &suggestion.command),
            (&self.arguments, &suggestion.args),
            (&self.url, &suggestion.browser_url),
        ] {
            input.update(cx, |input, cx| input.set_value(text.clone(), window, cx));
        }
        self.terminal = suggestion.terminal;
    }
}

fn new_profile(name: impl Into<String>) -> LaunchProfile {
    LaunchProfile {
        id: uuid::Uuid::new_v4().to_string(),
        name: name.into(),
        terminal: true,
        ..Default::default()
    }
}

impl EditorView {
    fn new(
        core: Arc<Core>,
        mut project: Project,
        folder_warning: Option<&'static str>,
        detect: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let advanced = project.needs_review;
        if project.profiles.is_empty() {
            project.profiles.push(new_profile("Launch"));
        }
        let default = project
            .profiles
            .iter()
            .position(|p| p.id == project.default_profile_id)
            .unwrap_or(0);
        let path = input(
            &display_path(&project.path),
            "Select a project folder",
            window,
            cx,
        );
        let project_id = if project.id.is_empty() {
            uuid::Uuid::new_v4().to_string()
        } else {
            project.id.clone()
        };
        let name = input(&project.name, "Project name", window, cx);
        let category = input(&project.category, "e.g. Web", window, cx);
        let icon = input(&project.icon, "Text or emoji", window, cx);
        let icon_changes = [&name, &category, &icon].map(|field| {
            cx.subscribe(field, |_, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            })
        });
        name.update(cx, |state, cx| state.focus(window, cx));
        let mut view = Self {
            core,
            project_id,
            name,
            _path_changes: watch_field(&path, cx),
            _icon_changes: icon_changes,
            path,
            picked_path: None,
            category,
            group: input(&project.group, "Optional", window, cx),
            icon,
            notes: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .rows(3)
                    .placeholder("Add notes…")
                    .default_value(project.notes.clone())
            }),
            profiles: project
                .profiles
                .iter()
                .cloned()
                .map(|profile| Profile::new(profile, window, cx))
                .collect(),
            current: default,
            default,
            original: project,
            detected: None,
            check: None,
            advanced,
            reviewed: false,
            folder_warning,
            pending: false,
            error: None,
            initial_detection: None,
        };
        if detect {
            let folder = view.folder(cx);
            let field = view.path.clone();
            let target = folder.clone();
            let scan = cx.background_spawn(async move { commands::detect_targets(target) });
            view.initial_detection = Some(cx.spawn(async move |entity, cx| {
                if let Ok(items) = scan.await
                    && !items.is_empty()
                {
                    let _ = entity.update(cx, |this, cx| {
                        if this.path == field && this.folder(cx) == folder {
                            this.detected = Some((folder, items));
                            cx.notify();
                        }
                    });
                }
            }));
        }
        view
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
        self.error = None;
        let core = self.core.clone();
        let task = cx.background_spawn(async move { action(&core) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.pending = false;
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

    fn select_profile(&mut self, index: usize) {
        self.current = index;
        self.check = None;
    }

    fn add_profile(&mut self, profile: LaunchProfile, window: &mut Window, cx: &mut Context<Self>) {
        self.select_profile(self.profiles.len());
        self.profiles.push(Profile::new(profile, window, cx));
    }

    fn remove_profile(&mut self) {
        if self.profiles.len() <= 1 {
            return;
        }
        self.profiles.remove(self.current);
        if self.default == self.current {
            self.default = 0;
        } else if self.default > self.current {
            self.default -= 1;
        }
        self.select_profile(self.default);
    }

    fn can_save(&self) -> bool {
        !self.original.needs_review || self.reviewed
    }

    fn is_dirty(&self, cx: &App) -> bool {
        if value(&self.name, cx) != self.original.name
            || self.folder(cx) != self.original.path
            || value(&self.category, cx) != self.original.category
            || value(&self.group, cx) != self.original.group
            || value(&self.icon, cx) != self.original.icon
            || self.notes.read(cx).value() != self.original.notes
        {
            return true;
        }
        if self.profiles.len() != self.original.profiles.len() {
            return true;
        }
        let default_id = &self.profiles[self.default].id;
        if !self.original.default_profile_id.is_empty()
            && *default_id != self.original.default_profile_id
        {
            return true;
        }
        for (draft, orig) in self.profiles.iter().zip(&self.original.profiles) {
            if value(&draft.name, cx) != orig.name
                || value(&draft.command, cx) != orig.command
                || value(&draft.arguments, cx) != orig.args
                || value(&draft.url, cx) != orig.browser_url
                || value(&draft.build, cx) != orig.build_command
                || value(&draft.build_args, cx) != orig.build_args
                || value(&draft.env_file, cx) != orig.env_file
                || draft.terminal != orig.terminal
                || draft.accept_input != orig.accept_input
                || draft.capture_terminal_errors != orig.capture_terminal_errors
                || !draft
                    .preference
                    .matches(orig.terminal_preference.as_ref(), cx)
            {
                return true;
            }
            match read_environment(draft.environment.iter().map(|row| row.read(cx))) {
                Ok(env) if env == orig.environment => {}
                _ => return true,
            }
        }
        false
    }

    fn folder(&self, cx: &App) -> String {
        let input = value(&self.path, cx);
        let path = folder_input(&input);
        for saved in self.picked_path.iter().chain([&self.original.path]) {
            if path == display_path(saved) {
                return saved.clone();
            }
        }
        path.to_owned()
    }

    fn read(&self, profiles: Vec<LaunchProfile>, cx: &App) -> Project {
        Project {
            id: self.project_id.clone(),
            name: value(&self.name, cx),
            path: self.folder(cx),
            group: value(&self.group, cx),
            category: value(&self.category, cx),
            icon: value(&self.icon, cx),
            notes: self.notes.read(cx).value().to_string(),
            profiles,
            default_profile_id: self.profiles[self.default].id.clone(),
            ..self.original.clone()
        }
    }

    pub(super) fn apply_folder(
        &mut self,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pending {
            return;
        }
        self.path.update(cx, |input, cx| {
            input.set_value(display_path(&folder.to_string_lossy()), window, cx)
        });
        self.picked_path = Some(folder.to_string_lossy().into_owned());
        self.folder_warning = None;
        let adding = self.original.id.is_empty();
        if adding
            && value(&self.name, cx).is_empty()
            && let Some(name) = folder.file_name()
        {
            self.name.update(cx, |input, cx| {
                input.set_value(name.to_string_lossy().into_owned(), window, cx)
            });
        }
        self.detect(adding, window, cx);
    }

    fn choose_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending {
            return;
        }
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Select project folder".into()),
        });
        self.pending = true;
        cx.notify();
        cx.spawn_in(window, async move |view, cx| {
            let result = prompt.await;
            let _ = view.update_in(cx, |this, window, cx| {
                this.pending = false;
                cx.notify();
                let folder = match result {
                    Ok(Ok(Some(paths))) => paths.into_iter().next(),
                    Ok(Ok(None)) => None,
                    Ok(Err(error)) => {
                        this.error = Some(error.to_string());
                        None
                    }
                    Err(_) => None,
                };
                if let Some(folder) = folder {
                    this.apply_folder(folder, window, cx);
                }
            });
        })
        .detach();
    }

    fn detect(&mut self, apply_first: bool, window: &Window, cx: &mut Context<Self>) {
        if self.pending {
            return;
        }
        self.initial_detection = None;
        let path = self.folder(cx);
        self.detected = None;
        if path.trim().is_empty() {
            self.error = Some("Choose a folder first.".into());
            cx.notify();
            return;
        }
        let field = self.path.clone();
        let handle = window.window_handle();
        let folder = path.clone();
        self.perform(
            move |_| commands::detect_targets(folder),
            move |this, items, cx| {
                if this.path == field && this.folder(cx) == path {
                    if apply_first && let Some(suggestion) = items.first() {
                        this.check = None;
                        let _ = handle.update(cx, |_, window, cx| {
                            this.profiles[this.current].apply(suggestion, window, cx);
                        });
                    }
                    this.detected = Some((path, items));
                }
            },
            cx,
        );
    }

    fn check_command(&mut self, cx: &mut Context<Self>) {
        self.check = None;
        let path = self.folder(cx);
        let profile = match self.profiles[self.current].read(cx) {
            Ok(profile) => profile,
            Err(error) => {
                self.advanced = true;
                self.check = Some(Err(error));
                cx.notify();
                return;
            }
        };
        self.perform(
            move |core| Ok(commands::check_profile(core, path, profile)),
            |this, result, _| {
                this.check = Some(result);
            },
            cx,
        );
    }

    pub(super) fn save(&mut self, cx: &mut Context<Self>) {
        if !self.can_save() || self.pending {
            return;
        }
        let mut profiles = Vec::with_capacity(self.profiles.len());
        for (index, draft) in self.profiles.iter().enumerate() {
            let error = match draft.read(cx) {
                Ok(profile)
                    if !profile.name.trim().is_empty() && !profile.command.trim().is_empty() =>
                {
                    profiles.push(profile);
                    continue;
                }
                Ok(_) => "Each launch profile needs a name and command.".into(),
                Err(error) => {
                    self.advanced = true;
                    error
                }
            };
            self.select_profile(index);
            self.error = Some(error);
            cx.notify();
            return;
        }
        let project = self.read(profiles, cx);
        self.perform(
            move |core| commands::save_project(core, project),
            |_, saved, cx| cx.emit(EditorEvent::Saved(Box::new(saved))),
            cx,
        );
    }

    pub(super) fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.pending {
            return false;
        }
        if !self.is_dirty(cx) {
            return true;
        }
        self.pending = true;
        let prompt = window.prompt(
            PromptLevel::Warning,
            "Discard unsaved changes?",
            Some("Your edits to this project will be lost."),
            &["Cancel", "Continue"],
            cx,
        );
        cx.spawn(async move |view, cx| {
            let accepted = matches!(prompt.await, Ok(1));
            let _ = view.update(cx, |this, cx| {
                this.pending = false;
                if accepted {
                    cx.emit(EditorEvent::Closed);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
        false
    }

    fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.original.id.clone();
        if id.is_empty() || self.pending {
            return;
        }
        let response = window.prompt(
            PromptLevel::Warning,
            &format!("Remove {} from CodePad?", self.original.name),
            Some("Your files on disk will stay untouched."),
            &["Cancel", "Remove"],
            cx,
        );
        self.pending = true;
        cx.notify();
        cx.spawn(async move |view, cx| {
            let confirmed = response.await.ok() == Some(1);
            let _ = view.update(cx, |this, cx| {
                this.pending = false;
                if confirmed {
                    let removed_id = id.clone();
                    this.perform(
                        move |core| commands::delete_project(core, id),
                        move |_, _, cx| cx.emit(EditorEvent::Removed(removed_id)),
                        cx,
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn advanced_fields(&self, profile: &Profile, cx: &mut Context<Self>) -> Div {
        let pending = self.pending;
        let mut environment = column()
            .gap_2()
            .child(heading("Environment variables"))
            .child(field(
                "Environment file",
                "env-file",
                &profile.env_file,
                pending,
            ))
            .child(label(
                "Read from the project folder at every launch. Variables added below win, and are saved as plain text.",
            ));
        for (index, variable) in profile.environment.iter().enumerate() {
            environment = environment.child(
                row()
                    .gap_2()
                    .items_start()
                    .child(
                        div().w(px(180.)).child(
                            Textarea::new(&variable.name)
                                .aria_label("Variable name")
                                .accessibility_id(format!("environment-name-{index}"))
                                .disabled(pending),
                        ),
                    )
                    .child(
                        div().flex_1().min_w_0().child(
                            Textarea::new(&variable.value)
                                .aria_label("Variable value")
                                .accessibility_id(format!("environment-value-{index}"))
                                .disabled(pending),
                        ),
                    )
                    .child(
                        Button::new(("remove-variable", index))
                            .small()
                            .ghost()
                            .icon(Glyph::X)
                            .tooltip("Remove variable")
                            .disabled(pending)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.profiles[this.current].environment.remove(index);
                                this.check = None;
                                cx.notify();
                            })),
                    ),
            );
        }
        environment = environment.child(
            Button::new("add-variable")
                .small()
                .icon(Glyph::Plus)
                .label("Add variable")
                .tooltip("Saved in plain text")
                .disabled(pending)
                .on_click(cx.listener(|this, _, window, cx| {
                    let variable = EnvironmentRow::new(String::new(), String::new(), window, cx);
                    variable
                        .name
                        .update(cx, |input, cx| input.focus(window, cx));
                    this.profiles[this.current].environment.push(variable);
                    this.check = None;
                    cx.notify();
                })),
        );
        column()
            .gap_3()
            .child(profile.preference.render_fields(
                pending,
                |this: &mut EditorView, kind, window, cx| {
                    this.check = None;
                    this.profiles[this.current]
                        .preference
                        .select_kind(kind, window, cx);
                    cx.notify();
                },
                cx,
            ))
            .when(cfg!(windows) && profile.terminal, |fields| {
                fields.child(
                    Checkbox::new("capture-terminal-errors")
                        .label("Capture terminal errors")
                        .tooltip("May hide input prompts")
                        .checked(profile.capture_terminal_errors)
                        .disabled(pending)
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            this.profiles[this.current].capture_terminal_errors = *checked;
                            this.check = None;
                            cx.notify();
                        })),
                )
            })
            .child(
                row()
                    .gap_3()
                    .child(field("Build command", "build", &profile.build, pending))
                    .child(field(
                        "Build arguments",
                        "build-args",
                        &profile.build_args,
                        pending,
                    )),
            )
            .child(environment)
    }
}

impl Render for EditorView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let current = &self.profiles[self.current];
        let pending = self.pending;
        let field = |name, id, entity: &Entity<InputState>| field(name, id, entity, pending);
        let top = row()
            .h(px(60.))
            .px_5()
            .flex_shrink_0()
            .bg(rgb(RAIL))
            .border_b_1()
            .border_color(rgb(BORDER))
            .gap_3()
            .child(project_badge(
                &self.project_id,
                &value(&self.name, cx),
                &value(&self.category, cx),
                &value(&self.icon, cx),
                false,
            ))
            .child(
                heading(if self.original.id.is_empty() {
                    "Add project"
                } else if self.original.needs_review {
                    "Review imported project"
                } else {
                    "Edit project"
                })
                .text_size(px(18.))
                .flex_1(),
            )
            .when(!self.original.id.is_empty(), |top| {
                top.child(
                    Button::new("remove-project")
                        .ghost()
                        .icon(glyph(Glyph::Trash, 15., RED))
                        .tooltip("Remove project")
                        .disabled(pending)
                        .on_click(cx.listener(|this, _, window, cx| this.remove(window, cx))),
                )
            })
            .child(
                Button::new("cancel-editor")
                    .ghost()
                    .label("Cancel")
                    .disabled(pending)
                    .on_click(cx.listener(|this, _, window, cx| {
                        if this.cancel(window, cx) {
                            cx.emit(EditorEvent::Closed);
                        }
                    })),
            )
            .child(
                Button::new("save-project")
                    .icon(Glyph::Check)
                    .primary()
                    .label("Save project")
                    .disabled(pending || !self.can_save())
                    .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
            );
        let project = section()
            .gap_3()
            .child(
                row()
                    .gap_3()
                    .child(field("Project name", "name", &self.name).flex_basis(px(110.)))
                    .child(field("Category", "category", &self.category))
                    .child(field("Group", "group", &self.group))
                    .child(field("Icon", "icon", &self.icon).max_w(px(112.))),
            )
            .child(
                row()
                    .items_end()
                    .gap_2()
                    .child(field("Folder", "path", &self.path))
                    .child(
                        Button::new("browse")
                            .icon(Glyph::FolderOpen)
                            .label("Browse")
                            .disabled(pending)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.choose_folder(window, cx)),
                            ),
                    ),
            )
            .when_some(self.folder_warning, |project, warning| {
                project.child(div().text_color(rgb(AMBER)).child(warning))
            });
        let mut tabs = row()
            .gap_1()
            .flex_wrap()
            .pb_2()
            .border_b_1()
            .border_color(rgb(BORDER));
        for (index, profile) in self.profiles.iter().enumerate() {
            let name = value(&profile.name, cx);
            tabs = tabs.child(
                Button::new(("profile-tab", index))
                    .small()
                    .ghost()
                    .when(self.current == index, |button| {
                        button.bg(rgb(SELECTED)).text_color(rgb(BLUE))
                    })
                    .when(self.default == index, |button| button.icon(Glyph::Check))
                    .child(
                        label(if name.is_empty() {
                            format!("Profile {}", index + 1)
                        } else {
                            name
                        })
                        .max_w(px(220.))
                        .text_color(rgb(if self.current == index { BLUE } else { SOFT })),
                    )
                    .disabled(pending)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_profile(index);
                        cx.notify();
                    })),
            );
        }
        tabs = tabs.child(
            Button::new("new-profile")
                .small()
                .ghost()
                .icon(Glyph::Plus)
                .label("New profile")
                .disabled(pending)
                .on_click(cx.listener(|this, _, window, cx| {
                    let name = if this.profiles.iter().any(|profile| {
                        value(&profile.name, cx)
                            .trim()
                            .eq_ignore_ascii_case("Develop")
                    }) {
                        "New profile"
                    } else {
                        "Develop"
                    };
                    this.add_profile(new_profile(name), window, cx);
                    this.profiles[this.current].command.update(cx, |input, cx| {
                        input.focus(window, cx);
                    });
                    cx.notify();
                })),
        );
        let mut profiles = section()
            .gap_3()
            .child(
                row()
                    .gap_2()
                    .child(heading("Launch profiles").flex_1())
                    .child(
                        Button::new("check-command")
                            .small()
                            .icon(Glyph::Check)
                            .label("Check command")
                            .tooltip("Check this profile without running it")
                            .disabled(pending)
                            .on_click(cx.listener(|this, _, _, cx| this.check_command(cx))),
                    )
                    .child(
                        Button::new("detect")
                            .small()
                            .icon(Glyph::Search)
                            .label("Detect commands")
                            .disabled(pending)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.detect(false, window, cx)),
                            ),
                    ),
            )
            .child(tabs);
        if let Some(check) = &self.check {
            let (message, color) = match check {
                Ok(message) => (message, GREEN),
                Err(message) => (message, RED),
            };
            profiles = profiles.child(
                row()
                    .items_start()
                    .gap_2()
                    .rounded_md()
                    .bg(rgb(RAIL))
                    .p_3()
                    .text_size(px(13.))
                    .text_color(rgb(color))
                    .child(div().flex_1().min_w_0().child(message.clone()))
                    .child(
                        Button::new("dismiss-check")
                            .small()
                            .ghost()
                            .icon(Glyph::X)
                            .tooltip("Dismiss command check")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.check = None;
                                cx.notify();
                            })),
                    ),
            );
        }
        if let Some((path, items)) = &self.detected
            && self.folder(cx) == *path
        {
            let mut choices = row().gap_2().flex_wrap().child(label(if items.is_empty() {
                "No commands detected"
            } else {
                "Detected commands"
            }));
            for (index, item) in items.iter().enumerate() {
                let item = item.clone();
                let source = path.clone();
                choices = choices.child(
                    Button::new(("suggestion", index))
                        .small()
                        .label(item.label.clone())
                        .disabled(pending)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if this.folder(cx) == source {
                                this.check = None;
                                this.profiles[this.current].apply(&item, window, cx);
                                cx.notify();
                            }
                        })),
                );
            }
            profiles = profiles.child(choices);
        }
        profiles = profiles
            .child(
                row()
                    .gap_2()
                    .items_end()
                    .child(field("Profile name", "profile-name", &current.name))
                    .child(
                        Button::new("duplicate-profile")
                            .ghost()
                            .icon(Glyph::Copy)
                            .tooltip("Duplicate profile")
                            .disabled(pending)
                            .on_click(cx.listener(|this, _, window, cx| {
                                match this.profiles[this.current].read(cx) {
                                    Ok(mut copy) => {
                                        copy.id = uuid::Uuid::new_v4().to_string();
                                        copy.name = format!("{} copy", copy.name.trim());
                                        this.add_profile(copy, window, cx);
                                        this.error = None;
                                    }
                                    Err(error) => {
                                        this.advanced = true;
                                        this.error = Some(error);
                                    }
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("remove-profile")
                            .ghost()
                            .icon(Glyph::Trash)
                            .tooltip("Remove profile")
                            .disabled(pending || self.profiles.len() <= 1)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.remove_profile();
                                cx.notify();
                            })),
                    )
                    .when(self.default == self.current, |bar| {
                        bar.child(
                            row()
                                .h(px(32.))
                                .gap_1()
                                .child(glyph(Glyph::Check, 14., GREEN))
                                .child(label("Default profile").text_color(rgb(SOFT))),
                        )
                    })
                    .when(self.default != self.current, |bar| {
                        bar.child(
                            Button::new("default-profile")
                                .label("Make default")
                                .disabled(pending)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.default = this.current;
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .child(
                row()
                    .gap_3()
                    .child(field("Command", "command", &current.command))
                    .child(field("Arguments", "arguments", &current.arguments)),
            )
            .child(
                row()
                    .items_end()
                    .gap_4()
                    .child(field("Browser URL", "url", &current.url))
                    .child(
                        div().pb_2().child(
                            Checkbox::new("terminal")
                                .label("Run in external terminal")
                                .tooltip("For programs you type into")
                                .checked(current.terminal)
                                .disabled(pending)
                                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                    this.check = None;
                                    this.profiles[this.current].terminal = *checked;
                                    cx.notify();
                                })),
                        ),
                    ),
            )
            .when(!current.terminal, |fields| {
                fields.child(
                    Checkbox::new("accept-input")
                        .label("Let me type to it in Activity")
                        .checked(current.accept_input)
                        .disabled(pending)
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            this.check = None;
                            this.profiles[this.current].accept_input = *checked;
                            cx.notify();
                        })),
                )
            })
            .child(
                row().gap_3().child(
                    Button::new("advanced-options")
                        .small()
                        .ghost()
                        .icon(if self.advanced {
                            Glyph::ChevronDown
                        } else {
                            Glyph::ChevronRight
                        })
                        .label("Advanced")
                        .disabled(pending)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.advanced = !this.advanced;
                            cx.notify();
                        })),
                ),
            )
            .when(self.advanced, |profiles| {
                profiles.child(self.advanced_fields(current, cx))
            });
        let notes = column().gap_2().child(heading("Notes")).child(
            Textarea::new(&self.notes)
                .aria_label("Project notes")
                .disabled(pending),
        );
        let width = (f32::from(window.viewport_size().width) - 64.).clamp(560., 900.);
        column()
            .size_full()
            .child(top)
            .when_some(self.error.clone(), |page, error| {
                page.child(div().px_5().py_2().text_color(rgb(RED)).child(error))
            })
            .child(
                div()
                    .overflow_y_scrollbar()
                    .id("editor-scroll")
                    .flex_1()
                    .min_h_0()
                    .child(
                        div().flex().justify_center().child(
                            column()
                                .w(px(width))
                                .gap_4()
                                .py_5()
                                .when(self.original.needs_review, |body| {
                                    body.child(
                                        tile()
                                            .p_4()
                                            .gap_3()
                                            .child(div().text_color(rgb(AMBER)).child(
                                                "Imported project. Check every profile's commands before launching.",
                                            ))
                                            .child(
                                                Checkbox::new("acknowledge-review")
                                                    .label("I checked all profiles")
                                                    .checked(self.reviewed)
                                                    .disabled(pending)
                                                    .on_click(cx.listener(
                                                        |this, checked: &bool, _, cx| {
                                                            this.reviewed = *checked;
                                                            cx.notify();
                                                        },
                                                    )),
                                            ),
                                    )
                                })
                                .child(project)
                                .child(profiles)
                                .child(notes),
                        ),
                    ),
            )
    }
}

impl Launcher {
    pub(super) fn edit(&mut self, id: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let (project, folder_warning, detect) = if let Some(id) = id {
            let Some(entry) = self.projects.iter().find(|entry| entry.project.id == id) else {
                return;
            };
            (
                entry.project.clone(),
                entry.folder_status.message,
                entry.folder_status.state == "available",
            )
        } else {
            (Project::default(), None, false)
        };
        let core = self.core.clone();
        let editor =
            cx.new(|cx| EditorView::new(core, project, folder_warning, detect, window, cx));
        let handle = window.window_handle();
        let subscription = cx.subscribe(&editor, move |this, _, event, cx| match event {
            EditorEvent::Saved(saved) => {
                let saved = (**saved).clone();
                this.close_editor();
                let _ = handle.update(cx, |_, window, cx| {
                    this.reset_page(Page::Library, window, cx);
                });
                if this.preferences.collapsed_groups.remove(&saved.group) {
                    this.remember();
                }
                this.selected = Some(saved.id);
                this.refresh(cx);
            }
            EditorEvent::Removed(id) => {
                this.close_editor();
                if this.selected.as_deref() == Some(id.as_str()) {
                    this.selected = None;
                    this.notes_draft = None;
                }
                this.refresh(cx);
            }
            EditorEvent::Closed => {
                this.close_editor();
                cx.notify();
            }
        });
        self.error = None;
        self.editor = Some(editor);
        self._editor_events = Some(subscription);
        cx.notify();
    }

    pub(super) fn close_editor(&mut self) {
        self.editor = None;
        self._editor_events = None;
    }

    pub(super) fn edit_folder(
        &mut self,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.modal {
            return;
        }
        if self.editor.is_none() {
            let key = folder_key(&folder.to_string_lossy());
            if let Some(id) = self.projects.iter().find_map(|entry| {
                (folder_key(&entry.project.path) == key).then(|| entry.project.id.clone())
            }) {
                self.edit(Some(&id), window, cx);
                return;
            }
            self.edit(None, window, cx);
        }
        if let Some(editor) = self.editor.clone() {
            editor.update(cx, |editor, cx| editor.apply_folder(folder, window, cx));
        }
    }

    pub(super) fn choose_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.modal {
            return;
        }
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Select project folder".into()),
        });
        self.busy.modal = true;
        cx.notify();
        cx.spawn_in(window, async move |view, cx| {
            let result = prompt.await;
            let _ = view.update_in(cx, |this, window, cx| {
                this.busy.modal = false;
                cx.notify();
                let folder = match result {
                    Ok(Ok(Some(paths))) => paths.into_iter().next(),
                    Ok(Ok(None)) => None,
                    Ok(Err(error)) => {
                        this.error = Some(error.to_string());
                        None
                    }
                    Err(_) => None,
                };
                if let Some(folder) = folder {
                    this.edit_folder(folder, window, cx);
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use codepad_core::TerminalPreference;
    use gpui_kit::{TestAppContext, base::Root, size, test::TestWindowExt};

    #[test]
    fn environment_rejects_duplicate_and_invalid_rows() {
        assert!(read_environment([("".into(), "value".into())]).is_err());
        assert!(read_environment([("A=B".into(), "".into())]).is_err());
        assert!(read_environment([("A".into(), "\0".into())]).is_err());
        assert!(
            read_environment([("A".into(), "one".into()), ("A".into(), "two".into())]).is_err()
        );
        assert_eq!(
            read_environment([("EMPTY".into(), "".into()), ("".into(), "".into())]).unwrap(),
            BTreeMap::from([("EMPTY".into(), "".into())])
        );
    }

    #[gpui_kit::test]
    fn review_requires_acknowledgment_and_duplicate_preserves_profile_fields(
        cx: &mut TestAppContext,
    ) {
        let source = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        let original = Core::new(source.path().to_owned(), || {}).unwrap();
        let imported = Core::new(target.path().to_owned(), || {}).unwrap();
        let environment = BTreeMap::from([
            ("MULTILINE".into(), "  x=y\r\nnext\t\n ".into()),
            (" key\twith spaces ".into(), "".into()),
        ]);
        commands::save_project(
            &original,
            Project {
                id: "imported".into(),
                name: "Imported".into(),
                icon: "CP".into(),
                path: source.path().to_string_lossy().into_owned(),
                profiles: vec![LaunchProfile {
                    id: "run".into(),
                    name: "Launch".into(),
                    command: "codepad-test-command".into(),
                    terminal: true,
                    capture_terminal_errors: true,
                    terminal_preference: Some(TerminalPreference {
                        kind: "custom".into(),
                        command: "my-terminal".into(),
                        args: "-e {shell} {args}".into(),
                    }),
                    environment: environment.clone(),
                    env_file: "config/.env".into(),
                    accept_input: true,
                    ..Default::default()
                }],
                ..Default::default()
            },
        )
        .unwrap();
        let backup = source
            .path()
            .join("backup.json")
            .to_string_lossy()
            .into_owned();
        commands::export_library(&original, backup.clone()).unwrap();
        commands::import_library(&imported, backup).unwrap();
        let (_sender, events) = async_channel::bounded(1);
        cx.update(gpui_kit::init);
        cx.update(theme);
        let window = cx.open_window(size(px(1100.), px(900.)), |window, cx| {
            let launcher = cx.new(|cx| Launcher::new(imported.clone(), events, window, cx));
            Root::new(launcher, window, cx)
        });
        cx.run_until_parked();
        let save_shortcut = if cfg!(target_os = "macos") {
            "cmd-s"
        } else {
            "ctrl-s"
        };
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("launch-imported").is_none());
            assert!(window.find("recover-imported").visible());
            window.click("quick", cx);
            window.click("quick-imported", cx);
            assert!(window.find("quick-edit").visible());
            assert!(window.try_find("quick-profile-run").is_none());
            assert!(window.try_find("quick-folder").is_none());
            assert!(window.try_find("quick-tools").is_none());
            window.click("quick-close", cx);
            window.click("details-imported", cx);
            assert!(window.try_find("manage-tools").is_none());
            window.click("edit-project", cx);
            window.click("save-project", cx);
            window.press(save_shortcut, cx);
        })
        .unwrap();
        cx.run_until_parked();
        assert!(
            commands::list_projects(&imported).unwrap()[0]
                .project
                .needs_review
        );
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click("duplicate-profile", cx);
            window.click("acknowledge-review", cx);
            window.press(save_shortcut, cx);
        })
        .unwrap();
        cx.run_until_parked();
        let saved = commands::list_projects(&imported)
            .unwrap()
            .remove(0)
            .project;
        assert!(!saved.needs_review);
        assert_eq!(saved.icon, "CP");
        assert_eq!(saved.default_profile_id, "run");
        assert_eq!(saved.profiles.len(), 2);
        for profile in &saved.profiles {
            assert_eq!(profile.environment, environment);
            assert_eq!(profile.env_file, "config/.env");
            assert!(profile.accept_input);
            assert!(profile.capture_terminal_errors);
            let terminal = profile.terminal_preference.as_ref().unwrap();
            assert_eq!(terminal.kind, "custom");
            assert_eq!(terminal.command, "my-terminal");
            assert_eq!(terminal.args, "-e {shell} {args}");
        }
        assert_ne!(saved.profiles[0].id, saved.profiles[1].id);
        assert_eq!(saved.profiles[1].name, "Launch copy");
    }
}
