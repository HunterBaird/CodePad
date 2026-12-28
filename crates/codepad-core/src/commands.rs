use crate::backup::{self, ImportResult};
use crate::detect::{
    DiscoveredProject, Suggestion, detect_in, scan_workspace as scan_workspace_in,
};
use crate::launch_checks::{check_profile_now, check_terminal};
use crate::launch_sets::{self, LaunchSet, SetLaunchResult};
use crate::platform::{external_path, folder_key, hide_console, open_folder};
use crate::projects::{
    LaunchProfile, LibraryProject, Project, find_project, library_file, library_folder_status,
    modify_projects, read_projects, validate_browser_url, validate_definition,
};
use crate::relocate::relocate_definition;
use crate::sessions::{
    SessionInfo, send_input as send_session_input, start_session, stop_session_by_id,
};
use crate::terminal_preferences::{self, TerminalPreference};
use crate::{
    config_file, external_tools, git_integration, library_lock, session_log, session_monitor,
    session_runner, storage,
};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryLocation {
    pub library_path: String,
    pub tools_path: String,
    pub executable_path: String,
    pub exists: bool,
    pub project_count: Option<usize>,
    pub error: Option<String>,
}

pub fn library_location(app: &crate::Core) -> Result<LibraryLocation, String> {
    let path = library_file(app);
    let result = read_projects(app);
    Ok(LibraryLocation {
        tools_path: config_file(app, external_tools::FILE)
            .to_string_lossy()
            .into(),
        executable_path: std::env::current_exe()
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .into(),
        exists: path.exists(),
        library_path: path.to_string_lossy().into(),
        project_count: result.as_ref().ok().map(Vec::len),
        error: result.err(),
    })
}

pub fn open_settings_folder(app: &crate::Core) -> Result<(), String> {
    let path = library_file(app);
    let folder = path.parent().ok_or("Invalid settings folder")?;
    fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    open_folder(&folder.to_string_lossy()).map_err(|e| e.to_string())
}

pub fn get_terminal_preference(app: &crate::Core) -> Result<TerminalPreference, String> {
    terminal_preferences::read_saved(app)
}

pub fn save_terminal_preference(
    app: &crate::Core,
    preference: TerminalPreference,
) -> Result<(), String> {
    check_terminal(&preference)?;
    let _guard = library_lock(app);
    terminal_preferences::write(&config_file(app, terminal_preferences::FILE), &preference)
}

pub fn check_profile(
    app: &crate::Core,
    path: String,
    profile: LaunchProfile,
) -> Result<String, String> {
    check_profile_now(app, path, profile)
}

pub fn list_projects(app: &crate::Core) -> Result<Vec<LibraryProject>, String> {
    Ok(read_projects(app)?
        .into_iter()
        .map(|project| LibraryProject {
            folder_status: library_folder_status(&project),
            project,
        })
        .collect())
}

pub fn relocate_project(app: &crate::Core, id: String, path: String) -> Result<usize, String> {
    modify_projects(app, |projects| {
        let project = projects
            .iter_mut()
            .find(|project| project.id == id)
            .ok_or("Project not found")?;
        relocate_definition(project, Path::new(&path))
    })
}

pub fn detect_targets(path: String) -> Result<Vec<Suggestion>, String> {
    detect_in(Path::new(&path))
}

pub fn scan_workspace(
    root: String,
    max_depth: Option<usize>,
) -> Result<Vec<DiscoveredProject>, String> {
    scan_workspace_in(Path::new(&root), max_depth.unwrap_or(3))
}

pub fn save_projects_batch(
    app: &crate::Core,
    projects: Vec<Project>,
) -> Result<Vec<Project>, String> {
    let mut prepared = Vec::with_capacity(projects.len());
    for mut project in projects {
        validate_definition(&mut project)?;
        let folder = Path::new(&project.path)
            .canonicalize()
            .map_err(|error| format!("{}: {error}", project.name))?;
        if !folder.is_dir() {
            return Err(format!("{}: project path must be a folder", project.name));
        }
        project.path = folder.to_string_lossy().to_string();
        project.needs_review = false;
        if project.id.is_empty() {
            project.id = uuid::Uuid::new_v4().to_string();
        }
        prepared.push(project);
    }
    modify_projects(app, |existing| {
        let mut paths: std::collections::HashSet<_> =
            existing.iter().map(|item| folder_key(&item.path)).collect();
        let mut added = Vec::new();
        for project in prepared {
            if paths.insert(folder_key(&project.path)) {
                existing.push(project.clone());
                added.push(project);
            }
        }
        Ok(added)
    })
}

