use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub(crate) fn backup_path(path: &Path) -> PathBuf {
    path.with_extension("json.bak")
}

pub(crate) fn create_private(path: &Path) -> std::io::Result<fs::File> {
    let mut options = fs::File::options();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path)?;
    #[cfg(unix)]
    restrict(path)?;
    Ok(file)
}

#[cfg(unix)]
fn restrict(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let folder = path.parent().ok_or("Invalid settings path")?;
    fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    let temporary = path.with_extension("tmp");
    let result = (|| -> std::io::Result<()> {
        let mut file = create_private(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        if path.exists() {
            #[cfg(unix)]
            restrict(path)?;
            fs::copy(path, backup_path(path))?;
            #[cfg(unix)]
            restrict(&backup_path(path))?;
        }
        fs::rename(&temporary, path)
    })();
    if let Err(error) = result {
        let _ = fs::remove_file(&temporary);
        return Err(format!(
            "Could not save {}: {error}",
            crate::display_path(&path.to_string_lossy())
        ));
    }
    Ok(())
}

pub(crate) fn write_json(path: &Path, value: &impl serde::Serialize) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|error| error.to_string())?;
    write_atomic(path, &bytes)
}

pub(crate) fn read_text(path: &Path) -> Result<Option<String>, String> {
    let source = if path.exists() {
        path.to_path_buf()
    } else {
        let backup = backup_path(path);
        if !backup.exists() {
            return Ok(None);
        }
        backup
    };
    fs::read_to_string(&source).map(Some).map_err(|error| {
        format!(
            "Could not read {}: {error}",
            crate::display_path(&source.to_string_lossy())
        )
    })
}

pub(crate) fn read_json<T: serde::de::DeserializeOwned + Default>(
    path: &Path,
) -> Result<T, String> {
    match read_text(path)? {
        None => Ok(T::default()),
        Some(text) => serde_json::from_str(&text).map_err(|error| {
            let backup = backup_path(path);
            let hint = if backup.exists() {
                format!(
                    " The previous version is saved at {}.",
                    crate::display_path(&backup.to_string_lossy())
                )
            } else {
                String::new()
            };
            format!(
                "Could not read {}: {error}.{hint}",
                crate::display_path(&path.to_string_lossy())
            )
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn only_the_owner_can_read_saved_files() {
        use std::os::unix::fs::PermissionsExt;
        let folder = crate::test_support::TempDir::new();
        let path = folder.path().join("library.json");
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        for file in [path.clone(), backup_path(&path), path.with_extension("tmp")] {
            fs::write(&file, "[]").unwrap();
            fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
        }
        write_json(&path, &vec![1]).unwrap();
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(&backup_path(&path)), 0o600);
    }

    #[test]
    fn saves_keep_a_backup_and_missing_files_recover_from_it() {
        let folder = std::env::temp_dir().join(format!("codepad-storage-{}", uuid::Uuid::new_v4()));
        let path = folder.join("library.json");
        write_json(&path, &vec![1]).unwrap();
        write_json(&path, &vec![1, 2]).unwrap();
        assert_eq!(read_json::<Vec<i32>>(&path).unwrap(), [1, 2]);
        assert_eq!(read_json::<Vec<i32>>(&backup_path(&path)).unwrap(), [1]);
        assert!(!path.with_extension("tmp").exists());
        fs::remove_file(&path).unwrap();
        assert_eq!(read_json::<Vec<i32>>(&path).unwrap(), [1]);
        write_json(&path, &vec![1, 3]).unwrap();
        assert_eq!(read_json::<Vec<i32>>(&backup_path(&path)).unwrap(), [1]);
        fs::write(&path, "broken").unwrap();
        let error = read_json::<Vec<i32>>(&path).unwrap_err();
        assert!(error.contains("previous version"), "{error}");
        assert_eq!(fs::read_to_string(&path).unwrap(), "broken");
        fs::remove_dir_all(folder).unwrap();
    }
}
