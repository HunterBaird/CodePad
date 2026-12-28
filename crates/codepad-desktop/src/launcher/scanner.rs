use super::*;
use codepad_core::{DiscoveredProject, LaunchProfile, Suggestion};
use gpui_kit::{
    EventEmitter, PathPromptOptions,
    component::{
        checkbox::Checkbox,
        menu::{DropdownMenu, PopupMenuItem},
    },
};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

#[derive(Clone)]
enum Source {
    Folder(PathBuf),
    Dropped(Vec<PathBuf>),
}

struct ScanRow {
    project: DiscoveredProject,
    key: String,
    selected: bool,
    suggestion: usize,
}

pub(super) enum ScannerEvent {
    Imported(usize),
    Error(Option<String>),
}

impl EventEmitter<ScannerEvent> for ScannerView {}

pub(super) struct ScannerView {
    core: Arc<Core>,
    existing_paths: HashSet<String>,
    filter: Entity<InputState>,
    group: Entity<InputState>,
    _filter_events: Subscription,
    source: Option<Source>,
    depth: usize,
    rows: Vec<ScanRow>,
    request: u64,
    scanning: bool,
    picking: bool,
    pending: bool,
}

impl ScannerView {
    pub(super) fn new(
        core: Arc<Core>,
        existing_paths: HashSet<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let filter = editor::input("", "", window, cx);
        let group = editor::input("", "Optional", window, cx);
        let filter_events = cx.subscribe(&filter, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Self {
            core,
            existing_paths,
            filter,
            group,
            _filter_events: filter_events,
            source: None,
            depth: 3,
            rows: Vec::new(),
            request: 0,
            scanning: false,
            picking: false,
            pending: false,
        }
    }

    pub(super) fn sync_existing_paths(&mut self, paths: HashSet<String>, cx: &mut Context<Self>) {
        self.existing_paths = paths;
        cx.notify();
    }

    pub(super) fn open(
        &mut self,
        paths: Vec<PathBuf>,
        existing_paths: HashSet<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.existing_paths = existing_paths;
        self.filter
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.group
            .update(cx, |input, cx| input.set_value("", window, cx));
        if !paths.is_empty() {
            self.run_scan(Source::Dropped(paths), cx);
        } else if self.rows.is_empty() {
            self.pick_scan_folder(window, cx);
        }
    }

    fn pick_scan_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending || self.scanning || self.picking {
            return;
        }
        self.picking = true;
        let request = self.request;
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose a workspace folder to scan".into()),
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = prompt.await;
            let _ = view.update_in(cx, |this, _, cx| {
                if this.request != request {
                    return;
                }
                this.picking = false;
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            this.run_scan(Source::Folder(path), cx);
                        }
                    }
                    Ok(Err(error)) => cx.emit(ScannerEvent::Error(Some(error.to_string()))),
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn run_scan(&mut self, source: Source, cx: &mut Context<Self>) {
        self.request += 1;
        let request = self.request;
        let depth = self.depth;
        self.source = Some(source.clone());
        self.scanning = true;
        self.picking = false;
        self.rows.clear();
        cx.emit(ScannerEvent::Error(None));
        let task = cx.background_spawn(async move { discover(source, depth) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                if this.request != request {
                    return;
                }
                this.scanning = false;
                match result {
                    Ok((items, warnings)) => {
                        this.rows = items
                            .into_iter()
                            .map(|project| {
                                let key = folder_key(&project.path);
                                ScanRow {
                                    selected: !project.suggestions.is_empty()
                                        && !this.existing_paths.contains(&key),
                                    project,
                                    key,
                                    suggestion: 0,
                                }
                            })
                            .collect();
                        if !warnings.is_empty() {
                            cx.emit(ScannerEvent::Error(Some(warnings.join("\n"))));
                        }
                    }
                    Err(error) => cx.emit(ScannerEvent::Error(Some(error))),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn set_scan_depth(&mut self, depth: usize, cx: &mut Context<Self>) {
        self.depth = depth;
        if let Some(Source::Folder(path)) = self.source.clone() {
            self.run_scan(Source::Folder(path), cx);
        }
        cx.notify();
    }

    fn select_discovered(&mut self, select: bool, cx: &mut Context<Self>) {
        for row in &mut self.rows {
            row.selected = select && !self.existing_paths.contains(&row.key);
        }
        cx.notify();
    }

    fn import_discovered(&mut self, cx: &mut Context<Self>) {
        if self.pending || self.scanning || self.picking {
            return;
        }
        let group = editor::value(&self.group, cx);
        let projects: Vec<_> = self
            .rows
            .iter()
            .filter(|row| row.selected && !self.existing_paths.contains(&row.key))
            .map(|row| build_project(&row.project, row.suggestion, group.trim()))
            .collect();
        if projects.is_empty() {
            return;
        }
        self.pending = true;
        cx.emit(ScannerEvent::Error(None));
        let core = self.core.clone();
        let task =
            cx.background_spawn(async move { commands::save_projects_batch(&core, projects) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.pending = false;
                match result {
                    Ok(added) => cx.emit(ScannerEvent::Imported(added.len())),
                    Err(error) => cx.emit(ScannerEvent::Error(Some(error))),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn scan_results(&self, busy: bool, cx: &mut Context<Self>) -> Div {
        let available = self
            .rows
            .iter()
            .filter(|row| !self.existing_paths.contains(&row.key));
        let new = available.clone().count();
        let selected = available.filter(|row| row.selected).count();
        let summary = format!(
            "{} found · {new} new · {selected} selected",
            project_count(self.rows.len())
        );
        let filter = editor::value(&self.filter, cx).trim().to_lowercase();
        let mut rows = column();
        let mut visible = false;
        for (index, row) in self.rows.iter().enumerate() {
            if matches_filter(&row.project, &filter) {
                visible = true;
                rows = rows.child(scan_row(
                    index,
                    row,
                    self.existing_paths.contains(&row.key),
                    busy,
                    cx,
                ));
            }
        }
        if !visible {
            rows = rows.child(label("No matches"));
        }
        column()
            .gap_3()
            .child(
                column()
                    .gap_3()
                    .child(
                        row()
                            .gap_2()
                            .child(editor::field("Filter", "scan-filter", &self.filter, busy))
                            .child(editor::field(
                                "Import into group",
                                "scan-group",
                                &self.group,
                                busy,
                            )),
                    )
                    .child(
                        row()
                            .gap_2()
                            .flex_wrap()
                            .child(label(summary).flex_1())
                            .child(
                                Button::new("scan-select-new")
                                    .small()
                                    .label("Select new")
                                    .disabled(busy || new == 0)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.select_discovered(true, cx)
                                    })),
                            )
                            .child(
                                Button::new("scan-select-none")
                                    .small()
                                    .label("Select none")
                                    .disabled(busy || selected == 0)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.select_discovered(false, cx)
                                    })),
                            )
                            .child(
                                Button::new("scan-import")
                                    .small()
                                    .primary()
                                    .label(if selected == 0 {
                                        "Import selected".into()
                                    } else {
                                        format!("Import {}", project_count(selected))
                                    })
                                    .disabled(busy || selected == 0)
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.import_discovered(cx)),
                                    ),
                            ),
                    ),
            )
            .child(rows)
    }
}

impl Render for ScannerView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = column().gap_4().p_6().max_w(px(1040.));
        let busy = self.pending || self.scanning || self.picking;
        let source_label = match &self.source {
            Some(Source::Folder(path)) => display_path(&path.to_string_lossy()),
            Some(Source::Dropped(paths)) => format!("Dropped folders ({})", paths.len()),
            None => String::new(),
        };
        let mut controls = row()
            .gap_3()
            .flex_wrap()
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(heading("Workspace folder"))
                    .when(matches!(self.source, Some(Source::Folder(_))), |col| {
                        col.child(wrapped_path(&source_label, cx))
                    })
                    .when(matches!(self.source, Some(Source::Dropped(_))), |col| {
                        col.child(label(source_label))
                    }),
            )
            .child(
                Button::new("scan-browse")
                    .label("Choose folder")
                    .icon(Glyph::FolderOpen)
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| this.pick_scan_folder(window, cx))),
            );
        if !matches!(&self.source, Some(Source::Dropped(_))) {
            let entity = cx.weak_entity();
            let selected = self.depth;
            controls = controls.child(
                Button::new("scan-depth")
                    .label(format!("Depth · {selected} levels"))
                    .icon(Glyph::ChevronDown)
                    .disabled(busy)
                    .dropdown_menu(move |menu, _, _| {
                        (2..=4).fold(menu, |menu, depth| {
                            let entity = entity.clone();
                            menu.item(
                                PopupMenuItem::new(format!("{depth} levels"))
                                    .checked(depth == selected)
                                    .on_click(move |_, _, cx| {
                                        let _ = entity
                                            .update(cx, |this, cx| this.set_scan_depth(depth, cx));
                                    }),
                            )
                        })
                    }),
            );
        }
        body = body.child(section().child(controls));
        if self.scanning {
            body = body.child(label("Scanning…"));
        } else if !self.rows.is_empty() {
            body = body.child(self.scan_results(busy, cx));
        } else if self.source.is_some() {
            body = body.child(heading("No projects found").pt_4());
        }
        column().flex_1().min_h_0().child(
            div()
                .overflow_y_scrollbar()
                .id("scanner-scroll")
                .flex_1()
                .min_h_0()
                .child(body),
        )
    }
}

