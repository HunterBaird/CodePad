use crate::command_line::quote;
use crate::detect::{Suggestion, suggestion, web_suggestion};
use std::collections::HashSet;
use std::fs;
use std::path::Path;

const MAX_TASKS: usize = 20;

fn read(folder: &Path, names: &[&str]) -> Option<String> {
    names
        .iter()
        .find_map(|name| fs::read_to_string(folder.join(name)).ok())
}

fn is_name(text: &str, extra: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphanumeric())
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || extra.contains(c))
}

pub(crate) fn python_servers(folder: &Path, python: &str, uv: bool) -> Vec<Suggestion> {
    let server = |name: &str, args: String, url: &str| {
        let (command, args) = if uv {
            ("uv", format!("run python {args}"))
        } else {
            (python, args)
        };
        web_suggestion(format!("Python · {name}"), command, &args, false, url)
    };
    let mut found = Vec::new();
    if folder.join("manage.py").is_file() {
        found.push(server(
            "Django server",
            "manage.py runserver".into(),
            "http://localhost:8000",
        ));
    }
    for module in ["main", "app"] {
        let file = format!("{module}.py");
        let Some(source) = read(folder, &[&file]) else {
            continue;
        };
        if let Some(app) = assigned(&source, "FastAPI(") {
            found.push(server(
                &format!("FastAPI · {file}"),
                format!("-m uvicorn {module}:{app} --reload"),
                "http://localhost:8000",
            ));
        } else if let Some(app) = assigned(&source, "Flask(") {
            found.push(server(
                &format!("Flask · {file}"),
                format!("-m flask --app {module}:{app} run --debug"),
                "http://localhost:5000",
            ));
        } else if source.contains("import streamlit") {
            found.push(server(
                &format!("Streamlit · {file}"),
                format!("-m streamlit run {file} --server.headless true"),
                "http://localhost:8501",
            ));
        }
    }
    found
}

fn assigned<'a>(source: &'a str, call: &str) -> Option<&'a str> {
    source.lines().find_map(|line| {
        let (name, value) = line.split_once('=')?;
        let name = name.split(':').next()?.trim_end();
        let value = value.trim_start();
        let called = value.rsplit_once(call).is_some_and(|(module, _)| {
            module.is_empty() || module.ends_with('.') && is_name(module.trim_end_matches('.'), "_")
        });
        (called && is_name(name, "_")).then_some(name)
    })
}

pub(crate) fn cargo(folder: &Path) -> Vec<Suggestion> {
    let Some(manifest) = read(folder, &["Cargo.toml"]) else {
        return Vec::new();
    };
    let run = |args: String| suggestion(format!("Rust · cargo {args}"), "cargo", &args, true);
    let mut found = Vec::new();
    if has_table(&manifest, "[package]") {
        let mut programs = binaries(folder, &manifest);
        if programs.len() < 2 {
            found.push(run("run".into()));
        } else {
            programs.truncate(MAX_TASKS);
            found.extend(programs.iter().map(|name| run(format!("run --bin {name}"))));
        }
    }
    for member in members(folder, &manifest) {
        let Some(manifest) = read(&member, &["Cargo.toml"]) else {
            continue;
        };
        if let Some(name) = names(&manifest, "[package]").next()
            && !binaries(&member, &manifest).is_empty()
            && found.len() < MAX_TASKS
        {
            found.push(run(format!("run -p {name}")));
        }
    }
    if found.is_empty() && !has_table(&manifest, "[workspace]") {
        found.push(run("run".into()));
    }
    found.push(suggestion(
        "Rust · cargo test".into(),
        "cargo",
        "test",
        false,
    ));
    found
}

fn has_table(manifest: &str, table: &str) -> bool {
    manifest.lines().any(|line| line.trim() == table)
}

fn names<'a>(manifest: &'a str, table: &'a str) -> impl Iterator<Item = &'a str> {
    let mut inside = false;
    manifest.lines().filter_map(move |line| {
        let line = line.trim();
        if line.starts_with('[') {
            inside = line == table;
        }
        let (key, value) = line.split_once('=')?;
        (inside && key.trim() == "name").then(|| value.split('"').nth(1))?
    })
}

