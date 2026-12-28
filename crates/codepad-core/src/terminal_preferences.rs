use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TerminalPreference {
    pub kind: String,
    pub command: String,
    pub args: String,
}

impl TerminalPreference {
    pub fn validate(&self) -> Result<(), String> {
        let allowed = if cfg!(windows) {
            &[
                "",
                "system",
                "powershell",
                "pwsh",
                "windows-terminal",
                "custom",
            ][..]
        } else if cfg!(target_os = "macos") {
            &["", "system", "custom"][..]
        } else {
            &["", "system", "gnome-terminal", "konsole", "xterm", "custom"][..]
        };
        if !allowed.contains(&self.kind.as_str()) {
            return Err("This terminal choice is not supported on this operating system. Choose another terminal in Settings.".into());
        }
        if self.kind == "custom" {
            if self.command.trim().is_empty() {
                return Err("Choose the executable for your custom terminal.".into());
            }
            let words = crate::command_line::split(&self.args)
                .map_err(|e| format!("Terminal argument quoting: {e}"))?;
            if !words.iter().any(|v| v == "{shell}") || !words.iter().any(|v| v == "{args}") {
                return Err("Custom terminal arguments must contain separate {shell} and {args} placeholders, for example: -e {shell} {args}".into());
            }
        }
        Ok(())
    }
}

pub(crate) const FILE: &str = "terminal.json";

pub(crate) fn read_saved(app: &crate::Core) -> Result<TerminalPreference, String> {
    read(&crate::config_file(app, FILE))
}

pub(crate) fn read(path: &Path) -> Result<TerminalPreference, String> {
    crate::storage::read_json(path).map_err(|e| format!("Could not read terminal preferences: {e}"))
}

pub(crate) fn write(path: &Path, preference: &TerminalPreference) -> Result<(), String> {
    preference.validate()?;
    crate::storage::write_json(path, preference)
}

pub(crate) fn custom_args(
    template: &str,
    shell: &str,
    args: &[String],
) -> Result<Vec<String>, String> {
    let mut result = Vec::new();
    for word in crate::command_line::split(template)? {
        match word.as_str() {
            "{shell}" => result.push(shell.to_string()),
            "{args}" => result.extend_from_slice(args),
            _ => result.push(word),
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn custom_terminal_preserves_argument_boundaries() {
        let args = custom_args(
            "--title 'My app' -e {shell} {args}",
            "/path with spaces/sh",
            &["-lc".into(), "echo 'a b'".into()],
        )
        .unwrap();
        assert_eq!(
            args,
            [
                "--title",
                "My app",
                "-e",
                "/path with spaces/sh",
                "-lc",
                "echo 'a b'"
            ]
        );
        assert!(
            TerminalPreference {
                kind: "custom".into(),
                command: "terminal".into(),
                args: "-e {shell}".into()
            }
            .validate()
            .is_err()
        );
    }
    #[test]
    fn preferences_roundtrip() {
        let path =
            std::env::temp_dir().join(format!("codepad-terminal-{}.json", uuid::Uuid::new_v4()));
        let value = TerminalPreference {
            kind: "custom".into(),
            command: "my-terminal".into(),
            args: "-e {shell} {args}".into(),
        };
        write(&path, &value).unwrap();
        assert_eq!(read(&path).unwrap().command, "my-terminal");
        std::fs::remove_file(path).unwrap();
    }
}
