
use std::io::{BufRead, IsTerminal, Write};
use std::path::PathBuf;
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("quiz") => quiz(),
        Some("serve") => serve(&args[1..]),
        Some("progress") => progress(),
        Some("fail") => fail(),
        _ => {
            eprintln!("Usage: session-lab quiz | serve [--child] [--seconds N] | progress | fail");
            ExitCode::from(64)
        }
    }
}

fn record(name: &str, contents: &str) {
    if let Some(folder) = std::env::var_os("SESSION_LAB_RECORD") {
        let path = PathBuf::from(folder).join(name);
        let partial = path.with_extension("partial");
        if std::fs::write(&partial, contents).is_ok() {
            let _ = std::fs::rename(&partial, &path);
        }
    }
}

fn ask(prompt: &str) -> Option<String> {
    print!("{prompt}");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    match std::io::stdin().lock().read_line(&mut line) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(line.trim().to_owned()),
    }
}

fn quiz() -> ExitCode {
    let console = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    record("quiz-pid", &std::process::id().to_string());
    println!("Session lab · interactive input");
    let no_input = || {
        eprintln!(
            "\nNo keyboard input reached this program. Turn on \"Run in external terminal\" for this profile."
        );
        ExitCode::from(2)
    };
    let Some(name) = ask("What's your name? ") else {
        return no_input();
    };
    let number = loop {
        let Some(answer) = ask("Pick a number from 1 to 10: ") else {
            return no_input();
        };
        match answer.parse::<u32>() {
            Ok(number @ 1..=10) => break number,
            _ => println!("\"{answer}\" is not a number from 1 to 10. Try again."),
        }
    };
    let name = if name.is_empty() {
        "friend".to_owned()
    } else {
        name
    };
    println!("Thanks, {name}! {number} doubled is {}.", number * 2);
    record(
        "quiz-answers",
        &format!("{name}\n{number}\nconsole={console}\n"),
    );
    ExitCode::SUCCESS
}

fn serve(args: &[String]) -> ExitCode {
    let role = if args.iter().any(|a| a == "--as-child") {
        "child"
    } else {
        "serve"
    };
    let limit = args
        .iter()
        .position(|a| a == "--seconds")
        .and_then(|i| args.get(i + 1))
        .and_then(|s| s.parse::<u64>().ok())
        .map(Duration::from_secs);
    record(&format!("{role}-pid"), &std::process::id().to_string());
    let mut child = None;
    if args.iter().any(|a| a == "--child") {
        let mut command = Command::new(std::env::current_exe().expect("own path"));
        command.args(["serve", "--as-child"]);
        if let Some(limit) = limit {
            command.args(["--seconds", &limit.as_secs().to_string()]);
        }
        match command.spawn() {
            Ok(spawned) => {
                println!("Started a child process (PID {}).", spawned.id());
                child = Some(spawned);
            }
            Err(error) => {
                eprintln!("Could not start the child process: {error}");
                return ExitCode::from(1);
            }
        }
    }
    if role == "serve" {
        println!(
            "Session lab · long-running program (PID {}).",
            std::process::id()
        );
        println!("Stop it from CodePad, or press Ctrl+C in its terminal.");
    }
    let started = Instant::now();
    let mut beats = 0u64;
    loop {
        beats += 1;
        record(&format!("{role}-beat"), &beats.to_string());
        if role == "serve" && beats.is_multiple_of(10) {
            println!("Still running · {}s", beats / 10);
        }
        if limit.is_some_and(|limit| started.elapsed() >= limit) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    if let Some(mut child) = child {
        let _ = child.wait();
    }
    if role == "serve" {
        println!("Time limit reached. Finished.");
    }
    ExitCode::SUCCESS
}

fn progress() -> ExitCode {
    println!("Session lab · progress output");
    for step in 0..=20 {
        print!(
            "\rDownloading assets [{:<20}] {:>3}%",
            "#".repeat(step),
            step * 5
        );
        let _ = std::io::stdout().flush();
        std::thread::sleep(Duration::from_millis(60));
    }
    println!("\n\x1b[32mDone.\x1b[0m All assets are ready.");
    record("progress-done", "100");
    ExitCode::SUCCESS
}

fn fail() -> ExitCode {
    println!("Session lab · a program that fails");
    println!("Connecting to the database…");
    eprintln!("\x1b[1;31merror:\x1b[0m could not connect to \x1b[38;5;208mlocalhost:5432\x1b[0m");
    eprintln!("\x1b[38;2;250;200;60mhint:\x1b[0m this failure is on purpose (exit code 7)");
    ExitCode::from(7)
}
