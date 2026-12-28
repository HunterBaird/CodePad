use std::ffi::c_void;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::ExitStatusExt;
use std::process::ExitStatus;
use std::ptr;

#[repr(C)]
#[derive(Default)]
struct StartupInfo {
    size: u32,
    reserved: *mut u16,
    desktop: *mut u16,
    title: *mut u16,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    columns: u32,
    rows: u32,
    fill: u32,
    flags: u32,
    show: u16,
    reserved_size: u16,
    reserved_bytes: *mut u8,
    stdin: *mut c_void,
    stdout: *mut c_void,
    stderr: *mut c_void,
}
#[repr(C)]
#[derive(Default)]
struct ProcessInfo {
    process: *mut c_void,
    thread: *mut c_void,
    pid: u32,
    tid: u32,
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateProcessW(
        application: *const u16,
        command: *mut u16,
        process_attributes: *const c_void,
        thread_attributes: *const c_void,
        inherit: i32,
        flags: u32,
        environment: *const c_void,
        directory: *const u16,
        startup: *const StartupInfo,
        process: *mut ProcessInfo,
    ) -> i32;
    fn WaitForSingleObject(handle: *mut c_void, timeout: u32) -> u32;
    fn GetExitCodeProcess(handle: *mut c_void, code: *mut u32) -> i32;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
    fn TerminateProcess(handle: *mut c_void, code: u32) -> i32;
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> *mut c_void;
    fn Process32FirstW(snapshot: *mut c_void, entry: *mut ProcessEntry) -> i32;
    fn Process32NextW(snapshot: *mut c_void, entry: *mut ProcessEntry) -> i32;
}

#[repr(C)]
struct ProcessEntry {
    size: u32,
    usage: u32,
    pid: u32,
    heap: usize,
    module: u32,
    threads: u32,
    parent: u32,
    priority: i32,
    flags: u32,
    exe: [u16; 260],
}

fn child_processes(pid: u32) -> io::Result<Vec<u32>> {
    let raw = unsafe { CreateToolhelp32Snapshot(0x2, 0) };
    if raw as isize == -1 {
        return Err(io::Error::last_os_error());
    }
    let snapshot = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut entry = ProcessEntry {
        size: size_of::<ProcessEntry>() as u32,
        usage: 0,
        pid: 0,
        heap: 0,
        module: 0,
        threads: 0,
        parent: 0,
        priority: 0,
        flags: 0,
        exe: [0; 260],
    };
    let mut children = Vec::new();
    let mut more = unsafe { Process32FirstW(snapshot.as_raw_handle(), &mut entry) } != 0;
    while more {
        let length = entry
            .exe
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.exe.len());
        let name = String::from_utf16_lossy(&entry.exe[..length]);
        if entry.parent == pid && entry.pid != pid && !name.eq_ignore_ascii_case("conhost.exe") {
            children.push(entry.pid);
        }
        more = unsafe { Process32NextW(snapshot.as_raw_handle(), &mut entry) } != 0;
    }
    Ok(children)
}

pub(crate) fn stop_terminal(shell: u32) -> Result<(), String> {
    let raw = unsafe { OpenProcess(0x0001 | 0x1000, 0, shell) };
    if raw.is_null() {
        return crate::platform::stop_process_tree(shell);
    }
    let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
    for child in child_processes(shell).unwrap_or_default() {
        let _ = crate::platform::stop_process_tree(child);
    }
    if unsafe { TerminateProcess(handle.as_raw_handle(), 0) } == 0
        && unsafe { WaitForSingleObject(handle.as_raw_handle(), 0) } != 0
    {
        return crate::platform::stop_process_tree(shell);
    }
    Ok(())
}

pub(crate) struct ConsoleProcess {
    handle: OwnedHandle,
    pid: u32,
}
impl ConsoleProcess {
    pub(crate) fn id(&self) -> u32 {
        self.pid
    }
    pub(crate) fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        match unsafe { WaitForSingleObject(self.handle.as_raw_handle(), 0) } {
            258 => Ok(None),
            0 => {
                let mut code = 0;
                if unsafe { GetExitCodeProcess(self.handle.as_raw_handle(), &mut code) } == 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(Some(ExitStatus::from_raw(code)))
            }
            _ => Err(io::Error::last_os_error()),
        }
    }
    pub(crate) fn wait(&mut self) -> io::Result<ExitStatus> {
        if unsafe { WaitForSingleObject(self.handle.as_raw_handle(), u32::MAX) } != 0 {
            return Err(io::Error::last_os_error());
        }
        self.try_wait()?
            .ok_or_else(|| io::Error::other("Console process did not finish"))
    }
}

