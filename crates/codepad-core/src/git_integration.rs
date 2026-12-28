use serde::Serialize;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitInfo {
    pub kind: String,
    pub root: Option<String>,
    pub branch: Option<String>,
    pub changed_files: Option<usize>,
    pub remote: Option<String>,
    pub repository_url: Option<String>,
    pub target_branch: Option<String>,
    pub upstream: bool,
    pub remote_commit: Option<String>,
    pub comparison: String,
    pub ahead: Option<u64>,
    pub behind: Option<u64>,
    pub base_branch: Option<String>,
    pub base_ahead: Option<u64>,
    pub base_behind: Option<u64>,
    pub checked_at: Option<u64>,
    pub last_commit_hash: Option<String>,
    pub last_commit_subject: Option<String>,
    pub last_commit_time: Option<u64>,
    pub error: Option<String>,
}

impl GitInfo {
    pub fn can_pull(&self) -> bool {
        self.upstream && self.ahead == Some(0) && self.behind.is_some_and(|behind| behind > 0)
    }
}

struct Output {
    success: bool,
    bytes: Vec<u8>,
}

fn git(path: &Path, args: &[&str], network: bool) -> Result<Output, String> {
    let timeout = Duration::from_secs(if network { 45 } else { 15 });
    git_within(path, args, network, timeout)
}

fn git_within(
    path: &Path,
    args: &[&str],
    network: bool,
    timeout: Duration,
) -> Result<Output, String> {
    let mut command = Command::new("git");
    #[cfg(windows)]
    let working_folder = crate::external_path(&path.to_string_lossy());
    #[cfg(not(windows))]
    let working_folder = path;
    command
        .args([
            "--no-pager",
            "--no-optional-locks",
            "-c",
            "core.fsmonitor=false",
            "-C",
        ])
        .arg(working_folder)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "Never")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if network {
        command.env("SSH_ASKPASS_REQUIRE", "never");
        if std::env::var_os("GIT_SSH_COMMAND").is_none()
            && text(path, &["config", "--get", "core.sshCommand"])?.is_none()
        {
            command.env("GIT_SSH_COMMAND", "ssh -oBatchMode=yes -oConnectTimeout=10");
        }
    }
    crate::platform::hide_console(&mut command);
    crate::session_runner::isolate(&mut command);
    let mut child = command
        .spawn()
        .map_err(|_| "Git is unavailable. Install Git and restart CodePad.".to_string())?;
    let pipe = child.stdout.take().unwrap();
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        pipe.take(8 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .map(|_| bytes)
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if started.elapsed() < timeout => {
                std::thread::sleep(Duration::from_millis(25))
            }
            _ => {
                #[cfg(windows)]
                let _ = crate::platform::stop_child(&mut child);
                #[cfg(unix)]
                let _ = crate::session_runner::signal_group(&child, true);
                let _ = child.kill();
                let _ = child.wait();
                break Err("Git took too long to respond. Try again.".to_string());
            }
        }
    };
    let bytes = reader
        .join()
        .map_err(|_| "Could not read Git output")?
        .map_err(|_| "Could not read Git output")?;
    if bytes.len() > 8 * 1024 * 1024 {
        return Err("Repository status is too large to display.".into());
    }
    Ok(Output {
        success: status?.success(),
        bytes,
    })
}

fn text(path: &Path, args: &[&str]) -> Result<Option<String>, String> {
    let output = git(path, args, false)?;
    Ok(output
        .success
        .then(|| String::from_utf8_lossy(&output.bytes).trim().to_string()))
}

fn changed_count(bytes: &[u8]) -> usize {
    let mut records = bytes
        .split(|byte| *byte == 0)
        .filter(|entry| !entry.is_empty());
    let mut count = 0;
    while let Some(entry) = records.next() {
        count += 1;
        if entry
            .get(..2)
            .is_some_and(|status| status.contains(&b'R') || status.contains(&b'C'))
        {
            records.next();
        }
    }
    count
}

