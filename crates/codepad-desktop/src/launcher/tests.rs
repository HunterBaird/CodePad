use super::Launcher;
use codepad_core::{Core, LaunchProfile, Project, commands};
use gpui_kit::{
    AppContext, Pixels, Point, TestAppContext, Window, base::Root, point, px, size,
    test::TestWindowExt,
};

fn test_core(folder: &tempfile::TempDir) -> (std::sync::Arc<Core>, async_channel::Receiver<()>) {
    let scheduler_thread = std::thread::current().id();
    let (changed, events) = async_channel::bounded(1);
    let core = Core::new(folder.path().to_owned(), move || {
        if std::thread::current().id() == scheduler_thread {
            let _ = changed.try_send(());
        }
    })
    .unwrap();
    (core, events)
}

fn project(folder: &tempfile::TempDir, name: &str, id: &str) -> Project {
    Project {
        id: id.into(),
        name: name.into(),
        path: folder.path().to_string_lossy().into_owned(),
        profiles: vec![LaunchProfile {
            id: "run".into(),
            name: "Run".into(),
            command: "codepad-missing-test-executable".into(),
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn open_launcher(
    cx: &mut TestAppContext,
    core: &std::sync::Arc<Core>,
    events: async_channel::Receiver<()>,
    width: f32,
    height: f32,
) -> gpui_kit::WindowHandle<Root> {
    cx.update(gpui_kit::init);
    cx.update(super::style::theme);
    let window = cx.open_window(size(px(width), px(height)), |window, cx| {
        let launcher = cx.new(|cx| Launcher::new(core.clone(), events, window, cx));
        Root::new(launcher, window, cx)
    });
    cx.run_until_parked();
    window
}

#[gpui_kit::test]
fn search_filters_launch_buttons_and_switches_to_activity(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    for (name, id) in [("Alpha", "first"), ("Beta", "second")] {
        commands::save_project(&core, project(&folder, name, id)).unwrap();
    }
    let window = open_launcher(cx, &core, events, 740., 540.);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("launch-first").visible());
        assert!(window.find("launch-second").visible());
        window.click("search", cx);
        window.input("ALPHA", cx);
        assert!(window.find("launch-first").visible());
        assert!(window.try_find("launch-second").is_none());
        window.click("Activity", cx);
        assert!(window.try_find("launch-first").is_none());
        window.click("Library", cx);
        assert!(window.find("launch-first").visible());
    })
    .unwrap();
}
#[gpui_kit::test]
fn older_terminal_failures_offer_capture_without_rerunning_automatically(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("history.json"), r#"[{
      "id":"legacy","projectId":"first","projectName":"Example","profileId":"run","profileName":"Run",
      "startedAt":100,"finishedAt":105,"status":"failed","terminal":true,"canStop":false,
      "exitCode":1,"message":"The command exited with code 1. See the captured output below.","output":""
    }]"#).unwrap();
    let (core, events) = test_core(&folder);
    let mut example = project(&folder, "Example", "first");
    example.profiles[0].terminal = true;
    commands::save_project(&core, example).unwrap();
    let window = open_launcher(cx, &core, events, 740., 540.);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("Activity", cx);
        window.click("diagnose-legacy", cx);
        assert!(window.find("capture-legacy").visible());
        assert!(window.find("Copy details-legacy").visible());
        assert!(window.try_find("Copy output-legacy").is_none());
    })
    .unwrap();
    assert_eq!(commands::list_sessions(&core).unwrap().sessions.len(), 1);
}
#[gpui_kit::test]
fn activity_keeps_the_launch_folder_after_relocation(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    let before = folder.path().join("Sample workspace");
    let after = folder.path().join("Moved project");
    std::fs::create_dir(&before).unwrap();
    let mut example = project(&folder, "Example", "first");
    example.path = before.to_string_lossy().into_owned();
    let saved = commands::save_project(&core, example).unwrap();
    let old_path = codepad_core::display_path(&saved.path);
    assert!(commands::launch_project(&core, saved.id.clone(), None).is_err());
    let session = commands::list_sessions(&core).unwrap().sessions.remove(0);
    std::fs::rename(&before, &after).unwrap();
    commands::relocate_project(&core, saved.id, after.to_string_lossy().into_owned()).unwrap();
    let new_path = codepad_core::display_path(&after.canonicalize().unwrap().to_string_lossy());
    let window = open_launcher(cx, &core, events, 740., 540.);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("Activity", cx);
        window.click("search", cx);
        window.input(&old_path.replace('\\', "/"), cx);
        let control = |name: &str| gpui_kit::SharedString::from(format!("{name}-{}", session.id));
        window.click(control("log"), cx);
        window.click(control("copy-folder"), cx);
        assert_eq!(cx.read_from_clipboard().unwrap().text(), Some(old_path));
        window.click(control("copy-current-folder"), cx);
        assert_eq!(cx.read_from_clipboard().unwrap().text(), Some(new_path));
        assert!(window.try_find(control("locate")).is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn changing_an_available_folder_previews_both_paths_and_preserves_files(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    let before = folder.path().join("First project");
    let after = folder.path().join("Dev's new folder");
    std::fs::create_dir(&before).unwrap();
    std::fs::create_dir(&after).unwrap();
    let mut original = project(&folder, "Example", "first");
    original.path = before.to_string_lossy().into_owned();
    original.profiles[0].args = format!(
        "\"{}\"",
        before.canonicalize().unwrap().join("main.py").display()
    );
    let saved = commands::save_project(&core, original).unwrap();
    let window = open_launcher(cx, &core, events, 1100., 760.);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("details-first", cx);
        assert!(window.try_find("locate-folder").is_none());
        assert!(window.find("inspector-menu-first").visible());
    })
    .unwrap();
    window
        .update(cx, |root, window, cx| {
            let launcher = root.view().clone().downcast::<Launcher>().unwrap();
            launcher.update(cx, |this, cx| {
                this.locate_project("first".into(), "Example".into(), window, cx)
            });
        })
        .unwrap();
    cx.simulate_path_prompt_response(|options| {
        assert!(options.directories && !options.files);
        Some(vec![after.canonicalize().unwrap()])
    });
    cx.run_until_parked();
    let destination = after.canonicalize().unwrap();
    let new_path = codepad_core::display_path(&destination.to_string_lossy());
    let (_, detail) = cx.pending_prompt().unwrap();
    assert!(detail.contains(&codepad_core::display_path(&saved.path)));
    assert!(detail.contains(&new_path));
    assert!(!detail.contains(r"\\?\"));
    assert_eq!(
        commands::list_projects(&core).unwrap()[0].project.path,
        saved.path
    );
    cx.simulate_prompt_answer("Continue");
    cx.run_until_parked();
    let updated = commands::list_projects(&core).unwrap().remove(0).project;
    assert_eq!(updated.path, destination.to_string_lossy());
    assert!(updated.profiles[0].args.contains("main.py"));
    assert!(!updated.profiles[0].args.contains("First project"));
    assert!(before.is_dir() && after.is_dir());
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("copy-project-path", cx);
        assert_eq!(cx.read_from_clipboard().unwrap().text(), Some(new_path));
    })
    .unwrap();
}

