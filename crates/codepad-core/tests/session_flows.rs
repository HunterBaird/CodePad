use codepad_core::{Core, LaunchProfile, Project, SessionInfo, SessionStatus, commands};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use std::{fs, thread};

const EXE: &str = std::env::consts::EXE_SUFFIX;

fn lab_source() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("support")
        .join("session_lab.rs")
}

fn quoted(path: &Path) -> String {
    let text = path.to_string_lossy();
    assert!(!text.contains('\''), "test paths cannot contain ': {text}");
    format!("'{text}'")
}

fn rustc() -> String {
    std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into())
}

fn compile(source: &Path, name: &str) -> PathBuf {
    let output = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}{EXE}"));
    let modified = |path: &Path| fs::metadata(path).and_then(|m| m.modified()).ok();
    if modified(&output).is_some() && modified(&output) >= modified(source) {
        return output;
    }
    let result = std::process::Command::new(rustc())
        .args(["--edition", "2021", "-O"])
        .arg(source)
        .arg("-o")
        .arg(&output)
        .output()
        .expect("rustc should run");
    assert!(
        result.status.success(),
        "could not compile {}: {}",
        source.display(),
        String::from_utf8_lossy(&result.stderr)
    );
    output
}

fn lab() -> &'static Path {
    static LAB: OnceLock<PathBuf> = OnceLock::new();
    LAB.get_or_init(|| compile(&lab_source(), "session-lab"))
}

struct Bench {
    root: PathBuf,
    core: Arc<Core>,
}

