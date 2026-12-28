use codepad_core::{SessionInfo, SessionStatus};

const MAX_SEPARATE: usize = 3;
const BODY_CHARS: usize = 180;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alert {
    pub title: String,
    pub body: String,
}

pub fn newly_failed<'a>(
    previous: &[SessionInfo],
    current: &'a [SessionInfo],
) -> Vec<&'a SessionInfo> {
    ended(previous, current, SessionStatus::Failed).collect()
}

const LONG_RUN: u64 = 10;

pub fn newly_finished<'a>(
    previous: &[SessionInfo],
    current: &'a [SessionInfo],
) -> Vec<&'a SessionInfo> {
    ended(previous, current, SessionStatus::Finished)
        .filter(|session| {
            session
                .finished_at
                .is_some_and(|end| end.saturating_sub(session.started_at) >= LONG_RUN)
        })
        .collect()
}

fn ended<'a>(
    previous: &[SessionInfo],
    current: &'a [SessionInfo],
    status: SessionStatus,
) -> impl Iterator<Item = &'a SessionInfo> {
    current
        .iter()
        .filter(move |session| session.status == status)
        .filter(|session| {
            previous
                .iter()
                .any(|before| before.id == session.id && before.status.is_active())
        })
}

pub fn finished_alerts(finished: &[&SessionInfo]) -> Vec<Alert> {
    if finished.len() > MAX_SEPARATE {
        let names: Vec<_> = finished.iter().map(|s| name(s)).collect();
        return vec![Alert {
            title: format!("{} sessions finished", finished.len()),
            body: clip(&names.join(", ")),
        }];
    }
    finished
        .iter()
        .map(|session| {
            let seconds = session
                .finished_at
                .unwrap_or_default()
                .saturating_sub(session.started_at);
            Alert {
                title: format!("{} finished", name(session)),
                body: match seconds / 60 {
                    0 => format!("It took {seconds} seconds."),
                    1 => "It took about a minute.".into(),
                    minutes => format!("It took about {minutes} minutes."),
                },
            }
        })
        .collect()
}

pub fn alerts(failed: &[&SessionInfo]) -> Vec<Alert> {
    if failed.len() > MAX_SEPARATE {
        let names: Vec<_> = failed.iter().map(|s| name(s)).collect();
        return vec![Alert {
            title: format!("{} sessions failed", failed.len()),
            body: clip(&names.join(", ")),
        }];
    }
    failed
        .iter()
        .map(|session| Alert {
            title: format!("{} failed", name(session)),
            body: summary(session),
        })
        .collect()
}

fn name(session: &SessionInfo) -> String {
    format!("{} · {}", session.project_name, session.profile_name)
}

fn summary(session: &SessionInfo) -> String {
    let line = session
        .message
        .as_deref()
        .and_then(|message| message.lines().map(str::trim).find(|line| !line.is_empty()));
    match (line, session.exit_code) {
        (Some(line), _) => clip(line),
        (None, Some(code)) => format!("Exited with code {code}."),
        (None, None) => "Open Activity in CodePad for details.".into(),
    }
}

fn clip(text: &str) -> String {
    if text.chars().count() <= BODY_CHARS {
        return text.to_owned();
    }
    let mut clipped: String = text.chars().take(BODY_CHARS - 1).collect();
    clipped.push('…');
    clipped
}

#[cfg_attr(test, allow(dead_code))]
pub fn show(alert: &Alert) -> Result<(), String> {
    let mut notification = notify_rust::Notification::new();
    notification
        .appname("CodePad")
        .summary(&alert.title)
        .body(&alert.body);
    #[cfg(windows)]
    {
        windows::register();
        notification.app_id(windows::APP_ID);
    }
    notification
        .show()
        .map(drop)
        .map_err(|error| error.to_string())
}

#[cfg(windows)]
#[cfg_attr(test, allow(dead_code))]
mod windows {
    use std::path::PathBuf;
    use std::sync::Once;

    pub const APP_ID: &str = "CodePad.Launcher";
    const ICON: &[u8] = include_bytes!("../../../assets/icon.png");