#[gpui_kit::test]
fn list_keeps_actions_aligned_and_clear_of_the_inspector(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    let mut first = project(
        &folder,
        "An exceptionally long project name that must truncate before the launch controls",
        "long",
    );
    first.profiles.push(LaunchProfile {
        id: "check".into(),
        name: "Check".into(),
        command: "cargo".into(),
        ..Default::default()
    });
    commands::save_project(&core, first).unwrap();
    commands::save_project(&core, project(&folder, "Beta", "short")).unwrap();
    let window = open_launcher(cx, &core, events, 740., 540.);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let long = window.find("details-long").bounds();
        let short = window.find("details-short").bounds();
        assert_eq!(long.origin.x, short.origin.x);
        assert_eq!(long.size.width, short.size.width);
        assert!(long.origin.y < short.origin.y);
        assert_eq!(
            window.find("menu-long").bounds().origin.x,
            window.find("menu-short").bounds().origin.x
        );
        assert_eq!(
            window.find("launch-long").bounds().origin.x,
            window.find("launch-short").bounds().origin.x
        );
        window.click("details-long", cx);
        let title = window.find("details-long").bounds();
        let launch = window.find("launch-long").bounds();
        let profiles = window.find("profiles-long").bounds();
        let menu = window.find("menu-long").bounds();
        assert!(title.size.width > px(80.));
        assert!(title.origin.x + title.size.width <= launch.origin.x);
        assert!(launch.origin.x + launch.size.width <= profiles.origin.x);
        assert!(profiles.origin.x + profiles.size.width <= menu.origin.x);
        assert!(menu.origin.x + menu.size.width <= px(740. - 294.));
    })
    .unwrap();
}

#[gpui_kit::test]
fn attention_status_filters_and_restores_projects(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let missing = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    commands::save_project(&core, project(&folder, "Alpha", "first")).unwrap();
    commands::save_project(&core, project(&missing, "Missing", "gone")).unwrap();
    missing.close().unwrap();
    let window = open_launcher(cx, &core, events, 1100., 760.);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("summary-running").is_none());
        window.click("summary-attention", cx);
        assert!(window.try_find("launch-first").is_none());
        assert!(window.find("recover-gone").visible());
        window.click("summary-attention", cx);
        assert!(window.find("launch-first").visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn empty_library_actions_fit_the_minimum_window(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    let window = open_launcher(cx, &core, events, 740., 540.);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        for id in ["empty-add", "empty-scan", "empty-import"] {
            let bounds = window.find(id).bounds();
            assert!(bounds.origin.y + bounds.size.height <= px(540.));
            assert!(bounds.origin.x + bounds.size.width <= px(740.));
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn quick_actions_and_commands_respect_search_focus(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    commands::save_project(&core, project(&folder, "Alpha", "first")).unwrap();
    let window = open_launcher(cx, &core, events, 740., 540.);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.press("/", cx);
        window.press("2", cx);
        assert!(window.try_find("clear-history").is_none());
        window.press("escape", cx);
        window.press("2", cx);
        assert!(window.find("clear-history").visible());
        window.press("1", cx);
        window.click("quick", cx);
        window.input("aph", cx);
        assert!(window.find("quick-first").visible());
        window.press("tab", cx);
        assert!(window.find("quick-profile-run").visible());
        window.input("change folder", cx);
        assert!(window.find("quick-locate").visible());
        window.press("escape", cx);
        window.press("tab", cx);
        window.press("backspace", cx);
        assert!(window.find("quick-first").visible());
        window.input(">activity", cx);
        assert!(window.try_find("quick-first").is_none());
        assert!(window.find("quick-activity").visible());
        window.press("enter", cx);
        assert!(window.find("clear-history").visible());
        assert!(window.try_find("quick-search").is_none());
    })
    .unwrap();
    assert!(commands::list_sessions(&core).unwrap().sessions.is_empty());
}

#[gpui_kit::test]
fn grouped_library_and_appearance_preferences_survive_navigation(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    let mut entry = project(&folder, "Alpha", "first");
    entry.group = "Work".into();
    commands::save_project(&core, entry).unwrap();
    let window = open_launcher(cx, &core, events, 1100., 760.);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("collapse-Work", cx);
        assert!(window.try_find("launch-first").is_none());
        window.click("Settings", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("Daylight", cx);
        window.click("Compact", cx);
        window.click("Library", cx);
        assert!(window.try_find("launch-first").is_none());
        window.click("group-Work", cx);
        assert!(window.find("launch-first").visible());
    })
    .unwrap();
    cx.run_until_parked();
    let preferences = core.desktop_preferences().unwrap();
    assert_eq!(preferences.theme, "Daylight");
    assert!(preferences.dense);
    assert!(preferences.collapsed_groups.contains("Work"));
}

