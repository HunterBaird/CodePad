use super::{
    editor::{field, input, value},
    *,
};
use codepad_core::{IconFormat, Tool, ToolChoice, ToolIcon, ToolList};
use gpui_kit::{
    AnyElement, App, EventEmitter, Global, Image, ImageFormat, PathPromptOptions, PromptLevel,
    component::checkbox::Checkbox, img,
};
use std::collections::HashMap;
use std::path::PathBuf;

type ImageKey = (String, u32, [u8; 3]);

#[derive(Default)]
struct ToolImages(HashMap<ImageKey, (Arc<ToolIcon>, Arc<Image>)>);

impl Global for ToolImages {}

fn tool_image(icon: &ToolIcon, size: u32, text: [u8; 3]) -> Image {
    let format = match icon.format {
        IconFormat::Png => ImageFormat::Png,
        IconFormat::Ico => ImageFormat::Ico,
        IconFormat::Svg => ImageFormat::Svg,
    };
    scaled(icon, size * 2, text).map_or_else(
        || Image::from_bytes(format, icon.bytes.clone()),
        |png| Image::from_bytes(ImageFormat::Png, png),
    )
}

fn lift_mark(picture: &mut image::RgbaImage, text: [u8; 3]) {
    const TILE: u8 = 72;
    let (mut visible, mut dark, mut light) = (0_u32, 0_u32, 0_u32);
    for pixel in picture.pixels().filter(|pixel| pixel[3] > 200) {
        let [r, g, b, _] = pixel.0;
        if r.max(g).max(b) - r.min(g).min(b) > 24 {
            return;
        }
        visible += 1;
        dark += u32::from(g < TILE);
        light += u32::from(g > 200);
    }
    if dark * 2 < visible || light * 50 < visible {
        return;
    }
    for pixel in picture.pixels_mut() {
        let strength = u32::from(pixel[1].saturating_sub(TILE)) * 255 / u32::from(255 - TILE);
        let alpha = strength * u32::from(pixel[3]) / 255;
        *pixel = image::Rgba([text[0], text[1], text[2], alpha as u8]);
    }
}

fn scaled(icon: &ToolIcon, size: u32, text: [u8; 3]) -> Option<Vec<u8>> {
    if icon.format == IconFormat::Svg {
        return None;
    }
    let mut picture = image::load_from_memory(&icon.bytes).ok()?.into_rgba8();
    lift_mark(&mut picture, text);
    let visible = |(x, y, pixel): (u32, u32, &image::Rgba<u8>)| (pixel[3] > 16).then_some((x, y));
    let (mut left, mut top, mut right, mut bottom) = (u32::MAX, u32::MAX, 0, 0);
    for (x, y) in picture.enumerate_pixels().filter_map(visible) {
        (left, right) = (left.min(x), right.max(x));
        (top, bottom) = (top.min(y), bottom.max(y));
    }
    if left > right {
        return None;
    }
    let (width, height) = (right - left + 1, bottom - top + 1);
    let side = width.max(height);
    let mut square = image::RgbaImage::new(side, side);
    let content = image::imageops::crop(&mut picture, left, top, width, height).to_image();
    image::imageops::overlay(
        &mut square,
        &content,
        i64::from((side - width) / 2),
        i64::from((side - height) / 2),
    );
    let square =
        image::imageops::resize(&square, size, size, image::imageops::FilterType::Lanczos3);
    let mut png = std::io::Cursor::new(Vec::new());
    square.write_to(&mut png, image::ImageFormat::Png).ok()?;
    Some(png.into_inner())
}

pub(super) fn tool_icon(
    choice: &ToolChoice,
    size: f32,
    color: ColorToken,
    cx: &mut App,
) -> AnyElement {
    let symbol = if choice.tool.terminal {
        Glyph::SquareTerminal
    } else {
        Glyph::AppWindow
    };
    let Some(icon) = &choice.icon else {
        return glyph(symbol, size, color).into_any_element();
    };
    let text = rgb(TEXT);
    let text = [text.r, text.g, text.b].map(|part| (part * 255.).round() as u8);
    let key = (choice.tool.id.clone(), size as u32, text);
    let images = &mut cx.default_global::<ToolImages>().0;
    let image = match images.get(&key) {
        Some((source, image)) if Arc::ptr_eq(source, icon) => image.clone(),
        _ => {
            let image = Arc::new(tool_image(icon, size as u32, text));
            images.insert(key, (icon.clone(), image.clone()));
            image
        }
    };
    img(image)
        .size(px(size))
        .flex_shrink_0()
        .with_fallback(move || glyph(symbol, size, color).into_any_element())
        .into_any_element()
}

