use crate::ports;
use crate::projects::Project;
use crate::session_status::SessionStatus;
use crate::sessions::{SessionInfo, Sessions};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub(crate) const FILE: &str = "launch-sets.json";
const MAX_ENTRIES: usize = 32;
const PORT_TIMEOUT: Duration = Duration::from_secs(120);
const POLL: Duration = Duration::from_millis(200);

pub(crate) fn file(app: &crate::Core) -> PathBuf {
    crate::config_file(app, FILE)
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchSet {
    pub id: String,
    pub name: String,
    pub entries: Vec<SetEntry>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetEntry {
    pub project_id: String,
    pub profile_id: String,
    #[serde(default)]
    pub wait: bool,
}

pub(crate) fn validate_set(set: &LaunchSet, projects: &[Project]) -> Result<(), String> {
    if set.name.trim().is_empty()
        || set.name.chars().count() > 80
        || set.entries.is_empty()
        || set.entries.len() > MAX_ENTRIES
    {
        return Err(
            "Give the launch set a name (up to 80 characters) and select 1–32 profiles.".into(),
        );
    }
    let mut seen = HashSet::new();
    for entry in &set.entries {
        if !seen.insert((&entry.project_id, &entry.profile_id)) {
            return Err("Select each profile only once in a launch set.".into());
        }
        let project = projects
            .iter()
            .find(|p| p.id == entry.project_id)
            .ok_or("A selected project no longer exists.")?;
        if !project.profiles.iter().any(|p| p.id == entry.profile_id) {
            return Err(format!("Choose a valid profile for {}.", project.name));
        }
    }
    Ok(())
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetLaunchResult {
    pub started: usize,
    pub skipped: Vec<String>,
    pub errors: Vec<String>,
    pub not_started: Vec<String>,
}

pub(crate) fn run_launch_set(
    set: &LaunchSet,
    projects: &[Project],
    sessions: &Sessions,
    mut launch: impl FnMut(&SetEntry) -> Result<SessionInfo, String>,
) -> Result<SetLaunchResult, String> {
    if set.entries.is_empty() || set.entries.len() > MAX_ENTRIES {
        return Err("Launch sets must contain 1–32 profiles.".into());
    }
    let mut result = SetLaunchResult::default();
    for (index, entry) in set.entries.iter().enumerate() {
        let name = entry_name(set, entry, projects);
        let rest = &set.entries[index + 1..];
        let wait = entry.wait && !rest.is_empty();
        let url = projects
            .iter()
            .find(|p| p.id == entry.project_id)
            .and_then(|p| p.profiles.iter().find(|p| p.id == entry.profile_id))
            .map_or("", |profile| profile.browser_url.as_str());
        let outcome = match sessions.active_id(&entry.project_id, &entry.profile_id)? {
            Some(id) => {
                result.skipped.push(format!("{name}: already active"));
                Ok(id)
            }
            None if wait && let Some(port) = ports::busy_port(url) => Err(format!(
                "port {port} is already in use, so CodePad can't tell when this profile is ready."
            )),
            None => launch(entry).map(|session| {
                result.started += 1;
                session.id
            }),
        };
        let outcome = outcome.and_then(|id| match wait {
            true => wait_until_ready(sessions, &id, url, PORT_TIMEOUT),
            false => Ok(()),
        });
        if let Err(error) = outcome {
            result.errors.push(format!("{name}: {error}"));
            if wait {
                result.not_started = rest
                    .iter()
                    .map(|entry| entry_name(set, entry, projects))
                    .collect();
                break;
            }
        }
    }
    Ok(result)
}

fn entry_name(set: &LaunchSet, entry: &SetEntry, projects: &[Project]) -> String {
    let Some(project) = projects.iter().find(|p| p.id == entry.project_id) else {
        return "Removed project".into();
    };
    let repeated = set
        .entries
        .iter()
        .filter(|other| other.project_id == entry.project_id)
        .count()
        > 1;
    match project.profiles.iter().find(|p| p.id == entry.profile_id) {
        Some(profile) if repeated => format!("{} · {}", project.name, profile.name),
        _ => project.name.clone(),
    }
}

fn wait_until_ready(
    sessions: &Sessions,
    id: &str,
    url: &str,
    timeout: Duration,
) -> Result<(), String> {
    let port = ports::url_port(url);
    let mut running_since = Instant::now();
    loop {
        let status = sessions.status(id)?;
        match status {
            Some(SessionStatus::Failed) => return Err("failed before it was ready.".into()),
            Some(SessionStatus::Stopped) => {
                return Err("was stopped before it was ready.".into());
            }
            None | Some(SessionStatus::Untracked) => {
                return Err("CodePad lost track of it before it was ready.".into());
            }
            Some(SessionStatus::Finished) if port.is_none() => return Ok(()),
            Some(SessionStatus::Building) => running_since = Instant::now(),
            _ => {}
        }
        if let Some(port) = port {
            if status != Some(SessionStatus::Building) && ports::busy_port(url).is_some() {
                return Ok(());
            }
            if running_since.elapsed() >= timeout {
                return Err(format!(
                    "port {port} didn't open within {} seconds.",
                    timeout.as_secs()
                ));
            }
        }
        std::thread::sleep(POLL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sessions::{start_session, stop_session_by_id};
    use crate::storage::{read_json, write_json};
    use crate::test_support::{TempDir, close_port, pipeline_fixture};
    use std::fs;

    fn one_profile_project() -> Project {
        serde_json::from_value(serde_json::json!({"id":"p", "name":"P", "path":"/tmp", "defaultProfileId":"run", "profiles":[{"id":"run", "name":"Run", "command":"echo", "args":"", "terminal":false,"browserUrl":""}]})).unwrap()
    }

    fn set_for(project: &Project) -> LaunchSet {
        LaunchSet {
            id: "s".into(),
            name: "Workspace".into(),
            entries: vec![SetEntry {
                project_id: project.id.clone(),
                profile_id: "run".into(),
                wait: false,
            }],
        }
    }

    #[test]
    fn launch_sets_reject_repeated_profiles() {
        let mut project = one_profile_project();
        let mut set = set_for(&project);
        assert!(validate_set(&set, std::slice::from_ref(&project)).is_ok());
        set.entries.push(set.entries[0].clone());
        assert!(validate_set(&set, std::slice::from_ref(&project)).is_err());
        let mut second = project.profiles[0].clone();
        second.id = "worker".into();
        second.name = "Worker".into();
        project.profiles.push(second);
        set.entries[1].profile_id = "worker".into();
        assert!(validate_set(&set, std::slice::from_ref(&project)).is_ok());
        assert_eq!(entry_name(&set, &set.entries[1], &[project]), "P · Worker");
    }

    #[test]
    fn sets_saved_by_earlier_versions_do_not_wait() {
        let entry: SetEntry =
            serde_json::from_str(r#"{"projectId":"p","profileId":"run"}"#).unwrap();
        assert!(!entry.wait);
    }

    fn waiting_set(
        folder: &TempDir,
        entries: &[(&str, &str, &str)],
    ) -> (std::sync::Arc<crate::Core>, LaunchSet) {
        let core = crate::Core::new(folder.path().join("config"), || {}).unwrap();
        for (id, command, url) in entries {
            let (mut project, mut profile) = pipeline_fixture(folder.path(), "", command);
            profile.build_command.clear();
            profile.browser_url = (*url).into();
            project.id = (*id).into();
            project.name = (*id).into();
            let path = folder.path().join(id);
            fs::create_dir(&path).unwrap();
            project.path = path.to_string_lossy().into_owned();
            project.profiles = vec![profile];
            crate::commands::save_project(&core, project).unwrap();
        }
        let set = LaunchSet {
            id: "waiting".into(),
            name: "Waiting".into(),
            entries: entries
                .iter()
                .map(|(id, ..)| SetEntry {
                    project_id: (*id).into(),
                    profile_id: "pipeline".into(),
                    wait: true,
                })
                .collect(),
        };
        crate::commands::save_launch_set(&core, set.clone()).unwrap();
        (core, set)
    }

    fn run_saved(core: &crate::Core) -> SetLaunchResult {
        let sets = crate::commands::list_launch_sets(core).unwrap();
        crate::commands::launch_set(core, sets[0].id.clone()).unwrap()
    }

    #[test]
    fn waiting_runs_entries_one_after_another_and_ends_at_a_failure() {
        let folder = TempDir::new();
        let slow = if cfg!(windows) {
            "ping -n 2 127.0.0.1 > NUL & echo done > ../marker"
        } else {
            "sleep 1; echo done > ../marker"
        };
        let check = if cfg!(windows) {
            "if exist ..\\marker (exit 0) else (exit 3)"
        } else {
            "test -f ../marker"
        };
        let (core, _) = waiting_set(
            &folder,
            &[
                (
                    "migrate",
                    &slow.replace("../", if cfg!(windows) { "..\\" } else { "../" }),
                    "",
                ),
                ("check", check, ""),
                ("broken", "exit 4", ""),
                ("last", "echo never", ""),
            ],
        );
        let result = run_saved(&core);
        assert_eq!(result.started, 3, "{:?}", result.errors);
        assert_eq!(result.errors.len(), 1, "{:?}", result.errors);
        assert!(
            result.errors[0].starts_with("broken: failed"),
            "{:?}",
            result.errors
        );
        assert_eq!(result.not_started, ["last"]);
    }

    #[test]
    fn waiting_for_a_port_ends_when_it_opens_or_the_time_is_up() {
        let folder = TempDir::new();
        let long = if cfg!(windows) {
            "ping -n 30 127.0.0.1 > NUL"
        } else {
            "sleep 30"
        };
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let url = format!("http://127.0.0.1:{port}");
        let (core, set) = waiting_set(
            &folder,
            &[("server", long, &url), ("client", "echo hi", "")],
        );
        let result = run_saved(&core);
        assert_eq!(result.started, 0);
        assert!(
            result.errors[0].contains("already in use"),
            "{:?}",
            result.errors
        );
        assert_eq!(result.not_started, ["client"]);
        close_port(listener);

        let id = crate::commands::launch_project(&core, set.entries[0].project_id.clone(), None)
            .unwrap()
            .id;
        let wait = |time| wait_until_ready(&core.sessions, &id, &url, time);
        assert!(
            wait(Duration::from_millis(300))
                .unwrap_err()
                .contains("didn't open")
        );
        let address = format!("127.0.0.1:{port}");
        let opener = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            std::net::TcpListener::bind(address).unwrap()
        });
        wait(Duration::from_secs(20)).unwrap();
        let result = run_saved(&core);
        assert_eq!(
            (result.started, result.skipped.len()),
            (1, 1),
            "{:?}",
            result.errors
        );
        drop(opener.join().unwrap());
        stop_session_by_id(&core.sessions, &id).unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        let error = loop {
            match wait(Duration::from_millis(100)) {
                Err(error) if error.contains("stopped") => break error,
                _ => assert!(Instant::now() < deadline, "the stop was never noticed"),
            }
        };
        assert!(error.contains("before it was ready"));
    }

    #[test]
    fn launch_sets_save_order_and_reject_removed_profiles() {
        let project = one_profile_project();
        let folder = TempDir::new();
        let path = folder.path().join(FILE);
        let mut set = set_for(&project);
        write_json(&path, &vec![set.clone()]).unwrap();
        let saved: Vec<LaunchSet> = read_json(&path).unwrap();
        assert_eq!(saved[0].entries[0].profile_id, "run");
        set.entries[0].profile_id = "removed".into();
        assert!(validate_set(&set, &[project]).is_err());
        fs::write(&path, "broken JSON").unwrap();
        assert!(read_json::<Vec<LaunchSet>>(&path).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "broken JSON");
    }

    #[test]
    fn launch_sets_continue_after_failure_and_skip_active_profiles() {
        let fixture = TempDir::new();
        let long_command = if cfg!(windows) {
            "ping -n 30 127.0.0.1 > NUL"
        } else {
            "sleep 30"
        };
        let mut projects = Vec::new();
        for (id, command) in [
            ("first", long_command),
            ("broken", ""),
            ("last", "echo launched > set-launched"),
        ] {
            let (mut project, mut profile) = pipeline_fixture(fixture.path(), "", command);
            profile.build_command.clear();
            if id == "broken" {
                profile.command = "codepad-definitely-missing".into();
            }
            project.id = id.into();
            project.name = id.into();
            project.profiles = vec![profile];
            projects.push(project);
        }
        let set = LaunchSet {
            id: "workspace".into(),
            name: "Workspace".into(),
            entries: projects
                .iter()
                .map(|p| SetEntry {
                    project_id: p.id.clone(),
                    profile_id: p.profiles[0].id.clone(),
                    wait: false,
                })
                .collect(),
        };
        let sessions = Sessions::default();
        let launch = |entry: &SetEntry| {
            let project = projects.iter().find(|p| p.id == entry.project_id).unwrap();
            start_session(project, &project.profiles[0], &sessions, None)
        };
        let result = run_launch_set(&set, &projects, &sessions, launch).unwrap();
        assert_eq!(result.started, 2);
        assert_eq!(result.errors.len(), 1);
        let result = run_launch_set(&set, &projects, &sessions, launch).unwrap();
        assert!(result.skipped.iter().any(|s| s.starts_with("first:")));
        let first_id = sessions.0.lock().unwrap()[0].info.id.clone();
        stop_session_by_id(&sessions, &first_id).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !fixture.path().join("set-launched").exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(fixture.path().join("set-launched").exists());
    }
}
