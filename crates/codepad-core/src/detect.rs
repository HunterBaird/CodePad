use crate::command_line::quote;
use crate::frameworks;
use serde::Serialize;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

const PYTHON_ENTRIES: [&str; 4] = ["main.py", "app.py", "run.py", "__main__.py"];

const SKIP_DIRS: [&str; 22] = [
    ".git",
    ".hg",
    ".svn",
    "node_modules",
    "target",
    "dist",
    "build",
    "out",
    ".next",
    ".nuxt",
    ".svelte-kit",
    ".venv",
    "venv",
    "__pycache__",
    ".pytest_cache",
    ".mypy_cache",
    ".cargo-home",
    ".pnpm-store",
    "vendor",
    "bin",
    "obj",
    "coverage",
];

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Suggestion {
    pub label: String,
    pub command: String,
    pub args: String,
    pub terminal: bool,
    pub browser_url: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredProject {
    pub name: String,
    pub path: String,
    pub tech_stack: Vec<String>,
    pub category: String,
    pub icon: String,
    pub is_git: bool,
    pub suggestions: Vec<Suggestion>,
}

pub(crate) fn suggestion(label: String, command: &str, args: &str, terminal: bool) -> Suggestion {
    Suggestion {
        label,
        command: command.to_string(),
        args: args.to_string(),
        terminal,
        browser_url: String::new(),
    }
}

pub(crate) fn web_suggestion(
    label: String,
    command: &str,
    args: &str,
    terminal: bool,
    browser_url: &str,
) -> Suggestion {
    Suggestion {
        label,
        command: command.to_string(),
        args: args.to_string(),
        terminal,
        browser_url: browser_url.to_string(),
    }
}

fn python_command(folder: &Path) -> String {
    let venv = folder.join(".venv").join(if cfg!(windows) {
        "Scripts/python.exe"
    } else {
        "bin/python"
    });
    if venv.is_file() {
        quote(&crate::external_path(&venv.to_string_lossy()))
    } else if cfg!(windows) {
        "py".into()
    } else {
        "python3".into()
    }
}

fn js_package_manager(folder: &Path) -> (&'static str, &'static str) {
    if folder.join("pnpm-lock.yaml").is_file() {
        ("pnpm", if cfg!(windows) { "pnpm.cmd" } else { "pnpm" })
    } else if folder.join("bun.lock").is_file() || folder.join("bun.lockb").is_file() {
        ("bun", "bun")
    } else if folder.join("yarn.lock").is_file() {
        ("yarn", if cfg!(windows) { "yarn.cmd" } else { "yarn" })
    } else {
        ("npm", if cfg!(windows) { "npm.cmd" } else { "npm" })
    }
}

fn port_after(text: &str, markers: &[&str]) -> Option<u16> {
    markers.iter().find_map(|marker| {
        let (_, rest) = text.split_once(marker)?;
        let rest = rest.trim_start_matches([' ', '=']);
        let end = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        rest[..end].parse().ok().filter(|port| *port > 0)
    })
}

fn script_url(folder: &Path, script_name: &str, script_body: &str) -> String {
    let url = infer_browser_url(script_name, script_body);
    let body = script_body.to_lowercase();
    let server = matches!(
        script_name.to_lowercase().as_str(),
        "dev" | "start" | "serve" | "preview" | "web"
    ) && !body.contains("tauri")
        && !body.contains("electron");
    let mut port = server
        .then(|| port_after(script_body, &["--port", " -p ", "PORT="]))
        .flatten();
    if port.is_none() && url == "http://localhost:5173" {
        port = ["vite.config.ts", "vite.config.js", "vite.config.mjs"]
            .iter()
            .find_map(|name| fs::read_to_string(folder.join(name)).ok())
            .and_then(|config| port_after(&config, &["port:"]));
    }
    port.map_or_else(|| url.to_owned(), |port| format!("http://localhost:{port}"))
}

fn dotnet_url(folder: &Path) -> String {
    fs::read_to_string(folder.join("Properties/launchSettings.json"))
        .ok()
        .and_then(|text| {
            serde_json::from_str::<serde_json::Value>(text.trim_start_matches('\u{feff}')).ok()
        })
        .and_then(|json| {
            json.get("profiles")?
                .as_object()?
                .values()
                .filter_map(|profile| profile.get("applicationUrl")?.as_str())
                .flat_map(|urls| urls.split(';'))
                .find(|url| url.starts_with("http://"))
                .map(str::to_owned)
        })
        .unwrap_or_default()
}

fn infer_browser_url(script_name: &str, script_body: &str) -> &'static str {
    let name = script_name.to_lowercase();
    if !matches!(name.as_str(), "dev" | "start" | "serve" | "preview" | "web") {
        return "";
    }
    let body = script_body.to_lowercase();
    if body.contains("tauri") || body.contains("electron") {
        return "";
    }
    if body.contains("vite") {
        if name == "preview" {
            return "http://localhost:4173";
        }
        return "http://localhost:5173";
    }
    if body.contains("astro") {
        return "http://localhost:4321";
    }
    if body.contains("next") || body.contains("react-scripts") || body.contains("nuxt") {
        return "http://localhost:3000";
    }
    if body.contains("ng serve") {
        return "http://localhost:4200";
    }
    if body.contains("hugo") {
        return "http://localhost:1313";
    }
    ""
}

