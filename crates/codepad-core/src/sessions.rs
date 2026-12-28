use crate::launch_checks::{
    build_step, checked_invocation, launch_error, parse_launch, validate_profile, without_build,
};
use crate::platform::hide_console;
use crate::projects::{LaunchProfile, Project};
use crate::session_child::SessionChild;
use crate::session_log::LogFile;
use crate::session_output::OutputLog;
use crate::session_status::SessionStatus;
use crate::terminal_launch::{create_private_dir, environment_file, launch_terminal};
use crate::{env_file, session_output, session_runner};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const STOP_GRACE: Duration = Duration::from_secs(2);
const HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(8);
const MONITOR_START_TIMEOUT: Duration = Duration::from_secs(15);
#[cfg(windows)]
const DELEGATED_TERMINAL_TIMEOUT: Duration = Duration::from_secs(20);
const MONITOR_STOPPED_REPORTING: &str =
    "The terminal monitor stopped reporting. Its program may still be running.";

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LaunchDetails {
    pub folder: String,
    pub command: String,
    pub build: Option<String>,
    pub executable: Option<String>,
    pub building: bool,
    pub terminal_kind: Option<String>,
    pub capture_errors: bool,
    pub environment_count: usize,
}

impl LaunchDetails {
    pub fn from_profile(project: &Project, profile: &LaunchProfile) -> Self {
        let command = |program: &str, args: &str| {
            if args.is_empty() {
                program.to_owned()
            } else {
                format!("{program} {args}")
            }
        };
        Self {
            folder: project.path.clone(),
            command: command(&profile.command, &profile.args),
            build: (!profile.build_command.trim().is_empty())
                .then(|| command(&profile.build_command, &profile.build_args)),
            executable: None,
            building: false,
            terminal_kind: profile
                .terminal_preference
                .as_ref()
                .map(|host| host.kind.clone()),
            capture_errors: profile.capture_terminal_errors,
            environment_count: profile.environment.len(),
        }
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch: Option<LaunchDetails>,
    #[serde(default)]
    pub started_at: u64,
    #[serde(default)]
    pub finished_at: Option<u64>,
    #[serde(default)]
    pub profile_id: String,
    pub id: String,
    pub project_id: String,
    pub project_name: String,
    pub profile_name: String,
    pub terminal: bool,
    pub can_stop: bool,
    pub status: SessionStatus,
    pub exit_code: Option<i32>,
    pub message: Option<String>,
    pub output: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default)]
    pub has_log: bool,
    #[serde(default)]
    pub accepts_input: bool,
}

pub(crate) struct Session {
    pub(crate) info: SessionInfo,
    pub(crate) pending_build: Option<(Project, LaunchProfile)>,
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) delegated_terminal: bool,
    pub(crate) child: Option<SessionChild>,
    pub(crate) output_log: session_output::OutputLog,
    pub(crate) input: Option<std::sync::mpsc::Sender<String>>,
    pub(crate) marker: Option<PathBuf>,
    pub(crate) runner: Option<PathBuf>,
    pub(crate) created_at: Instant,
    pub(crate) heartbeat: Option<(u64, Instant)>,
    pub(crate) stopping_at: Option<Instant>,
    pub(crate) cancel_browser: Arc<AtomicBool>,
    browser_url: String,
    site_known: bool,
}

#[derive(Default)]
pub(crate) struct Sessions(pub(crate) Mutex<Vec<Session>>, Option<PathBuf>);

impl Sessions {
    pub(crate) fn logging_to(folder: PathBuf) -> Self {
        Self(Mutex::default(), Some(folder))
    }

    pub(crate) fn log_folder(&self) -> Option<&Path> {
        self.1.as_deref()
    }

    pub(crate) fn status(&self, id: &str) -> Result<Option<SessionStatus>, String> {
        let items = self.0.lock().map_err(|error| error.to_string())?;
        Ok(items
            .iter()
            .find(|s| s.info.id == id)
            .map(|s| s.info.status))
    }

    pub(crate) fn is_active(&self, project_id: &str, profile_id: &str) -> Result<bool, String> {
        Ok(self.active_id(project_id, profile_id)?.is_some())
    }

    pub(crate) fn active_id(
        &self,
        project_id: &str,
        profile_id: &str,
    ) -> Result<Option<String>, String> {
        let mut items = self.0.lock().map_err(|error| error.to_string())?;
        for session in items.iter_mut() {
            crate::session_monitor::refresh(session);
        }
        Ok(items
            .iter()
            .rev()
            .find(|s| {
                s.info.project_id == project_id
                    && s.info.profile_id == profile_id
                    && s.info.status.is_active()
            })
            .map(|s| s.info.id.clone()))
    }
}