#[gpui_kit::test]
fn saved_launch_set_is_available_in_quick_launch(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    commands::save_project(&core, project(&folder, "Alpha", "first")).unwrap();
    let window = open_launcher(cx, &core, events, 1100., 760.);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.press("3", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("sets-new", cx);
        window.click("set-name", cx);
        window.input("Local stack", cx);
        window.click(("set-include", 0usize), cx);
        window.click("set-save", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let set = commands::list_launch_sets(&core).unwrap().remove(0);
    assert_eq!(set.name, "Local stack");
    assert_eq!(set.entries[0].project_id, "first");
    assert_eq!(set.entries[0].profile_id, "run");
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("quick", cx);
        window.input("local stack", cx);
        assert!(
            window
                .find(gpui_kit::SharedString::from(format!(
                    "quick-set-{}",
                    set.id
                )))
                .visible()
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_set_can_use_two_profiles_of_one_project_and_wait_between_them(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    let mut both = project(&folder, "Alpha", "first");
    both.profiles.push(LaunchProfile {
        id: "worker".into(),
        name: "Worker".into(),
        command: "codepad-missing-test-executable".into(),
        ..Default::default()
    });
    commands::save_project(&core, both).unwrap();
    let window = open_launcher(cx, &core, events, 1100., 760.);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.press("3", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("sets-new", cx);
        window.click("set-name", cx);
        window.input("Stack", cx);
        assert!(window.try_find(("set-another", 0usize)).is_none());
        window.click(("set-include", 0usize), cx);
        assert!(window.try_find(("set-wait", 0usize)).is_none());
        window.click(("set-another", 0usize), cx);
        assert!(window.try_find(("set-another", 0usize)).is_none());
        window.click(("set-wait", 0usize), cx);
        window.click("set-save", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let set = commands::list_launch_sets(&core).unwrap().remove(0);
    let entries: Vec<_> = set
        .entries
        .iter()
        .map(|entry| (entry.profile_id.as_str(), entry.wait))
        .collect();
    assert_eq!(entries, [("run", true), ("worker", false)]);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(
            gpui_kit::SharedString::from(format!("set-start-{}", set.id)),
            cx,
        );
    })
    .unwrap();
    cx.run_until_parked();
    let sessions = commands::list_sessions(&core).unwrap().sessions;
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].profile_id, "run");
}

#[gpui_kit::test]
fn the_global_shortcut_opens_quick_launch_and_the_window_size_is_saved(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    cx.update(gpui_kit::init);
    cx.update(super::style::theme);
    let mut launcher = None;
    let window = cx.open_window(size(px(1100.), px(760.)), |window, cx| {
        let view = cx.new(|cx| Launcher::new(core.clone(), events, window, cx));
        launcher = Some(view.clone());
        Root::new(view, window, cx)
    });
    let launcher = launcher.unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        launcher.update(cx, |this, cx| {
            this.summon(super::summon::Summon::Show, window, cx);
            assert!(this.quick.is_none());
            this.summon(super::summon::Summon::QuickLaunch, window, cx);
        });
        window.render_frame(cx);
        assert!(window.find("quick-close").visible());
        window.resize(size(px(900.), px(650.)));
        launcher.update(cx, |this, _| {
            this.window_moved(window);
            this.save_before_close();
        });
    })
    .unwrap();
    let saved = core.desktop_preferences().unwrap().window.unwrap();
    assert_eq!((saved.width, saved.height), (900., 650.));
    assert!(!saved.maximized);
}

#[gpui_kit::test]
fn lines_typed_in_activity_reach_the_program(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    let mut reader = project(&folder, "Reader", "reader");
    (reader.profiles[0].command, reader.profiles[0].args) = if cfg!(windows) {
        ("findstr.exe".into(), "/n .".into())
    } else {
        ("cat".into(), "-n".into())
    };
    reader.profiles[0].accept_input = true;
    commands::save_project(&core, reader).unwrap();
    let id = commands::launch_project(&core, "reader".into(), None)
        .unwrap()
        .id;
    let window = open_launcher(cx, &core, events, 1100., 760.);
    let named = |prefix: &str| gpui_kit::SharedString::from(format!("{prefix}-{id}"));
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.press("2", cx);
        window.render_frame(cx);
        window.click(named("log"), cx);
        window.click(named("input"), cx);
        window.input("hello", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.input("again", cx);
        window.click(named("send"), cx);
        window.click(named("end-input"), cx);
    })
    .unwrap();
    cx.run_until_parked();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let ended = loop {
        let session = commands::list_sessions(&core).unwrap().sessions.remove(0);
        if !session.status.is_active() {
            break session;
        }
        assert!(std::time::Instant::now() < deadline, "input never ended");
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    let typed: Vec<_> = ended
        .output
        .lines()
        .filter(|line| ["hello", "again"].contains(line))
        .collect();
    assert_eq!(typed, ["hello", "again"], "{}", ended.output);
    assert_eq!(ended.output.matches("hello").count(), 2, "{}", ended.output);
    assert_eq!(ended.output.matches("again").count(), 2, "{}", ended.output);
}

