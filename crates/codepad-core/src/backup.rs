use crate::launch_sets::{self, LaunchSet};
use crate::projects::{
    Project, parse_project_values, read_projects, validate_definition, write_projects,
};
use crate::{library_lock, platform::is_network_path, storage};
use serde::Serialize;
use serde_json::Value;
use std::fs;
use std::path::Path;

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    pub imported: usize,
    pub skipped: usize,
    pub sets_imported: usize,
    pub sets_skipped: usize,
}

pub(crate) fn export_library(app: &crate::Core, path: &Path) -> Result<usize, String> {
    if settings_destination(app, path) {
        return Err("Choose a different file: this one stores CodePad settings.".into());
    }
    let projects: Vec<_> = read_projects(app)?
        .into_iter()
        .map(|mut project| {
            project.needs_review = false;
            project
        })
        .collect();
    let sets: Vec<LaunchSet> = storage::read_json(&launch_sets::file(app))?;
    let document =
        serde_json::json!({"schemaVersion": 3, "projects": projects, "launchSets": sets});
    let bytes = serde_json::to_vec_pretty(&document).map_err(|error| error.to_string())?;
    fs::write(path, bytes).map_err(|error| error.to_string())?;
    Ok(projects.len())
}

fn settings_destination(app: &crate::Core, path: &Path) -> bool {
    let destination = path.canonicalize().unwrap_or_else(|_| path.to_owned());
    let Some(name) = destination.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let name = name.trim_end_matches([' ', '.']).to_ascii_lowercase();
    let reserved = [
        crate::projects::LIBRARY_FILE,
        launch_sets::FILE,
        crate::external_tools::FILE,
        crate::terminal_preferences::FILE,
        "history.json",
        "desktop.json",
    ];
    if !reserved.contains(&name.strip_suffix(".bak").unwrap_or(&name)) {
        return false;
    }
    let parent = destination.parent().unwrap_or(Path::new("."));
    match (parent.canonicalize(), app.config_dir.canonicalize()) {
        (Ok(parent), Ok(config)) => parent == config,
        _ => parent == app.config_dir,
    }
}

pub(crate) fn prepare_import(contents: &str) -> Result<(Vec<Project>, Vec<LaunchSet>), String> {
    let missing_projects = || "Backup must contain a projects list".to_string();
    let (entries, sets) = match serde_json::from_str(contents).map_err(|error| error.to_string())? {
        Value::Array(entries) => (entries, None),
        Value::Object(mut document) => match document.remove("projects") {
            Some(Value::Array(entries)) => (entries, document.remove("launchSets")),
            _ => return Err(missing_projects()),
        },
        _ => return Err(missing_projects()),
    };
    let mut incoming = parse_project_values(entries)?;
    for project in &mut incoming {
        if project.id.trim().is_empty() {
            return Err("Backup contains a project without an ID".into());
        }
        let name = project.name.clone();
        validate_definition(project)
            .map_err(|error| format!("Backup contains an invalid project ({name}): {error}"))?;
        if !is_network_path(&project.path)
            && let Ok(folder) = Path::new(&project.path).canonicalize()
            && folder.is_dir()
        {
            project.path = folder.to_string_lossy().into();
        }
        project.needs_review = true;
    }
    let sets = match sets {
        Some(sets @ Value::Array(_)) => serde_json::from_value(sets).map_err(|e| e.to_string())?,
        _ => Vec::new(),
    };
    Ok((incoming, sets))
}

pub(crate) fn import_document(app: &crate::Core, contents: &str) -> Result<ImportResult, String> {
    let (incoming, incoming_sets) = prepare_import(contents)?;
    let _guard = library_lock(app);
    let mut projects = read_projects(app)?;
    let mut result = ImportResult::default();
    for project in incoming {
        if projects.iter().any(|existing| existing.id == project.id) {
            result.skipped += 1;
        } else {
            projects.push(project);
            result.imported += 1;
        }
    }
    if result.imported > 0 {
        write_projects(app, &projects)?;
    }
    if !incoming_sets.is_empty() {
        let path = launch_sets::file(app);
        let mut sets: Vec<LaunchSet> = storage::read_json(&path)?;
        for mut set in incoming_sets {
            set.name = set.name.trim().into();
            if sets.iter().any(|s| s.id == set.id)
                || set.id.is_empty()
                || launch_sets::validate_set(&set, &projects).is_err()
            {
                result.sets_skipped += 1;
            } else {
                sets.push(set);
                result.sets_imported += 1;
            }
        }
        if result.sets_imported > 0 {
            storage::write_json(&path, &sets)?;
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn backup_with(project: serde_json::Value) -> String {
        serde_json::json!({ "schemaVersion": 3, "projects": [project] }).to_string()
    }

    fn backup_project() -> serde_json::Value {
        serde_json::json!({
            "id": "imported", "name": "  Imported  ", "path": "/does/not/exist",
            "defaultProfileId": "run",
            "profiles": [{ "id": "run", "name": "Run", "command": "app", "args": "--x",
                           "terminal": false, "browserUrl": "" }]
        })
    }

    #[test]
    fn imports_are_validated_and_need_review_before_launching() {
        let (projects, sets) = prepare_import(&backup_with(backup_project())).unwrap();
        assert!(sets.is_empty());
        assert_eq!(projects.len(), 1);
        assert!(projects[0].needs_review);
        assert_eq!(projects[0].name, "Imported");
        assert_eq!(projects[0].path, "/does/not/exist");

        let mut bad_env = backup_project();
        bad_env["profiles"][0]["environment"] = serde_json::json!({ "BAD=NAME": "x" });
        assert!(prepare_import(&backup_with(bad_env)).is_err());

        let mut bad_url = backup_project();
        bad_url["profiles"][0]["browserUrl"] = "file:///etc/passwd".into();
        assert!(prepare_import(&backup_with(bad_url)).is_err());

        let mut bad_quotes = backup_project();
        bad_quotes["profiles"][0]["args"] = "\"unfinished".into();
        assert!(prepare_import(&backup_with(bad_quotes)).is_err());

        let mut duplicate_profiles = backup_project();
        let profile = duplicate_profiles["profiles"][0].clone();
        duplicate_profiles["profiles"] = serde_json::json!([profile.clone(), profile]);
        assert!(prepare_import(&backup_with(duplicate_profiles)).is_err());

        let mut network = backup_project();
        network["path"] = r"\\localhost\C$\Windows".into();
        let (projects, _) = prepare_import(&backup_with(network)).unwrap();
        assert_eq!(projects[0].path, r"\\localhost\C$\Windows");
        let status = crate::projects::library_folder_status(&projects[0]);
        assert_eq!(status.state == "notChecked", cfg!(windows));

        let mut claims_reviewed = backup_project();
        claims_reviewed["needsReview"] = false.into();
        assert!(prepare_import(&backup_with(claims_reviewed)).unwrap().0[0].needs_review);
    }
}
