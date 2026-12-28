use super::*;
use gpui_kit::{
    ClickEvent, ClipboardItem, MouseButton,
    component::menu::{DropdownMenu, PopupMenuItem},
};
use std::collections::BTreeMap;

type ProjectAction = fn(&mut Launcher, String, &mut Window, &mut Context<Launcher>);

const ROW_HORIZONTAL_PADDING: f32 = 16.;
const ROW_GAP: f32 = 8.;
const ICON_BUTTON_WIDTH: f32 = 24.;
const CATEGORY_WIDTH: f32 = 72.;
const TOOL_SHORTCUT_WIDTH: f32 = 24.;
const TITLE_BADGE_GAP: f32 = 12.;
const GRID_CARD_PADDING: f32 = 26.;
const MONO_CHAR_WIDTH: f32 = 7.3;

pub(super) struct RowLayout {
    pub(super) narrow: bool,
    pub(super) show_category: bool,
    pub(super) show_tool_shortcut: bool,
    pub(super) show_state: bool,
    pub(super) state_width: f32,
    pub(super) action_width: f32,
    pub(super) row_height: f32,
    pub(super) path_columns: usize,
}

fn controls_area() -> Div {
    row().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

impl RowLayout {
    pub(super) fn compute(width: f32, list: bool, dense: bool) -> Self {
        let narrow = list && width < 510.;
        let show_category = list && width >= 830.;
        let show_tool_shortcut = list && width >= 690.;
        let show_state = list && width >= 550.;
        let state_width = (width * 0.21).clamp(150., 250.);
        let action_width = if narrow {
            80.
        } else if show_tool_shortcut {
            148.
        } else {
            112.
        };
        let badge_width = if dense { 28. } else { 36. };
        let path_width = if list {
            let mut fixed = ROW_HORIZONTAL_PADDING
                + 2. * ICON_BUTTON_WIDTH
                + 4. * ROW_GAP
                + action_width
                + badge_width
                + TITLE_BADGE_GAP;
            if show_state {
                fixed += state_width + ROW_GAP;
            }
            if show_category {
                fixed += CATEGORY_WIDTH + ROW_GAP;
            }
            if show_tool_shortcut {
                fixed += TOOL_SHORTCUT_WIDTH + ROW_GAP;
            }
            (width - fixed).max(0.)
        } else {
            (width - GRID_CARD_PADDING).max(0.)
        };
        Self {
            narrow,
            show_category,
            show_tool_shortcut,
            show_state,
            state_width,
            action_width,
            row_height: if dense { 44. } else { 64. },
            path_columns: (path_width / MONO_CHAR_WIDTH).floor() as usize,
        }
    }
}

fn by_name<T, K: Ord>(items: BTreeMap<&str, T>, key: impl Fn(&str) -> K) -> Vec<(&str, T)> {
    let mut items: Vec<_> = items.into_iter().collect();
    items.sort_by_cached_key(|(name, _)| key(name));
    items
}

struct SidebarEntry {
    id: SharedString,
    title: String,
    active: bool,
    compact_height: bool,
    icon: Glyph,
    icon_size: f32,
    count: Option<usize>,
    small: bool,
}

impl Launcher {
    fn sidebar_item(
        &self,
        entry: SidebarEntry,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Button {
        let active = entry.active;
        let tint = if active { BLUE } else { MUTED };
        let content = row()
            .gap_3()
            .w_full()
            .min_w_0()
            .when(entry.small, |item| item.justify_center())
            .child(glyph(entry.icon, entry.icon_size, tint))
            .when(!entry.small, |item| {
                item.child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .when(active, |label| label.font_weight(FontWeight::SEMIBOLD))
                        .child(entry.title.clone()),
                )
                .when_some(entry.count, |item, count| {
                    item.child(label(count.to_string()).text_color(rgb(if active {
                        BLUE
                    } else {
                        MUTED
                    })))
                })
            });
        Button::new(entry.id)
            .disabled(self.busy.modal)
            .ghost()
            .w_full()
            .h(px(if entry.compact_height { 28. } else { 32. }))
            .px(px(10.))
            .when(entry.small, |btn| btn.tooltip(entry.title))
            .when(active, |btn| btn.bg(rgb(HOVER)))
            .text_color(rgb(if active { TEXT } else { SOFT }))
            .child(content)
            .on_click(cx.listener(move |this, _, window, cx| on_click(this, window, cx)))
    }

    fn nav(
        &self,
        page: Page,
        id: SharedString,
        icon: Glyph,
        count: Option<usize>,
        small: bool,
        cx: &mut Context<Self>,
    ) -> Button {
        let active = self.page == page && (page != Page::Library || !self.filters.has_active());
        let title = if page == Page::Library {
            "All projects".to_owned()
        } else {
            page.title().to_owned()
        };
        self.sidebar_item(
            SidebarEntry {
                id,
                title,
                active,
                compact_height: false,
                icon,
                icon_size: 16.,
                count,
                small,
            },
            move |this, window, cx| this.change_page(page.clone(), window, cx),
            cx,
        )
    }

    fn toggle_library_filter(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        apply: impl FnOnce(&mut filters::Filters, bool),
    ) {
        if self.busy.modal {
            return;
        }
        let already_library = self.page == Page::Library;
        if !already_library {
            self.reset_page(Page::Library, window, cx);
        }
        apply(&mut self.filters, already_library);
        cx.notify();
    }
    fn live_dock(&self, small: bool, cx: &mut Context<Self>) -> Option<Div> {
        let live = self
            .sessions
            .iter()
            .filter(|session| session.status.is_active())
            .count();
        if live == 0 {
            return None;
        }
        let stoppable = self
            .sessions
            .iter()
            .any(|session| session.can_stop && session.status.is_active());
        let summary = format!("{live} active");
        let stop = Button::new("sidebar-stop-all")
            .small()
            .danger()
            .icon(Glyph::CircleStop)
            .when(!small, |button| button.label("Stop all"))
            .tooltip(if small {
                format!("Stop all · {summary}")
            } else {
                "Stop all active sessions".into()
            })
            .disabled(self.busy.modal || !stoppable)
            .on_click(cx.listener(|this, _, window, cx| this.stop_all(window, cx)));
        Some(if small {
            column()
                .items_center()
                .gap_1()
                .pb_2()
                .child(dot(GREEN))
                .child(stop)
        } else {
            row()
                .gap_2()
                .px_2()
                .pb_2()
                .child(dot(GREEN))
                .child(label(summary).text_color(rgb(GREEN)).flex_1())
                .child(stop)
        })
    }

    pub(super) fn sidebar(&self, small: bool, cx: &mut Context<Self>) -> Div {
        let mut categories = BTreeMap::new();
        let mut groups = BTreeMap::new();
        for entry in &self.projects {
            if !entry.project.group.is_empty() {
                *groups.entry(entry.project.group.as_str()).or_insert(0) += 1;
            }
            if !entry.project.category.is_empty() {
                *categories
                    .entry(entry.project.category.as_str())
                    .or_insert(0) += 1;
            }
        }
        let brand = row()
            .h(px(60.))
            .flex_shrink_0()
            .gap_2()
            .px_2()
            .when(small, |brand| brand.justify_center())
            .child(glyph(Glyph::CodeXml, 23., BLUE))
            .when(!small, |brand| {
                brand.child(heading("CodePad").text_size(px(17.)))
            });
        let quick = Button::new("quick")
            .ghost()
            .w_full()
            .h(px(32.))
            .tooltip("Quick launch")
            .when(!small, |button| {
                button.border_1().border_color(rgb(BORDER)).bg(rgb(BG))
            })
            .child(
                row()
                    .gap_2()
                    .w_full()
                    .when(small, |row| row.justify_center())
                    .child(glyph(Glyph::Search, 15., MUTED))
                    .when(!small, |row| {
                        row.child(label("Quick launch").text_color(rgb(SOFT)).flex_1())
                            .child(keycap(if cfg!(target_os = "macos") {
                                "⌘ K"
                            } else {
                                "Ctrl K"
                            }))
                    }),
            )
            .on_click(cx.listener(|this, _, window, cx| this.open_quick(window, cx)));
        let running = self
            .projects
            .iter()
            .filter(|item| self.active(&item.project.id).is_some())
            .count();
        let favorites = self.projects.iter().filter(|p| p.project.favorite).count();
        let fav_active = self.page == Page::Library && self.filters.favorites;
        let run_active =
            self.page == Page::Library && self.filters.kind == filters::Filter::Running;
        let mut links = column()
            .gap(px(2.))
            .pt_4()
            .child(self.nav(
                Page::Library,
                "Library".into(),
                Glyph::Folders,
                Some(self.projects.len()),
                small,
                cx,
            ))
            .child(self.sidebar_item(
                SidebarEntry {
                    id: "Favorites".into(),
                    title: "Favorites".into(),
                    active: fav_active,
                    compact_height: false,
                    icon: Glyph::Star,
                    icon_size: 16.,
                    count: Some(favorites),
                    small,
                },
                |this, window, cx| {
                    this.toggle_library_filter(window, cx, |filters, same_page| {
                        filters.favorites = if same_page { !filters.favorites } else { true };
                    });
                },
                cx,
            ))
            .child(self.sidebar_item(
                SidebarEntry {
                    id: "Running".into(),
                    title: "Running".into(),
                    active: run_active,
                    compact_height: false,
                    icon: Glyph::CirclePlay,
                    icon_size: 16.,
                    count: (running > 0).then_some(running),
                    small,
                },
                |this, window, cx| {
                    this.toggle_library_filter(window, cx, |filters, same_page| {
                        filters.kind = if same_page && filters.kind == filters::Filter::Running {
                            filters::Filter::All
                        } else {
                            filters::Filter::Running
                        };
                    });
                },
                cx,
            ));
        for (page, id, icon) in [
            (Page::Activity, "Activity", Glyph::Activity),
            (Page::Sets, "Sets", Glyph::Layers),
        ] {
            links = links.child(self.nav(page, id.into(), icon, None, small, cx));
        }
        if !small {
            for (is_group, title, items) in
                [(true, "Groups", groups), (false, "Categories", categories)].map(
                    |(is_group, title, items)| {
                        (is_group, title, by_name(items, |name| name.to_lowercase()))
                    },
                )
            {
                if items.is_empty() {
                    continue;
                }
                links = links.child(caption(title).text_size(px(12.)).mt_3().mb_1().px_2());
                for (name, count) in items {
                    let name_owned = name.to_owned();
                    let active = self.page == Page::Library
                        && if is_group {
                            self.filters.group.as_deref() == Some(name)
                        } else {
                            self.filters.category.as_deref() == Some(name)
                        };
                    let (prefix, icon) = if is_group {
                        ("group", Glyph::Folder)
                    } else {
                        ("category", Glyph::Tag)
                    };
                    links = links.child(self.sidebar_item(
                        SidebarEntry {
                            id: format!("{prefix}-{name}").into(),
                            title: name_owned.clone(),
                            active,
                            compact_height: true,
                            icon,
                            icon_size: 14.,
                            count: Some(count),
                            small: false,
                        },
                        move |this, window, cx| {
                            let target = name_owned.clone();
                            this.toggle_library_filter(window, cx, move |filters, same_page| {
                                let slot = if is_group {
                                    &mut filters.group
                                } else {
                                    &mut filters.category
                                };
                                if same_page && slot.as_deref() == Some(target.as_str()) {
                                    *slot = None;
                                } else {
                                    *slot = Some(target);
                                }
                            });
                        },
                        cx,
                    ));
                }
            }
        }
        let mut utilities = column()
            .gap(px(2.))
            .flex_shrink_0()
            .pt_2()
            .pb_2()
            .border_t_1()
            .border_color(rgb(BORDER))
            .children(self.live_dock(small, cx));
        for (page, id, icon) in [
            (Page::Scan, "Scan", Glyph::FolderSearch),
            (Page::Tools, "Tools", Glyph::Wrench),
            (Page::Settings, "Settings", Glyph::Settings),
        ] {
            utilities = utilities.child(self.nav(page, id.into(), icon, None, small, cx));
        }
        column()
            .h_full()
            .flex_shrink_0()
            .w(px(if small { 68. } else { 208. }))
            .bg(rgb(RAIL))
            .border_r_1()
            .border_color(rgb(BORDER))
            .px_3()
            .child(brand)
            .child(quick)
            .child(
                div()
                    .overflow_y_scrollbar()
                    .id("categories")
                    .flex_1()
                    .min_h_0()
                    .child(links.pb_3()),
            )
            .child(utilities)
    }

    pub(super) fn header(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let narrow = width < 650.;
        let activity = self.page == Page::Activity;
        let title = heading(if activity {
            self.page.title().to_string()
        } else {
            self.filters.header_title()
        })
        .text_size(px(19.))
        .min_w_0()
        .flex_1();
        let search = div()
            .min_w_0()
            .when(narrow, |field| field.flex_1())
            .when(!narrow, |field| {
                field.w(px((width * 0.32).clamp(180., 360.)))
            })
            .child(
                Input::new(&self.search)
                    .id("search")
                    .aria_label("Search CodePad")
                    .prefix(glyph(Glyph::Search, 15., MUTED))
                    .cleanable(true),
            );
        let mut line = row().gap_2().child(title);
        let mut controls = row().gap_1().child(search);
        if !activity {
            controls = controls
                .child(
                    Button::new("filters")
                        .ghost()
                        .icon(Glyph::SlidersHorizontal)
                        .tooltip("Filter and sort")
                        .when(
                            self.filters.open
                                || self.filters.has_active()
                                || self.preferences.sort != codepad_core::ProjectSort::Default,
                            |button| button.bg(rgb(SELECTED)).text_color(rgb(BLUE)),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.filters.open = !this.filters.open;
                            cx.notify();
                        })),
                )
                .child(self.view_selector(cx));
        }
        let mut header = column()
            .flex_shrink_0()
            .gap_2()
            .px(px(if narrow { 16. } else { 24. }))
            .py(px(14.))
            .border_b_1()
            .border_color(rgb(BORDER));
        let mut actions = row().gap_1();
        if activity {
            actions = actions.child(self.activity_actions(cx));
        } else {
            actions = actions
                .child(
                    Button::new("refresh")
                        .ghost()
                        .icon(Glyph::RefreshCw)
                        .disabled(self.busy.modal || self.refreshing)
                        .tooltip("Refresh library")
                        .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                )
                .child(
                    Button::new("add-project")
                        .primary()
                        .icon(Glyph::Plus)
                        .when(width >= 450., |button| button.label("Add project"))
                        .tooltip("Add project")
                        .disabled(self.busy.modal || self.refreshing)
                        .on_click(cx.listener(|this, _, window, cx| this.edit(None, window, cx))),
                );
        }
        if narrow {
            header = header.child(line.child(actions)).child(controls);
        } else {
            line = line
                .child(controls)
                .child(div().h(px(18.)).w(px(1.)).bg(rgb(BORDER)));
            header = header.child(line.child(actions));
        }
        header
            .when(activity, |header| header.child(self.activity_bar(cx)))
            .when(!activity, |header| {
                header.when_some(self.active_filter_chips(cx), |header, chips| {
                    header.child(chips)
                })
            })
            .when(!activity && self.filters.open, |header| {
                header.child(self.filter_bar(cx))
            })
    }

    fn view_selector(&self, cx: &mut Context<Self>) -> Div {
        row().gap(px(1.)).children(
            [
                (true, "List", Glyph::List),
                (false, "Grid", Glyph::LayoutGrid),
            ]
            .map(|(compact, name, icon)| {
                Button::new(name)
                    .ghost()
                    .small()
                    .tooltip(name)
                    .icon(glyph(
                        icon,
                        16.,
                        if self.preferences.list == compact {
                            BLUE
                        } else {
                            MUTED
                        },
                    ))
                    .when(self.preferences.list == compact, |btn| {
                        btn.bg(rgb(SELECTED))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.preferences.list = compact;
                        this.remember();
                        cx.notify();
                    }))
            }),
        )
    }
    fn empty_library(&self, cx: &mut Context<Self>) -> Div {
        let mut start = column()
            .w_full()
            .max_w(px(460.))
            .gap_1()
            .child(heading("No projects yet").text_size(px(22.)))
            .child(label("Drop a folder here, or:").mb_4());
        for (id, icon, title) in [
            ("empty-add", Glyph::FolderOpen, "Choose a folder"),
            ("empty-scan", Glyph::FolderSearch, "Scan a workspace"),
            ("empty-import", Glyph::Download, "Import a library"),
        ] {
            start = start.child(
                div().border_t_1().border_color(rgb(BORDER)).pt_1().child(
                    Button::new(id)
                        .ghost()
                        .w_full()
                        .h(px(48.))
                        .disabled(self.busy.modal)
                        .child(
                            row()
                                .w_full()
                                .gap_3()
                                .child(glyph(icon, 19., SOFT))
                                .child(heading(title).flex_1().min_w_0().text_size(px(14.)))
                                .child(glyph(Glyph::ChevronRight, 15., MUTED)),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| match id {
                            "empty-add" => this.choose_folder(window, cx),
                            "empty-scan" => this.change_page(Page::Scan, window, cx),
                            _ => this.backup_dialog(false, window, cx),
                        })),
                ),
            );
        }
        row().justify_center().pt(px(60.)).child(start)
    }

    pub(super) fn results(&self, width: f32, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let query = self.search.read(cx).value().trim().to_lowercase();
        let narrow = width < 550.;
        let mut results = column()
            .when(
                self.page != Page::Activity && !self.preferences.list,
                |items| items.gap_3().pt_4(),
            )
            .px(px(if narrow { 12. } else { 22. }))
            .pb_5();
        let mut empty = true;
        if self.page == Page::Activity {
            for session in &self.sessions {
                if !self
                    .activity
                    .filter
                    .matches(session, self.activity.focused.as_deref())
                {
                    continue;
                }
                if !self.matches_session(session, &query) {
                    continue;
                }
                empty = false;
                results = results.child(self.session_card(session, &query, cx));
            }
        } else {
            let mut entries: Vec<_> = self
                .projects
                .iter()
                .filter(|item| {
                    self.matches_search(item, &query)
                        && self.filters.matches_scope(&item.project)
                        && self.matches_filter(item, self.filters.kind)
                })
                .collect();
            self.sort_projects(&mut entries);
            empty = entries.is_empty();
            let compact = self.preferences.list;
            let columns = if compact {
                1
            } else {
                (((width - 36.) / 282.).floor() as u16).clamp(1, 5)
            };
            let gap = if self.preferences.dense { 8. } else { 12. };
            let item_width =
                (width - if narrow { 24. } else { 44. } - gap * f32::from(columns - 1))
                    / f32::from(columns);
            let mut groups = BTreeMap::new();
            for entry in entries {
                groups
                    .entry(entry.project.group.as_str())
                    .or_insert_with(Vec::new)
                    .push(entry);
            }
            let grouped =
                groups.keys().any(|name| !name.is_empty()) && self.filters.group.is_none();
            let groups = by_name(groups, |name| (name.is_empty(), name.to_lowercase()));
            for (group, entries) in groups {
                let filtering = !query.is_empty() || self.filters.has_active();
                let folded =
                    grouped && !filtering && self.preferences.collapsed_groups.contains(group);
                if grouped {
                    let name = group.to_string();
                    let title = if group.is_empty() { "Ungrouped" } else { group };
                    results = results.child(
                        row()
                            .gap_2()
                            .when(compact, |group| group.mt_3().mb_1())
                            .child(
                                Button::new(SharedString::from(format!("collapse-{group}")))
                                    .small()
                                    .ghost()
                                    .icon(if folded {
                                        Glyph::ChevronRight
                                    } else {
                                        Glyph::ChevronDown
                                    })
                                    .child(
                                        caption(title.to_string())
                                            .max_w(px((width - 160.).max(120.)))
                                            .text_size(px(13.))
                                            .text_color(rgb(SOFT)),
                                    )
                                    .child(count_label(entries.len()))
                                    .disabled(filtering)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if !this.preferences.collapsed_groups.remove(&name) {
                                            this.preferences.collapsed_groups.insert(name.clone());
                                        }
                                        this.remember();
                                        cx.notify();
                                    })),
                            )
                            .child(div().flex_1().h(px(1.)).bg(rgb(BORDER))),
                    );
                }
                if !folded {
                    let items = if compact {
                        column()
                    } else {
                        div()
                            .grid()
                            .grid_cols(columns)
                            .when(self.preferences.dense, |grid| grid.gap_2())
                            .when(!self.preferences.dense, |grid| grid.gap_3())
                    };
                    results = results.child(
                        items.children(
                            entries
                                .into_iter()
                                .map(|entry| self.project_item(entry, item_width, cx)),
                        ),
                    );
                }
            }
        }
        if empty
            && self.projects.is_empty()
            && self.page == Page::Library
            && !self.refreshing
            && query.is_empty()
            && !self.filters.has_active()
            && self.error.is_none()
        {
            results = results.child(self.empty_library(cx));
        } else if empty {
            let (icon, title) = if self.refreshing {
                (Glyph::RefreshCw, "Loading…")
            } else if self.page == Page::Library
                && query.is_empty()
                && self.filters.favorites
                && self.filters.group.is_none()
                && self.filters.category.is_none()
                && self.filters.kind == filters::Filter::All
            {
                (Glyph::Star, "No favorites yet")
            } else if self.page == Page::Library
                && query.is_empty()
                && !self.filters.favorites
                && self.filters.group.is_none()
                && self.filters.category.is_none()
                && self.filters.kind == filters::Filter::Running
            {
                (Glyph::CirclePlay, "Nothing running")
            } else if !query.is_empty()
                || self.filters.has_active()
                || (self.page == Page::Activity
                    && self.activity.filter != activity::HistoryFilter::All)
            {
                (Glyph::Search, "No matches")
            } else if self.page == Page::Activity {
                (Glyph::Clock, "No sessions yet")
            } else {
                (Glyph::Folder, "No projects")
            };
            results = results.child(
                column()
                    .pt(px(36.))
                    .items_center()
                    .gap_3()
                    .child(row().justify_center().child(glyph(icon, 26., MUTED)))
                    .child(heading(title).text_size(px(18.)))
                    .when(
                        !query.is_empty()
                            || self.filters.has_active()
                            || self.activity.filter != activity::HistoryFilter::All,
                        |area| {
                            area.child(
                                Button::new("reset-results")
                                    .small()
                                    .label("Clear filters")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.filters.clear_all();
                                        this.activity.reset();
                                        this.search.update(cx, |input, cx| {
                                            input.set_value("", window, cx)
                                        });
                                        cx.notify();
                                    })),
                            )
                        },
                    ),
            );
        }

        div()
            .overflow_y_scrollbar()
            .id(SharedString::from(format!("results-{}", self.page.title())))
            .flex_1()
            .min_h_0()
            .child(results)
    }

    pub(super) fn project_menu(
        &self,
        prefix: &str,
        entry: &LibraryProject,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let project = &entry.project;
        let target = project.id.clone();
        let reviewed = tools::project_tools_available(entry);
        let available = entry.folder_status.state == "available";
        let edit_title = if project.needs_review {
            "Review project…"
        } else {
            "Edit project…"
        };
        let folder_title = if available {
            "Change folder…"
        } else {
            "Locate folder…"
        };
        let repository = reviewed
            && self
                .project_git(&target)
                .is_some_and(|git| git.repository_url.is_some());
        let remote = reviewed
            && self
                .project_git(&target)
                .is_some_and(|git| git.remote.is_some());
        let url = reviewed.then(|| self.project_url(project)).flatten();
        let entity = cx.weak_entity();
        Button::new(SharedString::from(format!("{prefix}-{target}")))
            .small()
            .ghost()
            .icon(Glyph::Ellipsis)
            .tooltip("Project actions")
            .disabled(self.busy.project(&target) || self.refreshing)
            .dropdown_menu(move |menu, _, _| {
                let action = |title: &'static str, icon: Glyph, run: ProjectAction| {
                    let entity = entity.clone();
                    let id = target.clone();
                    PopupMenuItem::new(title)
                        .icon(icon)
                        .on_click(move |_, window, cx| {
                            let _ = entity.update(cx, |this, cx| {
                                if !this.busy.project(&id) && !this.refreshing {
                                    run(this, id.clone(), window, cx);
                                }
                            });
                        })
                };
                let mut menu = menu
                    .item(action(edit_title, Glyph::Pencil, |this, id, window, cx| {
                        this.edit(Some(&id), window, cx);
                    }))
                    .item(action("Project details", Glyph::Info, |this, id, _, cx| {
                        this.inspect(id, cx)
                    }))
                    .item(
                        action("Open with…", Glyph::Wrench, Launcher::open_tools_for)
                            .disabled(!reviewed),
                    );
                if let Some(url) = url.clone() {
                    let entity = entity.clone();
                    menu = menu.item(
                        PopupMenuItem::new("Open in browser")
                            .icon(Glyph::Globe)
                            .on_click(move |_, _, cx| {
                                let url = url.clone();
                                let _ = entity.update(cx, |this, cx| {
                                    this.spawn_command(
                                        move |_| commands::open_url(url),
                                        |_, (), _| {},
                                        cx,
                                    );
                                });
                            }),
                    );
                }
                menu = menu
                    .separator()
                    .item(
                        action("Open folder", Glyph::FolderOpen, |this, id, _, cx| {
                            this.spawn_command(
                                move |core| commands::open_project_folder(core, id),
                                |_, (), _| {},
                                cx,
                            );
                        })
                        .disabled(!available),
                    )
                    .item(action("Copy path", Glyph::Copy, |this, id, _, cx| {
                        if let Some(entry) = this.projects.iter().find(|item| item.project.id == id)
                        {
                            cx.write_to_clipboard(ClipboardItem::new_string(display_path(
                                &entry.project.path,
                            )));
                            this.notice = Some("Path copied".into());
                            cx.notify();
                        }
                    }))
                    .item(action(
                        folder_title,
                        Glyph::FolderSearch,
                        |this, id, window, cx| {
                            if let Some(entry) =
                                this.projects.iter().find(|item| item.project.id == id)
                            {
                                this.locate_project(id, entry.project.name.clone(), window, cx);
                            }
                        },
                    ));
                if remote {
                    menu = menu.item(action(
                        "Check Git updates",
                        Glyph::GitBranch,
                        |this, id, _, cx| {
                            this.inspect(id.clone(), cx);
                            this.check_remote(id, cx);
                        },
                    ));
                }
                if repository {
                    menu = menu.item(action(
                        "Open remote repository",
                        Glyph::ExternalLink,
                        |this, id, _, cx| {
                            this.spawn_command(
                                move |core| commands::open_repository(core, id),
                                |_, (), _| {},
                                cx,
                            );
                        },
                    ));
                }
                menu.separator().item(action(
                    "Duplicate project…",
                    Glyph::Copy,
                    Launcher::duplicate_project,
                ))
            })
    }

    fn profile_menu(&self, project: &Project, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let entity = cx.weak_entity();
        let id = project.id.clone();
        let profiles: Vec<_> = project
            .profiles
            .iter()
            .map(|profile| {
                (
                    profile.id.clone(),
                    profile.name.clone(),
                    profile.id == project.default_profile_id,
                )
            })
            .collect();
        Button::new(SharedString::from(format!("profiles-{id}")))
            .small()
            .ghost()
            .h(px(28.))
            .w(px(24.))
            .icon(Glyph::ChevronDown)
            .tooltip("Launch another profile")
            .disabled(self.busy.project(&id) || self.refreshing)
            .dropdown_menu(move |menu, _, _| {
                profiles.iter().fold(
                    menu.label("Launch profile"),
                    |menu, (profile, name, default)| {
                        let entity = entity.clone();
                        let id = id.clone();
                        let profile = profile.clone();
                        menu.item(PopupMenuItem::new(name.clone()).checked(*default).on_click(
                            move |_, _, cx| {
                                let _ = entity.update(cx, |this, cx| {
                                    if this.active(&id).is_none() {
                                        this.launch(id.clone(), Some(profile.clone()), cx);
                                    }
                                });
                            },
                        ))
                    },
                )
            })
    }

    fn card_state(&self, entry: &LibraryProject, cx: &mut Context<Self>) -> Div {
        let project = &entry.project;
        let line = row().gap_2().min_w_0().h(px(20.));

        if let Some(session) = self.active(&project.id) {
            let id = session.id.clone();
            return line.child(
                controls_area().child(
                    Button::new(SharedString::from(format!("activity-{id}")))
                        .small()
                        .ghost()
                        .px_0()
                        .h(px(20.))
                        .child(status(session.status))
                        .tooltip(format!("View {} in Activity", session.profile_name))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.show_session(id.clone(), window, cx)
                        })),
                ),
            );
        }
        if let Some(reason) = blocked(entry) {
            return line
                .child(glyph(Glyph::CircleAlert, 14., AMBER))
                .child(label(reason).text_color(rgb(AMBER)));
        }
        if let Some(session) = self.latest_failure(&project.id) {
            let id = session.id.clone();
            return line.child(
                controls_area().child(
                    Button::new(SharedString::from(format!("failure-{}", project.id)))
                        .small()
                        .ghost()
                        .px_0()
                        .h(px(20.))
                        .icon(glyph(Glyph::CircleX, 14., RED))
                        .label("Last run failed")
                        .text_color(rgb(RED))
                        .tooltip("View failure in Activity")
                        .disabled(self.busy.modal)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.show_session(id.clone(), window, cx)
                        })),
                ),
            );
        }
        if let Some(info) = self.project_git(&project.id)
            && let Some(branch) = &info.branch
        {
            let changes = info.changed_files.unwrap_or_default();
            let behind = info.behind.unwrap_or_default();
            return line
                .child(glyph(Glyph::GitBranch, 14., MUTED))
                .child(
                    mono_label(branch.clone(), cx)
                        .min_w_0()
                        .flex_1()
                        .text_color(rgb(SOFT)),
                )
                .when(changes > 0, |row| {
                    row.child(label(format!("{changes} changed")).text_color(rgb(AMBER)))
                })
                .when(behind > 0, |row| {
                    row.child(label(format!("↓ {behind}")).text_color(rgb(BLUE)))
                });
        }
        line.child(glyph(Glyph::SquareTerminal, 14., MUTED))
            .child(self.command_label(project, cx))
    }

    fn command_label(&self, project: &Project, cx: &gpui_kit::App) -> Div {
        let command = project
            .profiles
            .iter()
            .find(|profile| profile.id == project.default_profile_id)
            .map(|profile| format!("{} {}", profile.command, profile.args))
            .unwrap_or_default();
        mono_label(display_project_text(command.trim(), &project.path), cx)
            .min_w_0()
            .flex_1()
    }

    pub(super) fn running_url(&self, project: &Project) -> Option<&str> {
        self.sessions
            .iter()
            .filter(|session| session.project_id == project.id && session.status.is_live())
            .filter_map(|session| Some((session, session.url.as_deref()?)))
            .min_by_key(|(session, _)| session.profile_id != project.default_profile_id)
            .map(|(_, url)| url)
    }

    pub(super) fn project_url(&self, project: &Project) -> Option<String> {
        let configured = project
            .profiles
            .iter()
            .find(|profile| profile.id == project.default_profile_id)
            .map(|profile| profile.browser_url.as_str())
            .filter(|url| !url.is_empty());
        self.running_url(project).or(configured).map(str::to_owned)
    }

    pub(super) fn site_button(&self, id: String, url: String, cx: &mut Context<Self>) -> Button {
        Button::new(SharedString::from(id))
            .small()
            .ghost()
            .icon(Glyph::Globe)
            .tooltip(format!("Open {url}"))
            .on_click(cx.listener(move |this, _, _, cx| {
                let url = url.clone();
                this.spawn_command(move |_| commands::open_url(url), |_, (), _| {}, cx);
            }))
    }

    fn tool_shortcut(&self, entry: &LibraryProject, cx: &mut Context<Self>) -> Button {
        let id = entry.project.id.clone();
        let choice = self.preferred_choice();
        let tooltip = choice.map_or_else(
            || "Open with…".to_owned(),
            |choice| format!("Open in {}", choice.tool.name),
        );
        let preferred = choice.map(|choice| choice.tool.id.clone());
        let icon = choice.map_or_else(
            || glyph(Glyph::AppWindow, 16., SOFT).into_any_element(),
            |choice| tools::tool_icon(choice, 20., SOFT, cx),
        );
        Button::new(SharedString::from(format!("open-with-{id}")))
            .small()
            .ghost()
            .w(px(TOOL_SHORTCUT_WIDTH))
            .px_0()
            .child(icon)
            .tooltip(tooltip)
            .disabled(
                self.busy.project(&id) || self.refreshing || !tools::project_tools_available(entry),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(tool) = &preferred {
                    this.open_with(id.clone(), tool.clone(), cx);
                } else {
                    this.open_tools_for(id.clone(), window, cx);
                }
            }))
    }

    fn project_item(
        &self,
        entry: &LibraryProject,
        width: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let project = &entry.project;
        let list = self.preferences.list;
        let dense = self.preferences.dense;
        let layout = RowLayout::compute(width, list, dense);
        let path = path_text(&project.path, layout.path_columns);
        let selected = self.selected.as_ref() == Some(&project.id);
        let id = project.id.clone();
        let marker = if selected { BLUE } else { MUTED };
        let mut name = column()
            .min_w_0()
            .flex_1()
            .gap(px(2.))
            .child(heading(project.name.clone()).text_size(px(if list { 14.5 } else { 15. })));
        if !dense && list {
            name = name.child(mono_label(path.clone(), cx));
        } else if !list {
            name = name.child(label(project.category.clone()));
        }
        let open = {
            let id = id.clone();
            move |this: &mut Self,
                  event: &ClickEvent,
                  window: &mut Window,
                  cx: &mut Context<Self>| {
                if event.click_count() == 2
                    && this.selected.as_ref() == Some(&id)
                    && !this.busy.project(&id)
                    && !this.refreshing
                {
                    this.edit(Some(&id), window, cx);
                } else {
                    this.inspect(id.clone(), cx);
                }
            }
        };
        let card_id = SharedString::from(format!("card-{id}"));
        let title = Button::new(SharedString::from(format!("details-{id}")))
            .ghost()
            .flex_1()
            .min_w_0()
            .px_0()
            .h(px(if list && dense { 30. } else { 44. }))
            .tooltip(format!(
                "{} · {}",
                project.name,
                display_path(&project.path)
            ))
            .child(
                row()
                    .min_w_0()
                    .w_full()
                    .gap_3()
                    .child(badge(project, !list || !dense))
                    .child(name),
            )
            .on_click(cx.listener(open.clone()));
        let title = controls_area().flex_1().min_w_0().child(title);
        let starred = project.favorite;
        let id = project.id.clone();
        let favorite = Button::new(SharedString::from(format!("favorite-{id}")))
            .small()
            .ghost()
            .icon(glyph(
                if starred {
                    Glyph::StarFill
                } else {
                    Glyph::Star
                },
                14.,
                if starred { AMBER } else { marker },
            ))
            .tooltip(if starred {
                "Remove favorite"
            } else {
                "Add to favorites"
            })
            .disabled(self.busy.project(&id) || self.refreshing)
            .on_click(cx.listener(move |this, _, _, cx| this.favorite(id.clone(), !starred, cx)));
        let favorite = controls_area().child(favorite);
        let menu = controls_area().child(self.project_menu("menu", entry, cx));
        let action =
            self.launch_controls(entry, layout.narrow, !list || layout.show_tool_shortcut, cx);
        if list {
            return row()
                .id(card_id)
                .on_click(cx.listener(open))
                .w_full()
                .gap_2()
                .px_2()
                .h(px(layout.row_height))
                .border_b_1()
                .border_color(rgb(BORDER))
                .when(selected, |item| item.bg(rgb(SELECTED)))
                .when(!selected, |item| item.hover(|style| style.bg(rgb(HOVER))))
                .child(favorite)
                .child(title)
                .when(layout.show_category, |item| {
                    item.child(label(project.category.clone()).w(px(CATEGORY_WIDTH)))
                })
                .when(layout.show_state, |item| {
                    let has_context = self.active(&project.id).is_some()
                        || blocked(entry).is_some()
                        || self.latest_failure(&project.id).is_some()
                        || self
                            .project_git(&project.id)
                            .is_some_and(|git| git.branch.is_some());
                    item.child(
                        column()
                            .w(px(layout.state_width))
                            .gap(px(2.))
                            .child(self.card_state(entry, cx))
                            .when(!dense && has_context && blocked(entry).is_none(), |slot| {
                                slot.child(row().pl(px(22.)).child(self.command_label(project, cx)))
                            }),
                    )
                })
                .when(layout.show_tool_shortcut, |item| {
                    item.child(controls_area().child(self.tool_shortcut(entry, cx)))
                })
                .child(
                    controls_area()
                        .flex_shrink_0()
                        .w(px(layout.action_width))
                        .child(action),
                )
                .child(menu)
                .into_any_element();
        }
        tile()
            .id(card_id)
            .on_click(cx.listener(open))
            .min_w_0()
            .px_3()
            .py(px(if dense { 8. } else { 12. }))
            .gap(px(if dense { 6. } else { 12. }))
            .when(selected, |item| {
                item.border_color(rgb(BLUE)).bg(rgb(SELECTED))
            })
            .when(!selected, |item| {
                item.hover(|style| style.border_color(rgb(MUTED)))
            })
            .child(row().gap_1().child(title).child(favorite).child(menu))
            .child(
                column()
                    .gap_1()
                    .child(mono_label(path, cx))
                    .child(self.card_state(entry, cx)),
            )
            .child(
                row()
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .pt_2()
                    .child(controls_area().child(action))
                    .child(div().flex_1())
                    .child(controls_area().child(self.tool_shortcut(entry, cx))),
            )
            .into_any_element()
    }

    fn launch_controls(
        &self,
        entry: &LibraryProject,
        narrow: bool,
        show_profile: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let project = &entry.project;
        let id = project.id.clone();
        let controls = row().gap_1().flex_shrink_0();
        if let Some(session) = self.active(&id) {
            let site = self.running_url(project).map(|url| {
                self.site_button(format!("open-site-{id}"), url.to_owned(), cx)
                    .when(!self.preferences.list, |button| button.label("Open"))
            });
            let narrow = narrow || (site.is_some() && !show_profile);
            let targets: Vec<_> = self
                .sessions
                .iter()
                .filter(|item| {
                    item.project_id == id
                        && item.status.is_active()
                        && item.can_stop
                        && item.status != SessionStatus::Stopping
                })
                .collect();
            if targets.len() > 1 {
                let name = project.name.clone();
                let targets: Vec<_> = targets
                    .into_iter()
                    .map(|item| (item.id.clone(), item.profile_name.clone()))
                    .collect();
                return controls
                    .child(
                        Button::new(SharedString::from(format!("stop-project-{id}")))
                            .small()
                            .danger()
                            .icon(Glyph::Square)
                            .when(!narrow, |b| b.label(format!("Stop ({})", targets.len())))
                            .tooltip("Stop all of this project's sessions")
                            .disabled(self.busy.project(&id) || self.refreshing)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.confirm_stop_sessions(
                                    name.clone(),
                                    targets.clone(),
                                    window,
                                    cx,
                                );
                            })),
                    )
                    .children(site);
            }
            let session = targets.first().copied().unwrap_or(session);
            let restart = session.can_stop
                && session.status != SessionStatus::Stopping
                && tools::project_tools_available(entry)
                && project
                    .profiles
                    .iter()
                    .any(|profile| profile.id == session.profile_id);
            return controls
                .when(restart, |bar| {
                    let profile = session.profile_id.clone();
                    bar.child(
                        Button::new(SharedString::from(format!("restart-project-{id}")))
                            .small()
                            .ghost()
                            .icon(Glyph::RotateCw)
                            .tooltip(format!("Restart {}", session.profile_name))
                            .disabled(self.busy.project(&id) || self.refreshing)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.restart_profile(id.clone(), profile.clone(), cx);
                            })),
                    )
                })
                .child(self.stop_button(session, narrow, cx))
                .children(site);
        }
        if let Some(reason) = blocked(entry) {
            let name = project.name.clone();
            let missing = !["available", "notChecked"].contains(&entry.folder_status.state);
            let title = if missing {
                "Locate…"
            } else if project.needs_review {
                "Review…"
            } else {
                "Edit…"
            };
            return controls.child(
                Button::new(SharedString::from(format!("recover-{id}")))
                    .small()
                    .ghost()
                    .when(narrow, |b| b.px_1())
                    .label(title)
                    .tooltip(reason)
                    .text_color(rgb(AMBER))
                    .disabled(self.busy.project(&id) || self.refreshing)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if missing {
                            this.locate_project(id.clone(), name.clone(), window, cx);
                        } else {
                            this.edit(Some(&id), window, cx);
                        }
                    })),
            );
        }
        let profile = project
            .profiles
            .iter()
            .find(|profile| profile.id == project.default_profile_id)
            .map_or("Launch", |profile| profile.name.as_str());
        let split = project.profiles.len() > 1;
        let launch = Button::new(SharedString::from(format!("launch-{id}")))
            .small()
            .ghost()
            .h(px(28.))
            .px_2()
            .tooltip(format!("Launch {profile}"))
            .child(
                row()
                    .gap_2()
                    .child(glyph(Glyph::Play, 14., BLUE))
                    .when(!narrow, |row| {
                        row.child(
                            label(if split && show_profile {
                                profile.to_owned()
                            } else {
                                "Launch".into()
                            })
                            .max_w(px(84.))
                            .text_color(rgb(TEXT))
                            .font_weight(FontWeight::MEDIUM),
                        )
                    }),
            )
            .disabled(self.busy.project(&id) || self.refreshing)
            .on_click(cx.listener(move |this, _, _, cx| this.launch(id.clone(), None, cx)));
        row()
            .flex_shrink_0()
            .child(launch)
            .when(split, |row| row.child(self.profile_menu(project, cx)))
    }
}