#[gpui_kit::test]
fn choosing_a_theme_stops_following_the_system(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    let window = open_launcher(cx, &core, events, 1100., 1700.);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("Settings", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("match-system-On", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let saved = core.desktop_preferences().unwrap();
    assert!(saved.match_system);
    assert_eq!(saved.theme, "Graphite", "the dark choice is kept");
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("Nord", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let saved = core.desktop_preferences().unwrap();
    assert!(!saved.match_system);
    assert_eq!(saved.theme, "Nord");
}

fn save_worker(folder: &tempfile::TempDir, core: &Core, id: &str) {
    let (command, args) = if cfg!(windows) {
        ("ping.exe", "-n 15 127.0.0.1")
    } else {
        ("/bin/sleep", "15")
    };
    commands::save_project(
        core,
        Project {
            id: id.into(),
            name: id.into(),
            path: folder.path().to_string_lossy().into_owned(),
            profiles: vec![LaunchProfile {
                name: "Run".into(),
                command: command.into(),
                args: args.into(),
                ..Default::default()
            }],
            ..Default::default()
        },
    )
    .unwrap();
}

#[gpui_kit::test]
fn stopping_a_project_only_targets_its_own_sessions(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    for name in ["worker", "other"] {
        save_worker(&folder, &core, name);
        commands::launch_project(&core, name.into(), None).unwrap();
    }
    commands::launch_project(&core, "worker".into(), None).unwrap();
    let window = open_launcher(cx, &core, events, 740., 540.);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("stop-project-worker", cx);
    })
    .unwrap();
    assert!(cx.pending_prompt().unwrap().1.contains("2 active sessions"));
    cx.simulate_prompt_answer("Continue");
    cx.run_until_parked();
    let sessions = commands::list_sessions(&core).unwrap().sessions;
    commands::stop_all_sessions(&core).unwrap();
    assert_eq!(sessions.len(), 3);
    for session in sessions {
        assert_eq!(
            session.status == codepad_core::SessionStatus::Running,
            session.project_id == "other"
        );
    }
}

#[gpui_kit::test]
fn launch_and_stop_update_the_library_through_session_events(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    save_worker(&folder, &core, "worker");
    let window = open_launcher(cx, &core, events, 740., 540.);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("launch-worker", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let session = commands::list_sessions(&core).unwrap().sessions.remove(0);
    assert_eq!(session.status, codepad_core::SessionStatus::Running);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("launch-worker").is_none());
        assert!(window.find("restart-project-worker").visible());
        window.click(
            gpui_kit::SharedString::from(format!("activity-{}", session.id)),
            cx,
        );
        window.click(
            gpui_kit::SharedString::from(format!("relaunch-{}", session.id)),
            cx,
        );
    })
    .unwrap();
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(commands::list_sessions(&core).unwrap().sessions.len(), 1);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("Library", cx);
        window.click("details-worker", cx);
        let restart = window.find("restart-project-worker").bounds();
        let stop = window
            .within("results-Projects")
            .find(gpui_kit::SharedString::from(format!("stop-{}", session.id)))
            .bounds();
        let menu = window.find("menu-worker").bounds();
        assert!(restart.origin.x + restart.size.width <= stop.origin.x);
        assert!(stop.origin.x + stop.size.width <= menu.origin.x);
        window.click("close-inspector", cx);
        window.click(
            gpui_kit::SharedString::from(format!("stop-{}", session.id)),
            cx,
        );
    })
    .unwrap();
    cx.run_until_parked();
    let stopped = commands::list_sessions(&core).unwrap().sessions.remove(0);
    assert!(matches!(
        stopped.status,
        codepad_core::SessionStatus::Stopping | codepad_core::SessionStatus::Stopped
    ));
}

#[gpui_kit::test]
fn restart_stops_the_running_session_and_launches_a_new_one(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let scheduler_thread = std::thread::current().id();
    let (changed, events) = async_channel::bounded(1);
    let notify = changed.clone();
    let core = Core::new(folder.path().to_owned(), move || {
        if std::thread::current().id() == scheduler_thread {
            let _ = notify.try_send(());
        }
    })
    .unwrap();
    save_worker(&folder, &core, "worker");
    let first = commands::launch_project(&core, "worker".into(), None).unwrap();
    let window = open_launcher(cx, &core, events, 740., 540.);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("restart-project-worker", cx);
    })
    .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    let sessions = loop {
        cx.run_until_parked();
        let sessions = commands::list_sessions(&core).unwrap().sessions;
        if sessions.len() == 2 {
            break sessions;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "Restart never relaunched"
        );
        let _ = changed.try_send(());
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    let old = sessions.iter().find(|s| s.id == first.id).unwrap();
    let new = sessions.iter().find(|s| s.id != first.id).unwrap();
    assert!(!old.status.is_active(), "{:?}", old.status);
    assert_eq!(new.status, codepad_core::SessionStatus::Running);
    assert_eq!(new.profile_id, first.profile_id);
    let _ = changed.try_send(());
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window
                .find(gpui_kit::SharedString::from(format!("stop-{}", new.id)))
                .visible()
        );
        assert!(
            window
                .try_find(gpui_kit::SharedString::from(format!("stop-{}", first.id)))
                .is_none()
        );
    })
    .unwrap();
    commands::stop_all_sessions(&core).unwrap();
}

#[test]
#[cfg(windows)]
fn search_accepts_explorer_paths_and_mixed_separators() {
    let saved = Project {
        path: r"\\?\H:\Sample Projects\Sample".into(),
        ..Default::default()
    };
    assert!(super::matches_project(
        &saved,
        r#""H:\Sample Projects\Sample""#
    ));
    assert!(super::matches_project(&saved, "h:/sample projects/sample/"));
    assert!(super::matches_folder(
        r"\\?\UNC\Host\Share\Demo",
        "//host/share/demo/"
    ));
}

#[test]
fn path_labels_keep_the_folder_and_remove_windows_device_prefixes() {
    let path_text = |path: &str| super::style::path_text(path, 28);
    #[cfg(windows)]
    {
        assert_eq!(path_text(r"\\?\H:\Code\Test"), r"H:\Code\Test");
        assert_eq!(path_text(r"\\?\UNC\host\share\app"), r"\\host\share\app");
        assert_eq!(path_text(r"\\?\Volume{abc}\app"), r"\\?\Volume{abc}\app");
    }
    assert_eq!(
        path_text(r"C:\Sample Projects\Example\tools\sample-app"),
        r"C:\…\tools\sample-app"
    );
    assert_eq!(
        path_text("/users/developer/documents/work/project"),
        "/…/documents/work/project"
    );
    let long = path_text(&format!("/tmp/{}", "界".repeat(60)));
    assert_eq!(unicode_width::UnicodeWidthStr::width(long.as_str()), 28);
    assert_eq!(
        super::style::path_text(r"C:\Users\name\work\app", 12),
        r"C:\…\app"
    );
    assert_eq!(
        super::style::path_text(r"\\server\team\CodePad", 15),
        r"\\…\CodePad"
    );
    assert!(long.ends_with('界'));
}

