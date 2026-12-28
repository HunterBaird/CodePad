use crate::terminal_preferences::TerminalPreference;
use crate::{command_line, config_file, library_lock, storage};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

pub(crate) const LIBRARY_FILE: &str = "projects.json";

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub name: String,
    pub path: String,
    pub profiles: Vec<LaunchProfile>,
    pub default_profile_id: String,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub last_launched: Option<u64>,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub group: String,
    #[serde(default)]
    pub needs_review: bool,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchProfile {
    pub id: String,
    pub name: String,
    pub command: String,
    pub args: String,
    pub terminal: bool,
    #[serde(default)]
    pub capture_terminal_errors: bool,
    pub browser_url: String,
    #[serde(default)]
    pub terminal_preference: Option<TerminalPreference>,
    #[serde(default)]
    pub build_command: String,
    #[serde(default)]
    pub build_args: String,
    #[serde(default)]
    pub environment: BTreeMap<String, String>,
    #[serde(default)]
    pub env_file: String,
    #[serde(default)]
    pub accept_input: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyProject {
    id: String,
    name: String,
    path: String,
    command: String,
    args: String,
    terminal: bool,
    browser_url: String,
}

impl From<LegacyProject> for Project {
    fn from(old: LegacyProject) -> Self {
        let profile_id = format!("{}-launch", old.id);
        Project {
            id: old.id,
            name: old.name,
            path: old.path,
            default_profile_id: profile_id.clone(),
            profiles: vec![LaunchProfile {
                id: profile_id,
                name: "Launch".into(),
                command: old.command,
                args: old.args,
                terminal: old.terminal,
                browser_url: old.browser_url,
                ..Default::default()
            }],
            ..Default::default()
        }
    }
}

impl Project {
    pub(crate) fn duplicate(&self) -> Project {
        let mut copy = self.clone();
        copy.id = uuid::Uuid::new_v4().to_string();
        copy.name = format!("{} copy", self.name);
        copy.last_launched = None;
        for profile in &mut copy.profiles {
            let old = std::mem::replace(&mut profile.id, uuid::Uuid::new_v4().to_string());
            if copy.default_profile_id == old {
                copy.default_profile_id = profile.id.clone();
            }
        }
        copy
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderStatus {
    pub state: &'static str,
    pub message: Option<&'static str>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryProject {
    #[serde(flatten)]
    pub project: Project,
    pub folder_status: FolderStatus,
}

pub(crate) fn folder_status(path: &Path) -> FolderStatus {
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_dir() => FolderStatus {
            state: "available",
            message: None,
        },
        Ok(_) => FolderStatus {
            state: "notDirectory",
            message: Some("The saved path is no longer a folder. Locate your project folder."),
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => FolderStatus {
            state: "missing",
            message: Some(
                "This folder was not found. It may have moved, or its drive may be disconnected.",
            ),
        },
        Err(_) => FolderStatus {
            state: "unavailable",
            message: Some(
                "CodePad cannot access this folder. Check the drive or folder permissions, or locate it again.",
            ),
        },
    }
}

pub(crate) fn library_folder_status(project: &Project) -> FolderStatus {
    if project.needs_review && crate::platform::is_network_path(&project.path) {
        return FolderStatus {
            state: "notChecked",
            message: Some(
                "This project is in a network folder. CodePad connects to it after you review and save the project.",
            ),
        };
    }
    folder_status(Path::new(&project.path))
}

pub(crate) fn library_file(app: &crate::Core) -> PathBuf {
    config_file(app, LIBRARY_FILE)
}

pub(crate) fn read_projects(app: &crate::Core) -> Result<Vec<Project>, String> {
    let path = library_file(app);
    match storage::read_text(&path)? {
        None => Ok(Vec::new()),
        Some(contents) => parse_projects(&contents).map_err(|error| {
            let backup = storage::backup_path(&path);
            if backup.exists() {
                format!(
                    "{error}. The previous library is saved at {}.",
                    crate::display_path(&backup.to_string_lossy())
                )
            } else {
                error
            }
        }),
    }
}

pub(crate) fn find_project(app: &crate::Core, id: &str) -> Result<Project, String> {
    read_projects(app)?
        .into_iter()
        .find(|project| project.id == id)
        .ok_or_else(|| "Project not found".into())
}

pub(crate) fn write_projects(app: &crate::Core, projects: &[Project]) -> Result<(), String> {
    write_project_file(&library_file(app), projects)
}

pub(crate) fn write_project_file(path: &Path, projects: &[Project]) -> Result<(), String> {
    storage::write_json(path, &projects)
}

pub(crate) fn modify_projects<T>(
    app: &crate::Core,
    change: impl FnOnce(&mut Vec<Project>) -> Result<T, String>,
) -> Result<T, String> {
    let _guard = library_lock(app);
    let mut projects = read_projects(app)?;
    let result = change(&mut projects)?;
    write_projects(app, &projects)?;
    Ok(result)
}

pub(crate) fn parse_projects(contents: &str) -> Result<Vec<Project>, String> {
    let values: Vec<serde_json::Value> = serde_json::from_str(contents)
        .map_err(|error| format!("Could not read saved projects: {error}"))?;
    parse_project_values(values)
}

pub(crate) fn parse_project_values(values: Vec<serde_json::Value>) -> Result<Vec<Project>, String> {
    values
        .into_iter()
        .map(|value| {
            if value.get("profiles").is_some() {
                serde_json::from_value(value)
                    .map_err(|error| format!("Invalid saved project: {error}"))
            } else {
                serde_json::from_value::<LegacyProject>(value)
                    .map(Project::from)
                    .map_err(|error| format!("Invalid saved project: {error}"))
            }
        })
        .collect()
}

fn limit(value: &str, maximum: usize, label: &str) -> Result<(), String> {
    if value.chars().count() > maximum {
        return Err(format!("Keep {label} within {maximum} characters."));
    }
    Ok(())
}

pub(crate) fn validate_environment(environment: &BTreeMap<String, String>) -> Result<(), String> {
    for (key, value) in environment {
        if key.is_empty() || key.contains(['=', '\0']) || value.contains('\0') {
            return Err("Environment variable names must be nonempty and cannot contain = or a null character.".into());
        }
    }
    Ok(())
}

pub(crate) fn validate_browser_url(address: &str) -> Result<(), String> {
    if !address.is_empty() {
        let url = url::Url::parse(address).map_err(|_| "Enter a valid browser URL.")?;
        if !["http", "https"].contains(&url.scheme()) {
            return Err("Browser URL must use http or https.".into());
        }
    }
    Ok(())
}

pub(crate) fn validate_definition(project: &mut Project) -> Result<(), String> {
    project.name = project.name.trim().to_string();
    project.group = project.group.trim().to_string();
    project.category = project.category.trim().to_string();
    project.icon = project.icon.trim().to_string();
    limit(&project.name, 100, "project names")?;
    limit(&project.group, 80, "groups")?;
    limit(&project.category, 50, "categories")?;
    limit(&project.icon, 16, "icons")?;
    limit(&project.notes, 10000, "project notes")?;
    if project.name.is_empty() || project.profiles.is_empty() {
        return Err("Enter a project name and at least one launch profile".into());
    }
    let mut seen = HashSet::new();
    for profile in &mut project.profiles {
        profile.name = profile.name.trim().to_string();
        profile.command = profile.command.trim().to_string();
        profile.browser_url = profile.browser_url.trim().to_string();
        profile.env_file = profile.env_file.trim().to_string();
        if profile.id.is_empty() {
            profile.id = uuid::Uuid::new_v4().to_string();
        }
        if profile.name.is_empty() || profile.command.is_empty() {
            return Err("Each launch profile needs a name and command".into());
        }
        limit(&profile.name, 100, "profile names")?;
        if !seen.insert(profile.id.clone()) {
            return Err("Launch profile IDs must be unique".into());
        }
        for (label, value) in [
            ("command", &profile.command),
            ("arguments", &profile.args),
            ("build command", &profile.build_command),
            ("build arguments", &profile.build_args),
        ] {
            command_line::split(value).map_err(|error| {
                format!(
                    "Check the quotes in the {label} of {}: {error}",
                    profile.name
                )
            })?;
        }
        validate_environment(&profile.environment)?;
        validate_browser_url(&profile.browser_url)?;
    }
    if project.default_profile_id.is_empty() {
        project.default_profile_id = project.profiles[0].id.clone();
    }
    if !seen.contains(&project.default_profile_id) {
        return Err("Choose a valid default launch profile".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[cfg(windows)]
    #[test]
    fn batch_import_skips_a_plain_legacy_folder_path() {
        let folder = TempDir::new();
        let core = crate::Core::new(folder.path().to_owned(), || {}).unwrap();
        let (mut project, profile) = crate::test_support::pipeline_fixture(folder.path(), "", "");
        project.profiles = vec![profile];
        project.path = format!("{}/", crate::display_path(&project.path).replace('\\', "/"));
        write_projects(&core, &[project.clone()]).unwrap();
        let added = crate::commands::save_projects_batch(&core, vec![project.duplicate()]).unwrap();
        assert!(added.is_empty());
        assert_eq!(read_projects(&core).unwrap().len(), 1);
    }

    #[test]
    fn loads_a_saved_single_command_project_as_a_profile() {
        let old = r#"[{"id":"old-project","name":"Example","path":"C:/example","command":"python","args":"main.py","terminal":true,"browserUrl":""}]"#;
        let projects = parse_projects(old).unwrap();
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].default_profile_id, "old-project-launch");
        assert_eq!(projects[0].profiles[0].command, "python");
    }

    #[test]
    fn saves_and_reloads_multiple_profiles() {
        let folder = TempDir::new();
        let file = folder.path().join("projects.json");
        let mut project = Project {
            id: "example".into(),
            name: "Example".into(),
            path: folder.path().to_string_lossy().to_string(),
            default_profile_id: "run".into(),
            profiles: vec![LaunchProfile {
                id: "run".into(),
                name: "Launch".into(),
                command: "example".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        write_project_file(&file, &[project.clone()]).unwrap();
        project.profiles.push(LaunchProfile {
            id: "dev".into(),
            name: "Develop".into(),
            command: "example".into(),
            args: "--dev".into(),
            terminal: true,
            browser_url: "http://localhost:3000".into(),
            ..Default::default()
        });
        let expected = serde_json::to_value(&project).unwrap();
        write_project_file(&file, &[project]).unwrap();
        let backup =
            parse_projects(&fs::read_to_string(file.with_extension("json.bak")).unwrap()).unwrap();
        assert_eq!(backup[0].profiles.len(), 1);
        let loaded = parse_projects(&fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(serde_json::to_value(&loaded[0]).unwrap(), expected);
        assert_eq!(loaded[0].profiles.len(), 2);
        assert_eq!(loaded[0].profiles[1].name, "Develop");
    }

    #[test]
    fn duplicates_preserve_configuration_with_fresh_identity() {
        let project: Project = serde_json::from_value(serde_json::json!({"id":"one", "name":"Example", "path":"/tmp", "notes":"Setup notes", "group":"Work", "defaultProfileId":"run", "profiles":[{"id":"run", "name":"Run", "command":"echo", "args":"hello", "terminal":false,"browserUrl":""}]})).unwrap();
        let copy = project.duplicate();
        assert_ne!(copy.id, project.id);
        assert_ne!(copy.profiles[0].id, project.profiles[0].id);
        assert_eq!(copy.default_profile_id, copy.profiles[0].id);
        assert_eq!(copy.notes, "Setup notes");
        assert_eq!(copy.group, "Work");
        assert_eq!(copy.profiles[0].args, "hello");
    }

    #[test]
    fn reads_new_library_fields_with_defaults() {
        let data = r#"[{"id":"one","name":"One","path":"/tmp","defaultProfileId":"run","profiles":[{"id":"run","name":"Run","command":"echo","args":"","terminal":false,"browserUrl":""}]}]"#;
        let project = parse_projects(data).unwrap().remove(0);
        assert!(!project.favorite);
        assert!(!project.profiles[0].capture_terminal_errors);
        assert!(project.category.is_empty());
        assert!(project.last_launched.is_none());
    }
}
