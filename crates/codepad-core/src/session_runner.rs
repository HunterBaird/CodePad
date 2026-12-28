use crate::session_status::SessionStatus;
use serde::{Deserialize, Serialize};
use std::fs;
#[cfg(unix)]
use std::io::IsTerminal;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

static INTERRUPTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

struct OwnedChild {
    child: Child,
    completed: bool,
}
impl std::ops::Deref for OwnedChild {
    type Target = Child;
    fn deref(&self) -> &Child {
        &self.child
    }
}
impl std::ops::DerefMut for OwnedChild {
    fn deref_mut(&mut self) -> &mut Child {
        &mut self.child
    }
}
impl Drop for OwnedChild {
    fn drop(&mut self) {
        if !self.completed {
            #[cfg(unix)]
            let _ = signal_group(&self.child, true);
            #[cfg(not(unix))]
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

#[cfg(unix)]
extern "C" fn interrupted(_signal: i32) {
    INTERRUPTED.store(true, std::sync::atomic::Ordering::Relaxed);
}

#[derive(Serialize, Deserialize)]
pub(crate) struct RunSpec {
    pub executable: String,
    pub args: Vec<String>,
    pub folder: String,
    #[serde(default)]
    pub environment: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub capture_errors: bool,
    #[serde(default)]
    pub capture_output: bool,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Report {
    pub status: SessionStatus,
    pub exit_code: Option<i32>,
    pub message: Option<String>,
    pub updated_at: u64,
    #[serde(default)]
    pub output: String,
}

pub(crate) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[derive(Serialize, Deserialize)]
pub(crate) struct TerminalResult {
    pub code: i32,
    pub output: String,
}

fn report(
    folder: &Path,
    status: SessionStatus,
    exit_code: Option<i32>,
    message: Option<String>,
) -> Result<(), String> {
    report_output(folder, status, exit_code, message, String::new())
}

fn report_output(
    folder: &Path,
    status: SessionStatus,
    exit_code: Option<i32>,
    message: Option<String>,
    output: String,
) -> Result<(), String> {
    let bytes = serde_json::to_vec(&Report {
        status,
        exit_code,
        message,
        updated_at: now(),
        output,
    })
    .map_err(|error| error.to_string())?;
    fs::write(folder.join("report.json"), bytes).map_err(|error| error.to_string())
}

#[cfg(unix)]
pub(crate) fn isolate(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    command.process_group(0);
}

#[cfg(not(unix))]
pub(crate) fn isolate(_command: &mut Command) {}

#[cfg(unix)]
pub(crate) fn signal_group(child: &Child, force: bool) -> Result<(), String> {
    use rustix::process::{Pid, Signal, kill_process_group};
    let signal = if force { Signal::KILL } else { Signal::TERM };
    match kill_process_group(Pid::from_child(child), signal) {
        Ok(()) | Err(rustix::io::Errno::SRCH) => Ok(()),
        #[cfg(target_os = "macos")]
        Err(rustix::io::Errno::PERM) if has_exited(child) => Ok(()),
        Err(error) => Err(std::io::Error::from(error).to_string()),
    }
}

#[cfg(target_os = "macos")]
fn has_exited(child: &Child) -> bool {
    use rustix::process::{Pid, WaitId, WaitIdOptions, waitid};
    let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
    matches!(
        waitid(WaitId::Pid(Pid::from_child(child)), options),
        Ok(Some(_))
    )
}

pub(crate) fn run(folder: &Path) -> Result<(), String> {
    let spec: RunSpec = serde_json::from_slice(
        &fs::read(folder.join("run.json")).map_err(|error| error.to_string())?,
    )
    .map_err(|error| error.to_string())?;
    let mut command = Command::new(&spec.executable);
    command
        .args(&spec.args)
        .envs(&spec.environment)
        .current_dir(&spec.folder)
        .stdout(if spec.capture_output {
            Stdio::piped()
        } else {
            Stdio::inherit()
        })
        .stderr(if spec.capture_errors || spec.capture_output {
            Stdio::piped()
        } else {
            Stdio::inherit()
        });
    isolate(&mut command);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            report(
                folder,
                SessionStatus::Failed,
                None,
                Some(format!("Could not start {}: {error}", spec.executable)),
            )?;
            return Ok(());
        }
    };
    let output = crate::session_output::OutputLog::default();
    output.attach(&mut child, true);
    let mut child = OwnedChild {
        child,
        completed: false,
    };
    let mut stopped = false;
    let mut stop_at = None;
    #[cfg(unix)]
    {
        use rustix::process::{Pid, Signal, kill_process_group};
        unsafe { libc::signal(libc::SIGTTOU, libc::SIG_IGN) };
        let stdin = std::io::stdin();
        if stdin.is_terminal() {
            let group = Pid::from_child(&child);
            let _ = rustix::termios::tcsetpgrp(&stdin, group);
            let _ = kill_process_group(group, Signal::CONT);
        }
    }
    loop {
        if (folder.join("stop").exists() || INTERRUPTED.load(std::sync::atomic::Ordering::Relaxed))
            && !stopped
        {
            #[cfg(unix)]
            signal_group(&child, false)?;
            #[cfg(not(unix))]
            child.kill().map_err(|error| error.to_string())?;
            stopped = true;
            stop_at = Some(std::time::Instant::now());
        }
        if stop_at.is_some_and(|time| time.elapsed() >= Duration::from_secs(2)) {
            #[cfg(unix)]
            signal_group(&child, true)?;
            stop_at = None;
        }
        if stop_at.is_some() {
            report(folder, SessionStatus::Stopping, None, None)?;
            std::thread::sleep(Duration::from_millis(100));
            continue;
        }
        if let Some(exit) = child.try_wait().map_err(|error| error.to_string())? {
            child.completed = true;
            let captured = output.finish();
            let status = crate::session_output::completion(&exit, stopped, &captured);
            let message = if status == SessionStatus::Failed {
                Some(format!(
                    "The command exited unsuccessfully (code {:?}). Review its terminal output and check the profile arguments and project dependencies.",
                    exit.code()
                ))
            } else {
                None
            };
            report_output(folder, status, exit.code(), message, captured)?;
            break;
        }
        report(
            folder,
            if stopped {
                SessionStatus::Stopping
            } else {
                SessionStatus::Running
            },
            None,
            None,
        )?;
        std::thread::sleep(Duration::from_millis(200));
    }
    #[cfg(unix)]
    {
        let stdin = std::io::stdin();
        if stdin.is_terminal() {
            let _ = rustix::termios::tcsetpgrp(&stdin, rustix::process::getpgrp());
        }
    }
    println!("\nProcess finished. You can close this terminal.");
    Ok(())
}

pub fn run_from_args() -> bool {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(std::ffi::OsStr::new("--codepad-session")) {
        return false;
    }
    if let Some(folder) = args.next() {
        #[cfg(unix)]
        unsafe {
            for signal in [libc::SIGHUP, libc::SIGTERM, libc::SIGINT] {
                libc::signal(signal, interrupted as *const () as libc::sighandler_t);
            }
        }
        let folder = Path::new(&folder);
        if let Err(error) = run(folder) {
            let _ = report(folder, SessionStatus::Failed, None, Some(error.clone()));
            eprintln!("{error}");
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helper_reports_the_real_exit_code_and_spawn_errors() {
        let folder = std::env::temp_dir().join(format!("codepad-helper-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&folder).unwrap();
        let (executable, args) = if cfg!(windows) {
            ("cmd.exe", vec!["/C".into(), "exit 7".into()])
        } else {
            ("sh", vec!["-c".into(), "exit 7".into()])
        };
        for (executable, args, expected_code) in [
            (executable, args, Some(7)),
            ("codepad-not-a-command", vec![], None),
        ] {
            let spec = RunSpec {
                executable: executable.into(),
                args,
                folder: folder.to_string_lossy().into(),
                environment: Default::default(),
                capture_errors: false,
                capture_output: true,
            };
            fs::write(folder.join("run.json"), serde_json::to_vec(&spec).unwrap()).unwrap();
            run(&folder).unwrap();
            let result: Report =
                serde_json::from_slice(&fs::read(folder.join("report.json")).unwrap()).unwrap();
            assert_eq!(result.status, "failed");
            assert_eq!(result.exit_code, expected_code);
        }
        fs::remove_file(folder.join("run.json")).unwrap();
        fs::remove_file(folder.join("report.json")).unwrap();
        fs::remove_dir(folder).unwrap();
    }
}
