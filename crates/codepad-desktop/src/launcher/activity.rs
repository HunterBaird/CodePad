use super::*;
use gpui_kit::{ClipboardItem, HighlightStyle, ScrollHandle, StyledText};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

#[derive(Default, Clone, Copy, Eq, PartialEq)]
pub(super) enum HistoryFilter {
    #[default]
    All,
    Active,
    Selected,
    Status(SessionStatus),
}
impl HistoryFilter {
    pub fn matches(self, session: &SessionInfo, focused: Option<&str>) -> bool {
        match self {
            Self::All => true,
            Self::Active => session.status.is_active(),
            Self::Selected => Some(session.id.as_str()) == focused,
            Self::Status(expected) => session.status == expected,
        }
    }
}

pub(super) fn is_at_bottom(handle: &ScrollHandle) -> bool {
    let max = handle.max_offset().y;
    let scrolled = -handle.offset().y;
    max <= px(0.) || (max - scrolled) <= px(28.)
}

#[derive(Default)]
pub(super) struct ActivityState {
    pub(super) filter: HistoryFilter,
    pub(super) focused: Option<String>,
    pub(super) expanded: HashSet<String>,
    collapsed: HashSet<String>,
    search_collapsed_for: String,
    pub(super) scrolls: HashMap<String, ScrollHandle>,
    pub(super) inspector_scroll: ScrollHandle,
    lengths: HashMap<String, usize>,
    inputs: HashMap<String, (Entity<InputState>, Subscription)>,
}

impl ActivityState {
    pub(super) fn reset(&mut self) {
        self.filter = HistoryFilter::All;
        self.focused = None;
        self.expanded.clear();
        self.collapsed.clear();
        self.search_collapsed_for.clear();
    }

    pub(super) fn focus(&mut self, id: String) {
        self.filter = HistoryFilter::Selected;
        self.focused = Some(id.clone());
        self.collapsed.remove(&id);
        self.expanded.insert(id.clone());
        if let Some(handle) = self.scrolls.get(&id) {
            handle.scroll_to_bottom();
        }
    }

    pub(super) fn is_expanded(&self, id: &str, query: &str, has_output: bool) -> bool {
        if self.expanded.contains(id) {
            true
        } else if !query.is_empty() && has_output {
            self.search_collapsed_for != query || !self.collapsed.contains(id)
        } else {
            false
        }
    }

    pub(super) fn toggle(&mut self, id: &str, query: &str, currently_expanded: bool, active: bool) {
        if currently_expanded {
            self.expanded.remove(id);
            if !query.is_empty() {
                if self.search_collapsed_for != query {
                    self.collapsed.clear();
                    self.search_collapsed_for = query.to_owned();
                }
                self.collapsed.insert(id.to_owned());
            }
        } else {
            self.collapsed.remove(id);
            self.expanded.insert(id.to_owned());
            if active && let Some(handle) = self.scrolls.get(id) {
                handle.scroll_to_bottom();
            }
        }
    }

    pub(super) fn sync_sessions(
        &mut self,
        sessions: &[SessionInfo],
        selected_project: Option<&str>,
    ) {
        let mut live_ids = HashSet::with_capacity(sessions.len());
        for session in sessions {
            live_ids.insert(session.id.as_str());
            let handle = self.scrolls.entry(session.id.clone()).or_default();
            let prev_len = self.lengths.get(&session.id).copied();
            let grew = prev_len.is_some_and(|len| session.output.len() > len);
            if grew && is_at_bottom(handle) {
                handle.scroll_to_bottom();
            }
            if grew
                && selected_project == Some(session.project_id.as_str())
                && is_at_bottom(&self.inspector_scroll)
            {
                self.inspector_scroll.scroll_to_bottom();
            }
            self.lengths
                .insert(session.id.clone(), session.output.len());
        }
        self.scrolls.retain(|id, _| live_ids.contains(id.as_str()));
        self.lengths.retain(|id, _| live_ids.contains(id.as_str()));
        self.expanded.retain(|id| live_ids.contains(id.as_str()));
        self.collapsed.retain(|id| live_ids.contains(id.as_str()));
    }
}

fn timestamp(seconds: u64) -> String {
    if seconds == 0 {
        return "Unknown time".into();
    }
    jiff::Timestamp::from_second(seconds as i64)
        .map(|stamp| {
            stamp
                .to_zoned(jiff::tz::TimeZone::system())
                .strftime("%b %d, %Y  %H:%M:%S")
                .to_string()
        })
        .unwrap_or_else(|_| "Unknown time".into())
}

static ESCAPES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\x1b(?:\][^\x07\x1b]*(?:\x07|\x1b\\)|\[[0-?]*[ -/]*[@-~]|[ -/]*[0-~])").unwrap()
});

