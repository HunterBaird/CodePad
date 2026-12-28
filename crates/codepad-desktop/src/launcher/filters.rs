use super::*;
use codepad_core::ProjectSort;
use std::{
    cmp::Reverse,
    collections::HashMap,
    time::{Duration, Instant},
};

const GIT_CONCURRENCY: usize = 3;
const GIT_CACHE_TTL: Duration = Duration::from_secs(30);

#[derive(Default, PartialEq, Eq, Clone, Copy)]
pub(super) enum Filter {
    #[default]
    All,
    Running,
    Attention,
    Dirty,
    Updates,
}

#[derive(Default)]
pub(super) struct Filters {
    pub open: bool,
    pub favorites: bool,
    pub group: Option<String>,
    pub category: Option<String>,
    pub kind: Filter,
    pub git: HashMap<String, Result<GitInfo, String>>,
    targets: HashMap<String, String>,
    pub(super) checked_at: HashMap<String, Instant>,
    pub checking: bool,
    generation: u64,
}

impl Filters {
    pub(super) fn has_active(&self) -> bool {
        self.favorites
            || self.group.is_some()
            || self.category.is_some()
            || self.kind != Filter::All
    }

    pub(super) fn clear_all(&mut self) {
        self.favorites = false;
        self.group = None;
        self.category = None;
        self.kind = Filter::All;
    }

    pub(super) fn matches_scope(&self, project: &Project) -> bool {
        (!self.favorites || project.favorite)
            && self
                .group
                .as_deref()
                .is_none_or(|name| project.group == name)
            && self
                .category
                .as_deref()
                .is_none_or(|name| project.category == name)
    }

    pub(super) fn prune(&mut self, projects: &[LibraryProject]) {
        if let Some(group) = &self.group
            && !projects.iter().any(|item| &item.project.group == group)
        {
            self.group = None;
        }
        if let Some(category) = &self.category
            && !projects
                .iter()
                .any(|item| &item.project.category == category)
        {
            self.category = None;
        }
    }

    pub(super) fn header_title(&self) -> String {
        let count = usize::from(self.favorites)
            + usize::from(self.group.is_some())
            + usize::from(self.category.is_some())
            + usize::from(self.kind == Filter::Running);
        if count == 1 && matches!(self.kind, Filter::All | Filter::Running) {
            if self.favorites {
                return "Favorites".into();
            }
            if self.kind == Filter::Running {
                return "Running".into();
            }
            if let Some(group) = &self.group {
                return group.clone();
            }
            if let Some(category) = &self.category {
                return category.clone();
            }
        }
        "Projects".into()
    }
}