pub fn open_url(url: String) -> Result<(), String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("Enter a browser URL.".into());
    }
    validate_browser_url(trimmed)?;
    open::that(trimmed).map_err(|error| error.to_string())
}

pub fn save_project(app: &crate::Core, mut project: Project) -> Result<Project, String> {
    validate_definition(&mut project)?;
    let folder = Path::new(&project.path)
        .canonicalize()
        .map_err(|error| error.to_string())?;
    if !folder.is_dir() {
        return Err("Project path must be a folder".into());
    }
    project.path = folder.to_string_lossy().to_string();
    project.needs_review = false;
    if project.id.is_empty() {
        project.id = uuid::Uuid::new_v4().to_string();
    }
    modify_projects(app, |projects| {
        if let Some(existing) = projects.iter_mut().find(|item| item.id == project.id) {
            if folder_key(&existing.path) != folder_key(&project.path) {
                let destination = PathBuf::from(&project.path);
                project.path = existing.path.clone();
                relocate_definition(&mut project, &destination)?;
            }
            *existing = project.clone();
        } else {
            projects.push(project.clone());
        }
        Ok(project)
    })
}

pub fn delete_project(app: &crate::Core, id: String) -> Result<(), String> {
    modify_projects(app, |projects| {
        projects.retain(|project| project.id != id);
        Ok(())
    })
}

pub fn set_favorite(app: &crate::Core, id: String, favorite: bool) -> Result<(), String> {
    modify_projects(app, |projects| {
        let project = projects
            .iter_mut()
            .find(|item| item.id == id)
            .ok_or("Project not found")?;
        project.favorite = favorite;
        Ok(())
    })
}

pub fn duplicate_project(app: &crate::Core, id: String) -> Result<Project, String> {
    modify_projects(app, |projects| {
        let source = projects
            .iter()
            .find(|p| p.id == id)
            .ok_or("Project not found")?;
        let copy = source.duplicate();
        projects.push(copy.clone());
        Ok(copy)
    })
}

pub fn export_library(app: &crate::Core, path: String) -> Result<usize, String> {
    backup::export_library(app, Path::new(&path))
}

pub fn import_library(app: &crate::Core, path: String) -> Result<ImportResult, String> {
    let contents = fs::read_to_string(path).map_err(|error| error.to_string())?;
    backup::import_document(app, &contents)
}

pub fn launch_project(
    app: &crate::Core,
    id: String,
    profile_id: Option<String>,
) -> Result<SessionInfo, String> {
    launch_project_now(app, &id, profile_id.as_deref(), false)
}

pub fn port_conflict(
    app: &crate::Core,
    id: String,
    profile_id: Option<String>,
) -> Result<Option<crate::PortConflict>, String> {
    let project = find_project(app, &id)?;
    if project.needs_review {
        return Ok(None);
    }
    let selected = profile_id.as_deref().unwrap_or(&project.default_profile_id);
    let profile = project
        .profiles
        .iter()
        .find(|item| item.id == selected)
        .ok_or("Launch profile not found")?;
    crate::ports::conflict(app, &profile.browser_url)
}

pub fn run_with_output(
    app: &crate::Core,
    id: String,
    profile_id: String,
) -> Result<SessionInfo, String> {
    launch_project_now(app, &id, Some(&profile_id), true)
}

fn reviewed_project(app: &crate::Core, id: &str) -> Result<Project, String> {
    let project = find_project(app, id)?;
    if project.needs_review {
        return Err(format!(
            "{} was imported from a backup. Open it with Edit project, check its launch commands, and click Save project before launching it.",
            project.name
        ));
    }
    Ok(project)
}

fn launch_project_now(
    app: &crate::Core,
    id: &str,
    profile_id: Option<&str>,
    capture_output: bool,
) -> Result<SessionInfo, String> {
    let project = reviewed_project(app, id)?;
    let selected_id = profile_id.unwrap_or(&project.default_profile_id);
    let mut profile = project
        .profiles
        .iter()
        .find(|item| item.id == selected_id)
        .ok_or("Launch profile not found")?
        .clone();
    if capture_output {
        if app.sessions.is_active(id, selected_id)? {
            return Err("This profile is already running.".into());
        }
        profile.terminal = false;
        profile.capture_terminal_errors = false;
    } else if profile.terminal_preference.is_none() {
        profile.terminal_preference = Some(terminal_preferences::read_saved(app)?);
    }
    let launched = start_session(&project, &profile, &app.sessions, None);
    session_monitor::session_changed(app);
    let info = launched?;
    let _ = modify_projects(app, |projects| {
        if let Some(saved) = projects.iter_mut().find(|item| item.id == project.id) {
            saved.last_launched = Some(session_runner::now());
        }
        Ok(())
    });
    Ok(info)
}

