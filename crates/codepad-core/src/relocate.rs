use crate::command_line::{self, quote};
use crate::platform::display_path;
use crate::projects::Project;
use std::path::Path;

pub(crate) fn relocated_reference(value: &str, old: &Path, new: &Path) -> Option<String> {
    if !Path::new(value).is_absolute() || old.parent().is_none() {
        return None;
    }
    fn normalized(path: &str) -> String {
        let path = display_path(path);
        if cfg!(windows) {
            path.replace('\\', "/")
        } else {
            path
        }
    }
    let value = normalized(value);
    let old = normalized(&old.to_string_lossy());
    let parts: Vec<_> = value.split('/').filter(|part| !part.is_empty()).collect();
    let original: Vec<_> = old.split('/').filter(|part| !part.is_empty()).collect();
    if parts.len() < original.len()
        || !parts.iter().zip(&original).all(|(a, b)| {
            if cfg!(windows) {
                a.eq_ignore_ascii_case(b)
            } else {
                a == b
            }
        })
    {
        return None;
    }
    let suffix = &parts[original.len()..];
    if suffix
        .iter()
        .any(|part| *part == ".." || (cfg!(windows) && part.contains(':')))
    {
        return None;
    }
    let mut destination = new.to_owned();
    for part in suffix {
        destination.push(part);
    }
    Some(crate::external_path(&destination.to_string_lossy()))
}