struct ToolDraft {
    id: String,
    name: Entity<InputState>,
    command: Entity<InputState>,
    args: Entity<InputState>,
    terminal: bool,
    preferred: bool,
}

pub(super) enum ToolsEvent {
    CatalogLoaded(ToolList),
    OpenWith { project_id: String, tool_id: String },
    BackToProject(String),
    Notice(String),
    Error(Option<String>),
}

impl EventEmitter<ToolsEvent> for ToolsView {}

pub(super) struct ToolsView {
    core: Arc<Core>,
    catalog: Option<ToolList>,
    scanning: bool,
    pending: bool,
    draft: Option<ToolDraft>,
    project: Option<LibraryProject>,
}

pub(super) fn project_tools_available(entry: &LibraryProject) -> bool {
    !entry.project.needs_review && entry.folder_status.state == "available"
}

impl ToolsView {
    pub(super) fn new(
        core: Arc<Core>,
        catalog: Option<ToolList>,
        project: Option<LibraryProject>,
    ) -> Self {
        Self {
            core,
            catalog,
            scanning: false,
            pending: false,
            draft: None,
            project,
        }
    }

    pub(super) fn set_target(
        &mut self,
        project: Option<LibraryProject>,
        catalog: Option<ToolList>,
        cx: &mut Context<Self>,
    ) {
        self.project = project;
        if let Some(catalog) = catalog {
            self.catalog = Some(catalog);
        }
        self.draft = None;
        cx.notify();
    }