impl Session {
    pub(crate) fn new(info: SessionInfo) -> Self {
        Session {
            info,
            pending_build: None,
            delegated_terminal: false,
            child: None,
            output_log: Default::default(),
            input: None,
            marker: None,
            runner: None,
            created_at: Instant::now(),
            heartbeat: None,
            stopping_at: None,
            cancel_browser: Default::default(),
            browser_url: String::new(),
            site_known: false,
        }
    }

    fn mark_finished(&mut self) {
        self.remove_environment_file();
        self.info.can_stop = false;
        self.info.accepts_input = false;
        self.input = None;
        self.cancel_browser.store(true, Ordering::Relaxed);
        self.child = None;
    }

    fn find_site(&mut self) {
        if self.site_known {
            return;
        }
        let Some(printed) = crate::site_url::printed(&self.info.output) else {
            return;
        };
        self.site_known = printed.labelled;
        if printed.labelled || self.info.url.is_none() {
            self.info.url = Some(crate::site_url::with_page(&printed.url, &self.browser_url));
        }
    }

    fn fail(&mut self, message: impl Into<String>) {
        self.info.status = SessionStatus::Failed;
        self.info.message = Some(message.into());
    }

    fn remove_environment_file(&self) {
        if let Some(marker) = &self.marker {
            let _ = fs::remove_file(environment_file(marker));
        }
    }

    fn remove_launch_files(&mut self) {
        self.remove_environment_file();
        if let Some(path) = self.runner.take() {
            let _ = fs::remove_file(path.join("run.json"));
            let _ = fs::remove_dir(path);
        }
        if let Some(path) = self.marker.take() {
            let _ = fs::remove_file(path);
        }
    }
}

pub(crate) fn start_session(
    project: &Project,
    profile: &LaunchProfile,
    sessions: &Sessions,
    invocation: Option<(String, Vec<String>)>,
) -> Result<SessionInfo, String> {
    let id = uuid::Uuid::new_v4().to_string();
    let log = sessions
        .log_folder()
        .map(|folder| OutputLog::saving_to(LogFile::new(folder, &id)))
        .unwrap_or_default();
    let (session, result) = spawn_session(project, profile, invocation, id, log);
    let info = session.info.clone();
    sessions
        .0
        .lock()
        .map_err(|error| error.to_string())?
        .push(session);
    result.map(|()| info)
}

pub(crate) fn spawn_session(
    project: &Project,
    profile: &LaunchProfile,
    invocation: Option<(String, Vec<String>)>,
    id: String,
    output_log: OutputLog,
) -> (Session, Result<(), String>) {
    let mut session = Session::new(SessionInfo {
        launch: Some(LaunchDetails::from_profile(project, profile)),
        started_at: session_runner::now(),
        finished_at: None,
        profile_id: profile.id.clone(),
        id,
        project_id: project.id.clone(),
        project_name: project.name.clone(),
        profile_name: profile.name.clone(),
        terminal: profile.terminal,
        can_stop: false,
        status: SessionStatus::Running,
        exit_code: None,
        message: None,
        output: String::new(),
        url: None,
        has_log: false,
        accepts_input: false,
    });
    session.output_log = output_log;
    session.browser_url = profile.browser_url.clone();
    session.site_known =
        !profile.browser_url.is_empty() && crate::ports::url_port(&profile.browser_url).is_none();
    let busy_before = if profile.browser_url.is_empty() {
        None
    } else {
        crate::ports::busy_port(&profile.browser_url)
    };
    match launch(&mut session, project, profile, invocation) {
        Ok(child) => {
            session.child = child;
            if !session.info.terminal
                && let Some(child) = session.child.as_mut()
            {
                child.capture(&session.output_log);
                session.input = child.input();
                session.info.accepts_input = session.input.is_some();
            }
            session.info.can_stop = (session.child.is_some() || session.runner.is_some())
                && !session.delegated_terminal;
            if session.info.status != SessionStatus::Building && !profile.browser_url.is_empty() {
                if let Some(port) = busy_before {
                    session.info.message = Some(format!(
                        "Port {port} was already in use when this started, so CodePad didn't open {}. The program may have chosen another port; check its output.",
                        profile.browser_url
                    ));
                } else {
                    session.info.url = Some(profile.browser_url.clone());
                    open_browser_when_ready(
                        profile.browser_url.clone(),
                        session.cancel_browser.clone(),
                    );
                }
            }
            (session, Ok(()))
        }
        Err(error) => {
            session.remove_launch_files();
            session.pending_build = None;
            session.delegated_terminal = false;
            session.fail(error.clone());
            (session, Err(error))
        }
    }
}

