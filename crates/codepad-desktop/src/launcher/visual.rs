use super::{Launcher, Page, style};
use codepad_core::{Core, LaunchProfile, LaunchSet, Project, SetEntry, commands};
use gpui_kit::{
    AppContext, Bounds, WindowBounds, WindowOptions, component::WindowExt, px, size,
    test::TestWindowExt,
};
use std::{fs, path::Path};

fn seed(core: &Core, root: &Path) {
    let projects = [
        ("Atlas Studio", "Web", "pnpm", "dev"),
        ("Orbit API", "Server", "cargo", "run"),
        ("Beacon", "Python", "python", "main.py"),
        ("Canvas Editor", "Desktop", "pnpm", "start"),
        ("Delta Indexer", "Rust", "cargo", "run --release"),
        ("Folio", "Web", "npm", "run dev"),
        ("Gateway", "Infra", "docker", "compose up"),
        ("Helix CLI", "Node", "node", "cli.mjs"),
        ("Lumen Desktop", "Desktop", "pnpm", "dev"),
    ];
    for (index, (name, category, command, args)) in projects.into_iter().enumerate() {
        let path = root
            .join("Development Projects")
            .join(name.to_lowercase().replace(' ', "-"));
        fs::create_dir_all(&path).unwrap();
        let profiles = [
            ("dev", "Development", args),
            ("test", "Tests", "test"),
            ("build", "Build", "build"),
        ]
        .into_iter()
        .take(if index == 0 || index == 4 { 3 } else { 1 })
        .map(|(id, name, args)| LaunchProfile {
            id: id.into(),
            name: name.into(),
            command: command.into(),
            args: args.into(),
            browser_url: if (index, id) == (1, "dev") {
                "http://localhost:8080".into()
            } else {
                String::new()
            },
            ..Default::default()
        })
        .collect();
        commands::save_project(
            core,
            Project {
                id: format!("proj-{index}"),
                name: name.into(),
                category: category.into(),
                group: if index < 6 {
                    "Development"
                } else {
                    "Utilities"
                }
                .into(),
                favorite: index < 2,
                path: path.to_string_lossy().into_owned(),
                profiles,
                default_profile_id: "dev".into(),
                ..Default::default()
            },
        )
        .unwrap();
        if index == 8 {
            fs::remove_dir(path).unwrap();
        }
    }
    commands::save_launch_set(
        core,
        LaunchSet {
            id: "local".into(),
            name: "Local development".into(),
            entries: [
                (1, "dev", true),
                (0, "build", true),
                (0, "dev", false),
                (2, "dev", false),
            ]
            .into_iter()
            .map(|(n, profile, wait)| SetEntry {
                project_id: format!("proj-{n}"),
                profile_id: profile.into(),
                wait,
            })
            .collect(),
        },
    )
    .unwrap();
    fs::write(root.join("history.json"),r#"[
      {"id":"session-0","projectId":"proj-0","projectName":"Atlas Studio","profileId":"dev","profileName":"Development","terminal":false,"canStop":false,"status":"finished","exitCode":0,"startedAt":1797131773,"finishedAt":1797131863,"output":"Build completed successfully."},
      {"id":"session-1","projectId":"proj-1","projectName":"Orbit API","profileId":"dev","profileName":"Development","terminal":false,"canStop":false,"status":"failed","exitCode":1,"startedAt":1797130983,"finishedAt":1797131073,"message":"The process exited with code 1.","hasLog":true,"output":"Starting local server…\n\u001b[31mError: Port 8080 is already in use.\u001b[0m\nChoose another port and restart the server."}
    ]"#).unwrap();
}

impl Launcher {
    fn show_running_site(&mut self) {
        let mut session = self.sessions[0].clone();
        session.id = "running".into();
        session.project_id = "proj-0".into();
        session.profile_id = "dev".into();
        session.status = codepad_core::SessionStatus::Running;
        session.can_stop = true;
        session.url = Some("http://localhost:4321/".into());
        self.sessions.insert(0, session);
    }

    fn prefer_zed(&mut self) {
        if let Some(tools) = &mut self.tools_catalog {
            tools.preferred_tool_id = tools
                .tools
                .iter()
                .find(|choice| choice.icon.is_some() && choice.tool.name == "Zed")
                .map(|choice| choice.tool.id.clone());
        }
    }
}

