use std::path::PathBuf;
use std::sync::{Arc, Mutex};

mod backup;
mod command_line;
pub mod commands;
mod desktop_preferences;
mod detect;
mod env_file;
mod external_tools;
mod frameworks;
mod git_integration;
mod launch_checks;
mod launch_sets;
mod platform;
mod port_owner;
mod ports;
mod projects;
mod relocate;
mod session_child;
mod session_log;
mod session_monitor;
mod session_output;
mod session_runner;
mod session_status;
mod sessions;
#[cfg(unix)]
mod shell_env;
mod site_url;
mod storage;
mod terminal_launch;
mod terminal_preferences;
#[cfg(test)]
mod test_support;
mod tool_icons;
#[cfg(windows)]
mod windows_console;

pub use backup::ImportResult;
pub use commands::{LibraryLocation, SessionPage};
pub use desktop_preferences::{DesktopPreferences, ProjectSort, WindowPlacement};
pub use detect::{DiscoveredProject, Suggestion};
pub use external_tools::{Tool, ToolChoice, ToolList};
pub use git_integration::GitInfo;
pub use launch_sets::{LaunchSet, SetEntry, SetLaunchResult};
pub use platform::{display_path, external_path, folder_key};
pub use ports::{PortConflict, describe as describe_port_conflict, url_port};
pub use projects::{FolderStatus, LaunchProfile, LibraryProject, Project};
pub use session_runner::run_from_args;
pub use session_status::SessionStatus;
pub use sessions::{LaunchDetails, SessionInfo};
#[cfg(unix)]
pub use shell_env::adopt_login_path;
pub use terminal_preferences::TerminalPreference;
pub use tool_icons::{IconFormat, ToolIcon};

pub struct Core {
    config_dir: PathBuf,
    library_io: Mutex<()>,
    sessions: sessions::Sessions,
    history: session_monitor::History,
    on_sessions_changed: Box<dyn Fn() + Send + Sync>,
}

impl Core {
    pub fn new(
        config_dir: PathBuf,
        on_sessions_changed: impl Fn() + Send + Sync + 'static,
    ) -> std::io::Result<Arc<Self>> {
        let core = Arc::new(Self {
            sessions: sessions::Sessions::logging_to(config_dir.join(session_log::FOLDER)),
            config_dir,
            library_io: Mutex::default(),
            history: session_monitor::History::default(),
            on_sessions_changed: Box::new(on_sessions_changed),
        });
        session_monitor::start(Arc::downgrade(&core))?;
        Ok(core)
    }
}

fn library_lock(app: &Core) -> std::sync::MutexGuard<'_, ()> {
    app.library_io
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn config_file(app: &Core, name: &str) -> PathBuf {
    app.config_dir.join(name)
}

#[cfg(test)]
mod tests {
    use crate::{
        Core, SessionStatus, commands,
        test_support::{TempDir, pipeline_fixture},
    };
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    #[test]
    fn imported_projects_stay_blocked_across_restarts_until_reviewed() {
        let source = TempDir::new();
        let target = TempDir::new();
        let backup = source
            .path()
            .join("backup.json")
            .to_string_lossy()
            .into_owned();
        let original = Core::new(source.0.clone(), || {}).unwrap();
        let (project, _) = pipeline_fixture(source.path(), "echo build", "echo run");
        let saved = commands::save_project(&original, project).unwrap();
        let library = source.path().join("projects.json");
        let before = std::fs::read(&library).unwrap();
        assert!(commands::export_library(&original, library.to_string_lossy().into()).is_err());
        assert_eq!(std::fs::read(&library).unwrap(), before);
        commands::export_library(&original, backup.clone()).unwrap();
        let imported = Core::new(target.0.clone(), || {}).unwrap();
        assert_eq!(
            commands::import_library(&imported, backup)
                .unwrap()
                .imported,
            1
        );
        drop(imported);
        let reopened = Core::new(target.0.clone(), || {}).unwrap();
        let entry = commands::list_projects(&reopened).unwrap().remove(0);
        assert!(entry.project.needs_review);
        assert!(
            commands::run_with_output(
                &reopened,
                saved.id.clone(),
                saved.default_profile_id.clone(),
            )
            .is_err()
        );
        assert!(commands::git_status(&reopened, saved.id.clone(), false).is_err());
        assert!(
            commands::open_with(&reopened, saved.id.clone(), "test".into())
                .unwrap_err()
                .contains("imported")
        );
        assert!(
            commands::launch_project(&reopened, saved.id, None)
                .err()
                .unwrap()
                .contains("imported")
        );
        assert!(
            commands::list_sessions(&reopened)
                .unwrap()
                .sessions
                .is_empty()
        );
        assert!(
            !commands::save_project(&reopened, entry.project)
                .unwrap()
                .needs_review
        );
        assert!(
            !commands::list_projects(&original).unwrap()[0]
                .project
                .needs_review
        );
    }