fn collapse_overwrites(raw: &str) -> std::borrow::Cow<'_, str> {
    if !raw.contains('\r') {
        return raw.into();
    }
    let mut text = String::with_capacity(raw.len());
    for (index, line) in raw.split('\n').enumerate() {
        if index > 0 {
            text.push('\n');
        }
        let line = line.strip_suffix('\r').unwrap_or(line);
        match line.rsplit_once('\r') {
            Some((overwritten, visible)) => {
                for escape in ESCAPES.find_iter(overwritten) {
                    text.push_str(escape.as_str());
                }
                text.push_str(visible);
            }
            None => text.push_str(line),
        }
    }
    text.into()
}

pub(super) fn plain_output(raw: &str) -> String {
    ESCAPES
        .replace_all(&collapse_overwrites(raw), "")
        .into_owned()
}

const BASIC_COLORS: [ColorToken; 8] = [MUTED, RED, GREEN, AMBER, BLUE, MAGENTA, CYAN, TEXT];

fn nearest_color(red: u8, green: u8, blue: u8) -> Option<ColorToken> {
    let [red, green, blue] = [red, green, blue].map(|value| f32::from(value) / 255.);
    let max = red.max(green).max(blue);
    let chroma = max - red.min(green).min(blue);
    if chroma < 0.15 {
        return (max < 0.45).then_some(MUTED);
    }
    let hue = if max == red {
        60. * ((green - blue) / chroma).rem_euclid(6.)
    } else if max == green {
        60. * ((blue - red) / chroma + 2.)
    } else {
        60. * ((red - green) / chroma + 4.)
    };
    Some(match hue {
        hue if !(20. ..330.).contains(&hue) => RED,
        hue if hue < 70. => AMBER,
        hue if hue < 160. => GREEN,
        hue if hue < 200. => CYAN,
        hue if hue < 260. => BLUE,
        _ => MAGENTA,
    })
}

fn indexed_color(index: u16) -> Option<ColorToken> {
    const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    match index {
        0..=15 => Some(BASIC_COLORS[usize::from(index % 8)]),
        16..=231 => {
            let cube = index - 16;
            nearest_color(
                LEVELS[usize::from(cube / 36)],
                LEVELS[usize::from(cube / 6 % 6)],
                LEVELS[usize::from(cube % 6)],
            )
        }
        232..=255 => {
            let gray = (8 + 10 * (index - 232)) as u8;
            nearest_color(gray, gray, gray)
        }
        _ => None,
    }
}

fn apply_sgr(codes: &str, style: &mut HighlightStyle) {
    let mut params = codes.split(';').map(|value| {
        if value.is_empty() {
            Some(0)
        } else {
            value.parse::<u16>().ok()
        }
    });
    while let Some(code) = params.next() {
        match code {
            Some(0) => *style = HighlightStyle::default(),
            Some(1) => style.font_weight = Some(FontWeight::BOLD),
            Some(2) => style.fade_out = Some(0.35),
            Some(22) => {
                style.font_weight = None;
                style.fade_out = None;
            }
            Some(39) => style.color = None,
            Some(code @ (30..=37 | 90..=97)) => {
                style.color = Some(rgb(BASIC_COLORS[usize::from(code % 10)]).into())
            }
            Some(code @ (38 | 48)) => {
                let mut next = || params.next().flatten();
                let color = match next() {
                    Some(5) => next().and_then(indexed_color),
                    Some(2) => {
                        let channel = |value: Option<u16>| value.map(|v| v.min(255) as u8);
                        match (channel(next()), channel(next()), channel(next())) {
                            (Some(red), Some(green), Some(blue)) => nearest_color(red, green, blue),
                            _ => None,
                        }
                    }
                    _ => None,
                };
                if code == 38 {
                    style.color = color.map(|token| rgb(token).into());
                }
            }
            _ => {}
        }
    }
}

pub(super) fn render_output(raw: &str, query: &str) -> StyledText {
    let (text, highlights) = styled_output(raw, query);
    StyledText::new(text).with_highlights(highlights)
}

type Highlights = Vec<(std::ops::Range<usize>, HighlightStyle)>;