impl Bench {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("codepad-flow-{}", uuid::Uuid::new_v4()));
        for folder in ["settings", "project", "record"] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        let core = Core::new(root.join("settings"), || {}).unwrap();
        Self { root, core }
    }

    fn project_folder(&self) -> PathBuf {
        self.root.join("project")
    }

    fn record(&self, name: &str) -> PathBuf {
        self.root.join("record").join(name)
    }

    fn profile(&self, args: &str) -> LaunchProfile {
        LaunchProfile {
            id: "lab".into(),
            name: "Session Lab".into(),
            command: quoted(lab()),
            args: args.into(),
            environment: [(
                "SESSION_LAB_RECORD".into(),
                self.root.join("record").to_string_lossy().into_owned(),
            )]
            .into(),
            ..Default::default()
        }
    }

    fn launch(&self, profile: LaunchProfile) -> SessionInfo {
        let project = Project {
            id: "lab".into(),
            name: "Session Lab".into(),
            path: self.project_folder().to_string_lossy().into_owned(),
            default_profile_id: profile.id.clone(),
            profiles: vec![profile],
            ..Default::default()
        };
        commands::save_project(&self.core, project).unwrap();
        commands::launch_project(&self.core, "lab".into(), None).unwrap()
    }

    fn session(&self, id: &str) -> SessionInfo {
        commands::list_sessions(&self.core)
            .unwrap()
            .sessions
            .into_iter()
            .find(|session| session.id == id)
            .expect("session should be listed")
    }

    fn wait(&self, id: &str, what: &str, done: impl Fn(&SessionInfo) -> bool) -> SessionInfo {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let session = self.session(id);
            if done(&session) {
                return session;
            }
            assert!(
                Instant::now() < deadline,
                "session never {what}: status {:?}, exit {:?}, message {:?}, output {:?}",
                session.status,
                session.exit_code,
                session.message,
                session.output
            );
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn wait_until_ended(&self, id: &str) -> SessionInfo {
        self.wait(id, "ended", |session| !session.status.is_active())
    }

    fn wait_for_record(&self, name: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Ok(text) = fs::read_to_string(self.record(name)) {
                return text;
            }
            assert!(
                Instant::now() < deadline,
                "Session Lab never recorded {name}"
            );
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn beats(&self, role: &str) -> u64 {
        fs::read_to_string(self.record(&format!("{role}-beat")))
            .ok()
            .and_then(|text| text.trim().parse().ok())
            .unwrap_or(0)
    }

    fn wait_for_heartbeats(&self, roles: &[&str]) {
        for role in roles {
            let deadline = Instant::now() + Duration::from_secs(30);
            while self.beats(role) < 3 {
                assert!(Instant::now() < deadline, "{role} never started beating");
                thread::sleep(Duration::from_millis(50));
            }
        }
    }

    fn assert_stopped_beating(&self, roles: &[&str]) {
        thread::sleep(Duration::from_millis(500));
        let before: Vec<u64> = roles.iter().map(|role| self.beats(role)).collect();
        thread::sleep(Duration::from_millis(800));
        for (role, before) in roles.iter().zip(before) {
            assert_eq!(
                self.beats(role),
                before,
                "{role} is still running after Stop"
            );
        }
    }

    fn clear_record(&self) {
        for entry in fs::read_dir(self.root.join("record")).unwrap() {
            let _ = fs::remove_file(entry.unwrap().path());
        }
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = commands::stop_all_sessions(&self.core);
        thread::sleep(Duration::from_millis(300));
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn build_hands_off_to_the_program_under_one_session() {
    let bench = Bench::new();
    let built = bench.project_folder().join(format!("built-lab{EXE}"));
    let mut profile = bench.profile("progress");
    profile.build_command = quoted(Path::new(&rustc()));
    profile.build_args = format!(
        "--edition 2021 {} -o {}",
        quoted(&lab_source()),
        quoted(&built)
    );
    profile.command = format!("./built-lab{EXE}");
    assert!(!built.exists());

    let started = bench.launch(profile);
    assert_eq!(started.status, SessionStatus::Building);
    assert!(started.launch.as_ref().unwrap().building);

    let finished = bench.wait_until_ended(&started.id);
    assert_eq!(
        finished.status,
        SessionStatus::Finished,
        "{:?}",
        finished.message
    );
    assert_eq!(finished.id, started.id);
    assert_eq!(finished.started_at, started.started_at);
    assert!(finished.output.contains("100%"), "{}", finished.output);
    assert!(finished.output.contains("Done."), "{}", finished.output);
    let details = finished.launch.unwrap();
    assert!(!details.building);
    assert!(details.build.unwrap().contains("--edition 2021"));
    assert_eq!(bench.wait_for_record("progress-done"), "100");
    assert_eq!(
        commands::list_sessions(&bench.core).unwrap().sessions.len(),
        1
    );
}

#[test]
fn failed_build_shows_the_compiler_error_and_never_launches() {
    let bench = Bench::new();
    let broken = bench.project_folder().join("broken.rs");
    fs::write(
        &broken,
        "compile_error!(\"Session Lab: this build fails on purpose.\");\nfn main() {}\n",
    )
    .unwrap();
    let mut profile = bench.profile("progress");
    profile.build_command = quoted(Path::new(&rustc()));
    profile.build_args = format!(
        "{} -o {}",
        quoted(&broken),
        quoted(&broken.with_extension("out"))
    );

    let started = bench.launch(profile);
    let failed = bench.wait_until_ended(&started.id);
    assert_eq!(failed.status, SessionStatus::Failed);
    assert!(failed.message.unwrap().contains("Build failed"));
    assert!(
        failed.output.contains("fails on purpose"),
        "{}",
        failed.output
    );
    thread::sleep(Duration::from_millis(500));
    assert!(
        !bench.record("progress-done").exists(),
        "the program ran after a failed build"
    );
}

#[test]
fn stopping_during_the_build_cancels_the_launch() {
    let bench = Bench::new();
    let mut profile = bench.profile("progress");
    profile.build_command = quoted(lab());
    profile.build_args = "serve --seconds 60".into();

    let started = bench.launch(profile);
    assert_eq!(started.status, SessionStatus::Building);
    bench.wait_for_heartbeats(&["serve"]);
    commands::stop_session(&bench.core, started.id.clone()).unwrap();
    let stopped = bench.wait_until_ended(&started.id);
    assert_eq!(stopped.status, SessionStatus::Stopped);
    assert!(stopped.message.unwrap().contains("Build stopped"));
    bench.assert_stopped_beating(&["serve"]);
    assert!(
        !bench.record("progress-done").exists(),
        "the program ran after Stop"
    );
}

#[test]
fn stop_ends_the_program_and_its_child_process() {
    let bench = Bench::new();
    let started = bench.launch(bench.profile("serve --child --seconds 60"));
    assert!(started.can_stop);
    bench.wait_for_heartbeats(&["serve", "child"]);
    bench.wait(&started.id, "showed output", |s| {
        s.output.contains("long-running")
    });

    commands::stop_session(&bench.core, started.id.clone()).unwrap();
    let stopped = bench.wait_until_ended(&started.id);
    assert_eq!(stopped.status, SessionStatus::Stopped);
    assert!(!stopped.can_stop);
    bench.assert_stopped_beating(&["serve", "child"]);
}

#[test]
fn restart_starts_a_fresh_session_after_the_old_one_stops() {
    let bench = Bench::new();
    let first = bench.launch(bench.profile("serve --seconds 60"));
    bench.wait_for_heartbeats(&["serve"]);
    let first_pid = bench.wait_for_record("serve-pid");

    commands::stop_session(&bench.core, first.id.clone()).unwrap();
    bench.wait_until_ended(&first.id);
    bench.assert_stopped_beating(&["serve"]);
    bench.clear_record();
    let second = commands::launch_project(&bench.core, "lab".into(), None).unwrap();
    bench.wait_for_heartbeats(&["serve"]);

    assert_ne!(second.id, first.id);
    assert_ne!(bench.wait_for_record("serve-pid"), first_pid);
    assert_eq!(bench.session(&first.id).status, SessionStatus::Stopped);
    assert_eq!(bench.session(&second.id).status, SessionStatus::Running);
    let sessions = commands::list_sessions(&bench.core).unwrap().sessions;
    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions.iter().filter(|s| s.status.is_active()).count(), 1);
}

#[test]
fn typed_lines_reach_a_background_program_that_accepts_input() {
    let bench = Bench::new();
    let mut profile = bench.profile("quiz");
    profile.accept_input = true;
    let started = bench.launch(profile);
    let id = started.id.clone();
    let send = |line: &str| commands::send_input(&bench.core, id.clone(), line.into());
    assert!(started.accepts_input);
    bench.wait(&id, "asked for a name", |s| s.output.contains("name?"));
    send("Ada").unwrap();
    bench.wait(&id, "asked for a number", |s| s.output.contains("1 to 10"));
    send("7").unwrap();
    let ended = bench.wait_until_ended(&id);
    assert_eq!(ended.status, SessionStatus::Finished);
    assert!(
        ended.output.contains("Thanks, Ada! 7 doubled is 14."),
        "{}",
        ended.output
    );
    assert!(ended.output.contains("name? Ada\n"), "{}", ended.output);
    assert!(!ended.accepts_input);
    assert!(send("late").is_err());
}

#[test]
fn ending_the_input_lets_a_waiting_program_finish() {
    let bench = Bench::new();
    let mut profile = bench.profile("quiz");
    profile.accept_input = true;
    let started = bench.launch(profile);
    bench.wait(&started.id, "asked for a name", |s| {
        s.output.contains("name?")
    });
    commands::end_input(&bench.core, started.id.clone()).unwrap();
    assert_eq!(bench.wait_until_ended(&started.id).exit_code, Some(2));
}

#[test]
fn a_program_that_needs_input_explains_when_no_terminal_is_open() {
    let bench = Bench::new();
    let started = bench.launch(bench.profile("quiz"));
    let failed = bench.wait_until_ended(&started.id);
    assert_eq!(failed.status, SessionStatus::Failed);
    assert_eq!(failed.exit_code, Some(2));
    assert!(
        failed.output.contains("What's your name?"),
        "{}",
        failed.output
    );
    assert!(
        failed.output.contains("Run in external terminal"),
        "{}",
        failed.output
    );
}

#[cfg(windows)]
mod terminals {
    use super::*;
    use codepad_core::TerminalPreference;
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    fn driver() -> &'static Path {
        static DRIVER: OnceLock<PathBuf> = OnceLock::new();
        DRIVER.get_or_init(|| {
            let source = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests")
                .join("support")
                .join("console_driver.rs");
            compile(&source, "console-driver")
        })
    }

    fn drive(pid: &str, steps: &[&str]) {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let output = Command::new(driver())
            .arg(pid.trim())
            .args(steps)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .expect("console driver should run");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn found(command: &str) -> bool {
        Command::new("where.exe")
            .arg(command)
            .creation_flags(0x0800_0000)
            .output()
            .is_ok_and(|output| output.status.success())
    }

    fn terminal(kind: &str) -> Option<TerminalPreference> {
        let preference = match kind {
            "pwsh" if !found("pwsh") => return None,
            "windows-terminal" if !found("wt") => return None,
            "custom" => TerminalPreference {
                kind: kind.into(),
                command: "cmd.exe".into(),
                args: "/C {shell} {args}".into(),
            },
            _ => TerminalPreference {
                kind: kind.into(),
                ..Default::default()
            },
        };
        Some(preference)
    }

    fn in_terminal(mut profile: LaunchProfile, terminal: TerminalPreference) -> LaunchProfile {
        profile.terminal = true;
        profile.terminal_preference = Some(terminal);
        profile
    }

    fn close_terminal(bench: &Bench) -> [String; 2] {
        let folder = bench.project_folder();
        let drive = folder
            .components()
            .next()
            .unwrap()
            .as_os_str()
            .to_string_lossy();
        [format!("expect=PS {drive}\\"), "type=exit".into()]
    }

    fn answer_quiz(bench: &Bench) {
        let pid = bench.wait_for_record("quiz-pid");
        let close = close_terminal(bench);
        drive(
            &pid,
            &[
                "expect=What's your name?",
                "type=Ada Lovelace",
                "expect=Pick a number from 1 to 10:",
                "type=eleven",
                "expect=Try again.",
                "type=7",
                "expect=Thanks, Ada Lovelace! 7 doubled is 14.",
                "wait-exit",
                &close[0],
                &close[1],
            ],
        );
    }

    fn typed_input_reaches_the_program(kind: &str) {
        let Some(terminal) = terminal(kind) else {
            eprintln!("skipped: {kind} is not installed");
            return;
        };
        let bench = Bench::new();
        let started = bench.launch(in_terminal(bench.profile("quiz"), terminal));
        assert!(started.terminal);
        answer_quiz(&bench);
        let finished = bench.wait_until_ended(&started.id);
        assert_eq!(
            finished.status,
            SessionStatus::Finished,
            "{:?}",
            finished.message
        );
        assert_eq!(finished.exit_code, Some(0));
        assert_eq!(
            bench.wait_for_record("quiz-answers"),
            "Ada Lovelace\n7\nconsole=true\n"
        );
    }

    #[test]
    #[ignore = "opens a terminal window; run with cargo test-terminals"]
    fn typed_input_reaches_a_program_in_powershell() {
        typed_input_reaches_the_program("system");
    }

    #[test]
    #[ignore = "opens a terminal window; run with cargo test-terminals"]
    fn typed_input_reaches_a_program_in_powershell_7() {
        typed_input_reaches_the_program("pwsh");
    }

    #[test]
    #[ignore = "opens a terminal window; run with cargo test-terminals"]
    fn typed_input_reaches_a_program_in_windows_terminal() {
        typed_input_reaches_the_program("windows-terminal");
    }

    #[test]
    #[ignore = "opens a terminal window; run with cargo test-terminals"]
    fn typed_input_reaches_a_program_in_a_custom_terminal() {
        typed_input_reaches_the_program("custom");
    }

    #[test]
    #[ignore = "opens a terminal window; run with cargo test-terminals"]
    fn build_hands_off_to_a_terminal_program_that_takes_input() {
        let bench = Bench::new();
        let built = bench.project_folder().join("built-lab.exe");
        let mut profile = in_terminal(bench.profile("quiz"), terminal("system").unwrap());
        profile.build_command = quoted(Path::new(&rustc()));
        profile.build_args = format!(
            "--edition 2021 {} -o {}",
            quoted(&lab_source()),
            quoted(&built)
        );
        profile.command = "./built-lab.exe".into();

        let started = bench.launch(profile);
        assert_eq!(started.status, SessionStatus::Building);
        assert!(!started.terminal);
        let running = bench.wait(&started.id, "opened its terminal", |s| {
            s.terminal && s.status == SessionStatus::Running
        });
        assert_eq!(running.started_at, started.started_at);
        answer_quiz(&bench);
        let finished = bench.wait_until_ended(&started.id);
        assert_eq!(
            finished.status,
            SessionStatus::Finished,
            "{:?}",
            finished.message
        );
        assert!(finished.launch.unwrap().build.is_some());
        assert_eq!(
            commands::list_sessions(&bench.core).unwrap().sessions.len(),
            1
        );
    }

    fn stop_and_restart(kind: &str) {
        let Some(terminal) = terminal(kind) else {
            eprintln!("skipped: {kind} is not installed");
            return;
        };
        let bench = Bench::new();
        let profile = in_terminal(bench.profile("serve --child --seconds 90"), terminal);
        let mut previous = None;
        for round in ["first launch", "restart"] {
            let started = bench.launch(profile.clone());
            assert_ne!(Some(&started.id), previous.as_ref(), "{round}");
            bench.wait_for_heartbeats(&["serve", "child"]);
            bench.wait(&started.id, "became stoppable", |s| s.can_stop);
            commands::stop_session(&bench.core, started.id.clone()).unwrap();
            let stopped = bench.wait_until_ended(&started.id);
            assert_eq!(
                stopped.status,
                SessionStatus::Stopped,
                "{round}: {:?}",
                stopped.message
            );
            bench.assert_stopped_beating(&["serve", "child"]);
            bench.clear_record();
            previous = Some(started.id);
        }
    }

    #[test]
    #[ignore = "opens terminal windows; run with cargo test-terminals"]
    fn stop_and_restart_a_program_in_powershell() {
        stop_and_restart("system");
    }

    #[test]
    #[ignore = "opens terminal windows; run with cargo test-terminals"]
    fn stop_and_restart_a_program_in_powershell_7() {
        stop_and_restart("pwsh");
    }

    #[test]
    #[ignore = "opens terminal windows; run with cargo test-terminals"]
    fn stop_and_restart_a_program_in_windows_terminal() {
        stop_and_restart("windows-terminal");
    }

    #[test]
    #[ignore = "opens terminal windows; run with cargo test-terminals"]
    fn stop_and_restart_a_program_in_a_custom_terminal() {
        stop_and_restart("custom");
    }

    #[test]
    #[ignore = "opens a terminal window; run with cargo test-terminals"]
    fn ctrl_c_in_the_terminal_counts_as_stopped() {
        let bench = Bench::new();
        let profile = in_terminal(
            bench.profile("serve --child --seconds 90"),
            terminal("system").unwrap(),
        );
        let started = bench.launch(profile);
        bench.wait_for_heartbeats(&["serve", "child"]);
        let pid = bench.wait_for_record("serve-pid");
        let close = close_terminal(&bench);
        drive(
            &pid,
            &[
                "expect=press Ctrl+C",
                "ctrl-c",
                "wait-exit",
                &close[0],
                &close[1],
            ],
        );
        let stopped = bench.wait_until_ended(&started.id);
        assert_eq!(
            stopped.status,
            SessionStatus::Stopped,
            "{:?}",
            stopped.message
        );
        assert_eq!(stopped.message, None);
        bench.assert_stopped_beating(&["serve", "child"]);
    }
}