#[derive(Serialize)]
pub struct SessionPage {
    pub sessions: Vec<SessionInfo>,
    pub warning: Option<String>,
}

pub fn list_sessions(app: &crate::Core) -> Result<SessionPage, String> {
    match session_monitor::view(app) {
        Ok(sessions) => Ok(SessionPage {
            sessions,
            warning: None,
        }),
        Err(error) => Ok(SessionPage {
            sessions: session_monitor::live(app)?.into_iter().rev().collect(),
            warning: Some(format!(
                "Saved history is unavailable: {error}. Current sessions still work. Clear history to reset the saved history file."
            )),
        }),
    }
}

pub fn clear_launch_history(app: &crate::Core) -> Result<(), String> {
    session_monitor::clear(app)?;
    session_monitor::notify(app);
    Ok(())
}

pub fn send_input(app: &crate::Core, id: String, line: String) -> Result<(), String> {
    send_session_input(&app.sessions, &id, Some(&line))
}

pub fn end_input(app: &crate::Core, id: String) -> Result<(), String> {
    send_session_input(&app.sessions, &id, None)?;
    session_monitor::notify(app);
    Ok(())
}

pub fn git_pull(app: &crate::Core, id: String) -> Result<git_integration::GitInfo, String> {
    let project = reviewed_project(app, &id)?;
    git_integration::pull(Path::new(&project.path))
}

pub fn open_session_log(app: &crate::Core, id: String) -> Result<(), String> {
    let path = app
        .sessions
        .log_folder()
        .map(|folder| session_log::log_file(folder, &id))
        .filter(|path| path.is_file())
        .ok_or("The log file for this session no longer exists.")?;
    open::that(external_path(&path.to_string_lossy())).map_err(|error| error.to_string())
}

pub fn stop_session(app: &crate::Core, id: String) -> Result<SessionInfo, String> {
    let result = stop_session_by_id(&app.sessions, &id);
    session_monitor::session_changed(app);
    result
}

pub fn stop_all_sessions(app: &crate::Core) -> Result<usize, String> {
    let ids: Vec<String> = {
        let sessions = &app.sessions;
        let items = sessions.0.lock().map_err(|e| e.to_string())?;
        items
            .iter()
            .filter(|s| s.info.status.is_active() && s.info.can_stop)
            .map(|s| s.info.id.clone())
            .collect()
    };
    let mut stopped = 0;
    for id in ids {
        if stop_session_by_id(&app.sessions, &id).is_ok() {
            stopped += 1;
        }
    }
    session_monitor::session_changed(app);
    Ok(stopped)
}

pub fn list_launch_sets(app: &crate::Core) -> Result<Vec<LaunchSet>, String> {
    storage::read_json(&launch_sets::file(app))
}

pub fn save_launch_set(app: &crate::Core, mut set: LaunchSet) -> Result<(), String> {
    set.name = set.name.trim().into();
    let _guard = library_lock(app);
    launch_sets::validate_set(&set, &read_projects(app)?)?;
    if set.id.is_empty() {
        set.id = uuid::Uuid::new_v4().to_string();
    }
    let path = launch_sets::file(app);
    let mut sets: Vec<LaunchSet> = storage::read_json(&path)?;
    if let Some(existing) = sets.iter_mut().find(|s| s.id == set.id) {
        *existing = set;
    } else {
        sets.push(set);
    }
    storage::write_json(&path, &sets)
}

pub fn delete_launch_set(app: &crate::Core, id: String) -> Result<(), String> {
    let _guard = library_lock(app);
    let path = launch_sets::file(app);
    let mut sets: Vec<LaunchSet> = storage::read_json(&path)?;
    sets.retain(|s| s.id != id);
    storage::write_json(&path, &sets)
}