fn styled_output(raw: &str, query: &str) -> (String, Highlights) {
    let raw = collapse_overwrites(raw);
    let raw = raw.as_ref();
    let mut text = String::new();
    let mut highlights = Vec::new();
    let mut style = HighlightStyle::default();
    let mut offset = 0;
    let search = (!query.is_empty())
        .then(|| Regex::new(&format!("(?i){}", regex::escape(query))).ok())
        .flatten();
    for escape in ESCAPES.find_iter(raw).map(Some).chain([None]) {
        let end = escape.map_or(raw.len(), |item| item.start());
        let part = &raw[offset..end];
        let start = text.len();
        text.push_str(part);
        let mut tail = start;
        if let Some(search) = &search {
            for found in search.find_iter(part) {
                if tail < start + found.start() {
                    highlights.push((tail..start + found.start(), style));
                }
                let marked = HighlightStyle {
                    background_color: Some(rgb(AMBER).into()),
                    color: Some(rgb(BG).into()),
                    ..style
                };
                tail = start + found.end();
                highlights.push((start + found.start()..tail, marked));
            }
        }
        if tail < text.len() {
            highlights.push((tail..text.len(), style));
        }
        let Some(escape) = escape else {
            break;
        };
        offset = escape.end();
        if let Some(codes) = escape
            .as_str()
            .strip_prefix("\x1b[")
            .and_then(|seq| seq.strip_suffix('m'))
        {
            apply_sgr(codes, &mut style);
        }
    }
    (text, highlights)
}

fn takes_input(session: &SessionInfo) -> bool {
    session.accepts_input && session.status == SessionStatus::Running
}

