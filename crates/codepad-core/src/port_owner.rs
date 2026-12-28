pub(crate) fn describe(port: u16) -> Option<String> {
    let (pid, name) = find(port)?;
    Some(match name {
        Some(name) => format!("{name} (process {pid})"),
        None => format!("process {pid}"),
    })
}

#[cfg(windows)]
fn find(port: u16) -> Option<(u32, Option<String>)> {
    const AF_INET: u32 = 2;
    const AF_INET6: u32 = 23;
    [(AF_INET, 6, 2, 5), (AF_INET6, 14, 5, 13)]
        .into_iter()
        .find_map(|(family, size, port_at, pid_at)| {
            let table = listeners(family)?;
            let count = *table.first()? as usize;
            table[1..]
                .chunks_exact(size)
                .take(count)
                .find(|row| u16::from_be(row[port_at] as u16) == port)
                .map(|row| row[pid_at])
        })
        .map(|pid| (pid, process_name(pid)))
}

#[cfg(windows)]
fn listeners(family: u32) -> Option<Vec<u32>> {
    use std::ffi::c_void;
    const TCP_TABLE_OWNER_PID_LISTENER: u32 = 3;
    const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
    #[link(name = "iphlpapi")]
    unsafe extern "system" {
        fn GetExtendedTcpTable(
            table: *mut c_void,
            size: *mut u32,
            order: i32,
            family: u32,
            class: u32,
            reserved: u32,
        ) -> u32;
    }
    let mut table: Vec<u32> = Vec::new();
    for _ in 0..5 {
        let mut size = (table.len() * 4) as u32;
        let result = unsafe {
            GetExtendedTcpTable(
                table.as_mut_ptr().cast(),
                &mut size,
                0,
                family,
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        match result {
            0 if !table.is_empty() => return Some(table),
            0 | ERROR_INSUFFICIENT_BUFFER => table.resize(size as usize / 4 + 64, 0),
            _ => return None,
        }
    }
    None
}

#[cfg(windows)]
fn process_name(pid: u32) -> Option<String> {
    use std::ffi::c_void;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
        fn QueryFullProcessImageNameW(
            process: *mut c_void,
            flags: u32,
            name: *mut u16,
            size: *mut u32,
        ) -> i32;
    }
    let mut buffer = [0u16; 1024];
    let mut size = buffer.len() as u32;
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return None;
    }
    let process = unsafe { OwnedHandle::from_raw_handle(process) };
    let found = unsafe {
        QueryFullProcessImageNameW(process.as_raw_handle(), 0, buffer.as_mut_ptr(), &mut size)
    };
    let path = (found != 0).then(|| String::from_utf16_lossy(&buffer[..size as usize]))?;
    path.rsplit('\\').next().map(str::to_owned)
}

#[cfg(unix)]
fn find(port: u16) -> Option<(u32, Option<String>)> {
    let output = std::process::Command::new("lsof")
        .args(["-nP", "-sTCP:LISTEN", "-Fpc", &format!("-iTCP:{port}")])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    parse_lsof(&String::from_utf8_lossy(&output.stdout))
}

#[cfg(any(unix, test))]
fn parse_lsof(output: &str) -> Option<(u32, Option<String>)> {
    let mut lines = output.lines();
    let pid = lines.find_map(|line| line.strip_prefix('p')?.parse().ok())?;
    let name = lines
        .take_while(|line| !line.starts_with('p'))
        .find_map(|line| line.strip_prefix('c'))
        .map(str::to_owned);
    Some((pid, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_first_process_from_lsof() {
        assert_eq!(
            parse_lsof("p812\ncnode\nf23\np900\ncruby\n"),
            Some((812, Some("node".into())))
        );
        assert_eq!(parse_lsof("p812\np900\ncruby\n"), Some((812, None)));
        assert_eq!(parse_lsof(""), None);
    }

    #[cfg(windows)]
    #[test]
    fn finds_this_process_on_ipv4_and_ipv6() {
        for address in ["127.0.0.1:0", "[::1]:0"] {
            let listener = std::net::TcpListener::bind(address).unwrap();
            let port = listener.local_addr().unwrap().port();
            let (pid, name) = find(port).unwrap();
            assert_eq!(pid, std::process::id(), "{address}");
            assert!(name.unwrap().starts_with("codepad_core"));
        }
    }
}