    pub(super) fn load(&mut self, cx: &mut Context<Self>) {
        if self.scanning {
            return;
        }
        self.scanning = true;
        cx.emit(ToolsEvent::Error(None));
        let core = self.core.clone();
        let scan = cx.background_spawn(async move { commands::list_tools(&core) });
        cx.spawn(async move |view, cx| {
            let result = scan.await;
            let _ = view.update(cx, |this, cx| {
                this.scanning = false;
                match result {
                    Ok(catalog) => {
                        this.catalog = Some(catalog.clone());
                        cx.emit(ToolsEvent::CatalogLoaded(catalog));
                    }
                    Err(error) => cx.emit(ToolsEvent::Error(Some(error))),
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
        cx.emit(ToolsEvent::Error(None));
        let core = self.core.clone();
        let task = cx.background_spawn(async move { action(&core) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.pending = false;
                match result {
                    Ok(value) => success(this, value, cx),
                    Err(error) => cx.emit(ToolsEvent::Error(Some(error))),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn pick_executable(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending {
            return;
        }
        self.pending = true;
        cx.emit(ToolsEvent::Error(None));
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose a tool executable".into()),
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = prompt.await;
            let _ = view.update_in(cx, |this, window, cx| {
                this.pending = false;
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next()
                            && let Some(draft) = &this.draft
                        {
                            draft.command.update(cx, |input, cx| {
                                input.set_value(external_path(&path.to_string_lossy()), window, cx)
                            });
                        }
                    }
                    Ok(Err(error)) => cx.emit(ToolsEvent::Error(Some(error.to_string()))),
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn edit_tool(&mut self, id: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let catalog = self.catalog.as_ref();
        let preferred = catalog.and_then(|list| list.preferred_tool_id.as_deref());
        let existing = catalog.and_then(|list| {
            list.tools
                .iter()
                .find(|choice| choice.custom && Some(choice.tool.id.as_str()) == id)
        });
        if id.is_some() && existing.is_none() {
            return;
        }
        let tool = existing.map(|choice| &choice.tool);
        let draft = ToolDraft {
            id: id.unwrap_or_default().to_owned(),
            name: input(tool.map_or("", |tool| &tool.name), "Tool name", window, cx),
            command: input(
                tool.map_or("", |tool| &tool.command),
                "Executable or application path",
                window,
                cx,
            ),
            args: input(
                tool.map_or("{project}", |tool| &tool.args),
                "{project}",
                window,
                cx,
            ),
            terminal: tool.is_some_and(|tool| tool.terminal),
            preferred: id == preferred,
        };
        draft.name.update(cx, |state, cx| state.focus(window, cx));
        cx.emit(ToolsEvent::Error(None));
        self.draft = Some(draft);
        cx.notify();
    }

    fn save_tool(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = &self.draft else {
            return;
        };
        let tool = Tool {
            id: draft.id.clone(),
            name: value(&draft.name, cx),
            command: value(&draft.command, cx),
            args: value(&draft.args, cx),
            terminal: draft.terminal,
        };
        let preferred = draft.preferred;
        self.perform(
            move |core| commands::save_tool(core, tool, preferred),
            |this, (), cx| {
                this.draft = None;
                cx.emit(ToolsEvent::Notice("Tool saved".into()));
                this.load(cx);
            },
            cx,
        );
    }

    fn remove_tool(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending {
            return;
        }
        self.pending = true;
        let prompt = window.prompt(
            PromptLevel::Warning,
            "Remove custom tool?",
            None,
            &["Cancel", "Continue"],
            cx,
        );
        cx.spawn(async move |view, cx| {
            let accepted = matches!(prompt.await, Ok(1));
            let _ = view.update(cx, |this, cx| {
                this.pending = false;
                if accepted {
                    this.perform(
                        move |core| commands::remove_tool(core, id),
                        |this, (), cx| {
                            this.draft = None;
                            cx.emit(ToolsEvent::Notice("Tool removed".into()));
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

    fn tool_form(&self, draft: &ToolDraft, cx: &mut Context<Self>) -> Div {
        let busy = self.pending || self.scanning;
        let mut actions = row()
            .flex_wrap()
            .gap_2()
            .child(
                Button::new("save-tool")
                    .primary()
                    .label("Save tool")
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, _, cx| this.save_tool(cx))),
            )
            .child(
                Button::new("cancel-tool")
                    .label("Cancel")
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.draft = None;
                        cx.emit(ToolsEvent::Error(None));
                        cx.notify();
                    })),
            );
        if !draft.id.is_empty() {
            let id = draft.id.clone();
            actions = actions.child(
                Button::new("remove-tool")
                    .danger()
                    .label("Remove tool")
                    .disabled(busy)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.remove_tool(id.clone(), window, cx)
                    })),
            );
        }
        tile()
            .gap_3()
            .p_4()
            .child(heading(if draft.id.is_empty() {
                "Add a custom tool"
            } else {
                "Edit custom tool"
            }))
            .child(field("Name", "tool-name", &draft.name, busy))
            .child(field("Command", "tool-command", &draft.command, busy))
            .child(
                Button::new("browse-tool")
                    .small()
                    .label("Browse…")
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| this.pick_executable(window, cx))),
            )
            .child(field("Arguments", "tool-args", &draft.args, busy))
            .child(
                row()
                    .flex_wrap()
                    .gap_3()
                    .child(
                        Checkbox::new("tool-terminal")
                            .label("Run in terminal")
                            .checked(draft.terminal)
                            .disabled(busy)
                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                if let Some(draft) = &mut this.draft {
                                    draft.terminal = *checked;
                                    cx.notify();
                                }
                            })),
                    )
                    .child(
                        Checkbox::new("tool-preferred")
                            .label("Preferred tool")
                            .checked(draft.preferred)
                            .disabled(busy)
                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                if let Some(draft) = &mut this.draft {
                                    draft.preferred = *checked;
                                    cx.notify();
                                }
                            })),
                    ),
            )
            .child(actions)
    }

    fn tool_row(
        &self,
        choice: &ToolChoice,
        preferred: bool,
        project: Option<&LibraryProject>,
        cx: &mut Context<Self>,
    ) -> Div {
        let tool = &choice.tool;
        let busy = self.pending || self.scanning;
        let prefer_id = tool.id.clone();
        let mut item = row()
            .gap_3()
            .child(
                row()
                    .flex_shrink_0()
                    .size(px(30.))
                    .justify_center()
                    .child(tool_icon(choice, 24., MUTED, cx)),
            )
            .child(
                column()
                    .min_w_0()
                    .flex_1()
                    .gap_1()
                    .child(
                        row()
                            .gap_2()
                            .child(heading(tool.name.clone()).min_w_0())
                            .when(choice.custom, |r| r.child(label("Custom")))
                            .when(!choice.available, |r| {
                                r.child(label("Unavailable").text_color(rgb(AMBER)))
                            }),
                    )
                    .child(wrapped_path(&display_path(&tool.command), cx)),
            )
            .child(
                Button::new(SharedString::from(format!("prefer-{}", tool.id)))
                    .small()
                    .ghost()
                    .icon(glyph(
                        if preferred {
                            Glyph::StarFill
                        } else {
                            Glyph::Star
                        },
                        16.,
                        if preferred { AMBER } else { MUTED },
                    ))
                    .tooltip(if preferred {
                        "Preferred tool"
                    } else {
                        "Make preferred"
                    })
                    .disabled(busy || preferred)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let id = prefer_id.clone();
                        this.perform(
                            move |core| commands::prefer_tool(core, id),
                            |this, (), cx| this.load(cx),
                            cx,
                        );
                    })),
            );
        if choice.custom {
            let id = tool.id.clone();
            item = item.child(
                Button::new(SharedString::from(format!("edit-tool-{id}")))
                    .small()
                    .label("Edit")
                    .disabled(busy)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.edit_tool(Some(&id), window, cx)
                    })),
            );
        }
        if let Some(project) = project {
            let id = tool.id.clone();
            let project_id = project.project.id.clone();
            item = item.child(
                Button::new(SharedString::from(format!("open-tool-{id}")))
                    .small()
                    .primary()
                    .label("Open")
                    .disabled(busy || !choice.available || !project_tools_available(project))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(ToolsEvent::OpenWith {
                            project_id: project_id.clone(),
                            tool_id: id.clone(),
                        });
                    })),
            );
        }
        column()
            .border_b_1()
            .border_color(rgb(BORDER))
            .py_3()
            .child(item)
    }
}