impl Launcher {
    pub(super) fn sync_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids: HashSet<&str> = self
            .sessions
            .iter()
            .filter(|session| takes_input(session))
            .map(|session| session.id.as_str())
            .collect();
        self.activity
            .inputs
            .retain(|id, _| ids.contains(id.as_str()));
        for id in ids {
            if self.activity.inputs.contains_key(id) {
                continue;
            }
            let key = id.to_owned();
            let field = editor::input("", "Type a line and press Enter", window, cx);
            let sent = cx.subscribe_in(&field, window, move |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.send_line(&key, window, cx);
                }
            });
            self.activity.inputs.insert(id.to_owned(), (field, sent));
        }
    }

    fn send_line(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some((field, _)) = self.activity.inputs.get(id) else {
            return;
        };
        let line = editor::value(field, cx);
        match commands::send_input(&self.core, id.to_owned(), line) {
            Ok(()) => {
                field.update(cx, |field, cx| field.set_value("", window, cx));
                if let Some(handle) = self.activity.scrolls.get(id) {
                    handle.scroll_to_bottom();
                }
            }
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }

    fn input_row(&self, id: &str, field: &Entity<InputState>, cx: &mut Context<Self>) -> Div {
        let (send, end) = (id.to_owned(), id.to_owned());
        column()
            .gap_1()
            .child(
                row()
                    .gap_2()
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(field)
                                .id(SharedString::from(format!("input-{id}")))
                                .aria_label("Input for this program"),
                        ),
                    )
                    .child(
                        Button::new(SharedString::from(format!("send-{id}")))
                            .label("Send")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.send_line(&send, window, cx)
                            })),
                    )
                    .child(
                        Button::new(SharedString::from(format!("end-input-{id}")))
                            .ghost()
                            .label("End input")
                            .tooltip("Tell the program there is nothing more to read")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let id = end.clone();
                                this.spawn_command(
                                    move |core| commands::end_input(core, id),
                                    |_, (), _| {},
                                    cx,
                                );
                            })),
                    ),
            )
            .child(label("Lines you send are saved with the output."))
    }

    pub(super) fn stop_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.confirm(
            "Stop all sessions?".into(),
            "Running programs and builds will end.".into(),
            window,
            cx,
            |this, cx| {
                this.perform(
                    commands::stop_all_sessions,
                    |this, count, _| this.notice = Some(format!("Stopping {count} sessions")),
                    cx,
                )
            },
        );
    }
    pub(super) fn show_session(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.modal {
            return;
        }
        self.change_page(Page::Activity, window, cx);
        self.activity.focus(id);
        cx.notify();
    }

    pub(super) fn activity_bar(&self, cx: &mut Context<Self>) -> Div {
        if self.activity.filter == HistoryFilter::Selected {
            return row().child(
                Button::new("all-sessions")
                    .small()
                    .ghost()
                    .icon(Glyph::ChevronLeft)
                    .label("All sessions")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.change_page(Page::Activity, window, cx);
                    })),
            );
        }
        let mut bar = row().gap_2().flex_wrap();
        for (filter, name) in [
            (HistoryFilter::All, "All"),
            (HistoryFilter::Active, "Active"),
            (HistoryFilter::Status(SessionStatus::Failed), "Failed"),
            (HistoryFilter::Status(SessionStatus::Finished), "Finished"),
            (HistoryFilter::Status(SessionStatus::Stopped), "Stopped"),
        ] {
            let count = self
                .sessions
                .iter()
                .filter(|item| filter.matches(item, None))
                .count();
            bar = bar.child(
                Button::new(name)
                    .small()
                    .ghost()
                    .child(name)
                    .child(count_label(count))
                    .when(self.activity.filter == filter, |btn| {
                        btn.bg(rgb(SELECTED)).text_color(rgb(BLUE))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.activity.filter = filter;
                        this.activity.focused = None;
                        cx.notify();
                    })),
            );
        }
        bar
    }

    pub(super) fn activity_actions(&self, cx: &mut Context<Self>) -> Div {
        let stop = Button::new("stop-all")
            .small()
            .danger()
            .icon(Glyph::CircleStop)
            .label("Stop all")
            .disabled(
                self.busy.modal
                    || !self
                        .sessions
                        .iter()
                        .any(|item| item.can_stop && item.status.is_active()),
            )
            .on_click(cx.listener(|this, _, window, cx| this.stop_all(window, cx)));
        let clear = Button::new("clear-history")
            .small()
            .ghost()
            .label("Clear history")
            .disabled(self.busy.modal)
            .on_click(cx.listener(|this, _, window, cx| {
                this.confirm(
                    "Clear launch history?".into(),
                    "Running programs aren't affected. Saved output and log files are removed."
                        .into(),
                    window,
                    cx,
                    |this, cx| {
                        this.perform(
                            commands::clear_launch_history,
                            |this, _, _| {
                                this.activity.reset();
                                this.notice = Some("History cleared.".into());
                            },
                            cx,
                        );
                    },
                );
            }));
        row()
            .gap_2()
            .when(
                self.sessions.iter().any(|item| item.status.is_active()),
                |row| row.child(stop),
            )
            .child(clear)
    }

    fn rerun_with_output(
        &mut self,
        project_id: String,
        profile_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self
            .projects
            .iter()
            .find(|entry| entry.project.id == project_id && blocked(entry).is_none())
        else {
            return;
        };
        let project = &entry.project;
        let Some(profile) = project
            .profiles
            .iter()
            .find(|profile| profile.id == profile_id)
        else {
            return;
        };
        let details = codepad_core::LaunchDetails::from_profile(project, profile);
        let build = details
            .build
            .map(|command| format!("Build: {command}\n"))
            .unwrap_or_default();
        let handle = window.window_handle();
        let warning = format!(
            "Runs in the background, so you can't type into it.\n\nFolder: {}\n{build}Command: {}",
            display_path(&details.folder),
            details.command
        );
        self.confirm(
            format!("Run {} again with output?", project.name),
            warning,
            window,
            cx,
            move |this, cx| {
                let target = project_id.clone();
                this.perform_project(
                    target,
                    move |core| Ok(commands::run_with_output(core, project_id, profile_id)),
                    move |this, outcome, cx| match outcome {
                        Ok(session) => {
                            let _ = handle.update(cx, |_, window, cx| {
                                this.reset_page(Page::Activity, window, cx);
                            });
                            this.activity.focus(session.id);
                            if let Some(entry) = this
                                .projects
                                .iter_mut()
                                .find(|entry| entry.project.id == session.project_id)
                            {
                                entry.project.last_launched = Some(session.started_at);
                            }
                        }
                        Err(error) => {
                            this.activity.filter = HistoryFilter::All;
                            this.activity.focused = None;
                            this.error = Some(error);
                        }
                    },
                    cx,
                );
            },
        );
    }

    pub(super) fn matches_session(&self, session: &SessionInfo, query: &str) -> bool {
        if query.is_empty()
            || [
                &session.project_name,
                &session.profile_name,
                session.message.as_deref().unwrap_or_default(),
                &session.output,
            ]
            .iter()
            .any(|value| value.to_lowercase().contains(query))
        {
            return true;
        }
        if let Some(launch) = &session.launch
            && (matches_folder(&launch.folder, query)
                || launch
                    .executable
                    .as_ref()
                    .is_some_and(|exe| matches_folder(exe, query))
                || launch.command.to_lowercase().contains(query)
                || launch
                    .build
                    .as_ref()
                    .is_some_and(|build| build.to_lowercase().contains(query)))
        {
            return true;
        }
        self.projects.iter().any(|entry| {
            entry.project.id == session.project_id && matches_folder(&entry.project.path, query)
        })
    }

    pub(super) fn session_card(
        &self,
        session: &SessionInfo,
        query: &str,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = session.id.clone();
        let expanded = self
            .activity
            .is_expanded(&id, query, !session.output.trim().is_empty());
        let failed = session.status == SessionStatus::Failed;
        let mut info = format!(
            "{}  ·  {}",
            session.profile_name,
            timestamp(session.started_at)
        );
        let end = session.finished_at.or_else(|| {
            session
                .status
                .is_active()
                .then(|| jiff::Timestamp::now().as_second() as u64)
        });
        if let Some(end) = end
            && session.started_at > 0
        {
            info.push_str("  ·  ");
            info.push_str(&duration_text(end.saturating_sub(session.started_at)));
        }
        if let Some(code) = session.exit_code {
            info.push_str(&format!("  ·  Exit {code}"));
        }
        let entry = self
            .projects
            .iter()
            .find(|entry| entry.project.id == session.project_id);
        let profile = entry.and_then(|entry| {
            entry
                .project
                .profiles
                .iter()
                .find(|profile| profile.id == session.profile_id)
        });
        let mut top = row()
            .gap_3()
            .child(entry.map_or_else(
                || icon_box(Glyph::SquareTerminal, MUTED, 34.),
                |entry| badge(&entry.project, false),
            ))
            .child(
                column()
                    .min_w_0()
                    .flex_1()
                    .child(heading(session.project_name.clone()).text_size(px(14.5)))
                    .child(label(info)),
            )
            .child(status(session.status).w(px(82.)));
        if session.status.is_active() {
            top = top.child(self.stop_button(session, false, cx));
        }
        if let (Some(entry), Some(profile)) = (entry, profile)
            && blocked(entry).is_none()
            && session.status != SessionStatus::Stopping
        {
            let key = entry.project.id.clone();
            let running = self.sessions.iter().any(|item| {
                item.project_id == key && item.profile_id == profile.id && item.status.is_active()
            });
            let title = format!(
                "Run another instance of {} · {}?",
                entry.project.name, profile.name
            );
            let profile = profile.id.clone();
            top = top.child(
                Button::new(SharedString::from(format!("relaunch-{id}")))
                    .small()
                    .icon(if running {
                        Glyph::Plus
                    } else {
                        Glyph::RotateCw
                    })
                    .tooltip(if running {
                        "Run another instance…"
                    } else {
                        "Relaunch this profile"
                    })
                    .disabled(self.busy.project(&key) || self.refreshing)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let project = key.clone();
                        let profile = profile.clone();
                        if running {
                            this.confirm(
                                title.clone(),
                                "Both may use the same ports or files.".into(),
                                window,
                                cx,
                                move |this, cx| this.launch_now(project, Some(profile), cx),
                            );
                        } else {
                            this.launch(project, Some(profile), cx);
                        }
                    })),
            );
        }
        let key = id.clone();
        let active = session.status.is_active();
        let query_owned = query.to_owned();
        top = top.child(
            Button::new(SharedString::from(format!("log-{id}")))
                .ghost()
                .small()
                .icon(if expanded {
                    Glyph::ChevronUp
                } else {
                    Glyph::ChevronDown
                })
                .tooltip("Launch details and output")
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.activity.filter == HistoryFilter::Selected {
                        this.activity.filter = HistoryFilter::All;
                        this.activity.focused = None;
                    }
                    this.activity.toggle(&key, &query_owned, expanded, active);
                    cx.notify();
                })),
        );
        let mut card = column()
            .border_b_1()
            .border_color(rgb(BORDER))
            .gap_2()
            .py_3()
            .px_2()
            .child(top);
        if failed {
            let key = id.clone();
            let reason = reason_text(session).unwrap_or_else(|| match session.exit_code {
                Some(code) => format!("Exited with code {code}"),
                None => "Launch failed".into(),
            });
            card = card.child(
                row()
                    .gap_2()
                    .ml(px(40.))
                    .child(glyph(Glyph::TriangleAlert, 15., RED))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(13.))
                            .text_color(rgb(RED))
                            .child(reason),
                    )
                    .when(!expanded, |row| {
                        row.child(
                            Button::new(SharedString::from(format!("diagnose-{id}")))
                                .small()
                                .ghost()
                                .label("View details")
                                .icon(Glyph::ChevronDown)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.activity.toggle(&key, "", false, active);
                                    cx.notify();
                                })),
                        )
                    }),
            );
        } else if let Some(message) = reason_text(session) {
            card = card.child(
                div()
                    .text_size(px(13.))
                    .text_color(rgb(SOFT))
                    .ml(px(40.))
                    .child(message),
            );
        }
        if expanded {
            let fields = diagnostic_fields(session, entry, profile);
            let title = if session.terminal {
                "Terminal output"
            } else {
                "Output"
            };
            let log = plain_output(&session.output);
            let details = diagnostic_text(session, &fields, title, &log);
            let empty = log.trim().is_empty();
            let mut meta = column().gap_1().px_3().py_2().rounded_md().bg(rgb(PANEL));
            let mut timing = row().gap_3().flex_wrap();
            for (key, value) in fields {
                if key == "Output capture" || (key == "Execution" && !session.terminal) {
                    continue;
                }
                match key {
                    "Duration" | "Exit code" | "Started" | "Ended" => {
                        timing = timing.child(
                            row()
                                .gap_2()
                                .child(label(key))
                                .child(label(value).text_color(rgb(SOFT))),
                        );
                        continue;
                    }
                    _ => {}
                }
                let copy = match key {
                    "Working folder" => Some(("copy-folder", "Copy working folder")),
                    "Current folder" => Some(("copy-current-folder", "Copy current folder")),
                    "Executable" => Some(("copy-executable", "Copy executable path")),
                    _ => None,
                };
                let button = copy.map(|(prefix, title)| {
                    self.copy_button(format!("{prefix}-{id}"), title, value.clone(), cx)
                });
                meta = meta.child(
                    row()
                        .items_start()
                        .gap_3()
                        .child(label(key).w(px(116.)).flex_shrink_0())
                        .child(if copy.is_some() {
                            wrapped_path(&value, cx)
                        } else {
                            div()
                                .min_w_0()
                                .flex_1()
                                .text_size(px(13.))
                                .text_color(rgb(TEXT))
                                .when(!matches!(key, "Environment" | "Execution"), |field| {
                                    field.font_family(
                                        gpui_kit::component::Theme::global(cx)
                                            .mono_font_family
                                            .clone(),
                                    )
                                })
                                .child(value)
                        })
                        .children(button),
                );
            }
            if let Some(entry) = entry.filter(|item| item.folder_status.state != "available") {
                let project_id = entry.project.id.clone();
                let name = entry.project.name.clone();
                meta = meta.child(
                    row()
                        .gap_2()
                        .pt_1()
                        .child(label("Folder unavailable").text_color(rgb(AMBER)))
                        .child(
                            Button::new(SharedString::from(format!("locate-{id}")))
                                .small()
                                .label("Locate folder…")
                                .disabled(self.busy.project(&project_id) || self.refreshing)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.locate_project(
                                        project_id.clone(),
                                        name.clone(),
                                        window,
                                        cx,
                                    );
                                })),
                        ),
                );
            }
            let mut actions = row()
                .flex_wrap()
                .gap_2()
                .child(heading(title).text_size(px(13.)).flex_1());
            if failed
                && session.terminal
                && let (Some(entry), Some(profile)) = (entry, profile)
                && blocked(entry).is_none()
            {
                let project_id = entry.project.id.clone();
                let profile_id = profile.id.clone();
                actions = actions.child(
                    Button::new(SharedString::from(format!("capture-{id}")))
                        .small()
                        .secondary()
                        .icon(Glyph::RotateCw)
                        .label("Run with output…")
                        .tooltip("Run once in the background and capture output")
                        .disabled(
                            self.busy.project(&project_id)
                                || self.refreshing
                                || self.active(&project_id).is_some(),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.rerun_with_output(
                                project_id.clone(),
                                profile_id.clone(),
                                window,
                                cx,
                            )
                        })),
                );
            }
            if session.has_log {
                let id = id.clone();
                actions = actions.child(
                    Button::new(SharedString::from(format!("open-log-{id}")))
                        .small()
                        .ghost()
                        .icon(Glyph::FileText)
                        .label("Open full log")
                        .tooltip("Everything this session printed, in your text viewer")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let id = id.clone();
                            this.spawn_command(
                                move |core| commands::open_session_log(core, id),
                                |_, (), _| {},
                                cx,
                            );
                        })),
                );
            }
            for (name, data) in [("Copy output", log), ("Copy details", details)] {
                if data.trim().is_empty() {
                    continue;
                }
                actions = actions.child(
                    Button::new(SharedString::from(format!("{name}-{id}")))
                        .small()
                        .ghost()
                        .label(name)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(data.clone()));
                            this.notice = Some("Copied to clipboard.".into());
                            cx.notify();
                        })),
                );
            }
            card = card
                .child(meta.child(timing.mt_1().border_t_1().border_color(rgb(BORDER)).pt_2()))
                .child(actions);
            let input = self
                .activity
                .inputs
                .get(&id)
                .map(|(input, _)| self.input_row(&id, input, cx));
            if empty {
                return card
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(rgb(SOFT))
                            .child(output_hint(session)),
                    )
                    .children(input);
            }
            let search = self.search.read(cx).value();
            let output_el = render_output(&session.output, search.trim());
            let box_style = |el: Div| {
                el.p_3()
                    .bg(rgb(RAIL))
                    .rounded_md()
                    .text_size(px(13.))
                    .font_family(
                        gpui_kit::component::Theme::global(cx)
                            .mono_font_family
                            .clone(),
                    )
                    .child(output_el)
            };
            card = card.child(if let Some(handle) = self.activity.scrolls.get(&id) {
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .max_h(px(300.))
                    .rounded_md()
                    .bg(rgb(RAIL))
                    .child(
                        box_style(div())
                            .id(SharedString::from(format!("output-{id}")))
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(handle),
                    )
                    .vertical_scrollbar(handle)
            } else {
                div().child(
                    box_style(div())
                        .overflow_y_scrollbar()
                        .id(SharedString::from(format!("output-{id}")))
                        .max_h(px(300.)),
                )
            });
            card = card.children(input);
        }
        card
    }
}