impl Launcher {
    pub(super) fn refresh_git(&mut self, remote: bool, force: bool, cx: &mut Context<Self>) {
        let targets: HashMap<_, _> = self
            .projects
            .iter()
            .filter(|entry| tools::project_tools_available(entry))
            .map(|entry| (entry.project.id.clone(), entry.project.path.clone()))
            .collect();
        if self.filters.checking && targets == self.filters.targets {
            return;
        }
        let prev_targets = &self.filters.targets;
        self.filters
            .git
            .retain(|id, _| targets.contains_key(id) && targets.get(id) == prev_targets.get(id));
        self.filters
            .checked_at
            .retain(|id, _| targets.contains_key(id) && targets.get(id) == prev_targets.get(id));
        self.filters.targets = targets;
        let mut ids: Vec<_> = self
            .filters
            .targets
            .keys()
            .filter(|id| {
                remote
                    || force
                    || self
                        .filters
                        .checked_at
                        .get(*id)
                        .is_none_or(|stamp| stamp.elapsed() >= GIT_CACHE_TTL)
            })
            .cloned()
            .collect();
        if ids.is_empty() && !remote {
            return;
        }
        ids.sort_by_key(|id| Some(id) != self.selected.as_ref());
        self.filters.generation += 1;
        let generation = self.filters.generation;
        self.filters.checking = remote;
        let core = self.core.clone();
        let (tx, rx) = async_channel::unbounded();
        for id in &ids {
            let _ = tx.try_send(id.clone());
        }
        tx.close();
        let workers = GIT_CONCURRENCY.min(ids.len());
        let (done_tx, done_rx) = async_channel::unbounded();
        for _ in 0..workers {
            let rx = rx.clone();
            let done_tx = done_tx.clone();
            let app = core.clone();
            cx.background_spawn(async move {
                while let Ok(id) = rx.recv().await {
                    let result = commands::git_status(&app, id.clone(), remote);
                    if done_tx.send((id, result)).await.is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        drop(done_tx);
        cx.spawn(async move |view, cx| {
            let mut checked = 0;
            let mut errors = 0;
            while let Ok((id, result)) = done_rx.recv().await {
                if view
                    .update(cx, |this, cx| {
                        if this.filters.generation != generation {
                            return false;
                        }
                        if let Ok(info) = &result {
                            if info.remote.is_some() {
                                checked += 1;
                            }
                            if info.error.is_some() {
                                errors += 1;
                            }
                        } else {
                            errors += 1;
                        }
                        this.filters.git.insert(id.clone(), result);
                        this.filters.checked_at.insert(id, Instant::now());
                        cx.notify();
                        true
                    })
                    .ok()
                    != Some(true)
                {
                    return;
                }
            }
            let _ = view.update(cx, |this, cx| {
                if this.filters.generation != generation {
                    return;
                }
                this.filters.checking = false;
                if remote {
                    let behind = this
                        .filters
                        .git
                        .values()
                        .filter_map(|result| result.as_ref().ok())
                        .filter(|info| info.behind.unwrap_or_default() > 0)
                        .count();
                    this.notice = Some(format!(
                        "{checked} remotes checked  ·  {behind} behind  ·  {errors} errors"
                    ));
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn project_git(&self, id: &str) -> Option<&GitInfo> {
        self.filters.git.get(id).and_then(|info| info.as_ref().ok())
    }
    pub(super) fn latest_failure(&self, id: &str) -> Option<&SessionInfo> {
        self.sessions
            .iter()
            .filter(|session| session.project_id == id)
            .max_by_key(|session| session.started_at)
            .filter(|session| session.status == SessionStatus::Failed)
    }

    pub(super) fn matches_search(&self, item: &LibraryProject, query: &str) -> bool {
        let project = &item.project;
        let git = self.project_git(&project.id);
        matches_project(project, query)
            || git
                .and_then(|info| info.branch.as_ref())
                .is_some_and(|branch| branch.to_lowercase().contains(query))
    }

    pub(super) fn matches_filter(&self, item: &LibraryProject, kind: Filter) -> bool {
        let project = &item.project;
        let git = self.project_git(&project.id);
        match kind {
            Filter::All => true,
            Filter::Running => self.active(&project.id).is_some(),
            Filter::Attention => {
                blocked(item).is_some() || self.latest_failure(&project.id).is_some()
            }
            Filter::Dirty => git.and_then(|info| info.changed_files).unwrap_or_default() > 0,
            Filter::Updates => git.and_then(|info| info.behind).unwrap_or_default() > 0,
        }
    }
    pub(super) fn sort_projects(&self, entries: &mut [&LibraryProject]) {
        let sort = self.preferences.sort;
        let by_time = matches!(sort, ProjectSort::Recent | ProjectSort::Active);
        entries.sort_by_cached_key(|entry| {
            let project = &entry.project;
            (
                sort == ProjectSort::Active && self.active(&project.id).is_none(),
                Reverse(by_time.then_some(project.last_launched)),
                sort == ProjectSort::Default && !project.favorite,
                project.name.to_lowercase(),
            )
        });
    }
    pub(super) fn workspace_summary(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let query = self.search.read(cx).value().trim().to_lowercase();
        let projects: Vec<_> = self
            .projects
            .iter()
            .filter(|entry| {
                self.matches_search(entry, &query) && self.filters.matches_scope(&entry.project)
            })
            .collect();
        let total = projects.len();
        let shown = projects
            .iter()
            .filter(|entry| self.matches_filter(entry, self.filters.kind))
            .count();
        let summary = if self.refreshing {
            "Refreshing…".to_owned()
        } else if self.filters.checking {
            "Checking remotes…".to_owned()
        } else if shown == self.projects.len() {
            format!(
                "{total} {}",
                if total == 1 { "project" } else { "projects" }
            )
        } else {
            format!("{shown} of {} projects", self.projects.len())
        };
        let mut strip = row()
            .flex_shrink_0()
            .h(px(35.))
            .px_4()
            .gap_1()
            .border_t_1()
            .border_color(rgb(BORDER))
            .child(label(summary).min_w_0().flex_1());
        for (kind, id, title, icon) in [
            (
                Filter::Running,
                "summary-running",
                "running",
                Glyph::CirclePlay,
            ),
            (Filter::Dirty, "summary-dirty", "changed", Glyph::GitBranch),
            (
                Filter::Updates,
                "summary-updates",
                "behind",
                Glyph::ArrowDownToLine,
            ),
            (
                Filter::Attention,
                "summary-attention",
                "need attention",
                Glyph::CircleAlert,
            ),
        ] {
            let count = projects
                .iter()
                .filter(|entry| self.matches_filter(entry, kind))
                .count();
            let active = self.filters.kind == kind;
            if count == 0 && !active {
                continue;
            }
            let color = if active {
                BLUE
            } else if kind == Filter::Attention {
                AMBER
            } else if kind == Filter::Running {
                GREEN
            } else {
                MUTED
            };
            let title = if kind == Filter::Attention && count == 1 {
                "needs attention"
            } else {
                title
            };
            strip = strip.child(
                Button::new(id)
                    .ghost()
                    .small()
                    .px_2()
                    .when(active, |button| button.bg(rgb(SELECTED)))
                    .tooltip(if active {
                        "Remove filter".to_owned()
                    } else {
                        format!("Filter projects · {count} {title}")
                    })
                    .child(
                        row().gap_1().child(glyph(icon, 13., color)).child(
                            label(if width < 650. {
                                count.to_string()
                            } else {
                                format!("{count} {title}")
                            })
                            .text_color(rgb(color)),
                        ),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.filters.kind = if active { Filter::All } else { kind };
                        cx.notify();
                    })),
            );
        }
        strip
    }

    pub(super) fn active_filter_chips(&self, cx: &mut Context<Self>) -> Option<Div> {
        if !self.filters.has_active() {
            return None;
        }
        let mut bar = row().gap_1().flex_wrap().pt_1();
        if self.filters.favorites {
            bar = bar.child(
                Button::new("chip-favorites")
                    .small()
                    .ghost()
                    .bg(rgb(SELECTED))
                    .text_color(rgb(BLUE))
                    .icon(Glyph::StarFill)
                    .label("Favorites ×")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.filters.favorites = false;
                        cx.notify();
                    })),
            );
        }
        if let Some(group) = &self.filters.group {
            bar = bar.child(
                Button::new("chip-group")
                    .small()
                    .ghost()
                    .bg(rgb(SELECTED))
                    .text_color(rgb(BLUE))
                    .icon(Glyph::Folder)
                    .label(format!("{group} ×"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.filters.group = None;
                        cx.notify();
                    })),
            );
        }
        if let Some(category) = &self.filters.category {
            bar = bar.child(
                Button::new("chip-category")
                    .small()
                    .ghost()
                    .bg(rgb(SELECTED))
                    .text_color(rgb(BLUE))
                    .icon(Glyph::Tag)
                    .label(format!("{category} ×"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.filters.category = None;
                        cx.notify();
                    })),
            );
        }
        if self.filters.kind != Filter::All {
            let status_name = match self.filters.kind {
                Filter::Running => "Running",
                Filter::Attention => "Needs attention",
                Filter::Dirty => "Git changes",
                Filter::Updates => "Behind remote",
                Filter::All => "",
            };
            bar = bar.child(
                Button::new("chip-status")
                    .small()
                    .ghost()
                    .bg(rgb(SELECTED))
                    .text_color(rgb(BLUE))
                    .label(format!("{status_name} ×"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.filters.kind = Filter::All;
                        cx.notify();
                    })),
            );
        }
        let active_count = usize::from(self.filters.favorites)
            + usize::from(self.filters.group.is_some())
            + usize::from(self.filters.category.is_some())
            + usize::from(self.filters.kind != Filter::All);
        if active_count > 1 {
            bar = bar.child(
                Button::new("chip-clear-all")
                    .small()
                    .ghost()
                    .label("Clear filters")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.filters.clear_all();
                        cx.notify();
                    })),
            );
        }
        Some(bar)
    }

    pub(super) fn filter_bar(&self, cx: &mut Context<Self>) -> Div {
        let mut choices = row().gap_2().flex_wrap().child(
            Button::new("filter-favorites")
                .small()
                .ghost()
                .icon(if self.filters.favorites {
                    Glyph::StarFill
                } else {
                    Glyph::Star
                })
                .label("Favorites")
                .when(self.filters.favorites, |btn| {
                    btn.bg(rgb(SELECTED)).text_color(rgb(BLUE))
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.filters.favorites = !this.filters.favorites;
                    cx.notify();
                })),
        );
        for (kind, name) in [
            (Filter::All, "All"),
            (Filter::Running, "Running"),
            (Filter::Attention, "Needs attention"),
            (Filter::Dirty, "Git changes"),
            (Filter::Updates, "Behind remote"),
        ] {
            choices = choices.child(
                Button::new(name)
                    .small()
                    .ghost()
                    .label(name)
                    .when(self.filters.kind == kind, |btn| {
                        btn.bg(rgb(SELECTED)).text_color(rgb(BLUE))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.filters.kind = kind;
                        cx.notify();
                    })),
            );
        }
        let mut order = row().gap_2().flex_wrap().child(label("Sort by"));
        for (sort, name, tooltip) in [
            (
                ProjectSort::Default,
                "Default",
                "Favorites first, then by name",
            ),
            (
                ProjectSort::Name,
                "Name",
                "Alphabetical, ignoring favorites",
            ),
            (
                ProjectSort::Recent,
                "Recent",
                "Most recently launched first",
            ),
            (
                ProjectSort::Active,
                "Active first",
                "Running projects, then most recent",
            ),
        ] {
            order = order.child(
                Button::new(SharedString::from(format!("sort-{name}")))
                    .small()
                    .ghost()
                    .label(name)
                    .tooltip(tooltip)
                    .when(self.preferences.sort == sort, |btn| {
                        btn.bg(rgb(SELECTED)).text_color(rgb(BLUE))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.preferences.sort = sort;
                        this.remember();
                        cx.notify();
                    })),
            );
        }
        column().pt_2().gap_2().child(choices).child(
            order.child(div().flex_1()).child(
                Button::new("check-remotes")
                    .small()
                    .ghost()
                    .icon(Glyph::GitBranch)
                    .label(if self.filters.checking {
                        "Checking…"
                    } else {
                        "Check all Git updates"
                    })
                    .tooltip("Fetch and compare master/main without pulling")
                    .disabled(self.filters.checking || self.refreshing || self.busy.modal)
                    .on_click(cx.listener(|this, _, _, cx| this.refresh_git(true, true, cx))),
            ),
        )
    }
}
