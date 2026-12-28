use std::sync::atomic::{AtomicBool, Ordering};

static OPENED: AtomicBool = AtomicBool::new(false);

pub fn report_panics() {
    let main = std::thread::current().id();
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        default(info);
        if std::thread::current().id() == main && !OPENED.swap(true, Ordering::SeqCst) {
            let reason = info.payload_as_str().unwrap_or("Unexpected error");
            show(&message(&graphics_hint(reason)));
        }
    }));
}

#[cfg(target_os = "linux")]
pub fn require_display() {
    let found = ["WAYLAND_DISPLAY", "WAYLAND_SOCKET", "DISPLAY"]
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()));
    if !found {
        fail("No display was found. Open CodePad from a desktop session.");
    }
}

pub fn window_opened() {
    OPENED.store(true, Ordering::SeqCst);
}

pub fn fail_window(reason: &str) -> ! {
    fail(&graphics_hint(reason))
}

pub fn fail(reason: &str) -> ! {
    OPENED.store(true, Ordering::SeqCst);
    let text = message(reason);
    eprintln!("{text}");
    show(&text);
    std::process::exit(1);
}

fn graphics_hint(reason: &str) -> String {
    let hint = if cfg!(target_os = "linux") {
        "This is often a graphics driver problem. Try installing your graphics card's Vulkan driver (mesa-vulkan-drivers on Ubuntu and Debian)."
    } else {
        "This is often a graphics driver problem. Try updating your graphics driver."
    };
    format!("{}\n\n{hint}", reason.trim())
}

fn message(reason: &str) -> String {
    format!(
        "CodePad couldn't start.\n\n{}\n\nReport a problem: {}/issues",
        reason.trim(),
        env!("CARGO_PKG_REPOSITORY")
    )
}

#[cfg(windows)]
fn show(text: &str) {
    use std::ffi::c_void;
    const MB_ICONERROR: u32 = 0x10;
    const MB_SETFOREGROUND: u32 = 0x1_0000;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(owner: *mut c_void, text: *const u16, title: *const u16, kind: u32) -> i32;
    }
    let wide = |text: &str| -> Vec<u16> {
        text.encode_utf16()
            .filter(|unit| *unit != 0)
            .chain([0])
            .collect()
    };
    let (text, title) = (wide(text), wide("CodePad"));
    let _ = std::thread::spawn(move || unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_ICONERROR | MB_SETFOREGROUND,
        )
    })
    .join();
}

#[cfg(target_os = "macos")]
fn show(text: &str) {
    let _ = std::process::Command::new("/usr/bin/osascript")
        .args(["-e", "on run argv"])
        .args(["-e", "activate"])
        .args([
            "-e",
            "display alert \"CodePad\" message (item 1 of argv) as critical",
        ])
        .args(["-e", "end run", text])
        .output();
}

#[cfg(not(any(windows, target_os = "macos")))]
fn show(text: &str) {
    use std::process::Command;
    let dialogs: [(&str, &[&str]); 2] = [
        (
            "zenity",
            &["--error", "--no-markup", "--title=CodePad", "--text"],
        ),
        ("kdialog", &["--title", "CodePad", "--error"]),
    ];
    for (program, arguments) in dialogs {
        let shown = Command::new(program).args(arguments).arg(text).output();
        if shown.is_ok_and(|output| output.status.success()) {
            return;
        }
    }
    let _ = notify_rust::Notification::new()
        .appname("CodePad")
        .summary("CodePad couldn't start")
        .body(text)
        .show();
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_message_gives_the_reason_and_where_to_report_it() {
        let text = super::message(&super::graphics_hint(
            "failed to initialize graphics: no device\n",
        ));
        assert!(text.contains("failed to initialize graphics: no device\n\n"));
        assert!(text.contains("https://github.com/HunterBaird/CodePad/issues"));
    }
}