fn browser_url(remote: &str) -> Option<String> {
    let address = if remote.contains("://") {
        remote.to_string()
    } else {
        let (host, path) = remote.split_once(':')?;
        if host.contains(['/', '\\']) || !host.contains('@') {
            return None;
        }
        format!("ssh://{host}/{}", path.trim_start_matches('/'))
    };
    let parsed = url::Url::parse(&address).ok()?;
    if !["http", "https", "ssh", "git"].contains(&parsed.scheme()) {
        return None;
    }
    let host = parsed.host_str()?;
    let scheme = if parsed.scheme() == "http" {
        "http"
    } else {
        "https"
    };
    let port = if ["http", "https"].contains(&parsed.scheme()) {
        parsed
            .port()
            .map(|port| format!(":{port}"))
            .unwrap_or_default()
    } else {
        String::new()
    };
    let path = parsed.path().trim_end_matches('/').trim_end_matches(".git");
    if path.is_empty() || path == "/" {
        return None;
    }
    let host = if host.contains(':') {
        format!("[{host}]")
    } else {
        host.to_string()
    };
    Some(format!("{scheme}://{host}{port}{path}"))
}

fn remote_for(path: &Path, branch: Option<&str>) -> Result<Option<String>, String> {
    let remotes = text(path, &["remote"])?.unwrap_or_default();
    let names: Vec<&str> = remotes.lines().collect();
    if let Some(branch) = branch
        && let Some(remote) = text(
            path,
            &["config", "--get", &format!("branch.{branch}.remote")],
        )?
        && names.contains(&remote.as_str())
    {
        return Ok(Some(remote));
    }
    Ok(names
        .iter()
        .find(|name| **name == "origin")
        .or(names.first())
        .map(|name| name.to_string()))
}

fn upstream(path: &Path, branch: Option<&str>, remote: &str) -> Result<Option<String>, String> {
    let Some(branch) = branch else {
        return Ok(None);
    };
    let setting = |name: &str| {
        let key = format!("branch.{branch}.{name}");
        text(path, &["config", "--get", &key])
    };
    if setting("remote")?.as_deref() != Some(remote) {
        return Ok(None);
    }
    Ok(setting("merge")?.and_then(|merge| merge.strip_prefix("refs/heads/").map(str::to_owned)))
}

fn has_ref(path: &Path, reference: &str) -> Result<bool, String> {
    Ok(text(path, &["show-ref", "--verify", "--hash", reference])?.is_some())
}

fn cached_default(path: &Path, remote: &str) -> Result<Option<String>, String> {
    let prefix = format!("refs/remotes/{remote}/");
    let head = text(path, &["symbolic-ref", "--quiet", &format!("{prefix}HEAD")])?;
    let head = head
        .as_deref()
        .and_then(|reference| reference.strip_prefix(&prefix));
    for branch in head.into_iter().chain(["main", "master"]) {
        if has_ref(path, &format!("{prefix}{branch}"))? {
            return Ok(Some(branch.to_owned()));
        }
    }
    Ok(None)
}

fn set_branches(info: &mut GitInfo, upstream: Option<String>, default: Option<String>) {
    info.base_branch = default
        .clone()
        .filter(|base| upstream.as_ref().is_some_and(|upstream| upstream != base));
    info.upstream = upstream.is_some();
    info.target_branch = upstream.or(default);
}

