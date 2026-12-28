use crate::session_status::SessionStatus;
use crate::sessions::{Session, SessionInfo, update_session};
use crate::{session_log, session_runner};
use std::path::PathBuf;
use std::sync::{Mutex, Weak};
use std::time::{Duration, Instant};

const HISTORY_FILE: &str = "history.json";
const TICK: Duration = Duration::from_millis(500);
const OUTPUT_SAVE_INTERVAL: Duration = Duration::from_secs(15);
const OUTPUT_EVENT_INTERVAL: Duration = Duration::from_secs(1);
const FINISHED_IN_MEMORY: usize = 20;

#[derive(Default)]
pub(crate) struct History(Mutex<Option<Vec<SessionInfo>>>);

fn history_file(app: &crate::Core) -> PathBuf {
    crate::config_file(app, HISTORY_FILE)
}

pub(crate) fn refresh(session: &mut Session) {
    update_session(session);
    if !session.info.terminal {
        session.info.has_log = session.output_log.has_file();
    }
    stamp_finished(&mut session.info);
}

fn stamp_finished(info: &mut SessionInfo) -> bool {
    if !info.status.is_active() && info.finished_at.is_none() {
        info.finished_at = Some(session_runner::now());
        return true;
    }
    false
}

pub(crate) fn live(app: &crate::Core) -> Result<Vec<SessionInfo>, String> {
    let sessions = &app.sessions;
    let items = sessions.0.lock().map_err(|e| e.to_string())?;
    Ok(items.iter().map(|s| s.info.clone()).collect())
}

fn with_history<T>(
    app: &crate::Core,
    live: &[SessionInfo],
    work: impl FnOnce(&mut Vec<SessionInfo>) -> Result<T, String>,
) -> Result<T, String> {
    let state = &app.history;
    let mut cache = state
        .0
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if cache.is_none() {
        let saved: Vec<SessionInfo> = crate::storage::read_json(&history_file(app))?;
        if let Some(folder) = app.sessions.log_folder() {
            let keep = saved.iter().chain(live).map(|s| s.id.as_str()).collect();
            session_log::remove_except(folder, &keep);
        }
        *cache = Some(
            saved
                .into_iter()
                .map(|s| {
                    if live.iter().any(|l| l.id == s.id) {
                        s
                    } else {
                        restored(s)
                    }
                })
                .collect(),
        );
    }
    work(cache.as_mut().expect("history loaded"))
}

pub(crate) fn persist(app: &crate::Core) -> Result<(), String> {
    let live = live(app)?;
    with_history(app, &live, |saved| {
        let merged = merge_history(saved.clone(), &live);
        if merged != *saved {
            crate::storage::write_json(&history_file(app), &merged)?;
            if let Some(folder) = app.sessions.log_folder() {
                for old in saved.iter() {
                    if !merged.iter().any(|kept| kept.id == old.id) {
                        session_log::remove(folder, &old.id);
                    }
                }
            }
            *saved = merged;
        }
        Ok(())
    })
}

pub(crate) fn view(app: &crate::Core) -> Result<Vec<SessionInfo>, String> {
    let live = live(app)?;
    with_history(app, &live, |saved| {
        let merged = merge_history(saved.clone(), &live);
        Ok(merged
            .into_iter()
            .map(|record| {
                live.iter()
                    .find(|s| s.id == record.id)
                    .cloned()
                    .unwrap_or(record)
            })
            .collect())
    })
}