#[gpui_kit::test]
fn favorites_persist_and_filter_in_list_view(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    let mut first = project(&folder, "Alpha", "first");
    first.category = "Desktop".into();
    commands::save_project(&core, first).unwrap();
    commands::save_project(&core, project(&folder, "Beta", "second")).unwrap();
    let window = open_launcher(cx, &core, events, 1100., 760.);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("category-Desktop", cx);
        assert!(window.try_find("launch-second").is_none());
        window.click("List", cx);
        window.click("favorite-first", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(
        commands::list_projects(&core)
            .unwrap()
            .iter()
            .any(|item| item.project.id == "first" && item.project.favorite)
    );
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("Favorites", cx);
        assert!(window.find("launch-first").visible());
        assert!(window.try_find("launch-second").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn edit_from_inspector_keeps_other_profile_settings(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    let mut first = project(&folder, "Alpha", "first");
    first.profiles[0]
        .environment
        .insert("APP_MODE".into(), "test".into());
    first.profiles.push(LaunchProfile {
        id: "build".into(),
        name: "Build".into(),
        command: "cargo".into(),
        args: "build".into(),
        ..Default::default()
    });
    commands::save_project(&core, first).unwrap();
    let window = open_launcher(cx, &core, events, 1100., 760.);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("details-first", cx);
        assert!(window.find("profile-build").visible());
        window.click("edit-project", cx);
        window.click("category", cx);
        window.input("Rust", cx);
        window.click(("profile-tab", 1usize), cx);
        window.click("default-profile", cx);
        window.click("save-project", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let saved = commands::list_projects(&core).unwrap().remove(0).project;
    assert_eq!(saved.category, "Rust");
    assert_eq!(saved.default_profile_id, "build");
    assert_eq!(saved.profiles[0].environment["APP_MODE"], "test");
    assert_eq!(saved.profiles[1].args, "build");
}

#[gpui_kit::test]
fn quick_launch_offers_repair_for_unavailable_projects_and_closes_on_escape(
    cx: &mut TestAppContext,
) {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    commands::save_project(&core, project(&folder, "Alpha", "first")).unwrap();
    commands::save_project(&core, project(&folder, "Beta", "second")).unwrap();
    let missing = tempfile::tempdir().unwrap();
    commands::save_project(&core, project(&missing, "Gone", "missing")).unwrap();
    missing.close().unwrap();
    let window = open_launcher(cx, &core, events, 740., 540.);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.press(
            if cfg!(target_os = "macos") {
                "cmd-k"
            } else {
                "ctrl-k"
            },
            cx,
        );
        assert!(window.find("quick-first").visible());
        assert!(window.find("quick-second").visible());
        assert!(window.find("quick-missing").visible());
        window.input("gone", cx);
        window.press("enter", cx);
        assert!(window.find("quick-locate").visible());
        assert!(window.find("quick-copy").visible());
        assert!(window.try_find("quick-profile-run").is_none());
        assert!(window.try_find("quick-tools").is_none());
        window.press("escape", cx);
        window.press("down", cx);
        window.input("ALPHA", cx);
        assert!(window.try_find("quick-second").is_none());
        assert!(window.find("quick-first").visible());
        window.press("escape", cx);
        assert!(window.try_find("quick-search").is_none());
        assert!(window.find("launch-second").visible());
    })
    .unwrap();
    assert!(commands::list_sessions(&core).unwrap().sessions.is_empty());
}

#[gpui_kit::test]
fn check_and_save_a_new_project_from_filtered_results(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    let window = open_launcher(cx, &core, events, 1100., 840.);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("search", cx);
        window.input("no matches here", cx);
        window.click("add-project", cx);
        window.input("Example", cx);
        window.click("path", cx);
        let path = folder.path().to_string_lossy();
        if cfg!(windows) {
            window.input(&format!("\"{path}\""), cx);
        } else {
            window.input(&path, cx);
        }
        window.click("command", cx);
        window.input("cargo", cx);
        window.click("check-command", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(commands::list_sessions(&core).unwrap().sessions.is_empty());
    assert!(commands::list_projects(&core).unwrap().is_empty());
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("dismiss-check").visible());
        window.click("icon", cx);
        window.input("EX", cx);
        assert!(window.find("dismiss-check").visible());
        window.click("arguments", cx);
        window.input("test", cx);
        assert_eq!(window.find("arguments").value(), Some("test"));
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("dismiss-check").is_none());
        window.press(
            if cfg!(target_os = "macos") {
                "cmd-s"
            } else {
                "ctrl-s"
            },
            cx,
        );
    })
    .unwrap();
    cx.run_until_parked();
    let saved = commands::list_projects(&core).unwrap().remove(0).project;
    assert_eq!(saved.name, "Example");
    assert_eq!(
        std::path::Path::new(&saved.path),
        folder.path().canonicalize().unwrap()
    );
    assert_eq!(saved.icon, "EX");
    assert_eq!(saved.profiles[0].command, "cargo");
    assert_eq!(saved.profiles[0].args, "test");
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("edit-project").visible());
        assert!(
            window
                .find(gpui_kit::SharedString::from(format!("launch-{}", saved.id)))
                .visible()
        );
    })
    .unwrap();
}

fn card_edge(window: &Window, id: &str) -> Point<Pixels> {
    let find = |name: &str| window.find(gpui_kit::SharedString::from(format!("{name}-{id}")));
    let title = find("details").bounds();
    let left = title.origin.x.min(find("favorite").bounds().origin.x);
    point(left - px(4.), title.center().y)
}