fn compare(path: &Path, info: &mut GitInfo) -> Result<(), String> {
    info.ahead = None;
    info.behind = None;
    info.base_ahead = None;
    info.base_behind = None;
    info.remote_commit = None;
    if text(path, &["rev-parse", "--verify", "HEAD"])?.is_none() {
        info.comparison = "unborn".into();
        return Ok(());
    }
    let (Some(remote), Some(branch)) = (&info.remote, &info.target_branch) else {
        return Ok(());
    };
    let reference = format!("refs/remotes/{remote}/{branch}");
    info.remote_commit = text(path, &["rev-parse", "--verify", &reference])?;
    if info.remote_commit.is_none() {
        info.comparison = "notChecked".into();
        return Ok(());
    }
    if text(path, &["rev-parse", "--is-shallow-repository"])?.as_deref() == Some("true") {
        info.comparison = "shallow".into();
        return Ok(());
    }
    if let Some(base) = &info.base_branch
        && let Some((ahead, behind)) = distance(path, &format!("refs/remotes/{remote}/{base}"))?
    {
        info.base_ahead = Some(ahead);
        info.base_behind = Some(behind);
    }
    let Some((ahead, behind)) = distance(path, &reference)? else {
        info.comparison = "unrelated".into();
        return Ok(());
    };
    info.ahead = Some(ahead);
    info.behind = Some(behind);
    info.comparison = "compared".into();
    Ok(())
}

fn distance(path: &Path, reference: &str) -> Result<Option<(u64, u64)>, String> {
    if text(path, &["merge-base", "HEAD", reference])?.is_none() {
        return Ok(None);
    }
    let range = format!("HEAD...{reference}");
    let counts = text(path, &["rev-list", "--left-right", "--count", &range])?
        .ok_or("Could not compare Git commits")?;
    let mut counts = counts.split_whitespace().map(|count| count.parse().ok());
    match (counts.next().flatten(), counts.next().flatten()) {
        (Some(ahead), Some(behind)) => Ok(Some((ahead, behind))),
        _ => Err("Could not compare Git commits".into()),
    }
}

fn remote_branches(output: &str) -> (Option<String>, Vec<&str>) {
    let mut default = None;
    let mut branches = Vec::new();
    for line in output.lines() {
        let Some((value, name)) = line.split_once('\t') else {
            continue;
        };
        if let Some(target) = value.strip_prefix("ref: refs/heads/")
            && name == "HEAD"
        {
            default = Some(target.to_owned());
        } else if let Some(branch) = name.strip_prefix("refs/heads/") {
            branches.push(branch);
        }
    }
    (default, branches)
}