impl Launcher {
    pub(super) fn library_paths(&self) -> HashSet<String> {
        self.projects
            .iter()
            .map(|entry| folder_key(&entry.project.path))
            .collect()
    }

    pub(super) fn open_scanner(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let existing = self.library_paths();
        let scanner = if let Some(existing_view) = self.scanner.clone() {
            existing_view
        } else {
            let core = self.core.clone();
            let view = cx.new(|cx| ScannerView::new(core, existing.clone(), window, cx));
            let sub = cx.subscribe(&view, |this, _, event, cx| match event {
                ScannerEvent::Imported(count) => {
                    this.scanner = None;
                    this._scanner_events = None;
                    if this.page == Page::Scan {
                        this.page = Page::Library;
                    }
                    this.notice = Some(format!(
                        "Imported {} into your library",
                        project_count(*count)
                    ));
                    this.refresh(cx);
                }
                ScannerEvent::Error(error) => {
                    if this.page == Page::Scan {
                        this.error = error.clone();
                        cx.notify();
                    }
                }
            });
            self.scanner = Some(view.clone());
            self._scanner_events = Some(sub);
            view
        };
        scanner.update(cx, |view, cx| view.open(paths, existing, window, cx));
    }
}

fn scan_row(
    index: usize,
    result: &ScanRow,
    exists: bool,
    busy: bool,
    cx: &mut Context<ScannerView>,
) -> Div {
    let item = &result.project;
    let mut metadata = item.tech_stack.clone();
    if item.is_git && !metadata.iter().any(|tag| tag == "Git") {
        metadata.push("Git".into());
    }
    if exists {
        metadata.push("In library".into());
    }
    let details = column()
        .flex_1()
        .min_w_0()
        .gap_1()
        .child(heading(item.name.clone()))
        .child(wrapped_path(&display_path(&item.path), cx))
        .when(!metadata.is_empty(), |details| {
            details.child(label(metadata.join(" · ")))
        });
    let disabled = exists || busy;
    let card = row()
        .gap_3()
        .child(
            Checkbox::new(("scan-select", index))
                .accessibility_label(format!("Select {}", item.name))
                .checked(result.selected && !exists)
                .disabled(disabled)
                .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                    if let Some(row) = this.rows.get_mut(index) {
                        row.selected = *checked;
                        cx.notify();
                    }
                })),
        )
        .child(details);
    let card = if let Some(suggestion) = item.suggestions.get(result.suggestion) {
        let choices: Vec<_> = item
            .suggestions
            .iter()
            .map(|item| item.label.clone())
            .collect();
        let selected = result.suggestion;
        let entity = cx.weak_entity();
        let key = result.key.clone();
        card.child(
            Button::new(("scan-suggestion", index))
                .small()
                .child(
                    label(suggestion.label.clone())
                        .text_color(rgb(SOFT))
                        .max_w(px(184.)),
                )
                .tooltip(suggestion.label.clone())
                .icon(Glyph::ChevronDown)
                .disabled(disabled || choices.len() < 2)
                .dropdown_menu(move |menu, _, _| {
                    choices
                        .iter()
                        .enumerate()
                        .fold(menu, |menu, (choice, name)| {
                            let entity = entity.clone();
                            let key = key.clone();
                            menu.item(
                                PopupMenuItem::new(name.clone())
                                    .checked(choice == selected)
                                    .on_click(move |_, _, cx| {
                                        let _ = entity.update(cx, |this, cx| {
                                            if let Some(row) = this.rows.get_mut(index)
                                                && row.key == key
                                                && choice < row.project.suggestions.len()
                                            {
                                                row.suggestion = choice;
                                                cx.notify();
                                            }
                                        });
                                    }),
                            )
                        })
                }),
        )
    } else {
        card.child(label("No command found"))
    };
    column()
        .border_t_1()
        .border_color(rgb(BORDER))
        .py_3()
        .child(card)
}