#[gpui_kit::test]
fn whole_card_opens_details_but_its_controls_do_not(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    save_worker(&folder, &core, "worker");
    commands::launch_project(&core, "worker".into(), None).unwrap();
    commands::save_project(&core, project(&folder, "Alpha", "alpha")).unwrap();
    let session = commands::list_sessions(&core).unwrap().sessions.remove(0);
    let window = open_launcher(cx, &core, events, 1100., 760.);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        for view in ["List", "Grid"] {
            window.click(view, cx);
            let edge = card_edge(window, "alpha");
            window.drag(edge, edge, cx);
            assert!(window.find("edit-project").visible(), "{view}");
            window.click("close-inspector", cx);

            for control in ["favorite-alpha", "menu-alpha", "open-with-alpha"] {
                window.click(control, cx);
                assert!(
                    window.try_find("edit-project").is_none(),
                    "{view} {control}"
                );
                window.press("escape", cx);
            }

            let launch = window.find("launch-alpha").bounds().center();
            window.drag(launch, edge, cx);
            assert!(window.try_find("edit-project").is_none(), "{view} drag");

            window.click("restart-project-worker", cx);
            assert!(window.try_find("edit-project").is_none(), "{view} restart");
        }
        window.click(
            gpui_kit::SharedString::from(format!("activity-{}", session.id)),
            cx,
        );
        assert!(window.try_find("details-worker").is_none());
        window.click("Library", cx);
        assert!(window.try_find("edit-project").is_none());
    })
    .unwrap();
    commands::stop_all_sessions(&core).unwrap();
}

#[gpui_kit::test]
fn a_running_site_can_be_opened_from_every_layout(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    save_worker(&folder, &core, "worker");
    let mut site = project(&folder, "Site", "site");
    let (command, args) = if cfg!(windows) {
        (
            "cmd.exe",
            r#"/C "echo Local: http://localhost:6123/& ping -n 15 127.0.0.1 >nul""#,
        )
    } else {
        (
            "/bin/sh",
            r#"-c "echo Local: http://localhost:6123/; exec sleep 15""#,
        )
    };
    site.profiles[0].command = command.into();
    site.profiles[0].args = args.into();
    site.profiles[0].terminal = false;
    commands::save_project(&core, site).unwrap();
    for id in ["worker", "site"] {
        commands::launch_project(&core, id.into(), None).unwrap();
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !commands::list_sessions(&core)
        .unwrap()
        .sessions
        .iter()
        .any(|session| session.url.as_deref() == Some("http://localhost:6123/"))
    {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    for (width, height) in [(740., 540.), (1100., 760.)] {
        let window = open_launcher(cx, &core, events.clone(), width, height);
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            for (view, next) in [("List", "menu-site"), ("Grid", "open-with-site")] {
                window.click(view, cx);
                assert!(window.try_find("open-site-worker").is_none(), "{view}");
                let restart = window.find("restart-project-site").bounds();
                let open = window.find("open-site-site").bounds();
                let next = window.find(next).bounds();
                assert!(restart.right() < open.left(), "{view} {width}");
                assert!(open.right() <= next.left(), "{view} {width}");
            }
        })
        .unwrap();
    }
    commands::stop_all_sessions(&core).unwrap();
}

#[gpui_kit::test]
fn double_clicking_a_card_edits_only_the_project_clicked_first(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    for name in ["alpha", "beta", "delta"] {
        commands::save_project(&core, project(&folder, name, name)).unwrap();
    }
    let window = open_launcher(cx, &core, events, 1100., 760.);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("Grid", cx);
        window.double_click("details-delta", cx);
        assert!(window.try_find("save-project").is_none());
        window.double_click("details-delta", cx);
        assert!(window.find("save-project").visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn partial_grid_rows_align_and_reflow_beside_the_inspector(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    for name in ["alpha", "beta", "delta", "gamma"] {
        commands::save_project(&core, project(&folder, name, name)).unwrap();
    }
    let window = open_launcher(cx, &core, events, 1100., 760.);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("Grid", cx);
        let first = window.find("launch-alpha").bounds();
        let third = window.find("launch-delta").bounds();
        let last = window.find("launch-gamma").bounds();
        assert_eq!(first.origin.y, third.origin.y);
        assert!(first.origin.x < third.origin.x);
        assert_eq!(first.origin.x, last.origin.x);
        assert!(last.origin.y > first.origin.y);
        window.click("details-alpha", cx);
        let first = window.find("launch-alpha").bounds();
        let third = window.find("launch-delta").bounds();
        assert_eq!(first.origin.x, third.origin.x);
        assert!(third.origin.y > first.origin.y);
        assert!(window.find("edit-project").visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn activity_supports_multiple_open_logs_and_auto_expands_on_search(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(
        folder.path().join("history.json"),
        r#"[
      {"id":"s1","projectId":"p1","projectName":"Alpha","profileId":"run","profileName":"Run","startedAt":200,"finishedAt":205,"status":"finished","terminal":false,"canStop":false,"exitCode":0,"message":null,"output":"alpha ready on port 3000"},
      {"id":"s2","projectId":"p2","projectName":"Beta","profileId":"run","profileName":"Run","startedAt":100,"finishedAt":105,"status":"failed","terminal":false,"canStop":false,"exitCode":1,"message":"Failed","output":"unique needle in beta log"}
    ]"#,
    )
    .unwrap();
    let (core, events) = test_core(&folder);
    let window = open_launcher(cx, &core, events, 1100., 760.);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("Activity", cx);
        window.click("log-s1", cx);
        window.click("log-s2", cx);
        assert!(window.find("Copy output-s1").visible());
        assert!(window.find("Copy output-s2").visible());
        window.click("log-s1", cx);
        window.click("log-s2", cx);
        assert!(window.try_find("Copy output-s2").is_none());
        window.click("search", cx);
        window.input("unique needle", cx);
        assert!(window.find("Copy output-s2").visible());
        assert!(window.try_find("Copy output-s1").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn editor_escape_closes_clean_editor_and_prompts_when_dirty(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    commands::save_project(&core, project(&folder, "Alpha", "first")).unwrap();
    let window = open_launcher(cx, &core, events, 1100., 760.);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("details-first", cx);
        window.click("edit-project", cx);
        assert!(window.find("save-project").visible());
        window.press("escape", cx);
        assert!(window.try_find("save-project").is_none());
    })
    .unwrap();
    assert!(!cx.has_pending_prompt());
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("edit-project", cx);
        window.click("category", cx);
        window.input("Modified", cx);
        window.press("escape", cx);
    })
    .unwrap();
    assert!(cx.pending_prompt().unwrap().0.contains("Discard"));
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("save-project").visible());
        window.press("escape", cx);
    })
    .unwrap();
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Continue");
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("save-project").is_none());
    })
    .unwrap();
    assert!(
        commands::list_projects(&core).unwrap()[0]
            .project
            .category
            .is_empty()
    );
}

