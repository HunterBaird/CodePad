use crate::projects::{LaunchProfile, validate_browser_url, validate_environment};
use crate::terminal_preferences::{self, TerminalPreference};
use crate::{command_line, external_tools};
use std::path::Path;

pub(crate) fn parse_launch(
    folder: &Path,
    profile: &LaunchProfile,
) -> Result<(String, Vec<String>), String> {
    let mut words = command_line::split(&profile.command).map_err(|error| {
        format!("Invalid command quoting: {error}. Wrap paths containing spaces in double quotes.")
    })?;
    if words.is_empty() {
        return Err("Enter a launch command".into());
    }
    words.extend(command_line::split(&profile.args).map_err(|error| {
        format!("Invalid argument quoting: {error}. Check for an unmatched quote.")
    })?);
    let mut executable = words.remove(0);
    if executable.starts_with("./") || executable.starts_with(".\\") {
        executable = folder.join(&executable[2..]).to_string_lossy().to_string();
    }
    Ok((executable, words))
}

pub(crate) fn build_step(profile: &LaunchProfile) -> LaunchProfile {
    LaunchProfile {
        command: profile.build_command.clone(),
        args: profile.build_args.clone(),
        ..without_build(profile)
    }
}

pub(crate) fn without_build(profile: &LaunchProfile) -> LaunchProfile {
    LaunchProfile {
        build_command: String::new(),
        build_args: String::new(),
        ..profile.clone()
    }
}

pub(crate) fn launch_error(executable: &str, folder: &Path, error: &std::io::Error) -> String {
    let executable = crate::display_path(executable);
    let advice = match error.kind() {
        std::io::ErrorKind::NotFound => {
            "The command or runtime could not be found. Install it, use its full executable path, or restart CodePad after changing PATH."
        }
        std::io::ErrorKind::PermissionDenied => {
            "Access was denied. Check the file permissions and whether this file can be executed."
        }
        _ => {
            "Check the executable and launch profile. Scripts may need an explicit runtime, such as python or node."
        }
    };
    format!(
        "Could not start {executable}\nFolder: {}\n{advice}\nSystem details: {error}",
        crate::display_path(&folder.to_string_lossy())
    )
}

pub(crate) fn required_tool(command: &str) -> Result<String, String> {
    external_tools::resolve(command.trim()).map(|p| p.to_string_lossy().into_owned())
        .ok_or_else(|| format!("Command not found: {}. Install it or choose its full executable path. Restart CodePad after changing PATH.", crate::display_path(command)))
}

pub(crate) fn check_terminal(preference: &TerminalPreference) -> Result<(), String> {
    preference.validate()?;
    match preference.kind.as_str() {
        "custom" => required_tool(&preference.command).map(drop),
        "pwsh" => required_tool("pwsh").map(drop),
        "windows-terminal" => required_tool("wt").map(drop),
        "gnome-terminal" | "konsole" | "xterm" => required_tool(&preference.kind).map(drop),
        _ => Ok(()),
    }
}

pub(crate) fn validate_profile(folder: &Path, profile: &LaunchProfile) -> Result<(), String> {
    if !folder.is_dir() {
        return Err(format!(
            "Project folder is unavailable: {}",
            crate::display_path(&folder.to_string_lossy())
        ));
    }
    validate_environment(&profile.environment)?;
    validate_browser_url(&profile.browser_url)?;
    if profile.terminal {
        check_terminal(&profile.terminal_preference.clone().unwrap_or_default())?;
    }
    Ok(())
}