pub(super) fn reason_text(session: &SessionInfo) -> Option<String> {
    session.message.as_deref().map(|message| {
        let cleaned = message
            .strip_suffix(" See the captured output below.")
            .unwrap_or(message);
        if let Some(launch) = &session.launch {
            display_project_text(cleaned, &launch.folder)
        } else {
            cleaned.to_owned()
        }
    })
}

pub(super) fn output_hint(session: &SessionInfo) -> &'static str {
    if !session.terminal {
        if session.status.is_active() {
            return "Waiting for output…";
        }
        return "No output";
    }
    match session.launch.as_ref().map(|launch| launch.capture_errors) {
        Some(false) => "Output stayed in the terminal",
        Some(true) if session.status.is_active() => "Errors appear here when the command finishes",
        Some(true) => "No errors captured",
        None => "No saved output",
    }
}

fn diagnostic_fields(
    session: &SessionInfo,
    entry: Option<&LibraryProject>,
    profile: Option<&codepad_core::LaunchProfile>,
) -> Vec<(&'static str, String)> {
    let mut fields = Vec::new();
    let saved = session.launch.as_ref();
    let current = entry
        .zip(profile)
        .filter(|_| saved.is_none())
        .map(|(entry, profile)| codepad_core::LaunchDetails::from_profile(&entry.project, profile));
    let launch = saved.or(current.as_ref());
    if let Some(details) = saved {
        fields.push(("Working folder", display_path(&details.folder)));
    }
    if let Some(entry) = entry
        && saved
            .is_none_or(|details| folder_key(&details.folder) != folder_key(&entry.project.path))
    {
        fields.push(("Current folder", display_path(&entry.project.path)));
    }
    if let Some(details) = launch {
        if let Some(build) = &details.build {
            fields.push((
                if saved.is_some() {
                    "Build command"
                } else {
                    "Current build"
                },
                display_project_text(build, &details.folder),
            ));
        }
        fields.push((
            if saved.is_some() {
                "Command"
            } else {
                "Current command"
            },
            display_project_text(&details.command, &details.folder),
        ));
    }
    if let Some(executable) = saved.and_then(|details| details.executable.as_deref()) {
        fields.push(("Executable", display_path(executable)));
    }
    let mode = if session.terminal {
        let host = saved.and_then(|details| details.terminal_kind.as_deref());
        host.map_or_else(
            || "External terminal".into(),
            |kind| format!("External terminal · {}", terminal::host_name(kind)),
        )
    } else if session.status == SessionStatus::Building
        || saved.is_some_and(|details| details.building)
    {
        "Background build".into()
    } else {
        "Background process".into()
    };
    fields.push(("Execution", mode));
    let capture = if session.terminal {
        match saved {
            Some(details) if details.capture_errors => "Standard error only",
            Some(_) => "Off · interactive terminal",
            None => "Not recorded",
        }
    } else {
        "Standard output and error"
    };
    fields.push(("Output capture", capture.to_owned()));
    if let Some(details) = saved
        && details.environment_count > 0
    {
        fields.push((
            "Environment",
            format!(
                "{} {}",
                details.environment_count,
                if details.environment_count == 1 {
                    "variable"
                } else {
                    "variables"
                }
            ),
        ));
    }
    fields.push(("Started", timestamp(session.started_at)));
    if let Some(end) = session.finished_at {
        fields.push(("Ended", timestamp(end)));
        if session.started_at > 0 {
            fields.push((
                "Duration",
                duration_text(end.saturating_sub(session.started_at)),
            ));
        }
    }
    if let Some(code) = session.exit_code {
        fields.push(("Exit code", code.to_string()));
    }
    fields
}