fn spawn_captured(command: &mut Command, input: bool) -> std::io::Result<Child> {
    command
        .stdin(if input { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    session_runner::isolate(command);
    hide_console(command).spawn()
}

fn launch(
    session: &mut Session,
    project: &Project,
    profile: &LaunchProfile,
    invocation: Option<(String, Vec<String>)>,
) -> Result<Option<SessionChild>, String> {
    let working_path = crate::external_path(&project.path);
    let folder = Path::new(&working_path);
    if !folder.is_dir() {
        return Err(format!(
            "Project folder is unavailable: {}. Reconnect the drive or use Locate folder.",
            crate::display_path(&project.path)
        ));
    }
    let profile = &env_file::resolve(folder, profile)?;
    if let Some(details) = &mut session.info.launch {
        details.environment_count = profile.environment.len();
    }
    let invocation_is_custom = invocation.is_some();
    let (executable, args) = match invocation {
        Some(invocation) => invocation,
        None => parse_launch(folder, profile)?,
    };
    validate_profile(folder, profile)?;
    if !profile.build_command.trim().is_empty() {
        session.info.terminal = false;
        if let Some(details) = &mut session.info.launch {
            details.building = true;
        }
        let (build_exe, build_args) = checked_invocation(folder, &build_step(profile))?;
        if let Some(details) = &mut session.info.launch {
            details.executable = Some(build_exe.clone());
        }
        let mut command = Command::new(&build_exe);
        command
            .args(build_args)
            .current_dir(folder)
            .envs(&profile.environment);
        let child = spawn_captured(&mut command, false)
            .map_err(|e| launch_error(&build_exe, folder, &e))?;
        session.pending_build = Some((project.clone(), without_build(profile)));
        session.info.status = SessionStatus::Building;
        session.info.message = Some("Building before launch…".into());
        return Ok(Some(child.into()));
    }
    let (executable, args) = if invocation_is_custom {
        (executable, args)
    } else {
        checked_invocation(folder, profile)?
    };
    if let Some(details) = &mut session.info.launch {
        details.executable = Some(executable.clone());
    }
    if !profile.terminal {
        let mut command = Command::new(&executable);
        command
            .args(args)
            .envs(&profile.environment)
            .current_dir(folder);
        return spawn_captured(&mut command, profile.accept_input)
            .map(|child| Some(child.into()))
            .map_err(|error| launch_error(&executable, folder, &error));
    }
    let preference = profile.terminal_preference.clone().unwrap_or_default();
    session.delegated_terminal =
        cfg!(windows) && ["windows-terminal", "custom"].contains(&preference.kind.as_str());
    let tracking = if cfg!(windows) {
        let path = std::env::temp_dir().join(format!("codepad-session-{}.exit", session.info.id));
        session.marker = Some(path.clone());
        path
    } else {
        let path = std::env::temp_dir().join(format!("codepad-session-{}", session.info.id));
        create_private_dir(&path).map_err(|error| error.to_string())?;
        session.runner = Some(path.clone());
        let spec = session_runner::RunSpec {
            executable: executable.clone(),
            args: args.clone(),
            folder: project.path.clone(),
            environment: profile.environment.clone(),
            capture_errors: profile.capture_terminal_errors,
            capture_output: false,
        };
        fs::write(
            path.join("run.json"),
            serde_json::to_vec(&spec).map_err(|error| error.to_string())?,
        )
        .map_err(|error| error.to_string())?;
        path
    };
    launch_terminal(
        folder,
        &executable,
        &args,
        &tracking,
        profile.capture_terminal_errors,
        &preference,
        &profile.environment,
    )
}

fn open_browser_when_ready(address: String, cancel: Arc<AtomicBool>) {
    thread::spawn(move || {
        if let Some((addresses, port)) = crate::ports::local_target(&address) {
            for _ in 0..40 {
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                if crate::ports::accepting(&addresses, port) {
                    break;
                }
                thread::sleep(Duration::from_millis(500));
            }
        } else if url::Url::parse(&address).is_ok() {
            thread::sleep(Duration::from_secs(2));
        }
        if !cancel.load(Ordering::Relaxed) {
            let _ = open::that(address);
        }
    });
}

pub(crate) fn update_session(session: &mut Session) {
    if session.pending_build.is_some()
        && matches!(
            session.info.status,
            SessionStatus::Building | SessionStatus::Stopping
        )
    {
        update_build(session);
        return;
    }
    #[cfg(windows)]
    if session.delegated_terminal
        && session.info.status == SessionStatus::Running
        && !attach_delegated_terminal(session)
    {
        return;
    }
    if !session.info.terminal {
        session.info.output = session.output_log.text();
        session.find_site();
    }
    if !session.info.status.is_live() {
        return;
    }
    if session.runner.is_some() {
        update_runner(session);
        return;
    }
    if session.marker.is_some() {
        update_marker(session);
        if session.info.status != SessionStatus::Running {
            return;
        }
    }
    update_child(session);
}

fn update_build(session: &mut Session) {
    session.info.output = session.output_log.text();
    if session
        .stopping_at
        .is_some_and(|t| t.elapsed() < STOP_GRACE)
    {
        return;
    }
    #[cfg(unix)]
    if session.stopping_at.is_some()
        && let Some(child) = session.child.as_ref()
    {
        let _ = session_runner::signal_group(child, true);
    }
    match session.child.as_mut().map(|child| child.try_wait()) {
        Some(Ok(Some(exit))) => {
            let captured = session.output_log.finish();
            let stop_requested = session.info.status == SessionStatus::Stopping;
            let status = session_output::completion(&exit, stop_requested, &captured);
            let (project, profile) = session.pending_build.take().unwrap();
            session.child = None;
            if status == SessionStatus::Finished {
                let (mut next, _) = spawn_session(
                    &project,
                    &profile,
                    None,
                    session.info.id.clone(),
                    session.output_log.next(),
                );
                next.info.started_at = session.info.started_at;
                if let (Some(launch), Some(build)) =
                    (&mut next.info.launch, session.info.launch.take())
                {
                    launch.build = build.build;
                }
                *session = next;
            } else {
                session.info.status = status;
                session.info.exit_code = exit.code();
                session.info.output = captured;
                session.info.message = Some(if status == SessionStatus::Stopped {
                    "Build stopped. The application was not launched.".into()
                } else {
                    "Build failed. The application was not launched.".into()
                });
                session.info.can_stop = false;
            }
        }
        Some(Err(error)) => {
            session.fail(error.to_string());
            session.info.can_stop = false;
            session.pending_build = None;
        }
        _ => {}
    }
}

#[cfg(windows)]
fn attach_delegated_terminal(session: &mut Session) -> bool {
    let pid_file = session.marker.as_ref().map(|p| p.with_extension("pid"));
    let pid = pid_file
        .as_ref()
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|s| s.trim().parse::<u32>().ok());
    if let Some(pid) = pid
        && let Ok(child) = crate::windows_console::attach(pid)
    {
        session.child = Some(SessionChild::Console(child));
        session.delegated_terminal = false;
        session.info.can_stop = true;
        if let Some(path) = pid_file {
            let _ = fs::remove_file(path);
        }
        return true;
    }
    if session.marker.as_ref().is_some_and(|p| p.exists()) {
        return true;
    }
    if session.created_at.elapsed() > DELEGATED_TERMINAL_TIMEOUT {
        session.fail("The selected terminal did not start the command within 20 seconds. Check Settings → Terminal, or choose the default terminal.");
        session.remove_environment_file();
        session.info.can_stop = false;
    }
    false
}

fn update_runner(session: &mut Session) {
    let Some(runner) = session.runner.clone() else {
        return;
    };
    if let Some(child) = session.child.as_mut() {
        let _ = child.try_wait();
    }
    let report = fs::read(runner.join("report.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<session_runner::Report>(&bytes).ok());
    if let Some(report) = &report
        && session.heartbeat.map(|(stamp, _)| stamp) != Some(report.updated_at)
    {
        session.heartbeat = Some((report.updated_at, Instant::now()));
    }
    let stale = session
        .heartbeat
        .is_some_and(|(_, seen)| seen.elapsed() > HEARTBEAT_TIMEOUT);
    let mut confirmed_exit = false;
    match report {
        Some(report) if !(stale && report.status.is_live()) => {
            confirmed_exit = !report.status.is_live();
            if !(session.info.status == SessionStatus::Stopping
                && report.status == SessionStatus::Running)
            {
                session.info.status = report.status;
            }
            session.info.exit_code = report.exit_code;
            session.info.message = report.message;
            session.info.output = report.output;
        }
        Some(_) => session.fail(MONITOR_STOPPED_REPORTING),
        None if session.heartbeat.is_none()
            && session.created_at.elapsed() > MONITOR_START_TIMEOUT =>
        {
            session.fail("The terminal did not start its session monitor.")
        }
        None if stale => session.fail(MONITOR_STOPPED_REPORTING),
        None => {}
    }
    if !session.info.status.is_live() {
        session.mark_finished();
        if confirmed_exit {
            for file in ["run.json", "report.json", "stop"] {
                let _ = fs::remove_file(runner.join(file));
            }
            let _ = fs::remove_dir(&runner);
        }
        session.runner = None;
    }
}

fn update_marker(session: &mut Session) {
    let Some(marker) = session.marker.clone() else {
        return;
    };
    let Ok(value) = fs::read_to_string(&marker) else {
        return;
    };
    let result = serde_json::from_str::<session_runner::TerminalResult>(&value)
        .ok()
        .or_else(|| {
            value
                .trim()
                .parse::<i32>()
                .ok()
                .map(|code| session_runner::TerminalResult {
                    code,
                    output: String::new(),
                })
        });
    let Some(result) = result else {
        return;
    };
    let code = result.code;
    session.info.exit_code = Some(code);
    session.info.output = result.output;
    let stopped = session.info.status == SessionStatus::Stopping
        || session_output::interrupted(Some(code), &session.info.output);
    session.info.status = if stopped {
        SessionStatus::Stopped
    } else if code == 0 {
        SessionStatus::Finished
    } else {
        SessionStatus::Failed
    };
    session.info.message = (session.info.status == SessionStatus::Failed)
        .then(|| format!("The command exited with code {code}."));
    session.mark_finished();
    let _ = fs::remove_file(marker.with_extension("pid"));
    let _ = fs::remove_file(&marker);
    session.marker = None;
}

fn update_child(session: &mut Session) {
    if let (Some(started), Some(child)) = (session.stopping_at, session.child.as_ref()) {
        if started.elapsed() < STOP_GRACE {
            return;
        }
        #[cfg(unix)]
        if let Err(error) = session_runner::signal_group(child, true) {
            session.info.message = Some(format!("Could not stop the process group: {error}"));
            return;
        }
        #[cfg(windows)]
        let _ = child;
    }
    let Some(child) = session.child.as_mut() else {
        return;
    };
    match child.try_wait() {
        Ok(Some(exit)) => {
            session.info.exit_code = exit.code();
            session.info.output = session.output_log.finish();
            session.info.status = session_output::completion(
                &exit,
                session.info.status == SessionStatus::Stopping,
                &session.info.output,
            );
            if session.info.terminal && session.info.status != SessionStatus::Stopped {
                session.fail("The terminal closed before the command reported its result.");
            } else if session.info.status == SessionStatus::Failed {
                session.info.message = Some(match exit.code() {
                    Some(code) => format!("The program exited with code {code}."),
                    None => "The program ended without an exit code.".into(),
                });
            } else {
                session.info.message = None;
            }
            session.mark_finished();
        }
        Ok(None) => {}
        Err(error) => {
            session.fail(error.to_string());
            session.mark_finished();
        }
    }
}

pub(crate) fn send_input(sessions: &Sessions, id: &str, line: Option<&str>) -> Result<(), String> {
    let mut items = sessions.0.lock().map_err(|error| error.to_string())?;
    let session = items
        .iter_mut()
        .find(|item| item.info.id == id)
        .ok_or("Session not found")?;
    let input = session
        .input
        .as_ref()
        .filter(|_| session.info.status == SessionStatus::Running)
        .ok_or("This program isn't accepting input.")?;
    let Some(line) = line else {
        session.input = None;
        session.info.accepts_input = false;
        return Ok(());
    };
    let ending = if cfg!(windows) { "\r\n" } else { "\n" };
    session.output_log.echo(line);
    input
        .send(format!("{line}{ending}"))
        .map_err(|_| "The program closed its input.".into())
}

pub(crate) fn stop_session_by_id(sessions: &Sessions, id: &str) -> Result<SessionInfo, String> {
    let mut items = sessions.0.lock().map_err(|error| error.to_string())?;
    let session = items
        .iter_mut()
        .find(|item| item.info.id == id)
        .ok_or("Session not found")?;
    update_session(session);
    if !matches!(
        session.info.status,
        SessionStatus::Running | SessionStatus::Building
    ) {
        return Ok(session.info.clone());
    }
    if !session.info.can_stop {
        return Err("Stop is not available for this terminal on this platform".into());
    }
    session.cancel_browser.store(true, Ordering::Relaxed);
    if let Some(runner) = session.runner.as_ref() {
        fs::write(runner.join("stop"), b"stop").map_err(|error| error.to_string())?;
        session.info.status = SessionStatus::Stopping;
        return Ok(session.info.clone());
    }
    let child = session
        .child
        .as_mut()
        .ok_or("This session cannot be stopped from CodePad")?;
    #[cfg(unix)]
    {
        session_runner::signal_group(child, false)?;
        session.info.status = SessionStatus::Stopping;
        session.stopping_at = Some(Instant::now());
        Ok(session.info.clone())
    }
    #[cfg(windows)]
    {
        if session.marker.is_some() {
            crate::windows_console::stop_terminal(child.id())?;
        } else {
            crate::platform::stop_process_tree(child.id())?;
        }
        session.remove_environment_file();
        let mut child = session.child.take().expect("child checked above");
        if let Some(marker) = session.marker.take() {
            let _ = fs::remove_file(marker.with_extension("pid"));
            let _ = fs::remove_file(marker.with_extension("stderr"));
            let _ = fs::remove_file(marker);
        }
        session.info.message = session
            .pending_build
            .take()
            .map(|_| "Build stopped. The application was not launched.".into());
        session.info.status = SessionStatus::Stopped;
        session.info.can_stop = false;
        let output_log = session.output_log.clone();
        drop(items);
        let _ = child.wait();
        let output = output_log.finish();
        let mut items = sessions.0.lock().map_err(|error| error.to_string())?;
        let session = items
            .iter_mut()
            .find(|item| item.info.id == id)
            .ok_or("Session not found")?;
        session.info.output = output;
        session.info.has_log = session.output_log.has_file();
        Ok(session.info.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command_line::quote;
    use crate::session_monitor;
    use crate::test_support::{TempDir, pipeline_fixture};

    fn await_session(sessions: &Sessions) -> SessionInfo {
        let deadline = Instant::now() + Duration::from_secs(12);
        loop {
            let mut items = sessions.0.lock().unwrap();
            update_session(&mut items[0]);
            if !items[0].info.status.is_active() {
                return items[0].info.clone();
            }
            assert!(Instant::now() < deadline, "Session did not finish");
            drop(items);
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn test_info(terminal: bool, can_stop: bool) -> SessionInfo {
        SessionInfo {
            launch: None,
            started_at: session_runner::now(),
            finished_at: None,
            profile_id: String::new(),
            id: "test".into(),
            project_id: "test".into(),
            project_name: "Test".into(),
            profile_name: "Run".into(),
            terminal,
            can_stop,
            status: SessionStatus::Running,
            exit_code: None,
            message: None,
            output: String::new(),
            url: None,
            has_log: false,
            accepts_input: false,
        }
    }

    #[test]
    fn a_session_links_to_the_site_its_program_names() {
        let mut session = Session::new(test_info(false, true));
        let print = |session: &mut Session, output: &str| {
            session.info.output = output.into();
            session.find_site();
            session.info.url.clone().unwrap_or_default()
        };
        assert_eq!(print(&mut session, "Starting\n"), "");
        let api = "API http://localhost:4000/\n";
        assert_eq!(print(&mut session, api), "http://localhost:4000/");
        let site = format!("{api}Local: http://localhost:5174/\n");
        assert_eq!(print(&mut session, &site), "http://localhost:5174/");
        assert_eq!(
            print(&mut session, "Local: http://localhost:9/\n"),
            "http://localhost:5174/"
        );

        let mut session = Session::new(test_info(false, true));
        session.browser_url = "http://localhost:5173/admin".into();
        session.info.url = Some(session.browser_url.clone());
        assert_eq!(print(&mut session, api), "http://localhost:5173/admin");
        assert_eq!(print(&mut session, &site), "http://localhost:5174/admin");
    }

    #[test]
    fn a_running_program_links_to_the_port_it_took_instead_of_a_busy_one() {
        let other = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let busy = other.local_addr().unwrap().port();
        let fixture = TempDir::new();
        let wait = if cfg!(windows) {
            "ping -n 30 127.0.0.1 >nul"
        } else {
            "sleep 30"
        };
        let script = format!("echo Local: http://localhost:6123/&& {wait}");
        let (project, mut profile) = pipeline_fixture(fixture.path(), "echo build", &script);
        profile.build_command.clear();
        profile.browser_url = format!("http://127.0.0.1:{busy}/admin");
        let (mut session, started) = spawn_session(
            &project,
            &profile,
            None,
            "test".into(),
            OutputLog::default(),
        );
        started.unwrap();
        assert_eq!(session.info.url, None);
        let deadline = Instant::now() + Duration::from_secs(10);
        while session.info.url.is_none() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(40));
            update_session(&mut session);
        }
        let url = session.info.url.clone();
        let sessions = Sessions(Mutex::new(vec![session]), None);
        let id = sessions.0.lock().unwrap()[0].info.id.clone();
        stop_session_by_id(&sessions, &id).unwrap();
        assert_eq!(url.as_deref(), Some("http://localhost:6123/admin"));
    }

    #[test]
    fn build_failure_never_runs_existing_application() {
        let fixture = TempDir::new();
        let (project, profile) = pipeline_fixture(
            fixture.path(),
            "echo build-diagnostic && exit 7",
            "echo launched > should-not-exist",
        );
        let sessions = Sessions::default();
        let started = start_session(&project, &profile, &sessions, None).unwrap();
        assert_eq!(started.status, "building");
        let result = await_session(&sessions);
        assert_eq!(result.status, "failed");
        assert_eq!(result.exit_code, Some(7));
        assert!(result.output.contains("build-diagnostic"));
        assert!(result.message.unwrap().contains("Build failed"));
        assert!(!fixture.path().join("should-not-exist").exists());
    }

    #[test]
    fn builds_a_real_compiled_program_before_its_executable_exists() {
        let fixture = TempDir::new();
        let source = fixture.path().join("demo.rs");
        let executable = fixture
            .path()
            .join(if cfg!(windows) { "demo.exe" } else { "demo" });
        fs::write(&source, r#"fn main() { std::fs::write("compiled-result", std::env::var("CODEPAD_TEST_VALUE").unwrap()).unwrap(); }"#).unwrap();
        let (mut project, mut profile) = pipeline_fixture(fixture.path(), "", "");
        profile.build_command = quote(&std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into()));
        profile.build_args = format!(
            "{} -o {}",
            quote(&source.to_string_lossy()),
            quote(&executable.to_string_lossy())
        );
        profile.command = quote(&executable.to_string_lossy());
        profile.args.clear();
        project.profiles = vec![profile.clone()];
        assert!(!executable.exists());
        let sessions = Sessions::default();
        assert_eq!(
            start_session(&project, &profile, &sessions, None)
                .unwrap()
                .status,
            "building"
        );
        assert_eq!(await_session(&sessions).status, "finished");
        assert_eq!(
            fs::read_to_string(fixture.path().join("compiled-result")).unwrap(),
            "value with spaces"
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_terminal_tracks_the_shell_for_stop() {
        use crate::terminal_preferences::TerminalPreference;
        if crate::external_tools::resolve("wt").is_none() {
            return;
        }
        let fixture = TempDir::new();
        let (project, mut profile) =
            pipeline_fixture(fixture.path(), "", "ping -n 30 127.0.0.1 > NUL");
        profile.build_command.clear();
        profile.terminal = true;
        profile.terminal_preference = Some(TerminalPreference {
            kind: "windows-terminal".into(),
            ..Default::default()
        });
        let sessions = Sessions::default();
        let started = start_session(&project, &profile, &sessions, None).unwrap();
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let mut items = sessions.0.lock().unwrap();
            update_session(&mut items[0]);
            if items[0].info.can_stop {
                break;
            }
            assert!(Instant::now() < deadline, "Shell did not become trackable");
            drop(items);
            thread::sleep(Duration::from_millis(30));
        }
        assert_eq!(
            stop_session_by_id(&sessions, &started.id).unwrap().status,
            "stopped"
        );
    }

    #[test]
    fn successful_build_launches_once_with_environment_and_same_session_id() {
        let fixture = TempDir::new();
        let build = if cfg!(windows) {
            "echo %CODEPAD_TEST_VALUE% > build-value"
        } else {
            "printf '%s' \"$CODEPAD_TEST_VALUE\" > build-value"
        };
        let launch = if cfg!(windows) {
            "echo %CODEPAD_TEST_VALUE% > launch-value"
        } else {
            "printf '%s' \"$CODEPAD_TEST_VALUE\" > launch-value"
        };
        let (project, profile) = pipeline_fixture(fixture.path(), build, launch);
        let sessions = Sessions::default();
        let started = start_session(&project, &profile, &sessions, None).unwrap();
        let result = await_session(&sessions);
        assert_eq!(result.id, started.id);
        assert_eq!(result.status, "finished");
        let details = result.launch.unwrap();
        assert!(details.build.is_some());
        assert!(!details.building);
        assert!(details.executable.is_some());
        for path in ["build-value", "launch-value"] {
            assert_eq!(
                fs::read_to_string(fixture.path().join(path))
                    .unwrap()
                    .trim(),
                "value with spaces"
            );
        }
        assert_eq!(sessions.0.lock().unwrap().len(), 1);
    }

    #[test]
    fn stopping_a_build_cancels_the_launch() {
        let fixture = TempDir::new();
        let build = if cfg!(windows) {
            "ping -n 30 127.0.0.1 > NUL"
        } else {
            "sleep 30"
        };
        let (project, profile) =
            pipeline_fixture(fixture.path(), build, "echo launched > should-not-exist");
        let sessions = Sessions::default();
        let started = start_session(&project, &profile, &sessions, None).unwrap();
        stop_session_by_id(&sessions, &started.id).unwrap();
        assert_eq!(await_session(&sessions).status, "stopped");
        assert!(!fixture.path().join("should-not-exist").exists());
    }

    #[test]
    fn shared_session_launcher_accepts_preparsed_tool_arguments() {
        let project = Project {
            id: "tool-test".into(),
            name: "Tool test".into(),
            path: std::env::temp_dir().to_string_lossy().into(),
            ..Default::default()
        };
        let profile = LaunchProfile {
            id: "custom-test".into(),
            name: "Open with test tool".into(),
            command: "codepad-command-that-does-not-exist".into(),
            ..Default::default()
        };
        let sessions = Sessions::default();
        let invocation = if cfg!(windows) {
            (
                "cmd.exe".into(),
                vec![
                    "/C".into(),
                    "echo standard-output & echo diagnostic-error 1>&2 & exit 7".into(),
                ],
            )
        } else {
            (
                "sh".into(),
                vec![
                    "-c".into(),
                    "echo standard-output; echo diagnostic-error >&2; exit 7".into(),
                ],
            )
        };
        start_session(&project, &profile, &sessions, Some(invocation)).unwrap();
        let started = Instant::now();
        loop {
            let mut items = sessions.0.lock().unwrap();
            update_session(&mut items[0]);
            if items[0].info.status != SessionStatus::Running {
                assert_eq!(items[0].info.status, "failed");
                assert_eq!(items[0].info.exit_code, Some(7));
                assert!(items[0].info.output.contains("standard-output"));
                assert!(items[0].info.output.contains("diagnostic-error"));
                break;
            }
            assert!(started.elapsed() < Duration::from_secs(5));
            drop(items);
            thread::sleep(Duration::from_millis(20));
        }
        assert!(start_session(&project, &profile, &sessions, None).is_err());
        let items = sessions.0.lock().unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[1].info.status, "failed");
        assert!(items[1].info.message.is_some());
    }

    #[test]
    fn memory_keeps_active_and_recent_finished_sessions() {
        let fixture = TempDir::new();
        let (project, mut profile) = pipeline_fixture(fixture.path(), "", "exit 0");
        profile.build_command.clear();
        let sessions = Sessions::default();
        for _ in 0..25 {
            start_session(&project, &profile, &sessions, None).unwrap();
        }
        let mut items = sessions.0.lock().unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while items.iter().any(|s| s.info.status.is_active()) {
            assert!(Instant::now() < deadline, "sessions did not finish");
            for session in items.iter_mut() {
                session_monitor::refresh(session);
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(items.iter().all(|s| s.info.finished_at.is_some()));
        items[0].info.status = SessionStatus::Running;
        let newest = items.last().unwrap().info.id.clone();
        session_monitor::prune_finished(&mut items);
        assert_eq!(items.len(), 21);
        assert_eq!(items[0].info.status, SessionStatus::Running);
        assert_eq!(items.last().unwrap().info.id, newest);
    }

    #[test]
    fn terminal_marker_reports_command_exit() {
        let fixture = TempDir::new();
        let marker = fixture.path().join("marker");
        fs::write(&marker, "7").unwrap();
        fs::write(environment_file(&marker), "KEY\0value\0").unwrap();
        let mut session = Session::new(test_info(true, false));
        session.marker = Some(marker.clone());
        update_session(&mut session);
        assert_eq!(session.info.status, "failed");
        assert_eq!(session.info.exit_code, Some(7));
        assert_eq!(
            session.info.message.as_deref(),
            Some("The command exited with code 7.")
        );
        assert!(!marker.exists());
        assert!(!environment_file(&marker).exists());
        for (code, output, expected) in [
            (130, "", "stopped"),
            (-1073741510, "", "stopped"),
            (1, "Traceback…\nKeyboardInterrupt\n", "stopped"),
            (7, "fatal error <script>", "failed"),
        ] {
            session.info.status = SessionStatus::Running;
            session.marker = Some(marker.clone());
            let result = session_runner::TerminalResult {
                code,
                output: output.into(),
            };
            fs::write(&marker, serde_json::to_vec(&result).unwrap()).unwrap();
            update_session(&mut session);
            assert_eq!(session.info.status, expected);
            assert_eq!(session.info.output, output);
            if expected == "stopped" {
                assert!(session.info.message.is_none());
            }
        }
    }

    #[test]
    fn monitor_rejects_a_stale_terminal_heartbeat() {
        let fixture = TempDir::new();
        let folder = fixture.path().join("runner");
        fs::create_dir(&folder).unwrap();
        let report = session_runner::Report {
            status: SessionStatus::Running,
            exit_code: None,
            message: None,
            output: String::new(),
            updated_at: 0,
        };
        fs::write(
            folder.join("report.json"),
            serde_json::to_vec(&report).unwrap(),
        )
        .unwrap();
        let mut session = Session::new(test_info(true, true));
        session.runner = Some(folder.clone());
        session.heartbeat = Some((0, Instant::now() - Duration::from_secs(10)));
        update_session(&mut session);
        assert_eq!(session.info.status, "failed");
        assert!(!session.info.can_stop);
        assert!(session.info.message.as_ref().unwrap().contains("terminal"));
        assert!(folder.exists());
    }
}