pub(crate) fn checked_invocation(
    folder: &Path,
    profile: &LaunchProfile,
) -> Result<(String, Vec<String>), String> {
    let (executable, arguments) = parse_launch(folder, profile)?;
    let local = folder.join(&executable);
    let paths = profile
        .environment
        .iter()
        .find(|(k, _)| {
            if cfg!(windows) {
                k.eq_ignore_ascii_case("PATH")
            } else {
                k.as_str() == "PATH"
            }
        })
        .map(|(_, v)| {
            std::env::split_paths(v)
                .map(|p| if p.is_absolute() { p } else { folder.join(p) })
                .collect::<Vec<_>>()
        });
    let resolved = if external_tools::runnable(&local) {
        Some(local)
    } else if Path::new(&executable).components().count() > 1 {
        None
    } else if let Some(paths) = paths {
        external_tools::resolve_in(&executable, &paths)
    } else {
        external_tools::resolve(&executable)
    };
    let resolved = resolved.ok_or_else(|| format!("Command not found: {}. Install the required runtime or select its executable. Restart CodePad after changing PATH.", crate::display_path(&executable)))?;
    let stem = Path::new(&executable)
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    if ["python", "python3", "py", "node", "nodejs", "java"].contains(&stem.as_str())
        && let Some(entry) = arguments.first().filter(|a| !a.starts_with('-'))
        && ["py", "js", "mjs", "cjs", "jar"].contains(
            &Path::new(entry)
                .extension()
                .unwrap_or_default()
                .to_string_lossy()
                .as_ref(),
        )
        && !folder.join(entry).is_file()
    {
        return Err(format!(
            "Entry file not found: {}. Check Arguments or locate the project folder.",
            crate::display_path(entry)
        ));
    }
    Ok((crate::external_path(&resolved.to_string_lossy()), arguments))
}