fn diagnostic_text(
    session: &SessionInfo,
    fields: &[(&str, String)],
    title: &str,
    log: &str,
) -> String {
    let mut lines = vec![format!(
        "{} · {} · {}",
        session.project_name,
        session.profile_name,
        session.status.as_str()
    )];
    if let Some(reason) = reason_text(session) {
        lines.push(reason);
    }
    lines.extend(
        fields
            .iter()
            .map(|(label, value)| format!("{label}: {value}")),
    );
    lines.push(if log.trim().is_empty() {
        output_hint(session).to_owned()
    } else {
        format!("{title}:\n{log}")
    });
    lines.join("\n")
}
#[cfg(test)]
mod tests {
    use super::*;
    use codepad_core::{LaunchDetails, LaunchProfile};

    fn color_at(highlights: &Highlights, offset: usize) -> Option<gpui_kit::Hsla> {
        highlights
            .iter()
            .find(|(range, _)| range.contains(&offset))
            .and_then(|(_, style)| style.color)
    }

    #[test]
    fn extended_colors_do_not_reset_or_embolden_the_following_text() {
        let red = Some(rgb(RED).into());
        let (text, highlights) = styled_output("\x1b[1;38;2;255;0;0mfail\x1b[0m ok", "");
        assert_eq!(text, "fail ok");
        assert_eq!(color_at(&highlights, 0), red);
        assert_eq!(highlights[0].1.font_weight, Some(FontWeight::BOLD));
        assert_eq!(color_at(&highlights, 5), None);
        let (_, highlights) = styled_output("\x1b[38;5;1mx", "");
        assert_eq!(color_at(&highlights, 0), red);
        assert_eq!(highlights[0].1.font_weight, None);
        assert_eq!(indexed_color(196), Some(RED));
        assert_eq!(indexed_color(46), Some(GREEN));
        assert_eq!(indexed_color(21), Some(BLUE));
        assert_eq!(indexed_color(236), Some(MUTED));
        assert_eq!(indexed_color(252), None);
        let (_, highlights) = styled_output("\x1b[31;48;5;21mx", "");
        assert_eq!(color_at(&highlights, 0), red);
    }

