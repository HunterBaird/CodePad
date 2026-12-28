#[cfg(unix)]
use crate::launch_checks::required_tool;
use crate::session_child::SessionChild;
use crate::terminal_preferences::{self, TerminalPreference};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::process::Command;

#[cfg(windows)]
use crate::{launch_checks::required_tool, windows_console};

#[cfg(unix)]
fn sh_quote(value: &str) -> String {
    shell_words::quote(value).into_owned()
}

#[cfg(unix)]
fn helper_line(runner: &Path) -> Result<String, String> {
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    Ok(format!(
        "{} --codepad-session {}",
        sh_quote(&executable.to_string_lossy()),
        sh_quote(&runner.to_string_lossy())
    ))
}

#[cfg(unix)]
fn launch_custom_terminal(
    preference: &TerminalPreference,
    line: &str,
) -> Result<Option<SessionChild>, String> {
    let executable = required_tool(&preference.command)?;
    let args = terminal_preferences::custom_args(
        &preference.args,
        "/bin/sh",
        &["-lc".into(), line.into()],
    )?;
    Command::new(executable)
        .args(args)
        .spawn()
        .map(|c| Some(c.into()))
        .map_err(|e| e.to_string())
}

#[cfg(windows)]
pub(crate) fn terminal_folder(folder: &Path) -> String {
    crate::external_path(&folder.to_string_lossy())
}

pub(crate) fn environment_file(marker: &Path) -> PathBuf {
    marker.with_extension("env")
}

#[cfg(windows)]
fn write_environment(marker: &Path, environment: &BTreeMap<String, String>) -> std::io::Result<()> {
    use std::io::Write;
    let mut text = String::new();
    for (key, value) in environment {
        text.extend([key.as_str(), "\0", value.as_str(), "\0"]);
    }
    fs::File::create_new(environment_file(marker))?.write_all(text.as_bytes())
}

#[cfg(windows)]
fn ps_quote(value: &str) -> String {
    let mut quoted = String::from("'");
    for c in value.chars() {
        if matches!(c, '\'' | '\u{2018}'..='\u{201b}') {
            quoted.push(c);
        }
        quoted.push(c);
    }
    quoted.push('\'');
    quoted
}

#[cfg(windows)]
fn batch_arguments(executable: &str, args: &[String]) -> Option<String> {
    let safe = |text: &String| {
        !text.is_empty()
            && text.chars().all(|c| {
                c.is_alphanumeric()
                    || " -_./\\:=@+,~#".contains(c)
                    || !(c.is_ascii() || c.is_control())
            })
    };
    if !is_batch(executable) || (safe(&executable.to_owned()) && args.iter().all(safe)) {
        return None;
    }
    let mut line = String::from("/e:ON /v:OFF /d /c \"");
    line.push_str(&quote_batch_arg(executable));
    for arg in args {
        line.push(' ');
        let plain = |c: char| {
            c.is_alphanumeric() || "#$*+-./:?@\\_".contains(c) || !(c.is_ascii() || c.is_control())
        };
        if !arg.is_empty() && !arg.ends_with('\\') && arg.chars().all(plain) {
            line.push_str(arg);
        } else {
            line.push_str(&quote_batch_arg(arg));
        }
    }
    line.push('"');
    Some(line)
}

#[cfg(windows)]
fn is_batch(executable: &str) -> bool {
    Path::new(executable)
        .extension()
        .is_some_and(|kind| kind.eq_ignore_ascii_case("cmd") || kind.eq_ignore_ascii_case("bat"))
}

#[cfg(windows)]
fn quote_batch_arg(value: &str) -> String {
    let mut quoted = String::from("\"");
    let mut slashes = 0;
    for c in value.chars() {
        match c {
            '"' => {
                quoted.push_str(&"\\".repeat(slashes));
                quoted.push('"');
            }
            '%' => quoted.push_str("%%cd:~,"),
            _ => {}
        }
        slashes = if c == '\\' { slashes + 1 } else { 0 };
        quoted.push(c);
    }
    quoted.push_str(&"\\".repeat(slashes));
    quoted.push('"');
    quoted
}