#[gpui_kit::test]
fn settings_auto_saves_terminal_presets_and_keeps_save_button_for_custom(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    let window = open_launcher(cx, &core, events, 1100., 760.);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("Settings", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let (preset_id, expected_kind) = if cfg!(windows) {
        ("global-terminal-powershell", "powershell")
    } else {
        ("global-terminal-system", "system")
    };
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("save-terminal").is_none());
        window.click(preset_id, cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(
        commands::get_terminal_preference(&core).unwrap().kind,
        expected_kind
    );
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("global-terminal-custom", cx);
        assert!(window.find("save-terminal").visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn settings_shows_the_version_and_project_links(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    let window = open_launcher(cx, &core, events, 1100., 1500.);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("Settings", cx);
        for link in ["source", "report", "license", "notices"] {
            let id = gpui_kit::SharedString::from(format!("about-{link}"));
            assert!(window.find(id).visible(), "{link}");
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn keyboard_shortcuts_open_in_a_dialog_from_settings_or_the_question_mark(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt;
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    let window = open_launcher(cx, &core, events, 1100., 1600.);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("Settings", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(!window.has_active_dialog(cx));
        window.click("show-shortcuts", cx);
        assert!(window.has_active_dialog(cx));
        window.close_dialog(cx);
        window.render_frame(cx);
        window.blur(cx);
        window.press("?", cx);
        assert!(window.has_active_dialog(cx));
        let shortcut = if cfg!(target_os = "macos") {
            "cmd-k"
        } else {
            "ctrl-k"
        };
        window.press(shortcut, cx);
        window.render_frame(cx);
        assert!(!window.has_active_dialog(cx));
        assert!(window.find("quick-close").visible());
    })
    .unwrap();
    assert!(!cx.has_pending_prompt());
}

#[gpui_kit::test]
fn quick_launch_scrolls_past_first_page_of_items(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    for i in 0..10 {
        commands::save_project(
            &core,
            project(&folder, &format!("Project {i:02}"), &format!("p-{i:02}")),
        )
        .unwrap();
    }
    let window = open_launcher(cx, &core, events, 1100., 760.);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("quick", cx);
        assert!(window.try_find("quick-next").is_none());
        assert!(window.find("quick-p-00").visible());
        assert!(window.try_find("quick-p-09").is_some());
        for _ in 0..9 {
            window.press("down", cx);
        }
        assert!(window.find("quick-p-09").visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn library_filters_compose_across_favorites_group_category_and_search(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    for (id, name, group, category, favorite) in [
        ("p1", "Alpha Web", "Work", "Web", true),
        ("p2", "Beta Web", "Work", "Web", false),
        ("p3", "Gamma Rust", "Work", "Rust", true),
        ("p4", "Delta Web", "Personal", "Web", true),
    ] {
        let mut p = project(&folder, name, id);
        p.group = group.into();
        p.category = category.into();
        p.favorite = favorite;
        commands::save_project(&core, p).unwrap();
    }
    let window = open_launcher(cx, &core, events, 1100., 760.);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("group-Work", cx);
        assert!(window.find("launch-p1").visible());
        assert!(window.find("launch-p2").visible());
        assert!(window.find("launch-p3").visible());
        assert!(window.try_find("launch-p4").is_none());
        window.click("category-Web", cx);
        assert!(window.find("launch-p1").visible());
        assert!(window.find("launch-p2").visible());
        assert!(window.try_find("launch-p3").is_none());
        window.click("Favorites", cx);
        assert!(window.find("launch-p1").visible());
        assert!(window.try_find("launch-p2").is_none());
        assert!(window.find("chip-favorites").visible());
        assert!(window.find("chip-group").visible());
        assert!(window.find("chip-category").visible());
        assert!(window.find("chip-clear-all").visible());
        window.click("chip-favorites", cx);
        assert!(window.find("launch-p2").visible());
        window.click("chip-clear-all", cx);
        assert!(window.find("launch-p4").visible());
    })
    .unwrap();
}

#[test]
fn row_layout_budgets_columns_consistently_across_breakpoints() {
    use super::library::RowLayout;
    let narrow = RowLayout::compute(420., true, false);
    assert!(narrow.narrow);
    assert!(!narrow.show_state);
    assert!(!narrow.show_category);
    assert!(!narrow.show_tool_shortcut);
    assert!(narrow.path_columns > 0);

    let medium = RowLayout::compute(620., true, false);
    assert!(!medium.narrow);
    assert!(medium.show_state);
    assert!(!medium.show_tool_shortcut);
    assert!(!medium.show_category);

    let wide = RowLayout::compute(920., true, false);
    assert!(wide.show_state);
    assert!(wide.show_tool_shortcut);
    assert!(wide.show_category);
    assert!(wide.path_columns > narrow.path_columns);

    let grid = RowLayout::compute(280., false, true);
    assert!(!grid.narrow);
    assert!(grid.path_columns >= 30);
}

#[gpui_kit::test]
fn shortcuts_work_on_every_page_but_leave_text_fields_alone(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    commands::save_project(&core, project(&folder, "Alpha", "first")).unwrap();
    let window = open_launcher(cx, &core, events, 1100., 760.);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.press("3", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.press("2", cx);
        assert!(window.find("clear-history").visible());
        window.press("3", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("sets-new", cx);
        window.click("set-name", cx);
        window.input("2", cx);
        assert!(window.try_find("clear-history").is_none());
        assert!(window.find("set-name").visible());
        window.click("Settings", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.press("/", cx);
        assert!(window.find("launch-first").visible());
        window.input("zzz", cx);
        assert!(window.try_find("launch-first").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn quick_launch_cycles_themes_and_sidebar_stops_all_sessions(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    save_worker(&folder, &core, "worker");
    commands::launch_project(&core, "worker".into(), None).unwrap();
    let window = open_launcher(cx, &core, events, 1100., 760.);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("quick", cx);
        window.input(">switch color", cx);
        assert!(window.find("quick-theme-cycle").visible());
        window.press("enter", cx);
        assert!(window.try_find("quick-search").is_none());
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(core.desktop_preferences().unwrap().theme, "Gruvbox");
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("sidebar-stop-all", cx);
    })
    .unwrap();
    assert!(cx.pending_prompt().unwrap().0.contains("Stop all sessions"));
    cx.simulate_prompt_answer("Continue");
    cx.run_until_parked();
    let sessions = commands::list_sessions(&core).unwrap().sessions;
    commands::stop_all_sessions(&core).unwrap();
    assert!(
        sessions
            .iter()
            .all(|session| session.status != codepad_core::SessionStatus::Running)
    );
}

#[gpui_kit::test]
fn groups_sort_case_insensitively_with_ungrouped_last(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    for (name, id, group) in [
        ("Loose", "loose", ""),
        ("Second", "second", "beta"),
        ("First", "first", "Alpha"),
    ] {
        let mut entry = project(&folder, name, id);
        entry.group = group.into();
        commands::save_project(&core, entry).unwrap();
    }
    let window = open_launcher(cx, &core, events, 1100., 760.);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let top = |id: &str| window.find(id.to_owned()).bounds().origin.y;
        assert!(top("collapse-Alpha") < top("collapse-beta"));
        assert!(top("collapse-beta") < top("collapse-"));
        assert!(top("group-Alpha") < top("group-beta"));
    })
    .unwrap();
}

#[gpui_kit::test]
fn default_order_puts_favorites_first_but_name_sort_is_alphabetical(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    for (name, id) in [("Alpha", "alpha"), ("Beta", "beta")] {
        commands::save_project(&core, project(&folder, name, id)).unwrap();
    }
    commands::set_favorite(&core, "beta".into(), true).unwrap();
    let window = open_launcher(cx, &core, events, 1100., 760.);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let top = |id: &str| window.find(id.to_owned()).bounds().origin.y;
        assert!(top("details-beta") < top("details-alpha"));
        window.click("filters", cx);
        window.click("sort-Name", cx);
        let top = |id: &str| window.find(id.to_owned()).bounds().origin.y;
        assert!(top("details-alpha") < top("details-beta"));
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(
        core.desktop_preferences().unwrap().sort,
        codepad_core::ProjectSort::Name
    );
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("sort-Default", cx);
        let top = |id: &str| window.find(id.to_owned()).bounds().origin.y;
        assert!(top("details-beta") < top("details-alpha"));
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_busy_browser_port_asks_before_launching(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    save_worker(&folder, &core, "worker");
    let mut project = commands::list_projects(&core).unwrap().remove(0).project;
    project.profiles[0].browser_url = format!("http://localhost:{port}");
    commands::save_project(&core, project).unwrap();
    let window = open_launcher(cx, &core, events, 740., 540.);
    let click_launch = |cx: &mut TestAppContext| {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click("launch-worker", cx);
        })
        .unwrap();
        cx.run_until_parked();
    };

    click_launch(cx);
    let (title, detail) = cx.pending_prompt().unwrap();
    assert_eq!(title, format!("Port {port} is already in use"));
    assert!(detail.contains("is already in use by"), "{detail}");
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert!(commands::list_sessions(&core).unwrap().sessions.is_empty());

    click_launch(cx);
    cx.simulate_prompt_answer("Launch anyway");
    cx.run_until_parked();
    let sessions = commands::list_sessions(&core).unwrap().sessions;
    commands::stop_all_sessions(&core).unwrap();
    assert_eq!(sessions.len(), 1);
    assert!(
        sessions[0]
            .message
            .as_deref()
            .unwrap()
            .contains("didn't open")
    );
}

#[gpui_kit::test]
fn failures_notify_only_in_the_background_and_when_turned_on(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = test_core(&folder);
    cx.update(gpui_kit::init);
    cx.update(super::style::theme);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let keep = slot.clone();
    cx.open_window(size(px(740.), px(540.)), move |window, cx| {
        let launcher = cx.new(|cx| Launcher::new(core.clone(), events, window, cx));
        *keep.borrow_mut() = Some(launcher.clone());
        Root::new(launcher, window, cx)
    });
    cx.run_until_parked();
    let launcher = slot.borrow().clone().unwrap();
    let session = |id: &str, status: &str| -> codepad_core::SessionInfo {
        serde_json::from_value(serde_json::json!({
            "id": id, "projectId": "p", "projectName": "Atlas", "profileName": "Dev",
            "terminal": false, "canStop": false, "status": status,
            "exitCode": 1, "message": "Build failed", "output": ""
        }))
        .unwrap()
    };
    let round = |cx: &mut TestAppContext, active: bool, enabled: bool| {
        launcher.update(cx, |this, cx| {
            this.delivered.clear();
            this.window_active = active;
            this.preferences.notify_failures = enabled;
            this.apply_sessions(vec![session("s", "running")], cx);
            this.apply_sessions(vec![session("s", "failed")], cx);
            std::mem::take(&mut this.delivered)
        })
    };
    let shown = round(cx, false, true);
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].title, "Atlas · Dev failed");
    assert_eq!(shown[0].body, "Build failed");
    assert!(round(cx, true, true).is_empty());
    assert!(round(cx, false, false).is_empty());
}
