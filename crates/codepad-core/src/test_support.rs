use crate::command_line::quote;
use crate::projects::{LaunchProfile, Project};
use std::fs;
use std::path::{Path, PathBuf};

fn temp_dir() -> PathBuf {
    let short = std::env::temp_dir();
    short
        .canonicalize()
        .map(|long| PathBuf::from(crate::display_path(&long.to_string_lossy())))
        .unwrap_or(short)
}

pub(crate) struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new() -> Self {
        let root = temp_dir().join(format!("codepad-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let inside_temp = self.0.parent() == Some(temp_dir().as_path());
        let ours = self
            .0
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with("codepad-test-"));
        if inside_temp && ours {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

pub(crate) fn close_port(listener: std::net::TcpListener) {
    let address = listener.local_addr().unwrap();
    drop(listener);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while crate::ports::accepting(&[address.ip()], address.port()) {
        assert!(
            std::time::Instant::now() < deadline,
            "{address} stayed open"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

pub(crate) fn pipeline_fixture(
    folder: &Path,
    build: &str,
    launch: &str,
) -> (Project, LaunchProfile) {
    let shell = if cfg!(windows) { "cmd.exe" } else { "/bin/sh" };
    let switch = if cfg!(windows) { "/C" } else { "-c" };
    let profile = LaunchProfile {
        id: "pipeline".into(),
        name: "Build and run".into(),
        command: shell.into(),
        args: format!("{switch} {}", quote(launch)),
        build_command: shell.into(),
        build_args: format!("{switch} {}", quote(build)),
        environment: [("CODEPAD_TEST_VALUE".into(), "value with spaces".into())].into(),
        ..Default::default()
    };
    let project = Project {
        id: "pipeline".into(),
        name: "Pipeline".into(),
        path: folder.to_string_lossy().into(),
        profiles: vec![profile.clone()],
        default_profile_id: "pipeline".into(),
        ..Default::default()
    };
    (project, profile)
}
