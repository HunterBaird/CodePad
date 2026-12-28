
use std::ffi::c_void;
use std::time::{Duration, Instant};

type Handle = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Coord {
    x: i16,
    y: i16,
}
#[repr(C)]
#[derive(Default)]
struct SmallRect {
    left: i16,
    top: i16,
    right: i16,
    bottom: i16,
}
#[repr(C)]
#[derive(Default)]
struct ScreenInfo {
    size: Coord,
    cursor: Coord,
    attributes: u16,
    window: SmallRect,
    largest: Coord,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct KeyEvent {
    down: i32,
    repeat: u16,
    key: u16,
    scan: u16,
    character: u16,
    control: u32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct InputRecord {
    kind: u16,
    key: KeyEvent,
}

#[link(name = "kernel32")]
extern "system" {
    fn FreeConsole() -> i32;
    fn AttachConsole(pid: u32) -> i32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: *const c_void,
        disposition: u32,
        flags: u32,
        template: Handle,
    ) -> Handle;
    fn WriteConsoleInputW(
        input: Handle,
        records: *const InputRecord,
        count: u32,
        written: *mut u32,
    ) -> i32;
    fn GetConsoleScreenBufferInfo(output: Handle, info: *mut ScreenInfo) -> i32;
    fn ReadConsoleOutputCharacterW(
        output: Handle,
        text: *mut u16,
        length: u32,
        origin: Coord,
        read: *mut u32,
    ) -> i32;
    fn SetConsoleCtrlHandler(handler: *const c_void, add: i32) -> i32;
    fn GenerateConsoleCtrlEvent(event: u32, group: u32) -> i32;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
    fn WaitForSingleObject(handle: Handle, milliseconds: u32) -> u32;
    fn CloseHandle(handle: Handle) -> i32;
}
#[link(name = "user32")]
extern "system" {
    fn VkKeyScanW(character: u16) -> i16;
    fn MapVirtualKeyW(code: u32, kind: u32) -> u32;
}

const TIMEOUT: Duration = Duration::from_secs(20);

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let pid: u32 = match args.first().and_then(|pid| pid.parse().ok()) {
        Some(pid) => pid,
        None => fail("usage: console-driver <pid> <step>..."),
    };
    attach(pid);
    let input = open("CONIN$");
    let output = open("CONOUT$");
    for step in &args[1..] {
        if let Some(text) = step.strip_prefix("expect=") {
            expect(output, text);
        } else if let Some(text) = step.strip_prefix("type=") {
            type_line(input, text);
        } else if step == "ctrl-c" {
            unsafe {
                SetConsoleCtrlHandler(std::ptr::null(), 1);
                if GenerateConsoleCtrlEvent(0, 0) == 0 {
                    fail(&format!(
                        "Ctrl+C failed: {}",
                        std::io::Error::last_os_error()
                    ));
                }
            }
        } else if step == "wait-exit" {
            wait_exit(pid);
        } else {
            fail(&format!("unknown step: {step}"));
        }
    }
}

fn fail(message: &str) -> ! {
    eprintln!("console-driver: {message}");
    std::process::exit(1);
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn attach(pid: u32) {
    unsafe { FreeConsole() };
    let deadline = Instant::now() + TIMEOUT;
    while unsafe { AttachConsole(pid) } == 0 {
        if Instant::now() > deadline {
            fail(&format!(
                "could not attach to the console of process {pid}: {}",
                std::io::Error::last_os_error()
            ));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn open(name: &str) -> Handle {
    let handle = unsafe {
        CreateFileW(
            wide(name).as_ptr(),
            0x8000_0000 | 0x4000_0000,
            0x1 | 0x2,
            std::ptr::null(),
            3,
            0,
            std::ptr::null_mut(),
        )
    };
    if handle.is_null() || handle as isize == -1 {
        fail(&format!(
            "could not open {name}: {}",
            std::io::Error::last_os_error()
        ));
    }
    handle
}

fn screen(output: Handle) -> String {
    let mut info = ScreenInfo::default();
    if unsafe { GetConsoleScreenBufferInfo(output, &mut info) } == 0 {
        return String::new();
    }
    let length = info.size.x.max(0) as u32 * (info.cursor.y.max(0) as u32 + 1);
    let mut text = vec![0u16; length as usize];
    let mut read = 0;
    unsafe {
        ReadConsoleOutputCharacterW(
            output,
            text.as_mut_ptr(),
            length,
            Coord { x: 0, y: 0 },
            &mut read,
        )
    };
    text.truncate(read as usize);
    String::from_utf16_lossy(&text)
}

fn expect(output: Handle, wanted: &str) {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let text = screen(output);
        if text.contains(wanted) {
            return;
        }
        if Instant::now() > deadline {
            let shown: Vec<&str> = text
                .split("  ")
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .collect();
            fail(&format!(
                "\"{wanted}\" never appeared on screen. Screen text: {}",
                shown.join(" | ")
            ));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn key(character: u16, down: bool) -> InputRecord {
    let (key, shift) = match character {
        13 => (0x0D, false),
        _ => {
            let scan = unsafe { VkKeyScanW(character) };
            if scan == -1 {
                (0, false)
            } else {
                ((scan & 0xFF) as u16, scan & 0x100 != 0)
            }
        }
    };
    InputRecord {
        kind: 1,
        key: KeyEvent {
            down: down as i32,
            repeat: 1,
            key,
            scan: unsafe { MapVirtualKeyW(key as u32, 0) } as u16,
            character,
            control: if shift { 0x10 } else { 0 },
        },
    }
}

fn type_line(input: Handle, text: &str) {
    let records: Vec<InputRecord> = text
        .encode_utf16()
        .chain(Some(13))
        .flat_map(|character| [key(character, true), key(character, false)])
        .collect();
    let mut sent = 0;
    while sent < records.len() {
        let mut written = 0;
        let rest = &records[sent..];
        if unsafe { WriteConsoleInputW(input, rest.as_ptr(), rest.len() as u32, &mut written) } == 0
        {
            fail(&format!(
                "typing failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        sent += written as usize;
    }
}

fn wait_exit(pid: u32) {
    let process = unsafe { OpenProcess(0x0010_0000, 0, pid) };
    if process.is_null() {
        return;
    }
    let result = unsafe { WaitForSingleObject(process, TIMEOUT.as_millis() as u32) };
    unsafe { CloseHandle(process) };
    if result != 0 {
        fail(&format!("process {pid} did not exit"));
    }
}