pub fn launch_set(app: &crate::Core, id: String) -> Result<SetLaunchResult, String> {
    let sets: Vec<LaunchSet> = storage::read_json(&launch_sets::file(app))?;
    let set = sets
        .iter()
        .find(|s| s.id == id)
        .ok_or("Launch set not found")?;
    let projects = read_projects(app)?;
    let result = launch_sets::run_launch_set(set, &projects, &app.sessions, |entry| {
        launch_project_now(app, &entry.project_id, Some(&entry.profile_id), false)
    });
    session_monitor::session_changed(app);
    result
}

pub fn open_project_folder(app: &crate::Core, id: String) -> Result<(), String> {
    let project = find_project(app, &id)?;
    if !Path::new(&project.path).is_dir() {
        return Err("Project folder is missing".into());
    }
    open_folder(&project.path).map_err(|error| error.to_string())
}

pub fn git_status(
    app: &crate::Core,
    id: String,
    check_remote: bool,
) -> Result<git_integration::GitInfo, String> {
    let project = reviewed_project(app, &id)?;
    Ok(git_integration::inspect(
        Path::new(&project.path),
        check_remote,
    ))
}

pub fn open_repository(app: &crate::Core, id: String) -> Result<(), String> {
    let project = reviewed_project(app, &id)?;
    let target = git_integration::repository_target(Path::new(&project.path))?;
    match target {
        git_integration::Repository::Site(url) => open::that(url),
        git_integration::Repository::Folder(root) => open_folder(&root),
    }
    .map_err(|error| error.to_string())
}

fn tools_file(app: &crate::Core) -> PathBuf {
    config_file(app, external_tools::FILE)
}

pub fn list_tools(app: &crate::Core) -> Result<external_tools::ToolList, String> {
    external_tools::read(&tools_file(app))
        .map(external_tools::list)
        .map(external_tools::with_icons)
}

pub fn save_tool(
    app: &crate::Core,
    tool: external_tools::Tool,
    preferred: bool,
) -> Result<(), String> {
    let _guard = library_lock(app);
    let path = tools_file(app);
    let mut settings = external_tools::read(&path)?;
    external_tools::save(&mut settings, tool, preferred)?;
    external_tools::write(&path, &settings)
}

pub fn remove_tool(app: &crate::Core, id: String) -> Result<(), String> {
    let _guard = library_lock(app);
    let path = tools_file(app);
    let mut settings = external_tools::read(&path)?;
    settings.tools.retain(|tool| tool.id != id);
    if settings.preferred_tool_id.as_deref() == Some(&id) {
        settings.preferred_tool_id = None;
    }
    external_tools::write(&path, &settings)
}

pub fn prefer_tool(app: &crate::Core, id: String) -> Result<(), String> {
    let _guard = library_lock(app);
    let path = tools_file(app);
    let mut settings = external_tools::read(&path)?;
    if !external_tools::list(settings.clone())
        .tools
        .iter()
        .any(|choice| choice.tool.id == id)
    {
        return Err("Tool not found. Rescan the list or add a custom tool.".into());
    }
    settings.preferred_tool_id = Some(id);
    external_tools::write(&path, &settings)
}

pub fn open_with(app: &crate::Core, id: String, tool_id: String) -> Result<(), String> {
    open_with_now(app, &id, &tool_id)
}

fn open_with_now(app: &crate::Core, id: &str, tool_id: &str) -> Result<(), String> {
    let project = reviewed_project(app, id)?;
    let tool = external_tools::list(external_tools::read(&tools_file(app))?)
        .tools
        .into_iter()
        .find(|choice| choice.tool.id == tool_id)
        .ok_or("Tool not found. Rescan the list or add a custom tool.")?
        .tool;
    let (executable, args) = external_tools::invocation(&tool, Path::new(&project.path))?;
    if tool.terminal {
        let profile = LaunchProfile {
            id: tool.id,
            name: format!("Open with {}", tool.name),
            command: tool.command,
            args: tool.args,
            terminal: true,
            terminal_preference: Some(terminal_preferences::read_saved(app)?),
            ..Default::default()
        };
        let started = start_session(&project, &profile, &app.sessions, Some((executable, args)));
        session_monitor::session_changed(app);
        started?;
    } else {
        let mut command = Command::new(executable);
        command
            .args(args)
            .current_dir(external_path(&project.path))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut child = hide_console(&mut command)
            .spawn()
            .map_err(|error| format!("Could not open {}: {error}", tool.name))?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
    Ok(())
}