fn binaries(folder: &Path, manifest: &str) -> Vec<String> {
    let mut found: Vec<String> = names(manifest, "[[bin]]").map(str::to_owned).collect();
    if found.is_empty() && folder.join("src/main.rs").is_file() {
        found.extend(names(manifest, "[package]").next().map(str::to_owned));
    }
    for entry in fs::read_dir(folder.join("src/bin"))
        .into_iter()
        .flatten()
        .flatten()
    {
        let path = entry.path();
        let program = path.extension().is_some_and(|extension| extension == "rs")
            || path.join("main.rs").is_file();
        if let Some(name) = path.file_stem().and_then(|name| name.to_str())
            && program
            && is_name(name, "-_")
            && !found.iter().any(|known| known == name)
        {
            found.push(name.to_owned());
        }
    }
    found.sort();
    found
}

fn members(folder: &Path, manifest: &str) -> Vec<std::path::PathBuf> {
    let list = manifest
        .split_once("[workspace]")
        .and_then(|(_, rest)| rest.split_once("members"))
        .and_then(|(_, rest)| rest.split_once('['))
        .and_then(|(_, rest)| rest.split_once(']'))
        .map_or("", |(list, _)| list);
    let mut found = Vec::new();
    for member in list.split('"').skip(1).step_by(2) {
        match member.strip_suffix("/*") {
            Some(parent) => {
                let mut children: Vec<_> = fs::read_dir(folder.join(parent))
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|entry| entry.path())
                    .collect();
                children.sort();
                found.extend(children);
            }
            None => found.push(folder.join(member)),
        }
    }
    found
}

pub(crate) fn go(folder: &Path) -> Vec<Suggestion> {
    if !folder.join("go.mod").is_file() {
        return Vec::new();
    }
    let run = |target: &str| {
        suggestion(
            format!("Go · go run {target}"),
            "go",
            &format!("run {}", quote(target)),
            true,
        )
    };
    let mut commands: Vec<_> = fs::read_dir(folder.join("cmd"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().join("main.go").is_file())
        .map(|entry| run(&format!("./cmd/{}", entry.file_name().to_string_lossy())))
        .take(MAX_TASKS)
        .collect();
    commands.sort_by(|a, b| a.label.cmp(&b.label));
    if commands.is_empty() || folder.join("main.go").is_file() {
        commands.insert(0, run("."));
    }
    commands
}

pub(crate) fn web_servers(folder: &Path) -> Vec<Suggestion> {
    let server = |label: &str, command: &str, args: &str, url: &str| {
        web_suggestion(label.into(), command, args, false, url)
    };
    let mut found = Vec::new();
    if folder.join("bin/rails").is_file() {
        found.push(server(
            "Ruby · Rails server",
            "ruby",
            "bin/rails server",
            "http://localhost:3000",
        ));
    }
    if folder.join("artisan").is_file() {
        found.push(server(
            "PHP · Laravel server",
            "php",
            "artisan serve",
            "http://localhost:8000",
        ));
    } else if let Some(args) = [
        ("public/index.php", "-S localhost:8000 -t public"),
        ("index.php", "-S localhost:8000"),
    ]
    .into_iter()
    .find_map(|(file, args)| folder.join(file).is_file().then_some(args))
    {
        found.push(server(
            "PHP · built-in server",
            "php",
            args,
            "http://localhost:8000",
        ));
    }
    found
}

pub(crate) fn task_runners(folder: &Path, unattended: impl Fn(&str) -> bool) -> Vec<Suggestion> {
    let mut found = Vec::new();
    let mut add = |tool: &str, command: &str, prefix: &str, tasks: Vec<String>| {
        let mut seen = HashSet::new();
        for name in tasks
            .into_iter()
            .filter(|name| seen.insert(name.clone()))
            .take(MAX_TASKS)
        {
            found.push(suggestion(
                format!("{tool} · {name}"),
                command,
                &format!("{prefix}{name}"),
                !unattended(&name),
            ));
        }
    };
    let deno = read(folder, &["deno.json", "deno.jsonc"])
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|json| Some(json.get("tasks")?.as_object()?.keys().cloned().collect()));
    add("Deno", "deno", "task ", deno.unwrap_or_default());
    if let Some(text) = read(folder, &["justfile", "Justfile", ".justfile"]) {
        add(
            "Just",
            "just",
            "",
            text.lines().filter_map(recipe).map(str::to_owned).collect(),
        );
    }
    if let Some(text) = read(folder, &["Taskfile.yml", "Taskfile.yaml"]) {
        add("Task", "task", "", taskfile(&text));
    }
    found
}