#[cfg(windows)]
pub(crate) fn terminal_script(
    folder: &Path,
    executable: &str,
    args: &[String],
    marker: &Path,
    capture_errors: bool,
    load_environment: bool,
) -> String {
    let error_file = marker.with_extension("stderr");
    let environment = if load_environment {
        format!(
            "$envFile = {}; $pairs = [System.IO.File]::ReadAllText($envFile).Split([char]0); try {{ [System.IO.File]::Delete($envFile) }} catch {{ }}; for ($i = 0; $i + 1 -lt $pairs.Length; $i += 2) {{ [Environment]::SetEnvironmentVariable($pairs[$i], $pairs[$i + 1], 'Process') }}; Remove-Variable pairs; ",
            ps_quote(&environment_file(marker).to_string_lossy())
        )
    } else {
        String::new()
    };
    let mut script = format!(
        "$ErrorActionPreference = 'Stop'; $code = 130; $text = ''; $rawErrors = $false; $errorFile = {}; try {{ {environment}Set-Location -LiteralPath {}; $global:LASTEXITCODE = $null; $ErrorActionPreference = 'Continue'; ",
        ps_quote(&error_file.to_string_lossy()),
        ps_quote(&terminal_folder(folder))
    );
    let batch = batch_arguments(executable, args);
    if batch.is_some() || args.iter().any(|arg| arg.is_empty() || arg.contains('"')) {
        let (program, command_line) = match batch {
            Some(line) => (windows_console::cmd_path(), line),
            None => (
                executable.to_owned(),
                args.iter()
                    .map(|arg| windows_console::quote_arg(arg))
                    .collect::<Vec<_>>()
                    .join(" "),
            ),
        };
        script.push_str(&format!(
            "$process = Start-Process -FilePath {} -ArgumentList {} -NoNewWindow -PassThru",
            ps_quote(&program),
            ps_quote(&command_line)
        ));
        if capture_errors {
            script.push_str(" -RedirectStandardError $errorFile; $rawErrors = $true");
        }
        script.push_str("; $null = $process.Handle; $process.WaitForExit(); $global:LASTEXITCODE = $process.ExitCode");
    } else {
        script.push_str("& ");
        script.push_str(&ps_quote(executable));
        for arg in args {
            script.push(' ');
            script.push_str(&ps_quote(arg));
        }
        if capture_errors {
            script.push_str(" 2> $errorFile");
        }
    }
    script.push_str("; $ok = $?; $code = if ($null -ne $LASTEXITCODE) { $LASTEXITCODE } elseif ($ok) { 0 } else { 1 }");
    script.push_str(&format!(" }} catch {{ if ($_.Exception -is [System.Management.Automation.PipelineStoppedException]) {{ $code = 130 }} else {{ $code = 1; $text = [string]$_ }} }} finally {{ if ([System.IO.File]::Exists($errorFile)) {{ $stream = [System.IO.File]::OpenRead($errorFile); try {{ $unicode = -not $rawErrors -and $PSVersionTable.PSVersion.Major -lt 7; $start = [Math]::Max(0, $stream.Length - 32768); if ($unicode -and ($start % 2) -ne 0) {{ $start++ }}; [void]$stream.Seek($start, [System.IO.SeekOrigin]::Begin); $encoding = if ($unicode) {{ [System.Text.Encoding]::Unicode }} else {{ [System.Text.Encoding]::UTF8 }}; $reader = New-Object System.IO.StreamReader($stream, $encoding, $true); $text += $reader.ReadToEnd() }} finally {{ $stream.Dispose() }}; [System.IO.File]::Delete($errorFile) }}; if ($text.Length -gt 16384) {{ $text = $text.Substring($text.Length - 16384) }}; if ($text) {{ Write-Host $text -ForegroundColor Red }}; $result = @{{ code = [int]$code; output = $text }} | ConvertTo-Json -Compress; [System.IO.File]::WriteAllText({}, $result, (New-Object System.Text.UTF8Encoding($false))) }}", ps_quote(&marker.to_string_lossy())));
    script
}

#[cfg(all(windows, test))]
pub(crate) fn terminal_command(script: &str) -> std::process::Command {
    let mut command = std::process::Command::new("powershell.exe");
    command.env_remove("PSModulePath");
    command.args(["-NoLogo", "-NoProfile", "-NoExit", "-Command", script]);
    command
}