#[test]
#[ignore = "requires the native Windows graphics stack, run alone with --test-threads=1"]
fn offscreen_visuals() {
    let base = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target");
    let out = base.join("native-renders");
    std::fs::create_dir_all(&out).unwrap();
    let (changed, events) = async_channel::bounded(1);
    let fixture = tempfile::tempdir().unwrap();
    let core = Core::new(fixture.path().to_owned(), move || {
        let _ = changed.try_send(());
    })
    .unwrap();
    seed(&core, fixture.path());
    let dropped = ["Dashboard", "Backend"].map(|name| {
        let dir = fixture.path().join(name);
        fs::create_dir(&dir).unwrap();
        fs::write(
            dir.join("package.json"),
            r#"{"scripts":{"dev":"vite","test":"vitest"}}"#,
        )
        .unwrap();
        dir
    });
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            style::theme(cx);
            let narrow = std::env::var_os("CODEPAD_VISUAL_NARROW").is_some();
            let (width, height) = if narrow { (740., 540.) } else { (1100., 760.) };
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(width), px(height)),
                    cx,
                ))),
                show: false,
                focus: false,
                ..Default::default()
            };
            let task = gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| Launcher::new(core, events, window, cx))
            });
            cx.spawn(async move |cx| {
                let (handle, launcher) = task.await.unwrap();
                cx.update_window(handle, |_, window, _| {
                    window.resize(size(px(width), px(height)))
                })
                .unwrap();
                for name in [
                    "library",
                    "inspector",
                    "grid",
                    "grid-inspector",
                    "activity",
                    "editor",
                    "editor-advanced",
                    "settings",
                    "settings-full",
                    "shortcuts",
                    "sets",
                    "set-editor",
                    "scan",
                    "tools",
                    "quick",
                    "daylight",
                    "light-activity",
                    "tokyo-night",
                    "gruvbox",
                    "everforest",
                    "nord",
                    "empty",
                ] {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(190))
                        .await;
                    cx.update_window(handle, |_, window, cx| {
                        launcher.update(cx, |this, cx| {
                            this.close_editor();
                            this.selected = None;
                            this.quick = None;
                            window.close_all_dialogs(cx);
                            match name {
                                "inspector" | "grid-inspector" => this.inspect("proj-0".into(), cx),
                                "grid" => {
                                    this.preferences.list = false;
                                    this.show_running_site();
                                    this.prefer_zed();
                                }
                                "activity" | "light-activity" => {
                                    this.reset_page(Page::Activity, window, cx);
                                    this.activity.expanded.insert("session-1".into());
                                    if let Some(session) =
                                        this.sessions.iter_mut().find(|s| s.id == "session-0")
                                    {
                                        session.status = codepad_core::SessionStatus::Running;
                                        session.accepts_input = true;
                                        this.activity.expanded.insert("session-0".into());
                                    }
                                }
                                "editor" => this.edit(Some("proj-0"), window, cx),
                                "editor-advanced" => {
                                    this.edit(Some("proj-0"), window, cx);
                                    let editor = this.editor.clone().unwrap();
                                    editor.update(cx, |editor, _| editor.advanced = true);
                                }
                                "settings" | "settings-full" => {
                                    this.change_page(Page::Settings, window, cx)
                                }
                                "shortcuts" => {
                                    this.change_page(Page::Settings, window, cx);
                                    this.show_shortcuts(window, cx);
                                }
                                "sets" => this.change_page(Page::Sets, window, cx),
                                "set-editor" => {
                                    let view = this.sets_view.clone().unwrap();
                                    view.update(cx, |view, cx| {
                                        view.edit_set(Some("local"), window, cx)
                                    });
                                }
                                "tools" => this.change_page(Page::Tools, window, cx),
                                "quick" => this.open_quick(window, cx),
                                "scan" => {
                                    this.reset_page(Page::Scan, window, cx);
                                    this.open_scanner(dropped.to_vec(), window, cx);
                                }
                                "daylight" => {
                                    this.reset_page(Page::Library, window, cx);
                                    this.preferences.list = true;
                                    this.preferences.dense = true;
                                    this.prefer_zed();
                                    style::apply_theme("Daylight", cx);
                                }
                                "tokyo-night" | "gruvbox" | "everforest" | "nord" => {
                                    this.reset_page(Page::Library, window, cx);
                                    this.preferences.list = true;
                                    this.preferences.dense = false;
                                    let theme_name = match name {
                                        "tokyo-night" => "Tokyo Night",
                                        "gruvbox" => "Gruvbox",
                                        "everforest" => "Everforest",
                                        _ => "Nord",
                                    };
                                    style::apply_theme(theme_name, cx);
                                    this.inspect("proj-0".into(), cx);
                                }
                                "empty" => {
                                    this.reset_page(Page::Library, window, cx);
                                    style::apply_theme("Graphite", cx);
                                    this.projects.clear();
                                }
                                _ => {}
                            }
                            cx.notify();
                        });
                    })
                    .unwrap();
                    let tall = if matches!(name, "settings-full" | "editor-advanced") {
                        1500.
                    } else {
                        height
                    };
                    cx.update_window(handle, |_, window, cx| {
                        window.resize(size(px(width), px(tall)));
                        window.render_frame(cx);
                    })
                    .unwrap();
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(if name == "shortcuts" {
                            700
                        } else {
                            150
                        }))
                        .await;
                    cx.update_window(handle, |_, window, cx| {
                        assert_eq!(window.has_active_dialog(cx), name == "shortcuts", "{name}");
                        window.render_frame(cx);
                        let img = window.render_to_image().unwrap();
                        img.save(out.join(format!("{name}-{width}.png"))).unwrap();
                        window.close_all_dialogs(cx);
                    })
                    .unwrap();
                    if name == "shortcuts" {
                        for _ in 0..2 {
                            cx.update_window(handle, |_, window, cx| window.render_frame(cx))
                                .unwrap();
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(500))
                                .await;
                        }
                    }
                }
                drop(fixture);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
}