fn runs_unattended(script_name: &str, browser_url: &str) -> bool {
    let name = script_name.to_lowercase();
    let base = name.split(':').next().unwrap_or_default();
    !browser_url.is_empty()
        || matches!(
            base,
            "dev"
                | "serve"
                | "preview"
                | "web"
                | "watch"
                | "build"
                | "test"
                | "lint"
                | "format"
                | "typecheck"
                | "check"
        )
}

fn npm_scripts(folder: &Path) -> Vec<Suggestion> {
    let Ok(contents) = fs::read_to_string(folder.join("package.json")) else {
        return Vec::new();
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&contents) else {
        return Vec::new();
    };
    let (pm_label, pm_cmd) = js_package_manager(folder);
    json.get("scripts")
        .and_then(|value| value.as_object())
        .map(|scripts| {
            let mut entries: Vec<(&String, &serde_json::Value)> = scripts.iter().collect();
            entries.sort_by_key(|(name, _)| match name.as_str() {
                "dev" => 0,
                "start" => 1,
                "tauri" => 2,
                "serve" => 3,
                "build" => 4,
                "test" => 5,
                _ => 6,
            });
            entries
                .into_iter()
                .map(|(name, body)| {
                    let browser_url = body
                        .as_str()
                        .map(|text| script_url(folder, name, text))
                        .unwrap_or_default();
                    let args = if pm_label == "yarn" {
                        quote(name)
                    } else {
                        format!("run {}", quote(name))
                    };
                    web_suggestion(
                        format!("{pm_label} · {name}"),
                        pm_cmd,
                        &args,
                        !runs_unattended(name, &browser_url),
                        &browser_url,
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

fn docker_compose_suggestions(folder: &Path) -> Vec<Suggestion> {
    for candidate in [
        "compose.yml",
        "compose.yaml",
        "docker-compose.yml",
        "docker-compose.yaml",
    ] {
        if folder.join(candidate).is_file() {
            return vec![suggestion(
                "Docker · compose up".into(),
                "docker",
                "compose up",
                false,
            )];
        }
    }
    Vec::new()
}

const MAX_MAKE_TARGETS: usize = 20;

fn make_suggestions(folder: &Path) -> Vec<Suggestion> {
    let Some(contents) = ["GNUmakefile", "makefile", "Makefile"]
        .iter()
        .find_map(|name| fs::read_to_string(folder.join(name)).ok())
    else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    contents
        .lines()
        .filter_map(make_targets)
        .flat_map(str::split_whitespace)
        .filter(|name| {
            name.starts_with(|c: char| c.is_ascii_alphanumeric())
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
                && seen.insert(*name)
        })
        .take(MAX_MAKE_TARGETS)
        .map(|name| {
            let terminal = !runs_unattended(name, "") && name != "all";
            suggestion(format!("Make · {name}"), "make", name, terminal)
        })
        .collect()
}

fn make_targets(line: &str) -> Option<&str> {
    if line.starts_with(['\t', ' ', '#', '.']) {
        return None;
    }
    let (names, rest) = line.split_once(':')?;
    let rest = rest.trim_start_matches(':');
    (!names.contains(['=', '$']) && !rest.starts_with('=')).then_some(names)
}

fn java_tool(folder: &Path, wrapper: &str, installed: &str) -> String {
    let script = match (cfg!(windows), wrapper) {
        (true, "gradlew") => "gradlew.bat".into(),
        (true, name) => format!("{name}.cmd"),
        (false, name) => name.to_owned(),
    };
    let path = folder.join(script);
    if path.is_file() {
        quote(&crate::external_path(&path.to_string_lossy()))
    } else if cfg!(windows) && installed == "mvn" {
        "mvn.cmd".into()
    } else if cfg!(windows) {
        "gradle.bat".into()
    } else {
        installed.into()
    }
}

fn java_build_suggestions(folder: &Path) -> Vec<Suggestion> {
    let mut found = Vec::new();
    if let Ok(pom) = fs::read_to_string(folder.join("pom.xml")) {
        let maven = java_tool(folder, "mvnw", "mvn");
        if pom.contains("spring-boot-maven-plugin") {
            found.push(web_suggestion(
                "Maven · spring-boot:run".into(),
                &maven,
                "spring-boot:run",
                false,
                "http://localhost:8080",
            ));
        }
        if pom.contains("quarkus-maven-plugin") {
            found.push(web_suggestion(
                "Maven · quarkus:dev".into(),
                &maven,
                "quarkus:dev",
                false,
                "http://localhost:8080",
            ));
        }
        found.push(suggestion(
            "Maven · package".into(),
            &maven,
            "package",
            false,
        ));
    }
    let script = ["build.gradle.kts", "build.gradle"]
        .iter()
        .find_map(|name| fs::read_to_string(folder.join(name)).ok());
    if let Some(script) = script {
        let gradle = java_tool(folder, "gradlew", "gradle");
        if script.contains("org.springframework.boot") {
            found.push(web_suggestion(
                "Gradle · bootRun".into(),
                &gradle,
                "bootRun",
                false,
                "http://localhost:8080",
            ));
        } else if ["'application'", "\"application\"", "\n    application\n"]
            .iter()
            .any(|plugin| script.contains(plugin))
        {
            found.push(suggestion(
                "Gradle · run".into(),
                &gradle,
                "run --console=plain",
                true,
            ));
        }
        found.push(suggestion("Gradle · build".into(), &gradle, "build", false));
    }
    found
}

fn unix_executable(file: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(file).is_ok_and(|metadata| metadata.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        let _ = file;
        false
    }
}

pub(crate) fn detect_in(folder: &Path) -> Result<Vec<Suggestion>, String> {
    if !folder.is_dir() {
        return Err("Choose an existing project folder".into());
    }
    let mut entries: Vec<(String, PathBuf)> = fs::read_dir(folder)
        .map_err(|error| error.to_string())?
        .filter_map(|entry| entry.ok())
        .map(|entry| {
            (
                entry.file_name().to_string_lossy().into_owned(),
                entry.path(),
            )
        })
        .collect();
    entries.sort_by_key(|(name, _)| name.to_lowercase());
    let files: Vec<_> = entries.iter().filter(|(_, path)| path.is_file()).collect();
    let mut found = Vec::new();

    let has_uv = folder.join("uv.lock").is_file();
    let python = python_command(folder);
    found.extend(frameworks::python_servers(folder, &python, has_uv));
    for entry in PYTHON_ENTRIES {
        if folder.join(entry).is_file() {
            if has_uv {
                found.push(suggestion(
                    format!("uv · {entry}"),
                    "uv",
                    &format!("run {}", quote(entry)),
                    true,
                ));
            }
            found.push(suggestion(
                format!("Python · {entry}"),
                &python,
                &quote(entry),
                true,
            ));
        }
    }
    for (name, _) in &files {
        if name.ends_with(".py") && name != "manage.py" && !PYTHON_ENTRIES.contains(&name.as_str())
        {
            found.push(suggestion(
                format!("Python · {name}"),
                &python,
                &quote(name),
                true,
            ));
        }
    }
    found.extend(npm_scripts(folder));
    for (name, file) in &files {
        let extension = file
            .extension()
            .map(|extension| extension.to_string_lossy());
        let executable = || {
            let command = quote(&crate::external_path(&file.to_string_lossy()));
            suggestion(format!("Executable · {name}"), &command, "", false)
        };
        match extension.as_deref() {
            Some("js" | "mjs" | "cjs") => found.push(suggestion(
                format!("Node · {name}"),
                "node",
                &quote(name),
                true,
            )),
            Some("csproj") => {
                let url = dotnet_url(folder);
                found.push(web_suggestion(
                    format!(".NET · {name}"),
                    "dotnet",
                    &format!("run --project {}", quote(name)),
                    url.is_empty(),
                    &url,
                ));
            }
            Some("jar") => found.push(suggestion(
                format!("Java · {name}"),
                "java",
                &format!("-jar {}", quote(name)),
                true,
            )),
            Some("exe" | "AppImage") => found.push(executable()),
            None if matches!(name.as_str(), "gradlew" | "mvnw") => {}
            None if unix_executable(file) => found.push(executable()),
            _ => {}
        }
    }
    found.extend(frameworks::cargo(folder));
    found.extend(frameworks::go(folder));
    found.extend(frameworks::web_servers(folder));
    found.extend(docker_compose_suggestions(folder));
    found.extend(java_build_suggestions(folder));
    found.extend(make_suggestions(folder));
    found.extend(frameworks::task_runners(folder, |name| {
        runs_unattended(name, "")
    }));
    #[cfg(target_os = "macos")]
    for (name, path) in &entries {
        if path.is_dir() && path.extension().is_some_and(|extension| extension == "app") {
            found.push(suggestion(
                format!("macOS app · {name}"),
                "open",
                &format!("-a {}", quote(&path.to_string_lossy())),
                false,
            ));
        }
    }
    Ok(found)
}

fn infer_metadata(folder: &Path, suggestions: &[Suggestion]) -> (Vec<String>, String, String) {
    let mut stack = Vec::new();
    let has_pkg = folder.join("package.json").is_file();
    let has_ts = folder.join("tsconfig.json").is_file();
    let has_cargo = folder.join("Cargo.toml").is_file();
    let has_tauri = folder.join("src-tauri").join("tauri.conf.json").is_file();
    let has_python = folder.join("pyproject.toml").is_file()
        || folder.join("requirements.txt").is_file()
        || suggestions
            .iter()
            .any(|s| s.label.starts_with("Python") || s.label.starts_with("uv"));
    let has_go = folder.join("go.mod").is_file();
    let has_dotnet = suggestions.iter().any(|s| s.label.starts_with(".NET"));
    let has_java = folder.join("pom.xml").is_file()
        || folder.join("build.gradle").is_file()
        || folder.join("build.gradle.kts").is_file()
        || suggestions.iter().any(|s| s.label.starts_with("Java"));
    let has_ruby = folder.join("Gemfile").is_file();
    let has_php = suggestions.iter().any(|s| s.label.starts_with("PHP"))
        || folder.join("composer.json").is_file();
    let has_deno = folder.join("deno.json").is_file() || folder.join("deno.jsonc").is_file();
    let has_docker = folder.join("Dockerfile").is_file()
        || folder.join("docker-compose.yml").is_file()
        || folder.join("compose.yml").is_file();

    if has_tauri {
        stack.push("Tauri".into());
    }
    if has_cargo {
        stack.push("Rust".into());
    }
    if has_ts {
        stack.push("TypeScript".into());
    } else if has_pkg {
        stack.push("Node.js".into());
    }
    if has_python {
        stack.push("Python".into());
    }
    if has_go {
        stack.push("Go".into());
    }
    if has_dotnet {
        stack.push(".NET".into());
    }
    if has_java {
        stack.push("Java".into());
    }
    if has_ruby {
        stack.push("Ruby".into());
    }
    if has_php {
        stack.push("PHP".into());
    }
    if has_deno {
        stack.push("Deno".into());
    }
    if has_docker {
        stack.push("Docker".into());
    }

    let category = if has_tauri {
        "Desktop"
    } else if has_cargo {
        "Rust"
    } else if has_ts || has_pkg {
        if suggestions.iter().any(|s| !s.browser_url.is_empty()) {
            "Web"
        } else {
            "Node"
        }
    } else if has_python {
        "Python"
    } else if has_go {
        "Go"
    } else if has_dotnet {
        ".NET"
    } else if has_java {
        "Java"
    } else if has_ruby {
        "Ruby"
    } else if has_php {
        "PHP"
    } else if has_deno {
        "Deno"
    } else if has_docker {
        "Infra"
    } else {
        ""
    };

    (stack, category.into(), String::new())
}

fn is_project_root(folder: &Path) -> bool {
    const MARKERS: [&str; 22] = [
        "package.json",
        "Cargo.toml",
        "pyproject.toml",
        "requirements.txt",
        "go.mod",
        "pom.xml",
        "build.gradle",
        "build.gradle.kts",
        "docker-compose.yml",
        "compose.yml",
        "Makefile",
        "justfile",
        "Justfile",
        "Taskfile.yml",
        "Taskfile.yaml",
        "deno.json",
        "Gemfile",
        "composer.json",
        "index.php",
        "manage.py",
        "main.py",
        "app.py",
    ];
    if MARKERS.iter().any(|marker| folder.join(marker).is_file()) {
        return true;
    }
    if folder.join(".git").exists() {
        return true;
    }
    fs::read_dir(folder)
        .ok()
        .map(|entries| {
            entries.filter_map(|e| e.ok()).any(|entry| {
                entry
                    .path()
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| matches!(ext, "csproj" | "sln"))
            })
        })
        .unwrap_or(false)
}

pub(crate) fn scan_workspace(
    root: &Path,
    max_depth: usize,
) -> Result<Vec<DiscoveredProject>, String> {
    if !root.is_dir() {
        return Err("Choose an existing folder to scan".into());
    }
    let canonical_root = root.canonicalize().map_err(|e| e.to_string())?;
    let mut found = Vec::new();
    let mut visited = HashSet::new();
    let max_depth = max_depth.clamp(1, 5);
    const MAX_RESULTS: usize = 200;

    fn walk(
        dir: &Path,
        depth: usize,
        max_depth: usize,
        is_root: bool,
        visited: &mut HashSet<PathBuf>,
        found: &mut Vec<DiscoveredProject>,
    ) {
        if found.len() >= MAX_RESULTS || depth > max_depth {
            return;
        }
        let Ok(canonical) = dir.canonicalize() else {
            return;
        };
        if !visited.insert(canonical.clone()) {
            return;
        }
        if !is_root && is_project_root(&canonical) {
            let suggestions = detect_in(&canonical).unwrap_or_default();
            let (tech_stack, category, icon) = infer_metadata(&canonical, &suggestions);
            let is_git = canonical.join(".git").exists();
            let name = canonical
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Project".into());
            found.push(DiscoveredProject {
                name,
                path: canonical.to_string_lossy().into_owned(),
                tech_stack,
                category,
                icon,
                is_git,
                suggestions,
            });
            return;
        }
        if depth == max_depth {
            return;
        }
        let Ok(entries) = fs::read_dir(&canonical) else {
            return;
        };
        let mut subdirs: Vec<PathBuf> = entries
            .filter_map(|e| e.ok())
            .filter_map(|entry| {
                let path = entry.path();
                if !path.is_dir() {
                    return None;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') || SKIP_DIRS.contains(&name.as_str()) {
                    return None;
                }
                Some(path)
            })
            .collect();
        subdirs.sort();
        for sub in subdirs {
            if found.len() >= MAX_RESULTS {
                break;
            }
            walk(&sub, depth + 1, max_depth, false, visited, found);
        }
    }

    walk(
        &canonical_root,
        0,
        max_depth,
        true,
        &mut visited,
        &mut found,
    );
    if found.is_empty() && is_project_root(&canonical_root) {
        let suggestions = detect_in(&canonical_root).unwrap_or_default();
        let (tech_stack, category, icon) = infer_metadata(&canonical_root, &suggestions);
        let is_git = canonical_root.join(".git").exists();
        let name = canonical_root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Project".into());
        found.push(DiscoveredProject {
            name,
            path: canonical_root.to_string_lossy().into_owned(),
            tech_stack,
            category,
            icon,
            is_git,
            suggestions,
        });
    }
    found.sort_by_key(|a| a.name.to_lowercase());
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[cfg(windows)]
    #[test]
    fn canonical_workspace_suggestions_use_quoted_plain_windows_paths() {
        let root = TempDir::new();
        let project = root.path().join("Dev's sample project");
        let python = project.join(r".venv\Scripts\python.exe");
        let app = project.join("My app.exe");
        fs::create_dir_all(python.parent().unwrap()).unwrap();
        for file in [&python, &app, &project.join("main.py")] {
            fs::write(file, "").unwrap();
        }
        let saved = project.canonicalize().unwrap();
        let suggestions = detect_in(&saved).unwrap();
        for expected in [python, app] {
            let expected = crate::display_path(&expected.canonicalize().unwrap().to_string_lossy());
            assert!(
                suggestions.iter().any(|suggestion| {
                    crate::command_line::split(&suggestion.command).unwrap() == [expected.as_str()]
                }),
                "Missing command for {expected}"
            );
        }
    }

    #[test]
    fn detects_multiple_project_types() {
        let folder = TempDir::new();
        let folder = folder.path();
        fs::write(folder.join("main.py"), "print('hello')").unwrap();
        fs::write(folder.join("Cargo.toml"), "[package]").unwrap();
        fs::write(folder.join("package.json"), r#"{"scripts":{"dev":"vite"}}"#).unwrap();
        let found = detect_in(folder).unwrap();
        assert!(found.iter().any(|item| item.label == "Python · main.py"));
        assert!(found.iter().any(|item| item.label == "Rust · cargo run"));
        let dev = found.iter().find(|item| item.label == "npm · dev").unwrap();
        assert_eq!(dev.browser_url, "http://localhost:5173");
    }

    #[test]
    fn detects_pnpm_lockfile_and_uv_and_docker() {
        let folder = TempDir::new();
        let folder = folder.path();
        fs::write(folder.join("pnpm-lock.yaml"), "").unwrap();
        fs::write(
            folder.join("package.json"),
            r#"{"scripts":{"dev":"next dev","build":"next build"}}"#,
        )
        .unwrap();
        fs::write(folder.join("uv.lock"), "").unwrap();
        fs::write(folder.join("main.py"), "print(1)").unwrap();
        fs::write(folder.join("docker-compose.yml"), "services: {}").unwrap();
        let found = detect_in(folder).unwrap();
        let dev = found
            .iter()
            .find(|item| item.label == "pnpm · dev")
            .unwrap();
        assert_eq!(dev.browser_url, "http://localhost:3000");
        assert!(found.iter().any(|item| item.label == "uv · main.py"));
        assert!(found.iter().any(|item| item.label == "Docker · compose up"));
    }

    #[test]
    fn servers_and_builds_run_without_a_terminal_but_programs_get_one() {
        let folder = TempDir::new();
        let folder = folder.path();
        fs::write(
            folder.join("package.json"),
            r#"{"scripts":{
                "dev":"vite","dev:api":"node api.js","build":"vite build","test:unit":"vitest",
                "start":"next start","setup":"node setup.js","cli":"node cli.js"
            }}"#,
        )
        .unwrap();
        fs::write(folder.join("main.py"), "input()").unwrap();
        fs::write(folder.join("compose.yml"), "services: {}").unwrap();
        let found = detect_in(folder).unwrap();
        let terminal = |label: &str| {
            found
                .iter()
                .find(|item| item.label == label)
                .unwrap_or_else(|| panic!("missing {label}"))
                .terminal
        };
        for label in [
            "npm · dev",
            "npm · dev:api",
            "npm · build",
            "npm · test:unit",
            "npm · start",
            "Docker · compose up",
        ] {
            assert!(!terminal(label), "{label} should run without a terminal");
        }
        for label in ["npm · setup", "npm · cli", "Python · main.py"] {
            assert!(terminal(label), "{label} may ask for input");
        }
    }

    #[test]
    fn suggestion_order_puts_python_entries_first_and_build_tools_last() {
        let folder = TempDir::new();
        let folder = folder.path();
        for file in ["tool.py", "main.py", "server.js", "App.csproj", "go.mod"] {
            fs::write(folder.join(file), "").unwrap();
        }
        let labels: Vec<_> = detect_in(folder)
            .unwrap()
            .into_iter()
            .map(|s| s.label)
            .collect();
        assert_eq!(
            labels,
            [
                "Python · main.py",
                "Python · tool.py",
                ".NET · App.csproj",
                "Node · server.js",
                "Go · go run .",
            ]
        );
    }

    #[test]
    fn suggests_make_targets_without_variables_or_recipes() {
        let folder = TempDir::new();
        fs::write(
            folder.path().join("Makefile"),
            "# all: comment\nCC := gcc\nURL = http://x\n.PHONY: all test\nall: app\n\techo a: b\n\
             test lint: all\nserve::\n$(OBJ): x.c\n%.o: %.c\nout/app.o: x\ndeploy:\ntest: more\nFLAGS ::= x\n",
        )
        .unwrap();
        let found = detect_in(folder.path()).unwrap();
        let found: Vec<_> = found
            .iter()
            .map(|item| (item.command.as_str(), item.args.as_str(), item.terminal))
            .collect();
        assert_eq!(
            found,
            [
                ("make", "all", false),
                ("make", "test", false),
                ("make", "lint", false),
                ("make", "serve", false),
                ("make", "deploy", true),
            ]
        );
    }

    #[test]
    fn suggests_maven_and_gradle_tasks_with_the_project_wrapper() {
        let folder = TempDir::new();
        let maven = folder.path().join("maven");
        let gradle = folder.path().join("gradle");
        fs::create_dir(&maven).unwrap();
        fs::create_dir(&gradle).unwrap();
        fs::write(
            maven.join("pom.xml"),
            "<artifactId>spring-boot-maven-plugin</artifactId>",
        )
        .unwrap();
        fs::write(
            gradle.join("build.gradle.kts"),
            "plugins {\n    application\n}",
        )
        .unwrap();
        for wrapper in ["gradlew", "gradlew.bat"] {
            fs::write(gradle.join(wrapper), "").unwrap();
        }
        let found = detect_in(&maven).unwrap();
        assert_eq!(found[0].label, "Maven · spring-boot:run");
        assert_eq!(found[0].browser_url, "http://localhost:8080");
        assert!(found[0].command.starts_with("mvn"));
        assert_eq!(found[1].label, "Maven · package");
        let found = detect_in(&gradle).unwrap();
        let labels: Vec<_> = found.iter().map(|item| item.label.as_str()).collect();
        assert_eq!(labels, ["Gradle · run", "Gradle · build"]);
        assert!(found[0].command.contains("gradlew"));
        let projects = scan_workspace(folder.path(), 2).unwrap();
        assert_eq!(projects.len(), 2);
        assert!(projects.iter().all(|project| project.category == "Java"));
    }

    #[test]
    fn workspace_scan_discovers_projects_and_skips_ignored_dirs() {
        let root = TempDir::new();
        let web = root.path().join("alpha-web");
        fs::create_dir_all(web.join("node_modules/nested-pkg")).unwrap();
        fs::write(web.join("package.json"), r#"{"scripts":{"dev":"vite"}}"#).unwrap();
        fs::write(web.join("tsconfig.json"), "{}").unwrap();
        fs::write(web.join("node_modules/nested-pkg/package.json"), "{}").unwrap();

        let rust_app = root.path().join("group").join("beta-cli");
        fs::create_dir_all(&rust_app).unwrap();
        fs::write(rust_app.join("Cargo.toml"), "[package]").unwrap();

        let discovered = scan_workspace(root.path(), 3).unwrap();
        assert_eq!(discovered.len(), 2);
        assert_eq!(discovered[0].name, "alpha-web");
        assert!(discovered[0].tech_stack.contains(&"TypeScript".to_string()));
        assert_eq!(discovered[0].category, "Web");
        assert_eq!(discovered[1].name, "beta-cli");
        assert!(discovered[1].tech_stack.contains(&"Rust".to_string()));
    }
}