#[cfg(windows)]
pub(crate) fn launch_terminal(
    folder: &Path,
    executable: &str,
    args: &[String],
    marker: &Path,
    capture_errors: bool,
    preference: &TerminalPreference,
    environment: &BTreeMap<String, String>,
) -> Result<Option<SessionChild>, String> {
    if is_batch(executable) && args.iter().any(|arg| arg.contains(['\r', '\n'])) {
        return Err(
            "Arguments for a .cmd or .bat file can't contain line breaks. Remove them from Arguments."
                .into(),
        );
    }
    if !environment.is_empty() {
        write_environment(marker, environment)
            .map_err(|error| format!("Could not prepare the environment variables: {error}"))?;
    }
    let script = format!(
        "[IO.File]::WriteAllText({}, [string]$PID); {}",
        ps_quote(&marker.with_extension("pid").to_string_lossy()),
        terminal_script(
            folder,
            executable,
            args,
            marker,
            capture_errors,
            !environment.is_empty(),
        )
    );
    let shell = if preference.kind == "pwsh" {
        required_tool("pwsh")?
    } else {
        windows_console::powershell_path()?
    };
    let shell_args = vec![
        "-NoLogo".into(),
        "-NoProfile".into(),
        "-NoExit".into(),
        "-EncodedCommand".into(),
        windows_console::encode_script(&script),
    ];
    let (host, args) = match preference.kind.as_str() {
        "windows-terminal" => (
            required_tool("wt")?,
            [
                vec![
                    "-w".into(),
                    "new".into(),
                    "new-tab".into(),
                    "--".into(),
                    shell.clone(),
                ],
                shell_args,
            ]
            .concat(),
        ),
        "custom" => (
            required_tool(&preference.command)?,
            terminal_preferences::custom_args(&preference.args, &shell, &shell_args)?,
        ),
        _ => (shell, shell_args),
    };
    windows_console::spawn_program(&host, &args)
        .map(|child| Some(SessionChild::Console(child)))
        .map_err(|error| error.to_string())
}