    pub fn register() {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            let subkey = format!(r"Software\Classes\AppUserModelId\{APP_ID}");
            let Ok(key) = windows_registry::CURRENT_USER.create(subkey) else {
                return;
            };
            let _ = key.set_string("DisplayName", "CodePad");
            if let Some(icon) = icon_file() {
                let _ = key.set_string("IconUri", icon.to_string_lossy());
            }
        });
    }

    fn icon_file() -> Option<PathBuf> {
        let path = dirs::data_local_dir()?
            .join(crate::APP_FOLDER)
            .join("notification-icon.png");
        if std::fs::read(&path).ok().as_deref() != Some(ICON) {
            std::fs::create_dir_all(path.parent()?).ok()?;
            std::fs::write(&path, ICON).ok()?;
        }
        Some(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(id: &str, status: &str, message: Option<&str>, exit: Option<i32>) -> SessionInfo {
        serde_json::from_value(serde_json::json!({
            "id": id, "projectId": "p", "projectName": "Atlas", "profileName": "Dev",
            "terminal": false, "canStop": false, "status": status,
            "exitCode": exit, "message": message, "output": ""
        }))
        .unwrap()
    }

    #[test]
    fn only_sessions_that_were_active_and_then_failed_count() {
        let previous = [
            session("running", "running", None, None),
            session("building", "building", None, None),
            session("stopped", "running", None, None),
            session("old", "failed", None, Some(1)),
        ];
        let current = [
            session("running", "failed", Some("Exited"), Some(1)),
            session("building", "failed", Some("Build failed"), Some(2)),
            session("stopped", "stopped", None, None),
            session("old", "failed", None, Some(1)),
            session("new", "failed", Some("Could not start"), None),
        ];
        let ids: Vec<_> = newly_failed(&previous, &current)
            .iter()
            .map(|s| s.id.as_str())
            .collect();
        assert_eq!(ids, ["running", "building"]);
        assert!(newly_failed(&[], &current).is_empty());
    }

    #[test]
    fn only_longer_runs_that_succeed_are_announced_as_finished() {
        let run = |id: &str, status: &str, seconds: u64| {
            let mut run = session(id, status, None, Some(0));
            run.started_at = 100;
            run.finished_at = Some(100 + seconds);
            run
        };
        let previous = ["short", "long", "failed"].map(|id| session(id, "running", None, None));
        let current = [
            run("short", "finished", 9),
            run("long", "finished", 200),
            run("failed", "failed", 200),
            run("old", "finished", 200),
        ];
        let finished = newly_finished(&previous, &current);
        assert_eq!(finished.len(), 1);
        let alert = &finished_alerts(&finished)[0];
        assert_eq!(alert.title, "Atlas · Dev finished");
        assert_eq!(alert.body, "It took about 3 minutes.");
    }

    #[test]
    fn alerts_use_the_first_message_line_or_exit_code() {
        let a = session("a", "failed", Some("\nBuild failed\nsecond line"), Some(1));
        let b = session("b", "failed", None, Some(3));
        let c = session("c", "failed", None, None);
        let alerts = alerts(&[&a, &b, &c]);
        assert_eq!(alerts[0].title, "Atlas · Dev failed");
        assert_eq!(alerts[0].body, "Build failed");
        assert_eq!(alerts[1].body, "Exited with code 3.");
        assert_eq!(alerts[2].body, "Open Activity in CodePad for details.");
    }

    #[test]
    fn many_failures_become_one_summary_and_long_text_is_clipped() {
        let all: Vec<_> = (0..5)
            .map(|i| session(&i.to_string(), "failed", None, Some(1)))
            .collect();
        let refs: Vec<_> = all.iter().collect();
        let summary = alerts(&refs);
        assert_eq!(summary.len(), 1);
        assert_eq!(summary[0].title, "5 sessions failed");
        assert!(summary[0].body.starts_with("Atlas · Dev, Atlas · Dev"));
        let long = session("x", "failed", Some(&"e".repeat(500)), None);
        let body = &alerts(&[&long])[0].body;
        assert_eq!(body.chars().count(), BODY_CHARS);
        assert!(body.ends_with('…'));
    }
}