fn discover(source: Source, depth: usize) -> Result<(Vec<DiscoveredProject>, Vec<String>), String> {
    let paths = match source {
        Source::Folder(path) => {
            return commands::scan_workspace(path.to_string_lossy().into_owned(), Some(depth))
                .map(|items| (items, Vec::new()));
        }
        Source::Dropped(paths) => paths,
    };
    let mut items = Vec::new();
    let mut warnings = Vec::new();
    let mut seen = HashSet::new();
    for folder in paths {
        match discover_dropped_folder(&folder) {
            Ok(found) => items.extend(
                found
                    .into_iter()
                    .filter(|item| seen.insert(folder_key(&item.path))),
            ),
            Err(error) => warnings.push(format!(
                "{}: {error}",
                display_path(&folder.to_string_lossy())
            )),
        }
    }
    Ok((items, warnings))
}

fn discover_dropped_folder(folder: &Path) -> Result<Vec<DiscoveredProject>, String> {
    let canonical = folder.canonicalize().map_err(|error| error.to_string())?;
    let path = canonical.to_string_lossy().into_owned();
    let items = commands::scan_workspace(path.clone(), Some(1))?;
    if !items.is_empty() {
        return Ok(items);
    }
    Ok(vec![DiscoveredProject {
        name: folder.file_name().map_or_else(
            || "Project".into(),
            |name| name.to_string_lossy().into_owned(),
        ),
        suggestions: commands::detect_targets(path.clone())?,
        path,
        tech_stack: Vec::new(),
        category: String::new(),
        icon: String::new(),
        is_git: canonical.join(".git").exists(),
    }])
}