pub(crate) fn encode_script(script: &str) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut output = String::new();
    for chunk in bytes.chunks(3) {
        let n = ((chunk[0] as u32) << 16)
            | ((chunk.get(1).copied().unwrap_or(0) as u32) << 8)
            | chunk.get(2).copied().unwrap_or(0) as u32;
        output.push(ALPHABET[((n >> 18) & 63) as usize] as char);
        output.push(ALPHABET[((n >> 12) & 63) as usize] as char);
        output.push(if chunk.len() > 1 {
            ALPHABET[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        output.push(if chunk.len() > 2 {
            ALPHABET[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    output
}

pub(crate) fn attach(pid: u32) -> io::Result<ConsoleProcess> {
    let raw = unsafe { OpenProcess(0x1000 | 0x100000, 0, pid) };
    if raw.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(ConsoleProcess {
        handle: unsafe { OwnedHandle::from_raw_handle(raw) },
        pid,
    })
}

pub(crate) fn powershell_path() -> Result<String, String> {
    let root = std::env::var_os("SystemRoot").ok_or("Windows system folder unavailable")?;
    Ok(std::path::PathBuf::from(root)
        .join("System32/WindowsPowerShell/v1.0/powershell.exe")
        .to_string_lossy()
        .into())
}

pub(crate) fn cmd_path() -> String {
    std::env::var_os("SystemRoot").map_or_else(
        || "cmd.exe".into(),
        |root| {
            let path = std::path::PathBuf::from(root).join("System32/cmd.exe");
            path.to_string_lossy().into_owned()
        },
    )
}

#[cfg(test)]
pub(crate) fn spawn(script: &str) -> io::Result<ConsoleProcess> {
    spawn_program(
        &powershell_path().map_err(io::Error::other)?,
        &[
            "-NoLogo".into(),
            "-NoProfile".into(),
            "-NoExit".into(),
            "-EncodedCommand".into(),
            encode_script(script),
        ],
    )
}

pub(crate) fn quote_arg(value: &str) -> String {
    let mut result = String::from("\"");
    let mut slashes = 0;
    for c in value.chars() {
        if c == '\\' {
            slashes += 1;
            continue;
        }
        if c == '"' {
            result.push_str(&"\\".repeat(slashes * 2 + 1));
        } else {
            result.push_str(&"\\".repeat(slashes));
        }
        result.push(c);
        slashes = 0;
    }
    result.push_str(&"\\".repeat(slashes * 2));
    result.push('"');
    result
}

pub(crate) fn spawn_program(executable: &str, args: &[String]) -> io::Result<ConsoleProcess> {
    let command = std::iter::once(executable)
        .chain(args.iter().map(String::as_str))
        .map(quote_arg)
        .collect::<Vec<_>>()
        .join(" ");
    let executable = std::path::Path::new(executable);
    let mut command: Vec<u16> = command.encode_utf16().chain(Some(0)).collect();
    if command.len() > 32767 {
        return Err(io::Error::other(
            "Terminal command exceeds Windows' command-line limit",
        ));
    }
    let application: Vec<u16> = executable
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    let mut variables: Vec<_> = std::env::vars_os()
        .filter(|(key, _)| !key.to_string_lossy().eq_ignore_ascii_case("PSModulePath"))
        .collect();
    variables.sort_by_key(|(key, _)| key.to_string_lossy().to_uppercase());
    let mut environment = Vec::new();
    for (key, value) in variables {
        environment.extend(key.encode_wide());
        environment.push(b'=' as u16);
        environment.extend(value.encode_wide());
        environment.push(0);
    }
    environment.push(0);
    let startup = StartupInfo {
        size: size_of::<StartupInfo>() as u32,
        ..Default::default()
    };
    let mut info = ProcessInfo::default();
    let success = unsafe {
        CreateProcessW(
            application.as_ptr(),
            command.as_mut_ptr(),
            ptr::null(),
            ptr::null(),
            0,
            0x10 | 0x400,
            environment.as_ptr().cast(),
            ptr::null(),
            &startup,
            &mut info,
        )
    };
    if success == 0 {
        return Err(io::Error::last_os_error());
    }
    let handle = unsafe { OwnedHandle::from_raw_handle(info.process) };
    drop(unsafe { OwnedHandle::from_raw_handle(info.thread) });
    Ok(ConsoleProcess {
        handle,
        pid: info.pid,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn encodes_utf16_script_for_powershell() {
        assert_eq!(encode_script(""), "");
        assert_eq!(encode_script("a"), "YQA=");
        assert_eq!(encode_script("abc"), "YQBiAGMA");
    }
}