impl Render for ToolsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.pending || self.scanning;
        let content = if let Some(draft) = &self.draft {
            self.tool_form(draft, cx)
        } else {
            let mut list = column().gap_1().child(
                row()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        heading(
                            self.project
                                .as_ref()
                                .map_or_else(SharedString::default, |entry| {
                                    format!("Open {} with", entry.project.name).into()
                                }),
                        )
                        .flex_1(),
                    )
                    .child(
                        Button::new("rescan-tools")
                            .icon(Glyph::RefreshCw)
                            .small()
                            .label(if self.scanning {
                                "Scanning…"
                            } else {
                                "Rescan"
                            })
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| this.load(cx))),
                    )
                    .child(
                        Button::new("add-tool")
                            .icon(Glyph::Plus)
                            .small()
                            .primary()
                            .label("Add tool")
                            .disabled(busy)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.edit_tool(None, window, cx)),
                            ),
                    ),
            );
            if let Some(project) = &self.project {
                let id = project.project.id.clone();
                list = list.child(
                    Button::new("tools-back-to-project")
                        .small()
                        .ghost()
                        .label("Back to project")
                        .disabled(self.pending)
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(ToolsEvent::BackToProject(id.clone()));
                        })),
                );
            }
            if let Some(catalog) = &self.catalog {
                if catalog.tools.is_empty() && !self.scanning {
                    list = list.child(label("No tools found"));
                }
                for choice in &catalog.tools {
                    let preferred =
                        catalog.preferred_tool_id.as_deref() == Some(choice.tool.id.as_str());
                    list = list.child(self.tool_row(choice, preferred, self.project.as_ref(), cx));
                }
            }
            list
        };
        column().flex_1().min_h_0().child(
            div()
                .overflow_y_scrollbar()
                .id("tools-scroll")
                .flex_1()
                .min_h_0()
                .child(column().p_5().max_w(px(840.)).child(content)),
        )
    }
}