fn recipe(line: &str) -> Option<&str> {
    let line = line.strip_prefix('@').unwrap_or(line);
    let (head, rest) = line.split_once(':')?;
    if rest.starts_with('=') {
        return None;
    }
    let mut words = head.split(' ').filter(|word| !word.is_empty());
    let name = words.next().filter(|name| line.starts_with(name))?;
    let optional = words.all(|word| word.starts_with('*') || word.contains('='));
    (optional && is_name(name, "-_")).then_some(name)
}

fn taskfile(text: &str) -> Vec<String> {
    let mut indent = None;
    text.lines()
        .skip_while(|line| line.trim_end() != "tasks:")
        .skip(1)
        .take_while(|line| line.is_empty() || line.starts_with([' ', '#']))
        .filter_map(|line| {
            let name = line.trim_start();
            if name.is_empty() || name.starts_with('#') {
                return None;
            }
            let depth = line.len() - name.len();
            if depth != *indent.get_or_insert(depth) {
                return None;
            }
            let name = name.split_once(": ").map_or(name, |(name, _)| name);
            let name = name
                .trim_end()
                .trim_end_matches(':')
                .trim_matches(['"', '\'']);
            is_name(name, "-_:.").then(|| name.to_owned())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::detect::detect_in;
    use crate::test_support::TempDir;
    use std::fs;

    fn commands(files: &[(&str, &str)]) -> Vec<String> {
        let folder = TempDir::new();
        for (name, text) in files {
            let path = folder.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        detect_in(folder.path())
            .unwrap()
            .into_iter()
            .map(|item| {
                let mut line = format!("{} {}", item.command, item.args);
                if !item.browser_url.is_empty() {
                    line.push_str(&format!(" -> {}", item.browser_url));
                }
                line.trim().to_owned()
            })
            .collect()
    }

    #[test]
    fn python_frameworks_come_before_their_plain_scripts() {
        let python = if cfg!(windows) { "py" } else { "python3" };
        let found = commands(&[
            (
                "main.py",
                "from fastapi import FastAPI\napi: FastAPI = FastAPI(title='x')\n",
            ),
            ("app.py", "import flask\napp = flask.Flask(__name__)\n"),
            ("manage.py", ""),
        ]);
        assert_eq!(
            found[..3],
            [
                format!("{python} manage.py runserver -> http://localhost:8000"),
                format!("{python} -m uvicorn main:api --reload -> http://localhost:8000"),
                format!("{python} -m flask --app app:app run --debug -> http://localhost:5000"),
            ]
        );
        assert!(found.contains(&format!("{python} main.py")));
        assert!(!found.contains(&format!("{python} manage.py")));
        let uv = commands(&[("uv.lock", ""), ("manage.py", "")]);
        assert_eq!(
            uv,
            ["uv run python manage.py runserver -> http://localhost:8000"]
        );
        assert_eq!(commands(&[("main.py", "print('FastAPI(')")]).len(), 1);
    }

    #[test]
    fn cargo_and_go_list_each_program() {
        assert_eq!(
            commands(&[
                ("Cargo.toml", "[package]\nname = \"one\""),
                ("src/main.rs", "")
            ]),
            ["cargo run", "cargo test"]
        );
        assert_eq!(
            commands(&[
                (
                    "Cargo.toml",
                    "[package]\nname = \"one\"\n[dependencies]\nserde = \"1\""
                ),
                ("src/main.rs", ""),
                ("src/bin/extra.rs", ""),
            ]),
            ["cargo run --bin extra", "cargo run --bin one", "cargo test"]
        );
        assert_eq!(
            commands(&[
                (
                    "Cargo.toml",
                    "[workspace]\nmembers = [\n  \"crates/*\",\n  \"tool\",\n]"
                ),
                ("crates/app/Cargo.toml", "[package]\nname = \"my-app\""),
                ("crates/app/src/main.rs", ""),
                ("crates/core/Cargo.toml", "[package]\nname = \"core\""),
                ("crates/core/src/lib.rs", ""),
                (
                    "tool/Cargo.toml",
                    "[package]\nname = \"tool\"\n[[bin]]\nname = \"t\""
                ),
            ]),
            ["cargo run -p my-app", "cargo run -p tool", "cargo test"]
        );
        assert_eq!(
            commands(&[
                ("go.mod", ""),
                ("cmd/web/main.go", ""),
                ("cmd/api/main.go", "")
            ]),
            ["go run ./cmd/api", "go run ./cmd/web"]
        );
    }

    #[test]
    fn task_files_list_what_runs_without_arguments() {
        assert_eq!(
            commands(&[(
                "justfile",
                "set shell := [\"sh\"]\nname := 'x'\n# note: no\n@dev:\n  echo a: b\nbuild target='all': dev\n  x\ndeploy env:\n  x\n_hidden:\n  x\ntest *args:\n  x\n"
            )]),
            ["just dev", "just build", "just test"]
        );
        assert_eq!(
            commands(&[(
                "Taskfile.yml",
                "version: '3'\nvars:\n  a: b\ntasks:\n  # note\n  dev:\n    cmds:\n      - x\n\n  'docs:serve':\n    cmd: y\n  lint: golangci-lint run\nother:\n  no:\n"
            )]),
            ["task dev", "task docs:serve", "task lint"]
        );
        assert_eq!(
            commands(&[("deno.json", r#"{"tasks":{"dev":"deno run main.ts"}}"#)]),
            ["deno task dev"]
        );
    }

    #[test]
    fn ruby_and_php_sites_get_a_server() {
        assert_eq!(
            commands(&[("Gemfile", ""), ("bin/rails", "")]),
            ["ruby bin/rails server -> http://localhost:3000"]
        );
        assert_eq!(
            commands(&[("artisan", ""), ("public/index.php", "")]),
            ["php artisan serve -> http://localhost:8000"]
        );
        assert_eq!(
            commands(&[("public/index.php", "")]),
            ["php -S localhost:8000 -t public -> http://localhost:8000"]
        );
    }

    #[test]
    fn web_addresses_use_the_port_the_project_sets() {
        let script = |body: &str| format!(r#"{{"scripts":{{"dev":"{body}"}}}}"#);
        for (body, config, port) in [
            ("vite --port 4000", "", 4000),
            ("next dev -p 3001", "", 3001),
            ("PORT=8080 node server.js", "", 8080),
            ("vite", "export default { server: { port: 5999 } }", 5999),
            ("vite", "", 5173),
        ] {
            let found = commands(&[("package.json", &script(body)), ("vite.config.ts", config)]);
            assert!(
                found[0].ends_with(&format!("-> http://localhost:{port}")),
                "{body}: {found:?}"
            );
        }
        let settings = "\u{feff}{\"profiles\":{\"iis\":{},\"web\":{\"applicationUrl\":\"https://localhost:7001;http://localhost:5001\"}}}";
        let found = commands(&[
            ("Site.csproj", ""),
            ("Properties/launchSettings.json", settings),
        ]);
        assert_eq!(
            found,
            ["dotnet run --project Site.csproj -> http://localhost:5001"]
        );
    }
}