pub(crate) fn check_profile_now(
    app: &crate::Core,
    path: String,
    mut profile: LaunchProfile,
) -> Result<String, String> {
    if profile.terminal_preference.is_none() {
        profile.terminal_preference = Some(terminal_preferences::read_saved(app)?);
    }
    let folder = Path::new(&path);
    if folder.is_dir() {
        profile = crate::env_file::resolve(folder, &profile)?;
    }
    validate_profile(folder, &profile)?;
    let mut messages = vec![format!("Working folder: {}", crate::display_path(&path))];
    if !profile.env_file.trim().is_empty() {
        let count = crate::env_file::read(folder, &profile.env_file)?.len();
        messages.push(format!(
            "Environment file: {} ({count} {})",
            profile.env_file.trim(),
            if count == 1 { "variable" } else { "variables" }
        ));
    }
    if !profile.build_command.trim().is_empty() {
        let (exe, _) = checked_invocation(folder, &build_step(&profile))?;
        messages.push(format!(
            "Build command found: {}",
            crate::display_path(&exe)
        ));
        parse_launch(folder, &profile)?;
        messages.push("The launch command is checked after the build.".into());
    } else {
        let (exe, _) = checked_invocation(folder, &profile)?;
        messages.push(format!(
            "Launch command found: {}",
            crate::display_path(&exe)
        ));
    }
    if let Some(conflict) = crate::ports::conflict(app, &profile.browser_url)? {
        messages.push(format!(
            "Warning: {} CodePad won't open {} automatically.",
            crate::ports::describe(&conflict),
            profile.browser_url
        ));
    }
    Ok(messages.join("\n\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command_line::quote;
    use crate::test_support::{TempDir, pipeline_fixture};

    fn check_launch(path: String, command: String, args: String) -> Result<String, String> {
        let folder = Path::new(&path);
        if !folder.is_dir() {
            return Err(format!(
                "Project folder is unavailable: {path}. Reconnect the drive or use Locate folder."
            ));
        }
        let profile = LaunchProfile {
            command,
            args,
            ..Default::default()
        };
        let (executable, arguments) = parse_launch(folder, &profile)?;
        let local = folder.join(&executable);
        let resolved = if local.is_file() {
            Some(local)
        } else {
            external_tools::resolve(&executable)
        };
        match resolved {
            Some(resolved) => Ok(format!(
                "Command found: {}\nWorking folder: {path}\nArguments: {}\n\nNothing was run.",
                resolved.display(),
                arguments.join(" ")
            )),
            None => Err(format!(
                "Command not found: {executable}\nInstall the required runtime or choose its full executable path in Edit project. If you recently changed PATH, close and reopen CodePad."
            )),
        }
    }

    #[test]
    fn launch_checks_permissions_missing_entry_and_environment() {
        let fixture = TempDir::new();
        let (_, mut profile) = pipeline_fixture(fixture.path(), "exit 0", "exit 0");
        profile.command = "definitely-not-a-codepad-runtime".into();
        assert!(
            checked_invocation(fixture.path(), &profile)
                .unwrap_err()
                .contains("Command not found")
        );
        profile.environment.insert("bad=name".into(), "x".into());
        assert!(validate_profile(fixture.path(), &profile).is_err());
        profile.environment.clear();
        profile.browser_url = "file:///etc/passwd".into();
        assert!(validate_profile(fixture.path(), &profile).is_err());
    }

    #[test]
    fn parses_command_and_arguments_without_a_shell() {
        let profile = LaunchProfile {
            id: "run".into(),
            name: "Launch".into(),
            command: "python".into(),
            args: "main.py --title 'Hello world'".into(),
            terminal: true,
            ..Default::default()
        };
        let (command, args) = parse_launch(Path::new("."), &profile).unwrap();
        assert_eq!(command, "python");
        assert_eq!(args, ["main.py", "--title", "Hello world"]);
    }

    #[cfg(windows)]
    #[test]
    fn unquoted_windows_paths_are_not_mangled() {
        let profile = LaunchProfile {
            command: r"C:\Users\Example\tools\app.exe".into(),
            args: r#"--config C:\data\new\config.json "\\server\share\x y""#.into(),
            ..Default::default()
        };
        let (command, args) = parse_launch(Path::new("."), &profile).unwrap();
        assert_eq!(command, r"C:\Users\Example\tools\app.exe");
        assert_eq!(
            args,
            [
                "--config",
                r"C:\data\new\config.json",
                r"\\server\share\x y"
            ]
        );
    }

    #[test]
    fn command_check_reports_missing_commands_and_bad_quoting_without_running() {
        let fixture = TempDir::new();
        let folder = fixture.path().to_string_lossy().to_string();
        let missing = check_launch(
            folder.clone(),
            "codepad-no-such-runtime-12345".into(),
            String::new(),
        )
        .unwrap_err();
        assert!(missing.contains("Command not found"));
        assert!(missing.contains("PATH"));
        let quoting =
            check_launch(folder.clone(), "node".into(), "\"unfinished".into()).unwrap_err();
        assert!(quoting.contains("argument quoting"));
        let executable = std::env::current_exe().unwrap();
        let result = check_launch(
            folder.clone(),
            quote(&executable.to_string_lossy()),
            "--not-run".into(),
        )
        .unwrap();
        assert!(result.contains("Command found"));
        let missing_folder = check_launch(
            fixture.path().join("missing").to_string_lossy().into(),
            "node".into(),
            String::new(),
        )
        .unwrap_err();
        assert!(missing_folder.contains("Locate folder"));
    }

    #[test]
    fn build_steps_swap_in_the_build_command() {
        let profile = LaunchProfile {
            command: "app".into(),
            args: "--run".into(),
            build_command: "cargo".into(),
            build_args: "build".into(),
            ..Default::default()
        };
        let build = build_step(&profile);
        assert_eq!(
            (build.command.as_str(), build.args.as_str()),
            ("cargo", "build")
        );
        assert!(build.build_command.is_empty() && build.build_args.is_empty());
        let launch = without_build(&profile);
        assert_eq!(
            (launch.command.as_str(), launch.args.as_str()),
            ("app", "--run")
        );
        assert!(launch.build_command.is_empty());
    }

    #[test]
    fn spawn_error_explains_runtime_and_permissions() {
        let error = std::io::Error::from(std::io::ErrorKind::NotFound);
        let message = launch_error("missing-python", Path::new("example"), &error);
        assert!(message.contains("missing-python"));
        assert!(message.contains("Folder: example"));
        assert!(message.contains("runtime"));
        let denied = launch_error(
            "app",
            Path::new("example"),
            &std::io::Error::from(std::io::ErrorKind::PermissionDenied),
        );
        assert!(denied.contains("permissions"));
    }
}