pub(crate) fn clear(app: &crate::Core) -> Result<(), String> {
    let sessions = &app.sessions;
    let mut items = sessions.0.lock().map_err(|e| e.to_string())?;
    items.retain(|s| s.info.status.is_active());
    let live: Vec<_> = items.iter().map(|s| s.info.clone()).collect();
    let state = &app.history;
    let mut cache = state
        .0
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let records = merge_history(Vec::new(), &live);
    let path = history_file(app);
    crate::storage::write_json(&path, &records)?;
    *cache = Some(records);
    if let Some(folder) = sessions.log_folder() {
        let keep = live.iter().map(|s| s.id.as_str()).collect();
        session_log::remove_except(folder, &keep);
    }
    let backup = crate::storage::backup_path(&path);
    if backup.exists() {
        std::fs::remove_file(backup).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub(crate) fn session_changed(app: &crate::Core) {
    let _ = persist(app);
    notify(app);
}

pub(crate) fn notify(app: &crate::Core) {
    (app.on_sessions_changed)();
}

pub(crate) fn start(app: Weak<crate::Core>) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("codepad-sessions".into())
        .spawn(move || run(app))?;
    Ok(())
}

fn run(core: Weak<crate::Core>) {
    let mut last_save = Instant::now();
    let mut last_event = Instant::now();
    let mut output_unsaved = false;
    let mut event_pending = false;
    loop {
        std::thread::sleep(TICK);
        let Some(app) = core.upgrade() else {
            break;
        };
        let Ok((status_changed, output_changed)) = tick(&app) else {
            continue;
        };
        output_unsaved |= output_changed;
        if status_changed || (output_unsaved && last_save.elapsed() >= OUTPUT_SAVE_INTERVAL) {
            if persist(&app).is_ok() {
                output_unsaved = false;
                prune(&app);
            }
            last_save = Instant::now();
        }
        event_pending |= output_changed;
        if status_changed || (event_pending && last_event.elapsed() >= OUTPUT_EVENT_INTERVAL) {
            notify(&app);
            last_event = Instant::now();
            event_pending = false;
        }
    }
}

fn tick(app: &crate::Core) -> Result<(bool, bool), String> {
    let sessions = &app.sessions;
    let mut items = sessions.0.lock().map_err(|e| e.to_string())?;
    let mut status_changed = false;
    let mut output_changed = false;
    for session in items.iter_mut() {
        if !session.info.status.is_active() {
            status_changed |= stamp_finished(&mut session.info);
            continue;
        }
        let before = session.info.clone();
        refresh(session);
        if session.info != before {
            let mut same_except_output = session.info.clone();
            same_except_output.output = before.output.clone();
            if same_except_output == before {
                output_changed = true;
            } else {
                status_changed = true;
            }
        }
    }
    Ok((status_changed, output_changed))
}

fn prune(app: &crate::Core) {
    let sessions = &app.sessions;
    if let Ok(mut items) = sessions.0.lock() {
        prune_finished(&mut items);
    };
}

pub(crate) fn prune_finished(items: &mut Vec<Session>) {
    let finished = items.iter().filter(|s| !s.info.status.is_active()).count();
    let mut to_drop = finished.saturating_sub(FINISHED_IN_MEMORY);
    items.retain(|s| {
        if to_drop > 0 && !s.info.status.is_active() {
            to_drop -= 1;
            false
        } else {
            true
        }
    });
}

const SAVED_OUTPUT_CHARS: usize = 8192;
const SAVED_FINISHED: usize = 100;

pub(crate) fn merge_history(mut saved: Vec<SessionInfo>, live: &[SessionInfo]) -> Vec<SessionInfo> {
    for session in live {
        let mut record = session.clone();
        let skip = record
            .output
            .chars()
            .count()
            .saturating_sub(SAVED_OUTPUT_CHARS);
        record.output = record.output.chars().skip(skip).collect();
        if let Some(existing) = saved.iter_mut().find(|s| s.id == record.id) {
            *existing = record;
        } else {
            saved.push(record);
        }
    }
    saved.sort_by(|a, b| {
        b.started_at
            .cmp(&a.started_at)
            .then_with(|| b.id.cmp(&a.id))
    });
    let mut completed = 0;
    saved.retain(|s| {
        if s.status.is_active() {
            true
        } else {
            completed += 1;
            completed <= SAVED_FINISHED
        }
    });
    saved
}

pub(crate) fn restored(mut info: SessionInfo) -> SessionInfo {
    info.can_stop = false;
    if info.status.is_active() {
        info.status = SessionStatus::Untracked;
        info.message =
            Some("CodePad closed while this was running. It may still be running.".into());
    }
    info
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{read_json, write_json};
    use crate::test_support::{TempDir, pipeline_fixture};
    use std::fs;

    fn wait_for(app: &crate::Core, id: &str) -> SessionInfo {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let found = view(app).unwrap().into_iter().find(|s| s.id == id);
            if let Some(info) = found.filter(|s| !s.status.is_active()) {
                return info;
            }
            assert!(Instant::now() < deadline, "the session never ended");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    fn a_run_logs_its_build_and_program_with_env_file_variables() {
        let folder = TempDir::new();
        let config = folder.path().join("config");
        let core = crate::Core::new(config.clone(), || {}).unwrap();
        let show = if cfg!(windows) {
            "echo program %FROM_FILE% %CODEPAD_TEST_VALUE%"
        } else {
            "echo program $FROM_FILE $CODEPAD_TEST_VALUE"
        };
        let build = if cfg!(windows) {
            "echo build %FROM_FILE%"
        } else {
            "echo build $FROM_FILE"
        };
        let (mut project, _) = pipeline_fixture(folder.path(), build, show);
        project.profiles[0].env_file = " .env ".into();
        crate::commands::save_project(&core, project).unwrap();
        let launch = || crate::commands::launch_project(&core, "pipeline".into(), None);

        let missing = launch().err().unwrap();
        assert!(missing.contains("environment file"), "{missing}");
        fs::write(
            folder.path().join(".env"),
            "FROM_FILE=secret-token\nCODEPAD_TEST_VALUE=file",
        )
        .unwrap();
        let first = launch().unwrap();
        assert_eq!(first.launch.as_ref().unwrap().environment_count, 2);
        let info = wait_for(&core, &first.id);
        assert_eq!(info.status, "finished", "{:?}", info.message);
        assert!(info.has_log);
        let log = session_log::log_file(&config.join("logs"), &first.id);
        let text = fs::read_to_string(&log).unwrap();
        assert!(text.contains("build secret-token"), "{text}");
        assert!(
            text.contains("program secret-token value with spaces"),
            "the profile's own variable wins: {text}"
        );
        let library = fs::read_to_string(config.join("projects.json")).unwrap();
        assert!(!library.contains("secret-token"));

        let orphan = session_log::log_file(&config.join("logs"), "orphan");
        fs::write(&orphan, "x").unwrap();
        drop(core);
        let core = crate::Core::new(config, || {}).unwrap();
        view(&core).unwrap();
        assert!(log.exists() && !orphan.exists());
        clear(&core).unwrap();
        assert!(!log.exists());
    }

    #[test]
    fn history_survives_restart_and_bounds_saved_output() {
        let folder = TempDir::new();
        let path = folder.path().join(HISTORY_FILE);
        let mut info: SessionInfo = serde_json::from_value(serde_json::json!({"id":"run", "projectId":"p", "projectName":"Project", "profileName":"Run", "terminal":false,"canStop":false,"status":"failed","exitCode":7,"message":"Build failed","output":"é".repeat(10000),"startedAt":123,"finishedAt":124})).unwrap();
        let saved = merge_history(vec![], &[info.clone()]);
        write_json(&path, &saved).unwrap();
        let loaded: Vec<SessionInfo> = read_json(&path).unwrap();
        assert_eq!(loaded[0].exit_code, Some(7));
        assert_eq!(loaded[0].output.chars().count(), SAVED_OUTPUT_CHARS);
        assert_eq!(loaded[0].started_at, 123);
        assert_eq!(loaded[0].finished_at, Some(124));
        info.status = SessionStatus::Running;
        info.can_stop = true;
        assert_eq!(restored(info).status, "untracked");
    }
}