fn inspect_inner(path: &Path, check_remote: bool) -> Result<GitInfo, String> {
    if !path.is_dir() {
        return Err("Project folder is missing.".into());
    }
    let Some(root) = text(path, &["rev-parse", "--show-toplevel"])? else {
        return Ok(GitInfo {
            kind: "notRepository".into(),
            ..Default::default()
        });
    };
    let branch = text(path, &["symbolic-ref", "--quiet", "--short", "HEAD"])?;
    let remote = remote_for(path, branch.as_deref())?;
    let tracked = match &remote {
        Some(remote) => upstream(path, branch.as_deref(), remote)?,
        None => None,
    };
    let mut info = GitInfo {
        kind: "repository".into(),
        root: Some(root),
        remote,
        branch: branch.or_else(|| {
            text(path, &["rev-parse", "--short", "HEAD"])
                .ok()
                .flatten()
                .map(|hash| format!("Detached · {hash}"))
        }),
        comparison: "noRemote".into(),
        ..Default::default()
    };
    let status = git(
        path,
        &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
        false,
    )?;
    if status.success {
        info.changed_files = Some(changed_count(&status.bytes));
    } else {
        info.error = Some("Could not read working tree changes.".into());
    }
    if let Ok(Some(commit)) = text(path, &["log", "-1", "--format=%h%x00%ct%x00%s"]) {
        let mut parts = commit.splitn(3, '\0');
        info.last_commit_hash = parts.next().filter(|s| !s.is_empty()).map(str::to_string);
        info.last_commit_time = parts.next().and_then(|s| s.parse().ok());
        info.last_commit_subject = parts.next().filter(|s| !s.is_empty()).map(str::to_string);
    }
    let Some(remote) = info.remote.clone() else {
        return Ok(info);
    };
    info.repository_url =
        text(path, &["remote", "get-url", "--", &remote])?.and_then(|value| browser_url(&value));
    let known = match &tracked {
        Some(branch) if has_ref(path, &format!("refs/remotes/{remote}/{branch}"))? => {
            tracked.clone()
        }
        _ => None,
    };
    set_branches(&mut info, known, cached_default(path, &remote)?);
    info.comparison = "notChecked".into();
    compare(path, &mut info)?;
    if !check_remote {
        return Ok(info);
    }
    let refresh = (|| -> Result<(), String> {
        let mut names = vec!["HEAD", "refs/heads/main", "refs/heads/master"];
        let tracked_ref = tracked.as_ref().map(|name| format!("refs/heads/{name}"));
        names.extend(tracked_ref.as_deref());
        let mut arguments = vec!["ls-remote", "--symref", "--", &remote];
        arguments.extend(names);
        let refs = git(path, &arguments, true)?;
        if !refs.success {
            return Err(
                "Could not contact the remote. Check your connection and Git credentials.".into(),
            );
        }
        let refs = String::from_utf8_lossy(&refs.bytes);
        let (default, branches) = remote_branches(&refs);
        let has = |name: &str| branches.contains(&name);
        let default = default.or_else(|| {
            ["main", "master"]
                .into_iter()
                .find(|name| has(name))
                .map(str::to_owned)
        });
        let current = tracked.clone().filter(|name| has(name));
        set_branches(&mut info, current, default);
        let Some(target) = info.target_branch.clone() else {
            compare(path, &mut info)?;
            info.comparison = "noTarget".into();
            info.checked_at = Some(crate::session_runner::now());
            return Ok(());
        };
        let refspecs: Vec<_> = [Some(target), info.base_branch.clone()]
            .into_iter()
            .flatten()
            .map(|name| format!("+refs/heads/{name}:refs/remotes/{remote}/{name}"))
            .collect();
        let mut arguments = vec![
            "fetch",
            "--quiet",
            "--no-tags",
            "--no-recurse-submodules",
            "--no-write-fetch-head",
            "--no-auto-maintenance",
            "--refmap=",
            "--",
            &remote,
        ];
        arguments.extend(refspecs.iter().map(String::as_str));
        let fetched = git(path, &arguments, true)?;
        if !fetched.success {
            return Err(
                "Could not fetch the latest branch. Check your connection and Git credentials."
                    .into(),
            );
        }
        info.checked_at = Some(crate::session_runner::now());
        compare(path, &mut info)
    })();
    if let Err(error) = refresh {
        info.error = Some(error);
    }
    Ok(info)
}

pub(crate) fn inspect(path: &Path, check_remote: bool) -> GitInfo {
    inspect_inner(path, check_remote).unwrap_or_else(|error| GitInfo {
        kind: "unavailable".into(),
        error: Some(error),
        ..Default::default()
    })
}

const PULL_TIMEOUT: Duration = Duration::from_secs(15 * 60);

pub(crate) fn pull(path: &Path) -> Result<GitInfo, String> {
    let info = inspect(path, true);
    if let Some(error) = info.error {
        return Err(error);
    }
    if !info.upstream {
        return Err("This branch has no upstream on the remote to pull from.".into());
    }
    if info.behind == Some(0) {
        return Ok(info);
    }
    if !info.can_pull() {
        return Err(
            "Your branch and its upstream both have new commits. Merge or rebase them with your Git tool."
                .into(),
        );
    }
    let (Some(remote), Some(branch)) = (&info.remote, &info.target_branch) else {
        return Err("This branch has no upstream on the remote to pull from.".into());
    };
    let reference = format!("refs/remotes/{remote}/{branch}");
    let merged = git_within(
        path,
        &[
            "merge",
            "--ff-only",
            "--no-autostash",
            "--quiet",
            &reference,
        ],
        false,
        PULL_TIMEOUT,
    )?;
    if !merged.success {
        return Err(
            "Git couldn't update your files. Uncommitted changes may be in the way; commit or stash them and try again."
                .into(),
        );
    }
    let mut updated = inspect(path, false);
    updated.checked_at = info.checked_at;
    Ok(updated)
}