    #[test]
    fn output_collapses_carriage_returns_and_strips_other_escapes() {
        let raw = "\x1b[32mDownloading 10%\rDownloading 100%\r\nDone\x1b(B\x1b[m\r\n";
        let (text, highlights) = styled_output(raw, "");
        assert_eq!(text, "Downloading 100%\nDone\n");
        assert_eq!(color_at(&highlights, 0), Some(rgb(GREEN).into()));
        assert_eq!(plain_output(raw), "Downloading 100%\nDone\n");
        assert_eq!(plain_output("a\r\nb"), "a\nb");
        assert_eq!(plain_output("no returns"), "no returns");
    }

    #[test]
    fn durations_are_short_and_readable() {
        assert_eq!(duration_text(5), "5s");
        assert_eq!(duration_text(64), "1m 04s");
        assert_eq!(duration_text(3599), "59m 59s");
        assert_eq!(duration_text(7500), "2h 05m");
    }

    #[test]
    fn saved_failure_report_uses_launch_details_without_promising_missing_logs() {
        let project = Project {
            path: if cfg!(windows) {
                r"\\?\H:\Sample Projects\Example"
            } else {
                "/work/Example"
            }
            .into(),
            ..Default::default()
        };
        let profile = LaunchProfile {
            command: "uv".into(),
            args: "run example".into(),
            terminal: true,
            ..Default::default()
        };
        let mut session = SessionInfo {
            launch: Some(LaunchDetails::from_profile(&project, &profile)),
            started_at: 100,
            finished_at: Some(105),
            profile_id: "run".into(),
            id: "test".into(),
            project_id: "test".into(),
            project_name: "Example".into(),
            profile_name: "Launch".into(),
            terminal: true,
            can_stop: false,
            status: SessionStatus::Failed,
            exit_code: Some(1),
            message: Some("The command exited with code 1. See the captured output below.".into()),
            output: String::new(),
            url: None,
            has_log: false,
            accepts_input: false,
        };
        let fields = diagnostic_fields(&session, None, None);
        let report = diagnostic_text(&session, &fields, "Terminal output", "");
        assert!(report.contains("Command: uv run example"));
        assert!(report.contains("Duration: 5s"));
        assert!(report.contains("Exit code: 1"));
        assert!(report.contains("Output stayed in the terminal"));
        assert!(!report.contains("captured output below"));
        if cfg!(windows) {
            assert!(report.contains(r"Working folder: H:\Sample Projects\Example"));
        }
        session.launch.as_mut().unwrap().capture_errors = true;
        assert!(output_hint(&session).contains("No errors captured"));
        session.launch = None;
        assert!(output_hint(&session).contains("No saved output"));
    }
}
