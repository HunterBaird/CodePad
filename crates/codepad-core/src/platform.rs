use std::process::Command;

#[cfg_attr(not(windows), allow(unused_variables))]
pub(crate) fn hide_console(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

pub fn display_path(path: &str) -> String {
    #[cfg(windows)]
    {
        if let Some(drive) = path.strip_prefix(r"\\?\") {
            if drive.split('\\').any(|part| part.ends_with(['.', ' '])) {
                return path.to_string();
            }
            if drive
                .get(..4)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("UNC\\"))
            {
                return format!("\\\\{}", &drive[4..]);
            }
            let bytes = drive.as_bytes();
            if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && &bytes[1..3] == b":\\" {
                return drive.to_string();
            }
        }
    }
    path.to_string()
}

pub fn external_path(path: &str) -> String {
    let normal = display_path(path);
    if cfg!(windows) && normal != path && normal.encode_utf16().count() >= 248 {
        return path.to_owned();
    }
    normal
}

pub fn folder_key(path: &str) -> String {
    #[cfg(windows)]
    {
        let plain = display_path(&path.replace('/', "\\"));
        let trimmed = plain.trim_end_matches('\\');
        if plain.len() > trimmed.len() && (trimmed.is_empty() || trimmed.ends_with(':')) {
            return format!("{trimmed}\\").to_lowercase();
        }
        trimmed.to_lowercase()
    }
    #[cfg(not(windows))]
    {
        let trimmed = path.trim_end_matches('/');
        if trimmed.is_empty() && !path.is_empty() {
            return "/".into();
        }
        trimmed.to_owned()
    }
}

pub(crate) fn open_folder(path: &str) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    if is_bundle(std::path::Path::new(path)) {
        return Command::new("/usr/bin/open")
            .args(["-R", "--", path])
            .status()
            .and_then(|status| match status.success() {
                true => Ok(()),
                false => Err(std::io::Error::other("Finder couldn't show this folder")),
            });
    }
    open::that(folder_target(path))
}

fn folder_target(path: &str) -> String {
    let path = external_path(path);
    if cfg!(windows) {
        format!("{}\\", path.replace('/', "\\").trim_end_matches('\\'))
    } else {
        path
    }
}

#[cfg(any(target_os = "macos", test))]
fn is_bundle(path: &std::path::Path) -> bool {
    path.extension()
        .is_some_and(|kind| kind.eq_ignore_ascii_case("app") || path.join("Contents").is_dir())
}

pub(crate) fn is_network_path(path: &str) -> bool {
    if !cfg!(windows) {
        return false;
    }
    let path = path.trim_start().replace('/', "\\");
    if path.starts_with(r"\??\") {
        return true;
    }
    let plain = display_path(&path);
    plain.starts_with(r"\\") && !plain.starts_with(r"\\?\Volume{")
}

#[cfg(windows)]
pub(crate) fn stop_process_tree(pid: u32) -> Result<(), String> {
    let result =
        hide_console(Command::new("taskkill").args(["/PID", &pid.to_string(), "/T", "/F"]))
            .output()
            .map_err(|error| error.to_string())?;
    if !result.status.success() {
        return Err(String::from_utf8_lossy(&result.stderr).trim().to_string());
    }
    Ok(())
}

#[cfg(windows)]
pub(crate) fn stop_child(child: &mut std::process::Child) -> Result<(), String> {
    stop_process_tree(child.id())?;
    let _ = child.wait();
    Ok(())
}

#[cfg(test)]
mod folder_tests {
    use super::*;
    use crate::test_support::TempDir;