impl Launcher {
    pub(super) fn load_tools(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = self.tools_view.clone() {
            view.update(cx, |view, cx| view.load(cx));
            return;
        }
        if self.tools_scanning {
            return;
        }
        self.tools_scanning = true;
        self.error = None;
        let core = self.core.clone();
        let scan = cx.background_spawn(async move { commands::list_tools(&core) });
        cx.spawn(async move |view, cx| {
            let result = scan.await;
            let _ = view.update(cx, |this, cx| {
                this.tools_scanning = false;
                match result {
                    Ok(catalog) => this.tools_catalog = Some(catalog),
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn ensure_tools(&mut self, cx: &mut Context<Self>) {
        if self.tools_catalog.is_none() {
            self.load_tools(cx);
        }
    }

    pub(super) fn open_tools(
        &mut self,
        project_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let project = project_id.and_then(|id| {
            self.projects
                .iter()
                .find(|entry| entry.project.id == id)
                .cloned()
        });
        let catalog = self.tools_catalog.clone();
        if let Some(view) = self.tools_view.clone() {
            view.update(cx, |view, cx| {
                view.set_target(project, catalog, cx);
                view.load(cx);
            });
            return;
        }
        let core = self.core.clone();
        let view = cx.new(|_| ToolsView::new(core, catalog, project));
        let sub = cx.subscribe_in(&view, window, |this, _, event, window, cx| match event {
            ToolsEvent::CatalogLoaded(catalog) => {
                this.tools_catalog = Some(catalog.clone());
                cx.notify();
            }
            ToolsEvent::OpenWith {
                project_id,
                tool_id,
            } => this.open_with(project_id.clone(), tool_id.clone(), cx),
            ToolsEvent::BackToProject(id) => {
                let id = id.clone();
                this.change_page(Page::Library, window, cx);
                this.inspect(id, cx);
            }
            ToolsEvent::Notice(msg) => {
                this.notice = Some(msg.clone());
                cx.notify();
            }
            ToolsEvent::Error(err) => {
                if this.page == Page::Tools {
                    this.error = err.clone();
                    cx.notify();
                }
            }
        });
        view.update(cx, |view, cx| view.load(cx));
        self.tools_view = Some(view);
        self._tools_events = Some(sub);
    }

    pub(super) fn pick_action_path(
        &mut self,
        title: String,
        directory: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.busy.modal {
            return;
        }
        self.busy.modal = true;
        self.error = None;
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: !directory,
            directories: directory,
            multiple: false,
            prompt: Some(title.into()),
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = prompt.await;
            let _ = view.update_in(cx, |this, window, cx| {
                this.busy.modal = false;
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            action(this, path, window, cx);
                        }
                    }
                    Ok(Err(error)) => this.error = Some(error.to_string()),
                    Ok(Ok(None)) | Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn preferred_tool(&self) -> Option<&Tool> {
        self.preferred_choice().map(|choice| &choice.tool)
    }

    pub(super) fn preferred_choice(&self) -> Option<&ToolChoice> {
        let catalog = self.tools_catalog.as_ref()?;
        let preferred = catalog.preferred_tool_id.as_ref()?;
        catalog
            .tools
            .iter()
            .find(|choice| choice.available && &choice.tool.id == preferred)
    }

    pub(super) fn open_tools_for(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reset_page(Page::Tools, window, cx);
        self.open_tools(Some(id), window, cx);
        cx.notify();
    }

    pub(super) fn open_with(
        &mut self,
        project_id: String,
        tool_id: String,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self
            .projects
            .iter()
            .find(|entry| entry.project.id == project_id)
        else {
            return;
        };
        if !project_tools_available(entry) || self.refreshing {
            return;
        }
        let Some(tool) = self.tools_catalog.as_ref().and_then(|catalog| {
            catalog
                .tools
                .iter()
                .find(|choice| choice.available && choice.tool.id == tool_id)
        }) else {
            return;
        };
        let notice = format!("Opened {} with {}", entry.project.name, tool.tool.name);
        let target = project_id.clone();
        self.perform_project(
            target,
            move |core| commands::open_with(core, project_id, tool_id),
            move |this, (), _| this.notice = Some(notice),
            cx,
        );
    }

    pub(super) fn inspector_tools(&self, entry: &LibraryProject, cx: &mut Context<Self>) -> Div {
        let mut actions = row().flex_wrap().gap_2();
        if let Some(catalog) = &self.tools_catalog {
            for choice in catalog
                .tools
                .iter()
                .filter(|choice| choice.available)
                .take(6)
            {
                let id = choice.tool.id.clone();
                let project_id = entry.project.id.clone();
                let preferred = catalog.preferred_tool_id.as_deref() == Some(id.as_str());
                let title = if preferred {
                    format!("{} · Preferred", choice.tool.name)
                } else {
                    choice.tool.name.clone()
                };
                actions = actions.child(
                    Button::new(SharedString::from(format!("inspector-tool-{id}")))
                        .small()
                        .accessibility_label(title.clone())
                        .child(
                            row()
                                .gap_2()
                                .child(tool_icon(choice, 16., MUTED, cx))
                                .child(title),
                        )
                        .disabled(self.busy.modal || self.refreshing || self.tools_scanning)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_with(project_id.clone(), id.clone(), cx)
                        })),
                );
            }
        }
        let id = entry.project.id.clone();
        column().gap_2().child(heading("Open with").mt_3()).child(
            actions.child(
                Button::new("manage-tools")
                    .small()
                    .label("Manage tools…")
                    .disabled(self.busy.modal)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_tools_for(id.clone(), window, cx);
                    })),
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use codepad_core::FolderStatus;
    use gpui_kit::{TestAppContext, base::Root, size, test::TestWindowExt};

    #[test]
    fn tool_and_git_actions_require_review_and_an_available_folder() {
        let mut entry = LibraryProject {
            project: Project {
                needs_review: true,
                ..Project::default()
            },
            folder_status: FolderStatus {
                state: "available",
                message: None,
            },
        };
        assert!(!project_tools_available(&entry));
        entry.project.needs_review = false;
        assert!(project_tools_available(&entry));
        entry.folder_status.state = "missing";
        assert!(!project_tools_available(&entry));
    }

    #[gpui_kit::test]
    fn custom_tool_form_saves_and_clears_preferred_tool(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let core = Core::new(folder.path().to_owned(), || {}).unwrap();
        let (_sender, events) = async_channel::bounded(1);
        cx.update(gpui_kit::init);
        cx.update(theme);
        let window = cx.open_window(size(px(1100.), px(900.)), |window, cx| {
            let launcher = cx.new(|cx| Launcher::new(core.clone(), events, window, cx));
            Root::new(launcher, window, cx)
        });
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click("Tools", cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click("add-tool", cx);
            window.click("tool-name", cx);
            window.input("Test editor", cx);
            window.click("tool-command", cx);
            window.input("codepad-test-editor", cx);
            window.click("save-tool", cx);
        })
        .unwrap();
        cx.run_until_parked();
        let catalog = commands::list_tools(&core).unwrap();
        let id = catalog.preferred_tool_id.unwrap();
        let choice = catalog
            .tools
            .iter()
            .find(|choice| choice.tool.id == id)
            .unwrap();
        assert!(choice.custom);
        assert_eq!(choice.tool.name, "Test editor");
        assert_eq!(choice.tool.args, "{project}");
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click(SharedString::from(format!("edit-tool-{id}")), cx);
            window.render_frame(cx);
            window.click("tool-preferred", cx);
            window.render_frame(cx);
            window.click("save-tool", cx);
        })
        .unwrap();
        cx.run_until_parked();
        assert!(
            commands::list_tools(&core)
                .unwrap()
                .preferred_tool_id
                .is_none()
        );
    }
}

#[cfg(test)]
mod icon_tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    fn icon(picture: &RgbaImage) -> ToolIcon {
        let mut png = std::io::Cursor::new(Vec::new());
        picture.write_to(&mut png, image::ImageFormat::Png).unwrap();
        ToolIcon {
            format: IconFormat::Png,
            bytes: png.into_inner(),
        }
    }