pub(crate) enum Repository {
    Site(String),
    Folder(String),
}

pub(crate) fn repository_target(path: &Path) -> Result<Repository, String> {
    let root = text(path, &["rev-parse", "--show-toplevel"])?
        .ok_or("This project is not in a Git repository")?;
    let branch = text(path, &["symbolic-ref", "--quiet", "--short", "HEAD"])?;
    if let Some(remote) = remote_for(path, branch.as_deref())?
        && let Some(address) =
            text(path, &["remote", "get-url", "--", &remote])?.and_then(|value| browser_url(&value))
    {
        return Ok(Repository::Site(address));
    }
    Ok(Repository::Folder(root))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    struct Fixture {
        root: PathBuf,
        publisher: PathBuf,
        local: PathBuf,
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let temporary = std::env::temp_dir();
            if self.root.parent() == Some(temporary.as_path())
                && self
                    .root
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("codepad-git-")
            {
                let _ = fs::remove_dir_all(&self.root);
            }
        }
    }
    fn run(path: &Path, args: &[&str]) -> String {
        let output = git(path, args, false).unwrap();
        assert!(output.success, "Git test command failed: {args:?}");
        String::from_utf8_lossy(&output.bytes).trim().into()
    }
    fn identity(path: &Path, hooks: &Path) {
        run(path, &["config", "user.name", "CodePad Test"]);
        run(
            path,
            &["config", "user.email", "codepad-test@example.invalid"],
        );
        run(path, &["config", "commit.gpgsign", "false"]);
        run(path, &["config", "core.hooksPath", hooks.to_str().unwrap()]);
    }
    fn fixture(branch: &str) -> Fixture {
        let root = std::env::temp_dir().join(format!("codepad-git-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        let hooks = root.join("hooks");
        fs::create_dir(&hooks).unwrap();
        let remote = root.join("remote.git");
        let publisher = root.join("publisher");
        let local = root.join("local");
        let initial = format!("--initial-branch={branch}");
        run(
            &root,
            &["init", "--bare", &initial, remote.to_str().unwrap()],
        );
        run(&root, &["init", &initial, publisher.to_str().unwrap()]);
        identity(&publisher, &hooks);
        fs::write(publisher.join("app.txt"), "first version").unwrap();
        run(&publisher, &["add", "app.txt"]);
        run(&publisher, &["commit", "-m", "Initial"]);
        run(
            &publisher,
            &["remote", "add", "origin", remote.to_str().unwrap()],
        );
        run(&publisher, &["push", "-u", "origin", branch]);
        run(
            &root,
            &["clone", remote.to_str().unwrap(), local.to_str().unwrap()],
        );
        identity(&local, &hooks);
        Fixture {
            root,
            publisher,
            local,
        }
    }

    #[test]
    fn checks_new_master_commits_without_changing_local_work() {
        let f = fixture("master");
        let head = run(&f.local, &["rev-parse", "HEAD"]);
        fs::write(f.local.join("app.txt"), "unsaved local work").unwrap();
        fs::write(f.publisher.join("app.txt"), "new remote version").unwrap();
        run(&f.publisher, &["commit", "-am", "New remote version"]);
        run(&f.publisher, &["push", "origin", "master"]);
        let cached = inspect(&f.local, false);
        assert_eq!(cached.behind, Some(0));
        assert!(cached.checked_at.is_none());
        let checked = inspect(&f.local, true);
        assert!(checked.error.is_none(), "{:?}", checked.error);
        assert_eq!(checked.target_branch.as_deref(), Some("master"));
        assert_eq!(checked.behind, Some(1));
        assert_eq!(checked.changed_files, Some(1));
        assert!(checked.checked_at.is_some());
        assert_eq!(run(&f.local, &["rev-parse", "HEAD"]), head);
        assert_eq!(
            fs::read_to_string(f.local.join("app.txt")).unwrap(),
            "unsaved local work"
        );
        assert!(!f.local.join(".git/FETCH_HEAD").exists());
    }

    #[test]
    fn counts_renames_once_and_supports_worktrees() {
        let f = fixture("master");
        run(&f.local, &["mv", "app.txt", "renamed file.txt"]);
        fs::write(f.local.join("new file.txt"), "untracked").unwrap();
        assert_eq!(inspect(&f.local, false).changed_files, Some(2));
        let worktree = f.root.join("worktree");
        run(
            &f.local,
            &[
                "worktree",
                "add",
                "-b",
                "experiment",
                worktree.to_str().unwrap(),
            ],
        );
        assert!(worktree.join(".git").is_file());
        let nested = worktree.join("subfolder");
        fs::create_dir(&nested).unwrap();
        let info = inspect(&nested, false);
        assert_eq!(info.kind, "repository");
        assert_eq!(info.branch.as_deref(), Some("experiment"));
        assert_eq!(info.changed_files, Some(0));
    }

    #[test]
    fn compares_with_the_upstream_and_the_default_branch() {
        let f = fixture("main");
        run(&f.publisher, &["push", "origin", "main:master"]);
        run(&f.local, &["fetch", "origin"]);
        fs::write(f.publisher.join("main.txt"), "main").unwrap();
        run(&f.publisher, &["add", "main.txt"]);
        run(&f.publisher, &["commit", "-m", "On main"]);
        run(&f.publisher, &["push", "origin", "main"]);
        for remote in [false, true] {
            let info = inspect(&f.local, remote);
            assert_eq!(info.target_branch.as_deref(), Some("main"));
            assert_eq!(info.behind, Some(u64::from(remote)));
            assert!(info.base_branch.is_none());
        }

        run(&f.local, &["checkout", "-b", "feature/login"]);
        let info = inspect(&f.local, true);
        assert_eq!(info.target_branch.as_deref(), Some("main"));
        assert!(info.base_branch.is_none(), "no upstream yet");
        run(&f.local, &["push", "-u", "origin", "feature/login"]);
        fs::write(f.local.join("local.txt"), "local").unwrap();
        run(&f.local, &["add", "local.txt"]);
        run(&f.local, &["commit", "-m", "Not pushed"]);
        for remote in [false, true] {
            let info = inspect(&f.local, remote);
            assert!(info.error.is_none(), "{:?}", info.error);
            assert_eq!(info.target_branch.as_deref(), Some("feature/login"));
            assert_eq!((info.ahead, info.behind), (Some(1), Some(0)));
            assert_eq!(info.base_branch.as_deref(), Some("main"));
            assert_eq!((info.base_ahead, info.base_behind), (Some(1), Some(1)));
        }
        run(
            &f.publisher,
            &["push", "origin", "--delete", "feature/login"],
        );
        let info = inspect(&f.local, true);
        assert_eq!(info.target_branch.as_deref(), Some("main"));
        assert!(info.base_branch.is_none());
    }

    #[test]
    fn pull_only_fast_forwards_and_keeps_local_work() {
        let f = fixture("main");
        let publish = |text: &str| {
            fs::write(f.publisher.join("app.txt"), text).unwrap();
            run(&f.publisher, &["commit", "-am", text]);
            run(&f.publisher, &["push", "origin", "main"]);
        };
        let read = |name: &str| fs::read_to_string(f.local.join(name)).unwrap();
        publish("second");
        fs::write(f.local.join("notes.txt"), "mine").unwrap();
        assert!(inspect(&f.local, true).can_pull());
        let info = pull(&f.local).unwrap();
        assert_eq!((info.ahead, info.behind), (Some(0), Some(0)));
        assert!(info.checked_at.is_some() && !info.can_pull());
        assert_eq!(
            (read("app.txt"), read("notes.txt")),
            ("second".into(), "mine".into())
        );

        publish("third");
        fs::write(f.local.join("app.txt"), "unsaved").unwrap();
        run(&f.local, &["config", "merge.autostash", "true"]);
        assert!(pull(&f.local).err().unwrap().contains("Uncommitted"));
        assert_eq!(read("app.txt"), "unsaved");

        run(&f.local, &["commit", "-am", "Local"]);
        let head = run(&f.local, &["rev-parse", "HEAD"]);
        assert!(
            pull(&f.local)
                .err()
                .unwrap()
                .contains("both have new commits")
        );
        assert_eq!(run(&f.local, &["rev-parse", "HEAD"]), head);

        run(&f.local, &["checkout", "-b", "private"]);
        assert!(pull(&f.local).err().unwrap().contains("no upstream"));
    }

    #[test]
    fn handles_main_divergence_and_failed_remote_checks() {
        let f = fixture("main");
        fs::write(f.local.join("local.txt"), "local").unwrap();
        run(&f.local, &["add", "local.txt"]);
        run(&f.local, &["commit", "-m", "Local commit"]);
        fs::write(f.publisher.join("remote.txt"), "remote").unwrap();
        run(&f.publisher, &["add", "remote.txt"]);
        run(&f.publisher, &["commit", "-m", "Remote commit"]);
        run(&f.publisher, &["push", "origin", "main"]);
        let info = inspect(&f.local, true);
        assert!(info.error.is_none(), "{:?}", info.error);
        assert_eq!(info.target_branch.as_deref(), Some("main"));
        assert_eq!((info.ahead, info.behind), (Some(1), Some(1)));
        run(
            &f.local,
            &[
                "remote",
                "set-url",
                "origin",
                f.root.join("missing.git").to_str().unwrap(),
            ],
        );
        let failed = inspect(&f.local, true);
        assert_eq!(failed.kind, "repository");
        assert!(failed.error.is_some());
        assert!(failed.checked_at.is_none());
        assert_eq!(failed.behind, Some(1));
    }

    #[test]
    fn distinguishes_missing_targets_and_detached_heads() {
        let f = fixture("develop");
        let info = inspect(&f.local, true);
        assert_eq!(info.target_branch.as_deref(), Some("develop"));
        assert_eq!(info.comparison, "compared");
        let empty = f.root.join("empty.git");
        run(&f.root, &["init", "--bare", empty.to_str().unwrap()]);
        run(
            &f.local,
            &["remote", "add", "empty", empty.to_str().unwrap()],
        );
        run(&f.local, &["config", "branch.develop.remote", "empty"]);
        let info = inspect(&f.local, true);
        assert_eq!(info.comparison, "noTarget");
        assert!(info.behind.is_none());
        run(&f.local, &["checkout", "--detach", "HEAD"]);
        assert!(
            inspect(&f.local, false)
                .branch
                .unwrap()
                .starts_with("Detached")
        );
        assert_eq!(inspect(&f.root, false).kind, "notRepository");
        assert_eq!(inspect(&f.root.join("missing"), false).kind, "unavailable");
    }

    #[test]
    fn converts_only_supported_repository_urls_and_removes_credentials() {
        assert_eq!(
            browser_url("git@github.com:owner/repo.git").as_deref(),
            Some("https://github.com/owner/repo")
        );
        assert_eq!(
            browser_url("ssh://git@example.com:2222/team/repo.git").as_deref(),
            Some("https://example.com/team/repo")
        );
        assert_eq!(
            browser_url("https://user:secret@example.com/team/repo.git?token=secret").as_deref(),
            Some("https://example.com/team/repo")
        );
        assert!(browser_url("file:///tmp/repo.git").is_none());
        assert!(browser_url("C:/projects/repo").is_none());
    }

    #[test]
    fn reads_last_commit_summary() {
        let f = fixture("main");
        let info = inspect(&f.local, false);
        assert_eq!(info.last_commit_subject.as_deref(), Some("Initial"));
        assert!(
            info.last_commit_hash
                .as_deref()
                .is_some_and(|h| !h.is_empty())
        );
        assert!(info.last_commit_time.is_some());
    }
}