fn matches_filter(item: &DiscoveredProject, filter: &str) -> bool {
    filter.is_empty()
        || matches_folder(&item.path, filter)
        || format!(
            "{} {} {} {}",
            item.name,
            display_path(&item.path),
            item.tech_stack.join(" "),
            item.category,
        )
        .to_lowercase()
        .contains(filter)
}

fn project_count(count: usize) -> String {
    let noun = if count == 1 { "project" } else { "projects" };
    format!("{count} {noun}")
}

fn launch_profile(suggestion: &Suggestion, name: &str) -> LaunchProfile {
    LaunchProfile {
        id: uuid::Uuid::new_v4().to_string(),
        name: name.into(),
        command: suggestion.command.clone(),
        args: suggestion.args.clone(),
        terminal: suggestion.terminal,
        browser_url: suggestion.browser_url.clone(),
        ..Default::default()
    }
}

fn build_project(item: &DiscoveredProject, chosen: usize, group: &str) -> Project {
    let mut profiles = Vec::new();
    let chosen = if chosen < item.suggestions.len() {
        chosen
    } else {
        0
    };
    if let Some(primary) = item.suggestions.get(chosen) {
        let name = primary.label.split('·').nth(1).map(str::trim).unwrap_or("");
        profiles.push(launch_profile(
            primary,
            if name.is_empty() { "Launch" } else { name },
        ));
        for (index, suggestion) in item.suggestions.iter().enumerate() {
            if profiles.len() == 3 {
                break;
            }
            let name = suggestion
                .label
                .split('·')
                .nth(1)
                .unwrap_or(&suggestion.label)
                .trim();
            let name = if name.is_empty() { "Run" } else { name };
            if index != chosen
                && !profiles
                    .iter()
                    .any(|profile| profile.name.to_lowercase() == name.to_lowercase())
            {
                profiles.push(launch_profile(suggestion, name));
            }
        }
    } else {
        profiles.push(LaunchProfile {
            id: uuid::Uuid::new_v4().to_string(),
            name: "Launch".into(),
            command: if cfg!(windows) { "cmd.exe" } else { "sh" }.into(),
            terminal: true,
            ..Default::default()
        });
    }
    Project {
        name: item.name.clone(),
        path: item.path.clone(),
        default_profile_id: profiles[0].id.clone(),
        profiles,
        group: group.into(),
        category: item.category.clone(),
        icon: item.icon.clone(),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chosen_suggestion_leads_three_distinct_profiles() {
        let item = DiscoveredProject {
            name: "Workspace".into(),
            path: "workspace".into(),
            tech_stack: vec!["Node".into()],
            category: "Web".into(),
            icon: String::new(),
            is_git: true,
            suggestions: ["Dev", "Test", "DEV", "Build", "Check"]
                .into_iter()
                .map(|name| Suggestion {
                    label: format!("npm · {name}"),
                    command: "npm".into(),
                    args: format!("run {name}"),
                    terminal: false,
                    browser_url: String::new(),
                })
                .collect(),
        };
        let project = build_project(&item, 2, "Examples");
        let names: Vec<_> = project
            .profiles
            .iter()
            .map(|profile| profile.name.as_str())
            .collect();
        assert_eq!(names, ["DEV", "Test", "Build"]);
        assert_eq!(project.default_profile_id, project.profiles[0].id);
        assert_eq!(project.profiles[0].args, "run DEV");
        assert_eq!(project.group, "Examples");
        assert_eq!(project.category, "Web");
    }

    #[test]
    fn repeated_dropped_folder_produces_one_manual_project() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().to_owned();
        let (items, warnings) = discover(Source::Dropped(vec![path.clone(), path]), 3).unwrap();
        assert!(warnings.is_empty());
        assert_eq!(items.len(), 1);
        assert!(items[0].suggestions.is_empty());
        let project = build_project(&items[0], 0, "");
        assert_eq!(project.profiles.len(), 1);
        assert!(project.profiles[0].terminal);
        assert_eq!(project.default_profile_id, project.profiles[0].id);
    }
}