    fn drawn(picture: &RgbaImage) -> RgbaImage {
        let png = scaled(&icon(picture), 32, [1, 2, 3]).unwrap();
        image::load_from_memory(&png).unwrap().into_rgba8()
    }

    #[test]
    fn tool_icons_lose_margins_and_dark_tiles_but_keep_their_colors() {
        let bar = RgbaImage::from_fn(64, 64, |x, y| {
            let inside = (16..48).contains(&x) && (24..40).contains(&y);
            Rgba(if inside { [200, 0, 0, 255] } else { [0; 4] })
        });
        let result = drawn(&bar);
        assert_eq!(result.dimensions(), (32, 32));
        assert_eq!(result.get_pixel(0, 16), &Rgba([200, 0, 0, 255]));
        assert_eq!(result.get_pixel(16, 1)[3], 0);

        let tile = |mark: [u8; 4]| {
            RgbaImage::from_fn(64, 64, |x, y| {
                let inside = (16..48).contains(&x) && (16..48).contains(&y);
                Rgba(if inside { mark } else { [20, 20, 20, 255] })
            })
        };
        let result = drawn(&tile([255; 4]));
        assert_eq!(result.get_pixel(0, 0), &Rgba([1, 2, 3, 255]));

        let result = drawn(&tile([0, 120, 255, 255]));
        assert_eq!(result.get_pixel(0, 0), &Rgba([20, 20, 20, 255]));
        assert_eq!(result.get_pixel(16, 16), &Rgba([0, 120, 255, 255]));

        assert!(scaled(&icon(&RgbaImage::new(8, 8)), 32, [0; 3]).is_none());
        let broken = ToolIcon {
            format: IconFormat::Ico,
            bytes: b"broken".to_vec(),
        };
        assert!(scaled(&broken, 32, [0; 3]).is_none());
    }
}
