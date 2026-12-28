use crate::tool_icons::{self, ToolIcon};
use serde::{Deserialize, Serialize};
#[cfg(any(unix, test))]
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tool {
    pub id: String,
    pub name: String,
    pub command: String,
    pub args: String,
    pub terminal: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolChoice {
    #[serde(flatten)]
    pub tool: Tool,
    pub custom: bool,
    pub available: bool,
    #[serde(skip)]
    pub icon: Option<Arc<ToolIcon>>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Settings {
    #[serde(default)]
    pub tools: Vec<Tool>,
    #[serde(default)]
    pub preferred_tool_id: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolList {
    pub tools: Vec<ToolChoice>,
    pub preferred_tool_id: Option<String>,
}

pub(crate) const FILE: &str = "tools.json";

pub(crate) fn read(path: &Path) -> Result<Settings, String> {
    crate::storage::read_json(path)
        .map_err(|error| format!("Could not read your saved tools: {error}"))
}

pub(crate) fn write(path: &Path, settings: &Settings) -> Result<(), String> {
    crate::storage::write_json(path, settings)
}

pub(crate) fn runnable(path: &Path) -> bool {
    #[cfg(target_os = "macos")]
    if path.is_dir() && path.extension().is_some_and(|extension| extension == "app") {
        return true;
    }
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path).is_ok_and(|metadata| metadata.permissions().mode() & 0o111 != 0)
    }
    #[cfg(windows)]
    {
        path.extension().is_some_and(|extension| {
            ["exe", "com", "cmd", "bat"]
                .contains(&extension.to_string_lossy().to_lowercase().as_str())
        })
    }
}

pub(crate) fn resolve_in(command: &str, paths: &[PathBuf]) -> Option<PathBuf> {
    let path = Path::new(command);
    if path.is_absolute() || path.components().count() > 1 {
        return runnable(path).then(|| path.to_path_buf());
    }
    for folder in paths {
        for extension in if cfg!(windows) {
            &[".exe", ".com", ".cmd", ".bat", ""][..]
        } else {
            &[""][..]
        } {
            let candidate = folder.join(format!("{command}{extension}"));
            if runnable(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

pub(crate) fn resolve(command: &str) -> Option<PathBuf> {
    let paths: Vec<_> = std::env::var_os("PATH")
        .map(|value| {
            std::env::split_paths(&value)
                .filter(|path| path.is_absolute())
                .collect()
        })
        .unwrap_or_default();
    resolve_in(command, &paths)
}

fn detected() -> Vec<Tool> {
    let mut tools = Vec::new();
    for (id, name, cli, terminal) in [
        ("vscode", "Visual Studio Code", "code", false),
        (
            "vscode-insiders",
            "VS Code Insiders",
            "code-insiders",
            false,
        ),
        ("cursor", "Cursor", "cursor", false),
        ("windsurf", "Windsurf", "windsurf", false),
        ("zed", "Zed", "zed", false),
        ("sublime", "Sublime Text", "subl", false),
        ("idea", "IntelliJ IDEA", "idea", false),
        ("pycharm", "PyCharm", "pycharm", false),
        ("webstorm", "WebStorm", "webstorm", false),
        ("rider", "Rider", "rider", false),
        ("clion", "CLion", "clion", false),
        ("neovim", "Neovim", "nvim", true),
        ("vim", "Vim", "vim", true),
    ] {
        let mut command = None;
        #[cfg(windows)]
        {
            let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
            let program_files = std::env::var_os("ProgramFiles").map(PathBuf::from);
            let program_files_x86 = std::env::var_os("ProgramFiles(x86)").map(PathBuf::from);
            let suffix = match id {
                "vscode" => Some("Microsoft VS Code/Code.exe"),
                "vscode-insiders" => Some("Microsoft VS Code Insiders/Code - Insiders.exe"),
                "cursor" => Some("cursor/Cursor.exe"),
                "windsurf" => Some("Windsurf/Windsurf.exe"),
                "zed" => Some("Zed/zed.exe"),
                "sublime" => Some("Sublime Text/sublime_text.exe"),
                _ => None,
            };
            if let Some(suffix) = suffix {
                let roots = [
                    local.map(|path| path.join("Programs")),
                    program_files,
                    program_files_x86,
                ];
                command = roots
                    .into_iter()
                    .flatten()
                    .map(|root| root.join(suffix))
                    .find(|candidate| runnable(candidate));
            }
        }
        #[cfg(target_os = "macos")]
        {
            let app = match id {
                "vscode" => Some("Visual Studio Code.app"),
                "vscode-insiders" => Some("Visual Studio Code - Insiders.app"),
                "cursor" => Some("Cursor.app"),
                "windsurf" => Some("Windsurf.app"),
                "zed" => Some("Zed.app"),
                "sublime" => Some("Sublime Text.app"),
                "idea" => Some("IntelliJ IDEA.app"),
                "pycharm" => Some("PyCharm.app"),
                "webstorm" => Some("WebStorm.app"),
                "rider" => Some("Rider.app"),
                "clion" => Some("CLion.app"),
                _ => None,
            };
            if let Some(app) = app {
                let roots = [
                    Some(PathBuf::from("/Applications")),
                    std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Applications")),
                ];
                command = roots
                    .into_iter()
                    .flatten()
                    .map(|root| root.join(app))
                    .find(|candidate| runnable(candidate));
            }
        }
        if command.is_none() {
            command = resolve(cli);
        }
        if let Some(command) = command {
            tools.push(Tool {
                id: id.into(),
                name: name.into(),
                command: command.to_string_lossy().into(),
                args: "{project}".into(),
                terminal,
            });
        }
    }
    tools
}

pub(crate) fn list(settings: Settings) -> ToolList {
    let mut tools: Vec<_> = detected()
        .into_iter()
        .map(|tool| ToolChoice {
            tool,
            custom: false,
            available: true,
            icon: None,
        })
        .collect();
    tools.extend(settings.tools.into_iter().map(|tool| {
        let available = resolve(&tool.command).is_some();
        ToolChoice {
            tool,
            custom: true,
            available,
            icon: None,
        }
    }));
    tools.sort_by_key(|choice| {
        (
            settings.preferred_tool_id.as_deref() != Some(choice.tool.id.as_str()),
            choice.tool.name.to_lowercase(),
        )
    });
    ToolList {
        tools,
        preferred_tool_id: settings.preferred_tool_id,
    }
}

pub(crate) fn with_icons(mut list: ToolList) -> ToolList {
    for choice in &mut list.tools {
        choice.icon = resolve(&choice.tool.command)
            .and_then(|command| tool_icons::find(&command))
            .map(Arc::new);
    }
    list
}

pub(crate) fn save(settings: &mut Settings, mut tool: Tool, preferred: bool) -> Result<(), String> {
    tool.name = tool.name.trim().into();
    tool.command = tool.command.trim().into();
    if tool.name.is_empty() || tool.command.is_empty() {
        return Err("Enter a tool name and an executable or command.".into());
    }
    if tool.command.contains(['\n', '\r', '\0']) {
        return Err("Enter one executable or command, with flags in Arguments.".into());
    }
    crate::command_line::split(&tool.args)
        .map_err(|error| format!("Check the quotes in Arguments: {error}"))?;
    if tool.id.is_empty() {
        tool.id = format!("custom-{}", uuid::Uuid::new_v4());
    }
    if !tool.id.starts_with("custom-") {
        return Err("Detected tools cannot be edited. Add a custom tool instead.".into());
    }
    if preferred {
        settings.preferred_tool_id = Some(tool.id.clone());
    } else if settings.preferred_tool_id.as_deref() == Some(&tool.id) {
        settings.preferred_tool_id = None;
    }
    if let Some(existing) = settings
        .tools
        .iter_mut()
        .find(|existing| existing.id == tool.id)
    {
        *existing = tool;
    } else {
        settings.tools.push(tool);
    }
    Ok(())
}

pub(crate) fn invocation(tool: &Tool, folder: &Path) -> Result<(String, Vec<String>), String> {
    if !folder.is_dir() {
        return Err("Project folder is missing.".into());
    }
    let command = resolve(&tool.command).ok_or_else(|| {
        format!(
            "{} could not be found. Edit its command or browse to the application.",
            tool.name
        )
    })?;
    let project_path = crate::external_path(&folder.to_string_lossy());
    let mut args: Vec<String> = crate::command_line::split(&tool.args)?
        .into_iter()
        .map(|arg| arg.replace("{project}", &project_path))
        .collect();
    #[cfg(target_os = "macos")]
    if command
        .extension()
        .is_some_and(|extension| extension == "app")
    {
        args.splice(0..0, ["-a".into(), command.to_string_lossy().into()]);
        return Ok(("/usr/bin/open".into(), args));
    }
    Ok((
        crate::external_path(&command.to_string_lossy()),
        std::mem::take(&mut args),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir as Fixture;

    fn tool() -> Tool {
        Tool {
            id: String::new(),
            name: "Test editor".into(),
            command: std::env::current_exe().unwrap().to_string_lossy().into(),
            args: "{project}".into(),
            terminal: false,
        }
    }

    #[test]
    fn saves_tools_and_preferences_across_restarts() {
        let f = Fixture::new();
        let path = f.0.join("tools.json");
        let mut settings = read(&path).unwrap();
        save(&mut settings, tool(), true).unwrap();
        write(&path, &settings).unwrap();
        let mut loaded = read(&path).unwrap();
        assert_eq!(loaded.tools.len(), 1);
        assert_eq!(
            loaded.preferred_tool_id.as_deref(),
            Some(loaded.tools[0].id.as_str())
        );
        let mut edited = loaded.tools[0].clone();
        edited.name = "Renamed editor".into();
        edited.terminal = true;
        save(&mut loaded, edited, false).unwrap();
        write(&path, &loaded).unwrap();
        let latest = read(&path).unwrap();
        assert_eq!(latest.tools.len(), 1);
        assert_eq!(latest.tools[0].name, "Renamed editor");
        assert!(latest.tools[0].terminal);
        assert!(latest.preferred_tool_id.is_none());
        assert_eq!(
            read(&path.with_extension("json.bak")).unwrap().tools[0].name,
            "Test editor"
        );
    }

    #[test]
    fn substitutes_project_paths_after_splitting_arguments() {
        let f = Fixture::new();
        let folder = f.0.join("Project's & $ notes");
        fs::create_dir(&folder).unwrap();
        let mut editor = tool();
        editor.args = "--folder {project} '--label=My project' --workspace={project}".into();
        let (command, args) = invocation(&editor, &folder).unwrap();
        assert_eq!(command, editor.command);
        assert_eq!(
            args,
            [
                "--folder".to_string(),
                folder.to_string_lossy().into(),
                "--label=My project".into(),
                format!("--workspace={}", folder.display())
            ]
        );
        #[cfg(windows)]
        assert_eq!(
            invocation(&editor, &folder.canonicalize().unwrap())
                .unwrap()
                .1[1],
            folder.to_string_lossy()
        );
        editor.args.clear();
        assert!(invocation(&editor, &folder).unwrap().1.is_empty());
    }

    #[test]
    fn validates_arguments_and_preserves_unavailable_custom_tools() {
        let mut settings = Settings::default();
        let mut editor = tool();
        editor.args = "'unclosed".into();
        assert!(save(&mut settings, editor.clone(), false).is_err());
        editor.args.clear();
        editor.command = "codepad-editor-that-is-not-installed".into();
        save(&mut settings, editor, false).unwrap();
        let choices = list(settings);
        let custom = choices.tools.iter().find(|choice| choice.custom).unwrap();
        assert!(!custom.available);
        assert!(
            invocation(&custom.tool, &std::env::temp_dir())
                .unwrap_err()
                .contains("could not be found")
        );
    }

    #[test]
    fn resolves_executables_from_explicit_search_paths() {
        let f = Fixture::new();
        let binary = f.0.join(if cfg!(windows) {
            "my-editor.exe"
        } else {
            "my-editor"
        });
        fs::write(&binary, "test").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert_eq!(
            resolve_in("my-editor", std::slice::from_ref(&f.0)),
            Some(binary)
        );
        assert!(resolve_in("my-editor", &[]).is_none());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_app_bundles_use_open_with_a_literal_project_argument() {
        let f = Fixture::new();
        let application = f.0.join("Test Editor's 日本語.app");
        let project = f.0.join("Project's & space 日本語");
        fs::create_dir(&application).unwrap();
        fs::create_dir(&project).unwrap();
        let mut editor = tool();
        editor.command = application.to_string_lossy().into();
        editor.args = "{project}".into();
        let (command, args) = invocation(&editor, &project).unwrap();
        assert_eq!(command, "/usr/bin/open");
        assert_eq!(
            args,
            vec![
                "-a".to_string(),
                application.to_string_lossy().into(),
                project.to_string_lossy().into()
            ]
        );
        fs::remove_dir(&application).unwrap();
        assert!(invocation(&editor, &project).is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_requires_execute_permission_for_command_line_tools() {
        use std::os::unix::fs::PermissionsExt;
        let f = Fixture::new();
        let binary = f.0.join("editor");
        fs::write(&binary, "#!/bin/sh\nexit 0\n").unwrap();
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(resolve_in("editor", std::slice::from_ref(&f.0)).is_none());
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            resolve_in("editor", std::slice::from_ref(&f.0)),
            Some(binary.clone())
        );
        let mut editor = tool();
        editor.command = binary.to_string_lossy().into();
        let (command, args) = invocation(&editor, &f.0).unwrap();
        assert_eq!(command, binary.to_string_lossy());
        assert_eq!(args, vec![f.0.to_string_lossy().into_owned()]);
    }

    #[cfg(windows)]
    #[test]
    fn batch_launchers_receive_the_project_as_one_argument() {
        use std::os::windows::process::CommandExt;
        let f = Fixture::new();
        let folder = f.0.join("Project's & space");
        fs::create_dir(&folder).unwrap();
        let batch = f.0.join("editor.cmd");
        fs::write(
            &batch,
            "@echo off\r\nset \"output=%~1\"\r\nset output> \"%~dp0received.txt\"\r\n",
        )
        .unwrap();
        let mut editor = tool();
        editor.command = batch.to_string_lossy().into();
        let (command, args) = invocation(&editor, &folder).unwrap();
        let status = std::process::Command::new(command)
            .args(args)
            .current_dir(&folder)
            .creation_flags(0x08000000)
            .status()
            .unwrap();
        assert!(status.success());
        assert_eq!(
            fs::read_to_string(f.0.join("received.txt")).unwrap().trim(),
            format!("output={}", folder.display())
        );
    }
}