    #[cfg(windows)]
    #[test]
    fn opened_folders_cannot_be_mistaken_for_a_program_beside_them() {
        for (path, target) in [
            (r"C:\work\app", r"C:\work\app\"),
            (r"\\?\C:\work\app", r"C:\work\app\"),
            ("C:/work/app/", r"C:\work\app\"),
            (r"C:\", r"C:\"),
            (r"\\?\UNC\server\share\app", r"\\server\share\app\"),
        ] {
            assert_eq!(folder_target(path), target, "{path}");
        }
    }

    #[test]
    fn app_bundles_are_recognized() {
        let folder = TempDir::new();
        let make = |name: &str| {
            let path = folder.path().join(name);
            std::fs::create_dir_all(&path).unwrap();
            path
        };
        assert!(is_bundle(&make("Tool.app")));
        make("Tool.workflow/Contents");
        assert!(is_bundle(&folder.path().join("Tool.workflow")));
        assert!(!is_bundle(&make("socket.io")));
        assert!(!is_bundle(&make("project")));
    }

    #[test]
    fn network_paths_are_recognized_in_every_spelling() {
        for path in [
            r"\\server\share",
            "//server/share",
            r"\/server\share",
            r"\\?\UNC\server\share",
            r"\\.\UNC\server\share",
            r"\??\UNC\server\share",
        ] {
            assert_eq!(is_network_path(path), cfg!(windows), "{path}");
        }
        for path in [
            r"C:\work",
            r"\\?\C:\work",
            "/home/me/app",
            r"\work",
            "app",
            "",
        ] {
            assert!(!is_network_path(path), "{path}");
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::fs;
    use std::process::{Child, Stdio};
    use std::time::Duration;

    #[test]
    fn display_path_strips_only_plain_verbatim_prefixes() {
        assert_eq!(display_path(r"\\?\C:\Projects\app"), r"C:\Projects\app");
        assert_eq!(display_path(r"\\?\UNC\server\share\x"), r"\\server\share\x");
        assert_eq!(
            display_path(r"\\?\Volume{example}\x"),
            r"\\?\Volume{example}\x"
        );
        assert_eq!(display_path(r"C:\plain"), r"C:\plain");
    }

    #[test]
    fn equivalent_windows_folder_spellings_share_a_key_without_changing_roots() {
        assert_eq!(
            folder_key(r"\\?\H:\My Work\Demo"),
            folder_key("h:/my work/demo/")
        );
        assert_eq!(
            folder_key(r"\\?\unc\Server\Share\Demo"),
            folder_key("//SERVER/share/demo/")
        );
        assert_eq!(folder_key(r"\\?\C:\"), folder_key("C:/"));
        assert_ne!(folder_key("C:"), folder_key("C:/"));
        assert_ne!(folder_key(""), folder_key("/"));
        assert_ne!(
            folder_key(r"\\?\Volume{example}\foo"),
            folder_key(r"Volume{example}\foo")
        );
    }

    #[test]
    fn stops_only_its_spawned_process() {
        let mut child = hide_console(Command::new("ping.exe").args(["127.0.0.1", "-t"]))
            .spawn()
            .unwrap();
        assert!(child.try_wait().unwrap().is_none());
        stop_child(&mut child).unwrap();
        assert!(child.try_wait().unwrap().is_some());
    }

    #[test]
    fn stop_terminates_descendants_and_keeps_unrelated_processes() {
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut std::ffi::c_void;
            fn WaitForSingleObject(handle: *mut std::ffi::c_void, millis: u32) -> u32;
        }
        struct Cleanup(Child);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                if self.0.try_wait().ok().flatten().is_none() {
                    let _ = stop_child(&mut self.0);
                }
            }
        }
        let mut unrelated = Cleanup(
            hide_console(Command::new("ping.exe").args(["127.0.0.1", "-t"]))
                .stdout(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let marker = std::env::temp_dir().join(format!("codepad-child-{}", uuid::Uuid::new_v4()));
        let script = format!(
            "$p = Start-Process ping.exe -ArgumentList '127.0.0.1','-t' -WindowStyle Hidden -PassThru; [System.IO.File]::WriteAllText('{}', [string]$p.Id); $p.WaitForExit()",
            marker.to_string_lossy().replace('\'', "''")
        );
        let mut root = Cleanup(
            hide_console(Command::new("powershell.exe").args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                &script,
            ]))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
        );
        let started = std::time::Instant::now();
        let pid = loop {
            if let Ok(value) = fs::read_to_string(&marker)
                && let Ok(pid) = value.parse::<u32>()
            {
                break pid;
            }
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "Descendant did not start"
            );
            std::thread::sleep(Duration::from_millis(50));
        };
        let raw = unsafe { OpenProcess(0x00100000, 0, pid) };
        assert!(!raw.is_null());
        let descendant = unsafe { OwnedHandle::from_raw_handle(raw) };
        stop_child(&mut root.0).unwrap();
        assert_eq!(
            unsafe { WaitForSingleObject(descendant.as_raw_handle(), 3000) },
            0,
            "Descendant survived Stop"
        );
        assert!(
            unrelated.0.try_wait().unwrap().is_none(),
            "An unrelated process was stopped"
        );
        fs::remove_file(marker).unwrap();
    }
}
