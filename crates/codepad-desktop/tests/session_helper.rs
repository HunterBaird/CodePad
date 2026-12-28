#![cfg(unix)]

use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

struct Session {
    root: PathBuf,
    helper: Child,
}

impl Session {
    fn start(executable: &str, args: &[&str]) -> Self {
        let root =
            std::env::temp_dir().join(format!("CodePad's helper 日本語 {}", uuid::Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        fs::write(
            root.join("run.json"),
            serde_json::to_vec(&json!({
                "executable": executable, "args": args, "folder": root,
                "capture_output": true,
            }))
            .unwrap(),
        )
        .unwrap();
        let helper = Command::new(env!("CARGO_BIN_EXE_codepad-desktop"))
            .arg("--codepad-session")
            .arg(&root)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("start the real CodePad helper");
        Self { root, helper }
    }

    fn report(&self) -> Option<Value> {
        fs::read(self.root.join("report.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
    }

    fn wait_for(&mut self, description: &str, predicate: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !predicate(self) {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {description}; last report: {:?}",
                self.report()
            );
            sleep(Duration::from_millis(20));
        }
    }

    fn finish(&mut self) -> Value {
        self.wait_for("a final report", |s| {
            s.report().is_some_and(|r| {
                matches!(
                    r["status"].as_str(),
                    Some("finished" | "failed" | "stopped")
                )
            })
        });
        let report = self.report().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(exit) = self.helper.try_wait().unwrap() {
                assert!(exit.success(), "helper itself failed: {exit}");
                return report;
            }
            assert!(
                Instant::now() < deadline,
                "helper did not exit after its report"
            );
            sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = fs::write(self.root.join("stop"), "");
        let deadline = Instant::now() + Duration::from_secs(4);
        while matches!(self.helper.try_wait(), Ok(None)) && Instant::now() < deadline {
            sleep(Duration::from_millis(20));
        }
        let _ = self.helper.kill();
        let _ = self.helper.wait();
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn helper_preserves_folder_and_literal_arguments() {
    let literal = "spaces 'quotes' \"double\" 日本語 ; $(touch INJECTED)";
    let mut session = Session::start(
        "/bin/sh",
        &[
            "-c",
            "pwd -P > cwd; printf '%s' \"$1\" > argument; printf stdout; printf stderr >&2",
            "codepad-test",
            literal,
        ],
    );
    let report = session.finish();
    assert_eq!(report["status"], "finished");
    assert_eq!(report["exit_code"], 0);
    assert_eq!(
        fs::read_to_string(session.root.join("argument")).unwrap(),
        literal
    );
    assert_eq!(
        fs::read_to_string(session.root.join("cwd")).unwrap().trim(),
        session.root.canonicalize().unwrap().to_str().unwrap()
    );
    assert!(!session.root.join("INJECTED").exists());
    let output = report["output"].as_str().unwrap();
    assert!(output.contains("stdout") && output.contains("stderr"));
}

#[test]
fn helper_reports_failures_and_interrupts() {
    for (script, status, code) in [
        ("printf diagnostic >&2; exit 7", "failed", Some(7)),
        ("kill -INT $$", "stopped", None),
        ("exit 130", "stopped", Some(130)),
    ] {
        let mut session = Session::start("/bin/sh", &["-c", script]);
        let report = session.finish();
        assert_eq!(report["status"], status, "{script}");
        assert_eq!(report["exit_code"].as_i64(), code);
        if status == "failed" {
            assert!(report["output"].as_str().unwrap().contains("diagnostic"));
            assert!(report["message"].is_string());
        } else {
            assert!(report["message"].is_null());
        }
    }
    let mut session = Session::start("/codepad-test-missing-executable", &[]);
    let report = session.finish();
    assert_eq!(report["status"], "failed");
    assert!(report["exit_code"].is_null());
    assert!(
        report["message"]
            .as_str()
            .unwrap()
            .contains("Could not start")
    );
}

#[test]
fn helper_drains_large_output_and_keeps_its_tail() {
    let mut session = Session::start(
        "/bin/sh",
        &[
            "-c",
            "head -c 131072 /dev/zero | tr '\\0' x; printf '\\nLAST-OUTPUT\\n'; exit 7",
        ],
    );
    let report = session.finish();
    assert_eq!(report["status"], "failed");
    let output = report["output"].as_str().unwrap();
    assert_eq!(output.len(), 32 * 1024);
    assert!(output.ends_with("\nLAST-OUTPUT\n"));
}

#[test]
fn stop_kills_stubborn_descendants_and_leaves_other_sessions_running() {
    let mut unrelated = Session::start("/bin/sh", &["-c", "exec sleep 60"]);
    unrelated.wait_for("unrelated session to start", |s| {
        s.report().is_some_and(|r| r["status"] == "running")
    });
    let mut session = Session::start(
        "/bin/sh",
        &[
            "-c",
            "trap '' TERM; /bin/sh -c 'trap \"\" TERM; echo ready > ready; sleep 4; echo survived > survived' & wait",
        ],
    );
    session.wait_for("descendant to install its signal handler", |s| {
        s.root.join("ready").exists()
    });
    fs::write(session.root.join("stop"), "").unwrap();
    session.wait_for("stopping report", |s| {
        s.report().is_some_and(|r| r["status"] == "stopping")
    });
    let stopped_at = Instant::now();
    let report = session.finish();
    assert_eq!(report["status"], "stopped");
    assert!(report["message"].is_null());
    sleep(Duration::from_secs(5).saturating_sub(stopped_at.elapsed()));
    assert!(
        !session.root.join("survived").exists(),
        "descendant survived Stop"
    );
    assert!(unrelated.helper.try_wait().unwrap().is_none());
    unrelated.wait_for("unrelated session to keep reporting", |s| {
        s.report().is_some_and(|r| r["status"] == "running")
    });
    fs::write(unrelated.root.join("stop"), "").unwrap();
    let report = unrelated.finish();
    assert_eq!(report["status"], "stopped", "{report}");
}