#[cfg(target_os = "macos")]
pub(crate) fn launch_terminal(
    _folder: &Path,
    _executable: &str,
    _args: &[String],
    runner: &Path,
    _capture_errors: bool,
    preference: &TerminalPreference,
    _environment: &BTreeMap<String, String>,
) -> Result<Option<SessionChild>, String> {
    let line = helper_line(runner)?;
    if preference.kind == "custom" {
        return launch_custom_terminal(preference, &line);
    }
    let escaped = line.replace('\\', "\\\\").replace('"', "\\\"");
    let script = format!("tell application \"Terminal\" to do script \"{escaped}\"");
    let status = Command::new("osascript")
        .args(["-e", &script])
        .status()
        .map_err(|error| error.to_string())?;
    if status.success() {
        Ok(None)
    } else {
        Err("Could not open Terminal".into())
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) fn launch_terminal(
    _folder: &Path,
    _executable: &str,
    _args: &[String],
    runner: &Path,
    _capture_errors: bool,
    preference: &TerminalPreference,
    _environment: &BTreeMap<String, String>,
) -> Result<Option<SessionChild>, String> {
    let mut line = helper_line(runner)?;
    line.push_str("; printf '\\nProcess finished. Press Enter to close. '; read -r _");
    if preference.kind == "custom" {
        return launch_custom_terminal(preference, &line);
    }
    for (terminal, prefix) in [
        ("x-terminal-emulator", vec!["-e"]),
        ("gnome-terminal", vec!["--"]),
        ("konsole", vec!["-e"]),
        ("xterm", vec!["-e"]),
    ] {
        if !["", "system"].contains(&preference.kind.as_str()) && terminal != preference.kind {
            continue;
        }
        if let Ok(child) = Command::new(terminal)
            .args(prefix)
            .args(["sh", "-lc", &line])
            .spawn()
        {
            return Ok(Some(child.into()));
        }
    }
    Err("No supported terminal was found. Install xterm, GNOME Terminal, Konsole, or x-terminal-emulator.".into())
}

pub(crate) fn create_private_dir(path: &Path) -> std::io::Result<()> {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::platform::{hide_console, stop_process_tree};
    use crate::test_support::TempDir;
    use crate::{external_tools, session_output, session_runner};
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};

    fn hidden_powershell(script: &str) -> Command {
        let mut command = Command::new("powershell.exe");
        command.args(["-NoProfile", "-NonInteractive", "-Command", script]);
        hide_console(&mut command);
        command
    }

    fn compile_probe(folder: &Path, name: &str, source: &str) -> std::path::PathBuf {
        let file = folder.join(format!("{name}.rs"));
        let probe = folder.join(format!("{name}.exe"));
        fs::write(&file, source).unwrap();
        let compiler = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let compilation = Command::new(compiler)
            .arg(&file)
            .arg("-o")
            .arg(&probe)
            .output()
            .unwrap();
        assert!(
            compilation.status.success(),
            "{}",
            String::from_utf8_lossy(&compilation.stderr)
        );
        probe
    }

    #[test]
    fn terminal_uses_normal_drive_and_unc_paths_but_preserves_special_paths() {
        assert_eq!(
            terminal_folder(Path::new(r"\\?\H:\Sample Projects\Sample App")),
            r"H:\Sample Projects\Sample App"
        );
        assert_eq!(
            terminal_folder(Path::new(r"\\?\UNC\server\share\My Project")),
            r"\\server\share\My Project"
        );
        for path in [
            r"\\?\Volume{example}\folder".to_string(),
            format!(r"\\?\C:\{}", "a".repeat(260)),
            r"\\?\C:\special.\folder".to_string(),
        ] {
            assert_eq!(terminal_folder(Path::new(&path)), path);
        }
        let script = terminal_script(
            Path::new(r"\\?\C:\Test's Project"),
            "app.exe",
            &[],
            Path::new(r"C:\Temp\exit"),
            false,
            false,
        );
        assert!(script.contains("Set-Location -LiteralPath 'C:\\Test''s Project'"));
        assert!(!script.contains(r"\\?\C:\Test"));
    }

    #[test]
    fn quotes_in_names_never_end_a_powershell_string() {
        let fixture = TempDir::new();
        let marker = fixture.path().join("exit.txt");
        let mut shells = vec![windows_console::powershell_path().unwrap()];
        shells.extend(required_tool("pwsh").ok());
        for quote in ['\'', '\u{2018}', '\u{2019}', '\u{201a}', '\u{201b}'] {
            let folder = fixture
                .path()
                .join(format!("{quote}; New-Item injected; {quote}s app"));
            fs::create_dir(&folder).unwrap();
            let args = ["/C".into(), "echo ran> ran.txt".into(), quote.to_string()];
            let script = terminal_script(&folder, "cmd.exe", &args, &marker, false, false);
            for shell in &shells {
                let mut command = Command::new(shell);
                command
                    .env_remove("PSModulePath")
                    .current_dir(fixture.path())
                    .args(["-NoProfile", "-NonInteractive", "-EncodedCommand"])
                    .arg(windows_console::encode_script(&script));
                hide_console(&mut command).output().unwrap();
                assert!(!fixture.path().join("injected").exists(), "{shell} {quote}");
                assert!(folder.join("ran.txt").exists(), "{shell} {quote}");
                fs::remove_file(folder.join("ran.txt")).unwrap();
                fs::remove_file(&marker).unwrap();
            }
        }
    }

    #[test]
    fn batch_files_receive_special_characters_as_text() {
        let fixture = TempDir::new();
        let folder = fixture.path().join("a&mkdir injected&b");
        fs::create_dir(&folder).unwrap();
        let batch = folder.join("tool.cmd");
        fs::write(
            &batch,
            "@echo off\r\nsetlocal DisableDelayedExpansion\r\n>\"%~dp0received.txt\" echo [%*]\r\nexit /b 7\r\n",
        )
        .unwrap();
        let batch = batch.to_string_lossy();
        let marker = fixture.path().join("exit.txt");
        let mut shells = vec![windows_console::powershell_path().unwrap()];
        shells.extend(required_tool("pwsh").ok());
        let project = folder.to_string_lossy().into_owned();
        for shell in &shells {
            for (args, received) in [
                (vec!["run"], "[run]".to_owned()),
                (vec![project.as_str()], format!("[\"{project}\"]")),
                (
                    vec!["run", "dev&mkdir injected"],
                    "[run \"dev&mkdir injected\"]".into(),
                ),
                (
                    vec!["a|mkdir injected", "^<x>"],
                    "[\"a|mkdir injected\" \"^<x>\"]".into(),
                ),
                (
                    vec!["x\"&mkdir injected&\""],
                    "[\"x\"\"&mkdir injected&\"\"\"]".into(),
                ),
                (vec!["%OS%", ""], "[\"%OS%\" \"\"]".into()),
            ] {
                let args: Vec<String> = args.into_iter().map(Into::into).collect();
                let script = terminal_script(&folder, &batch, &args, &marker, false, false);
                let mut command = Command::new(shell);
                command
                    .env_remove("PSModulePath")
                    .current_dir(fixture.path())
                    .args(["-NoProfile", "-NonInteractive", "-EncodedCommand"])
                    .arg(windows_console::encode_script(&script));
                hide_console(&mut command).output().unwrap();
                let output = fs::read_to_string(folder.join("received.txt")).unwrap_or_default();
                assert_eq!(output.trim(), received, "{shell} {args:?}");
                assert!(!folder.join("injected").exists(), "{shell} {args:?}");
                assert!(
                    !fixture.path().join("injected").exists(),
                    "{shell} {args:?}"
                );
                let result: session_runner::TerminalResult =
                    serde_json::from_str(&fs::read_to_string(&marker).unwrap()).unwrap();
                assert_eq!(result.code, 7, "{shell} {args:?}");
                fs::remove_file(folder.join("received.txt")).unwrap();
                fs::remove_file(&marker).unwrap();
            }
        }
    }

    #[test]
    fn plain_batch_arguments_keep_the_direct_call() {
        let args = ["run".into(), "dev:web".into(), "My app".into()];
        assert!(batch_arguments(r"C:\Program Files\nodejs\npm.CMD", &args).is_none());
        assert!(batch_arguments(r"C:\a&b\npm.CMD", &args).is_some());
        assert!(batch_arguments(r"C:\a&b\node.exe", &["a&b".into()]).is_none());
    }

    #[test]
    fn terminal_reports_success_failure_and_missing_commands() {
        let fixture = TempDir::new();
        let folder = fixture.path().join("CodePad test's folder");
        fs::create_dir(&folder).unwrap();
        let marker = folder.join("exit.txt");
        for (executable, args, expected) in [
            ("cmd.exe", vec!["/C".into(), "exit 0".into()], "0"),
            ("cmd.exe", vec!["/C".into(), "exit 7".into()], "7"),
            ("codepad-command-that-does-not-exist", vec![], "1"),
        ] {
            let script = terminal_script(&folder, executable, &args, &marker, false, false);
            let status = hidden_powershell(&script)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .unwrap();
            assert!(status.success());
            let result: session_runner::TerminalResult =
                serde_json::from_str(&fs::read_to_string(&marker).unwrap()).unwrap();
            assert_eq!(result.code.to_string(), expected);
            fs::remove_file(&marker).unwrap();
        }
    }

    #[test]
    fn terminal_takes_environment_values_from_a_file_it_deletes() {
        let fixture = TempDir::new();
        let marker = fixture.path().join("test's.exit");
        let seen = fixture.path().join("seen.txt");
        let environment: BTreeMap<String, String> = [
            ("CODEPAD_A", "it's \"quoted\" $env:PATH `n; exit 9"),
            ("CODEPAD_B", "two\r\nlines and a tab\t"),
            ("CODEPAD_C", "  naïve 界 🚀  "),
            ("CODEPAD_D", "2026-12-21T10:00:00Z"),
            ("CODEPAD_E", "a=b=c"),
        ]
        .map(|(key, value)| (key.into(), value.into()))
        .into();
        let read_back = format!(
            "; [IO.File]::WriteAllText('{}', (@($env:CODEPAD_A, $env:CODEPAD_B, $env:CODEPAD_C, $env:CODEPAD_D, $env:CODEPAD_E) -join [string][char]0))",
            seen.to_string_lossy()
        );
        let args = ["/C".into(), "exit 0".into()];
        let script = terminal_script(fixture.path(), "cmd.exe", &args, &marker, false, true);
        for value in environment.values() {
            assert!(!script.contains(value.as_str()));
        }
        let mut shells = vec![windows_console::powershell_path().unwrap()];
        shells.extend(required_tool("pwsh").ok());
        for shell in shells {
            write_environment(&marker, &environment).unwrap();
            let mut command = Command::new(&shell);
            command.env_remove("PSModulePath").args([
                "-NoProfile",
                "-NonInteractive",
                "-EncodedCommand",
                &windows_console::encode_script(&format!("{script}{read_back}")),
            ]);
            assert!(
                hide_console(&mut command)
                    .output()
                    .unwrap()
                    .status
                    .success()
            );
            let result: session_runner::TerminalResult =
                serde_json::from_str(&fs::read_to_string(&marker).unwrap()).unwrap();
            assert_eq!(result.code, 0, "{shell}: {}", result.output);
            let values: Vec<_> = environment.values().map(String::as_str).collect();
            assert_eq!(
                fs::read_to_string(&seen).unwrap(),
                values.join("\0"),
                "{shell}"
            );
            assert!(!environment_file(&marker).exists());
            fs::remove_file(&marker).unwrap();
            fs::remove_file(&seen).unwrap();
        }
    }

    #[test]
    fn terminal_does_not_run_a_command_without_its_environment() {
        let fixture = TempDir::new();
        let marker = fixture.path().join("missing.exit");
        let args = ["/C".into(), "echo ran > ran.txt".into()];
        let script = terminal_script(fixture.path(), "cmd.exe", &args, &marker, false, true);
        hidden_powershell(&script).output().unwrap();
        let result: session_runner::TerminalResult =
            serde_json::from_str(&fs::read_to_string(&marker).unwrap()).unwrap();
        assert_eq!(result.code, 1);
        assert!(result.output.contains("missing.env"), "{}", result.output);
        assert!(!fixture.path().join("ran.txt").exists());
    }

    #[test]
    fn terminal_passes_empty_and_quoted_arguments_exactly() {
        let fixture = TempDir::new();
        let probe = compile_probe(
            fixture.path(),
            "args_probe",
            r#"fn main() { let args: Vec<String> = std::env::args().skip(1).collect(); std::fs::write("args.json", format!("{:?}", args)).unwrap(); }"#,
        );
        let marker = fixture.path().join("exit.txt");
        let expected: Vec<String> = vec![
            "".into(),
            r#"say "hi""#.into(),
            "two words".into(),
            r"C:\folder with space\".into(),
            r#"a\"b"#.into(),
        ];
        for capture in [false, true] {
            let script = terminal_script(
                fixture.path(),
                &probe.to_string_lossy(),
                &expected,
                &marker,
                capture,
                false,
            );
            let status = hidden_powershell(&script)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .unwrap();
            assert!(status.success());
            let result: session_runner::TerminalResult =
                serde_json::from_str(&fs::read_to_string(&marker).unwrap()).unwrap();
            assert_eq!(result.code, 0);
            assert_eq!(
                fs::read_to_string(fixture.path().join("args.json")).unwrap(),
                format!("{expected:?}")
            );
            fs::remove_file(&marker).unwrap();
            fs::remove_file(fixture.path().join("args.json")).unwrap();
        }
    }

    #[test]
    fn selected_terminals_preserve_real_console_streams() {
        let fixture = TempDir::new();
        let probe = compile_probe(
            fixture.path(),
            "probe",
            r#"use std::io::{IsTerminal, stdin, stdout, stderr}; fn main() { let ok = stdin().is_terminal() && stdout().is_terminal() && stderr().is_terminal() && std::env::var("CODEPAD_TERMINAL_VALUE").unwrap() == "a 'quoted' value"; std::process::exit(if ok { 0 } else { 9 }); }"#,
        );
        for kind in ["system", "pwsh", "windows-terminal", "custom"] {
            if kind == "pwsh" && external_tools::resolve("pwsh").is_none() {
                continue;
            }
            if kind == "windows-terminal" && external_tools::resolve("wt").is_none() {
                continue;
            }
            let preference = TerminalPreference {
                kind: kind.into(),
                command: windows_console::powershell_path().unwrap(),
                args: "-NoLogo -NoProfile -Command & {shell} {args}".into(),
            };
            let preference = if kind == "custom" {
                TerminalPreference {
                    command: required_tool("cmd.exe").unwrap(),
                    args: "/C {shell} {args}".into(),
                    ..preference
                }
            } else {
                preference
            };
            let marker = fixture.path().join(format!("{kind}.exit"));
            let env = [("CODEPAD_TERMINAL_VALUE".into(), "a 'quoted' value".into())]
                .into_iter()
                .collect();
            let mut host = launch_terminal(
                fixture.path(),
                &probe.to_string_lossy(),
                &[],
                &marker,
                false,
                &preference,
                &env,
            )
            .unwrap()
            .unwrap();
            let deadline = Instant::now() + Duration::from_secs(20);
            while !marker.exists() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(30));
            }
            let result = fs::read_to_string(&marker)
                .ok()
                .and_then(|s| serde_json::from_str::<session_runner::TerminalResult>(&s).ok());
            if let Ok(pid) = fs::read_to_string(marker.with_extension("pid"))
                .unwrap_or_default()
                .parse::<u32>()
            {
                let _ = stop_process_tree(pid);
            }
            if host.try_wait().unwrap().is_none() {
                let _ = stop_process_tree(host.id());
            }
            assert_eq!(
                result.map(|r| r.code),
                Some(0),
                "Terminal {kind} did not preserve interactive handles/environment"
            );
            assert!(!environment_file(&marker).exists());
        }
    }

    #[test]
    fn real_terminal_has_console_handles_and_child_inherits_them() {
        let fixture = TempDir::new();
        let marker = fixture.path().join("console-result.json");
        let probe = compile_probe(
            fixture.path(),
            "console_probe",
            r#"use std::io::{IsTerminal, stdin, stdout, stderr}; fn main() { std::process::exit(if stdin().is_terminal() && stdout().is_terminal() && stderr().is_terminal() { 0 } else { 9 }); }"#,
        );
        let script = terminal_script(
            fixture.path(),
            &probe.to_string_lossy(),
            &[],
            &marker,
            false,
            false,
        );
        let script = format!("Import-Module PSReadLine -ErrorAction Stop; {script}; exit");
        let mut child = windows_console::spawn(&script).unwrap();
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            if child.try_wait().unwrap().is_some() {
                break;
            }
            if Instant::now() > deadline {
                let _ = stop_process_tree(child.id());
                panic!("Native console test timed out");
            }
            thread::sleep(Duration::from_millis(50));
        }
        let result: session_runner::TerminalResult = serde_json::from_str(
            &fs::read_to_string(&marker).expect("Console did not execute launch script"),
        )
        .unwrap();
        assert_eq!(
            result.code, 0,
            "Native terminal/child received redirected console handles: {}",
            result.output
        );
    }

    #[test]
    fn configured_interactive_project_runs_in_real_console() {
        let Ok(project_folder) = std::env::var("CODEPAD_TERMINAL_SMOKE_PROJECT") else {
            return;
        };
        let entry = std::env::var("CODEPAD_TERMINAL_SMOKE_COMMAND")
            .expect("set CODEPAD_TERMINAL_SMOKE_COMMAND to the name `uv run` should start");
        let fixture = TempDir::new();
        let marker = fixture.path().join("project-result.json");
        let trace = fixture.path().join("prompts.json");
        let python = format!(
            r#"import builtins, pathlib, json, sys
trace = pathlib.Path({})
state = {{'stdin_console': sys.stdin.isatty(), 'stdout_console': sys.stdout.isatty(), 'stderr_console': sys.stderr.isatty(), 'prompts': []}}
answers = iter(['0,0', 'q'])
def observed_input(prompt=''):
    state['prompts'].append(prompt)
    trace.write_text(json.dumps(state))
    sys.stdout.write(prompt)
    sys.stdout.flush()
    return next(answers)
builtins.input = observed_input
"#,
            serde_json::to_string(&trace.to_string_lossy()).unwrap()
        );
        fs::write(fixture.path().join("sitecustomize.py"), python).unwrap();
        let prefix = format!(
            "$env:PYTHONPATH = '{}'; $env:UV_OFFLINE = 'true'; ",
            fixture.path().to_string_lossy().replace('\'', "''")
        );
        let script = terminal_script(
            Path::new(&project_folder),
            "uv",
            &["run".into(), entry],
            &marker,
            false,
            false,
        );
        let mut child = windows_console::spawn(&format!("{prefix}{script}; exit")).unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if child.try_wait().unwrap().is_some() {
                break;
            }
            if Instant::now() > deadline {
                let stderr =
                    fs::read_to_string(marker.with_extension("stderr")).unwrap_or_default();
                let _ = stop_process_tree(child.id());
                panic!("Actual project launch timed out: {stderr}");
            }
            thread::sleep(Duration::from_millis(50));
        }
        let result: session_runner::TerminalResult =
            serde_json::from_str(&fs::read_to_string(&marker).unwrap()).unwrap();
        assert_eq!(result.code, 0, "{}", result.output);
        let state: serde_json::Value = serde_json::from_str(
            &fs::read_to_string(trace).expect("Project never reached input()"),
        )
        .unwrap();
        assert_eq!(state["stdin_console"], true);
        assert_eq!(state["stdout_console"], true);
        assert_eq!(state["stderr_console"], true);
        assert_eq!(state["prompts"].as_array().unwrap().len(), 2);
        eprintln!("Real project console check: {state}");
    }

    #[test]
    fn terminal_rebuilds_module_paths_and_loads_psreadline() {
        let mut command = terminal_command(
            "try { Import-Module PSReadLine -ErrorAction Stop; [Console]::Out.Write((Get-Module PSReadLine).Name); exit 0 } catch { [Console]::Error.Write($_); exit 1 }",
        );
        assert!(
            command
                .get_envs()
                .any(|(key, value)| key == "PSModulePath" && value.is_none())
        );
        let result = hide_console(&mut command).output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(String::from_utf8_lossy(&result.stdout).contains("PSReadLine"));
        assert!(!String::from_utf8_lossy(&result.stderr).contains("Cannot load PSReadline"));
    }

    #[test]
    fn terminal_shows_a_prompt_without_newline_before_reading_input() {
        use std::io::{Read, Write};
        let fixture = TempDir::new();
        let marker = fixture.path().join("interactive.json");
        let script = terminal_script(
            fixture.path(),
            "cmd.exe",
            &[
                "/D".into(),
                "/C".into(),
                "set /p demo_input=codepad-prompt: & echo received-input & exit 0".into(),
            ],
            &marker,
            false,
            false,
        );
        let mut child = hidden_powershell(&script)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdout = child.stdout.take().unwrap();
        let (sender, receiver) = std::sync::mpsc::channel();
        thread::spawn(move || {
            let mut seen = Vec::new();
            let mut byte = [0u8];
            while stdout.read(&mut byte).unwrap_or(0) != 0 {
                seen.push(byte[0]);
                if seen.ends_with(b"codepad-prompt:") {
                    let _ = sender.send(true);
                    break;
                }
            }
            let _ = stdout.read_to_end(&mut seen);
        });
        if receiver.recv_timeout(Duration::from_secs(5)).is_err() {
            let _ = child.kill();
            let _ = child.wait();
            panic!("Interactive prompt was hidden before the program could read input");
        }
        child.stdin.take().unwrap().write_all(b"hello\r\n").unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                assert!(status.success());
                break;
            }
            if Instant::now() > deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("Interactive input was not delivered");
            }
            thread::sleep(Duration::from_millis(20));
        }
        let result: session_runner::TerminalResult =
            serde_json::from_str(&fs::read_to_string(marker).unwrap()).unwrap();
        assert_eq!(result.code, 0);
    }

    #[test]
    fn terminal_captures_stderr_keeps_stdout_direct_and_keeps_last_exit_code() {
        let fixture = TempDir::new();
        let marker = fixture.path().join("output.json");
        for (line, code) in [
            (
                "echo standard-output & echo diagnostic-error 1>&2 & exit 7",
                7,
            ),
            ("echo KeyboardInterrupt 1>&2 & exit 1", 1),
            ("exit 130", 130),
        ] {
            let script = terminal_script(
                fixture.path(),
                "cmd.exe",
                &["/C".into(), line.into()],
                &marker,
                true,
                false,
            );
            let result = hidden_powershell(&script).output().unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            let recorded: session_runner::TerminalResult =
                serde_json::from_str(&fs::read_to_string(&marker).unwrap()).unwrap();
            assert_eq!(recorded.code, code);
            if code == 7 {
                assert!(String::from_utf8_lossy(&result.stdout).contains("standard-output"));
                assert!(
                    recorded.output.contains("diagnostic-error"),
                    "{}",
                    recorded.output
                );
            } else {
                assert!(
                    session_output::interrupted(Some(code), &recorded.output),
                    "{}",
                    recorded.output
                );
            }
        }
    }
}