    #[test]
    fn diagnostic_retry_captures_both_streams_without_changing_the_profile() {
        let folder = TempDir::new();
        let core = Core::new(folder.0.clone(), || {}).unwrap();
        let script = if cfg!(windows) {
            "echo command-output & echo error-output 1>&2 & exit 7"
        } else {
            "echo command-output; echo error-output >&2; exit 7"
        };
        let (mut project, _) = pipeline_fixture(folder.path(), "echo build", script);
        project.profiles[0].terminal = true;
        let mut saved = commands::save_project(&core, project).unwrap();
        let started =
            commands::run_with_output(&core, saved.id.clone(), saved.default_profile_id.clone())
                .unwrap();
        assert!(!started.terminal);
        let deadline = Instant::now() + Duration::from_secs(10);
        let finished = loop {
            let session = commands::list_sessions(&core).unwrap().sessions.remove(0);
            if !session.status.is_active() {
                break session;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(40));
        };
        assert_eq!(finished.exit_code, Some(7));
        assert!(finished.output.contains("command-output"));
        assert!(finished.output.contains("error-output"));
        assert!(commands::list_projects(&core).unwrap()[0].project.profiles[0].terminal);
        saved.profiles[0].args = "edited".into();
        commands::save_project(&core, saved).unwrap();
        crate::session_monitor::persist(&core).unwrap();
        let reopened = Core::new(folder.0.clone(), || {}).unwrap();
        let session = commands::list_sessions(&reopened)
            .unwrap()
            .sessions
            .remove(0);
        let details = session.launch.unwrap();
        assert!(details.command.contains("error-output"));
        assert!(details.build.unwrap().contains("echo build"));
        assert_eq!(details.environment_count, 1);
        assert!(
            !std::fs::read_to_string(folder.path().join("history.json"))
                .unwrap()
                .contains("value with spaces")
        );
    }

    #[test]
    fn a_busy_browser_port_is_reported_and_the_page_is_not_opened() {
        let folder = TempDir::new();
        let core = Core::new(folder.0.clone(), || {}).unwrap();
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let sleeper = if cfg!(windows) {
            "ping -n 15 127.0.0.1 >nul"
        } else {
            "sleep 15"
        };
        let (mut server, _) = pipeline_fixture(folder.path(), "echo build", sleeper);
        server.profiles[0].build_command.clear();
        server.profiles[0].build_args.clear();
        server.profiles[0].browser_url = format!("http://127.0.0.1:{port}");
        let server = commands::save_project(&core, server).unwrap();

        let conflict = commands::port_conflict(&core, server.id.clone(), None)
            .unwrap()
            .unwrap();
        assert_eq!((conflict.port, &conflict.owner), (port, &None));
        #[cfg(windows)]
        assert!(conflict.program.unwrap().starts_with("codepad_core"));
        let check = commands::check_profile(&core, server.path.clone(), server.profiles[0].clone())
            .unwrap();
        assert!(
            check.contains(&format!("Port {port} is already in use by ")),
            "{check}"
        );
        let started = commands::launch_project(&core, server.id.clone(), None).unwrap();
        assert!(
            started
                .message
                .unwrap()
                .contains(&format!("Port {port} was already in use"))
        );

        let other = folder.path().join("client");
        std::fs::create_dir(&other).unwrap();
        let (mut client, _) = pipeline_fixture(&other, "echo build", "echo client");
        client.id = "client".into();
        client.name = "Client".into();
        client.profiles[0].browser_url = format!("http://localhost:{port}/");
        let client = commands::save_project(&core, client).unwrap();
        let conflict = commands::port_conflict(&core, client.id.clone(), None)
            .unwrap()
            .unwrap();
        assert_eq!(conflict.owner.as_deref(), Some("Pipeline · Build and run"));

        commands::stop_all_sessions(&core).unwrap();
        drop(listener);
        assert_eq!(
            commands::port_conflict(&core, client.id, None).unwrap(),
            None
        );
    }

    #[test]
    fn monitor_notifies_and_persists_default_profile_completion() {
        let folder = TempDir::new();
        let (sender, events) = mpsc::channel();
        let core = Core::new(folder.0.clone(), move || {
            let _ = sender.send(());
        })
        .unwrap();
        let (mut project, _) = pipeline_fixture(folder.path(), "echo build", "echo launched");
        project.profiles[0].build_command.clear();
        project.profiles[0].build_args.clear();
        let saved = commands::save_project(&core, project).unwrap();
        let started = commands::launch_project(&core, saved.id, None).unwrap();
        assert_eq!(started.profile_id, saved.default_profile_id);
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            events
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap();
            let latest = commands::list_sessions(&core).unwrap().sessions.remove(0);
            if !latest.status.is_active() {
                assert_eq!(latest.status, SessionStatus::Finished);
                break;
            }
        }
        drop(core);
        let reopened = Core::new(folder.0.clone(), || {}).unwrap();
        let history = commands::list_sessions(&reopened).unwrap();
        assert_eq!(history.sessions[0].id, started.id);
        assert_eq!(history.sessions[0].status, SessionStatus::Finished);
    }
}
