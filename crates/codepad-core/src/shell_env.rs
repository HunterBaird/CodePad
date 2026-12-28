use std::ffi::OsString;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const MARKER: &str = "__CODEPAD_PATH__";
const TIMEOUT: Duration = Duration::from_secs(5);

pub(crate) fn merged_path(shell: &OsString, current: &OsString) -> OsString {
    let mut entries: Vec<PathBuf> = Vec::new();
    for entry in std::env::split_paths(shell).chain(std::env::split_paths(current)) {
        if !entry.as_os_str().is_empty() && !entries.contains(&entry) {
            entries.push(entry);
        }
    }
    std::env::join_paths(entries).unwrap_or_else(|_| current.clone())
}

pub(crate) fn parse_output(output: &str) -> Option<String> {
    let value = output.rsplit_once(MARKER)?.1.trim_end_matches(['\r', '\n']);
    (!value.is_empty()).then(|| value.to_owned())
}

pub(crate) fn shell_path(shell: &str) -> Option<String> {
    let mut child = Command::new(shell)
        .args(["-i", "-l", "-c"])
        .arg(format!("printf '{MARKER}%s' \"$PATH\""))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() < TIMEOUT => {
                std::thread::sleep(Duration::from_millis(20))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut output = String::new();
    child.stdout.take()?.read_to_string(&mut output).ok()?;
    parse_output(&output)
}

pub fn adopt_login_path() {
    use std::io::IsTerminal;
    if std::io::stdin().is_terminal() {
        return;
    }
    let shell = std::env::var("SHELL")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/bin/sh".into());
    let Some(found) = shell_path(&shell) else {
        return;
    };
    let current = std::env::var_os("PATH").unwrap_or_default();
    let merged = merged_path(&OsString::from(found), &current);
    unsafe { std::env::set_var("PATH", merged) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_path_after_profile_noise() {
        assert_eq!(
            parse_output("Welcome!\n__CODEPAD_PATH__/opt/homebrew/bin:/usr/bin\n").as_deref(),
            Some("/opt/homebrew/bin:/usr/bin")
        );
        assert_eq!(parse_output("no marker"), None);
        assert_eq!(parse_output("__CODEPAD_PATH__"), None);
    }

    #[test]
    fn shell_entries_come_first_without_duplicates() {
        let merged = merged_path(
            &OsString::from("/opt/homebrew/bin:/usr/bin"),
            &OsString::from("/usr/bin:/bin:/usr/sbin"),
        );
        assert_eq!(
            merged,
            OsString::from("/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin")
        );
    }

    #[test]
    fn reads_the_path_from_a_real_shell() {
        let path = shell_path("/bin/sh").expect("sh prints its PATH");
        assert!(!path.is_empty());
        assert!(shell_path("/codepad/missing/shell").is_none());
    }
}