pub(crate) fn relocate_definition(
    project: &mut Project,
    destination: &Path,
) -> Result<usize, String> {
    let destination = destination
        .canonicalize()
        .map_err(|error| format!("Cannot use the selected folder: {error}"))?;
    if !destination.is_dir() {
        return Err("Choose a project folder, rather than a file.".into());
    }
    let old = Path::new(&project.path);
    if crate::folder_key(&project.path) == crate::folder_key(&destination.to_string_lossy()) {
        project.path = destination.to_string_lossy().into_owned();
        return Ok(0);
    }
    let remap = |input: &str| -> Option<String> {
        let mut words = command_line::split(input).ok()?;
        let mut changed = false;
        for word in &mut words {
            let replacement = relocated_reference(word, old, &destination).or_else(|| {
                let (flag, value) = word.split_once('=')?;
                if !flag.starts_with('-') {
                    return None;
                }
                relocated_reference(value, old, &destination).map(|path| format!("{flag}={path}"))
            });
            if let Some(replacement) = replacement {
                *word = replacement;
                changed = true;
            }
        }
        changed.then(|| {
            words
                .iter()
                .map(|word| quote(word))
                .collect::<Vec<_>>()
                .join(" ")
        })
    };
    let mut adjusted = 0;
    for profile in &mut project.profiles {
        let mut changed = false;
        for field in [
            &mut profile.command,
            &mut profile.args,
            &mut profile.build_command,
            &mut profile.build_args,
        ] {
            if let Some(value) = remap(field.as_str()) {
                *field = value;
                changed = true;
            }
        }
        if let Some(path) = relocated_reference(&profile.env_file, old, &destination) {
            profile.env_file = path;
            changed = true;
        }
        adjusted += usize::from(changed);
    }
    project.path = destination.to_string_lossy().into();
    Ok(adjusted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launch_checks::parse_launch;
    use crate::projects::{LaunchProfile, folder_status, parse_projects, write_project_file};
    use crate::test_support::TempDir;
    use std::fs;
    use std::path::PathBuf;

    #[test]
    fn relocates_a_moved_project_without_losing_its_settings() {
        let fixture = TempDir::new();
        let original = fixture.0.join("Original project");
        let moved = fixture.0.join("Moved project's folder");
        fs::create_dir(&original).unwrap();
        let original = original.canonicalize().unwrap();
        fs::write(original.join("main.py"), "test").unwrap();
        let external = fixture.0.join("external-python.exe");
        let mut project = Project {
            id: "saved-project".into(),
            name: "My app".into(),
            path: original.canonicalize().unwrap().to_string_lossy().into(),
            profiles: vec![
                LaunchProfile {
                    id: "launch".into(),
                    name: "Launch".into(),
                    command: "uv".into(),
                    args: "run main.py".into(),
                    terminal: true,
                    browser_url: "http://localhost:3000".into(),
                    ..Default::default()
                },
                LaunchProfile {
                    id: "local".into(),
                    name: "Local executable".into(),
                    command: quote(&original.join("app.exe").to_string_lossy()),
                    args: format!(
                        "--config={} --shared={}",
                        quote(&original.join("config.json").to_string_lossy()),
                        quote(&external.to_string_lossy())
                    ),
                    ..Default::default()
                },
                LaunchProfile {
                    id: "external".into(),
                    name: "External runtime".into(),
                    command: quote(&external.to_string_lossy()),
                    args: "main.py --title 'Keep my title'".into(),
                    ..Default::default()
                },
            ],
            default_profile_id: "launch".into(),
            favorite: true,
            category: "Games".into(),
            icon: "G".into(),
            last_launched: Some(12345),
            ..Default::default()
        };
        let before = serde_json::to_value(&project).unwrap();
        let file = fixture.0.join("projects.json");
        write_project_file(&file, &[project.clone()]).unwrap();
        assert!(
            original.starts_with(fixture.0.canonicalize().unwrap())
                && moved.starts_with(&fixture.0)
        );
        fs::rename(&original, &moved).unwrap();
        assert_eq!(folder_status(Path::new(&project.path)).state, "missing");
        assert_eq!(relocate_definition(&mut project, &moved).unwrap(), 1);
        write_project_file(&file, &[project]).unwrap();
        let saved = parse_projects(&fs::read_to_string(&file).unwrap())
            .unwrap()
            .remove(0);
        assert_eq!(folder_status(Path::new(&saved.path)).state, "available");
        assert_eq!(saved.path, moved.canonicalize().unwrap().to_string_lossy());
        let after = serde_json::to_value(&saved).unwrap();
        for field in [
            "id",
            "name",
            "defaultProfileId",
            "favorite",
            "category",
            "icon",
            "lastLaunched",
        ] {
            assert_eq!(after[field], before[field], "Changed {field}");
        }
        assert_eq!(after["profiles"][0], before["profiles"][0]);
        assert_eq!(after["profiles"][2], before["profiles"][2]);
        let (command, args) = parse_launch(Path::new(&saved.path), &saved.profiles[1]).unwrap();
        assert_eq!(
            PathBuf::from(command),
            Path::new(&crate::external_path(&saved.path)).join("app.exe")
        );
        assert_eq!(
            args[0],
            format!(
                "--config={}",
                Path::new(&crate::external_path(&saved.path))
                    .join("config.json")
                    .display()
            )
        );
        assert_eq!(args[1], format!("--shared={}", external.display()));
        assert!(
            after.get("folderStatus").is_none(),
            "Folder availability must be computed rather than saved"
        );
    }

    #[test]
    fn refuses_bad_relocation_targets_without_modifying_the_project() {
        let fixture = TempDir::new();
        let file = fixture.0.join("not-a-folder");
        fs::write(&file, "test").unwrap();
        let mut project = Project {
            id: "saved".into(),
            name: "Saved".into(),
            path: fixture.0.join("missing").to_string_lossy().into(),
            favorite: true,
            ..Default::default()
        };
        let original = serde_json::to_value(&project).unwrap();
        assert_eq!(folder_status(&file).state, "notDirectory");
        assert!(relocate_definition(&mut project, &file).is_err());
        assert!(relocate_definition(&mut project, &fixture.0.join("also-missing")).is_err());
        assert_eq!(serde_json::to_value(&project).unwrap(), original);
    }

    #[test]
    fn relocation_does_not_rewrite_external_or_escaping_paths() {
        let fixture = TempDir::new();
        let old = fixture.0.join("Project");
        let new = fixture.0.join("New project");
        assert!(
            relocated_reference(
                &fixture.0.join("Project-other/file.py").to_string_lossy(),
                &old,
                &new
            )
            .is_none()
        );
        assert!(
            relocated_reference(&old.join("../outside.py").to_string_lossy(), &old, &new).is_none()
        );
        assert!(relocated_reference("main.py", &old, &new).is_none());
    }
}
