use serde::Serialize;
use socket2::{Domain, Socket, Type};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;
use url::{Host, Url};

const CONNECT_TIMEOUT: Duration = Duration::from_millis(200);

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortConflict {
    pub port: u16,
    pub owner: Option<String>,
    pub program: Option<String>,
}

pub(crate) fn local_target(address: &str) -> Option<(Vec<IpAddr>, u16)> {
    let url = Url::parse(address.trim()).ok()?;
    let port = url.port_or_known_default()?;
    let addresses = match url.host()? {
        Host::Domain(name) if name.eq_ignore_ascii_case("localhost") => vec![
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V6(Ipv6Addr::LOCALHOST),
        ],
        Host::Ipv4(ip) if ip.is_loopback() => vec![IpAddr::V4(ip)],
        Host::Ipv6(ip) if ip.is_loopback() => vec![IpAddr::V6(ip)],
        _ => return None,
    };
    Some((addresses, port))
}

pub(crate) fn accepting(addresses: &[IpAddr], port: u16) -> bool {
    addresses
        .iter()
        .any(|ip| connects(SocketAddr::new(*ip, port)).is_ok())
}

fn connects(address: SocketAddr) -> std::io::Result<()> {
    let socket = Socket::new(Domain::for_address(address), Type::STREAM, None)?;
    #[cfg(windows)]
    fail_fast(&socket);
    socket.connect_timeout(&address.into(), CONNECT_TIMEOUT)
}

#[cfg(windows)]
fn fail_fast(socket: &Socket) {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawSocket;
    const SIO_TCP_INITIAL_RTO: u32 = 0x9800_0011;
    #[repr(C)]
    struct InitialRto {
        rtt: u16,
        max_syn_retransmissions: u8,
    }
    #[link(name = "ws2_32")]
    unsafe extern "system" {
        fn WSAIoctl(
            socket: usize,
            code: u32,
            input: *const c_void,
            input_size: u32,
            output: *mut c_void,
            output_size: u32,
            returned: *mut u32,
            overlapped: *mut c_void,
            completion: *const c_void,
        ) -> i32;
    }
    let parameters = InitialRto {
        rtt: u16::MAX,
        max_syn_retransmissions: u8::MAX - 1,
    };
    let mut returned = 0;
    unsafe {
        WSAIoctl(
            socket.as_raw_socket() as usize,
            SIO_TCP_INITIAL_RTO,
            (&raw const parameters).cast(),
            size_of::<InitialRto>() as u32,
            std::ptr::null_mut(),
            0,
            &mut returned,
            std::ptr::null_mut(),
            std::ptr::null(),
        );
    }
}

pub(crate) fn busy_port(address: &str) -> Option<u16> {
    let (addresses, port) = local_target(address)?;
    accepting(&addresses, port).then_some(port)
}

pub(crate) fn conflict(app: &crate::Core, address: &str) -> Result<Option<PortConflict>, String> {
    let Some(port) = busy_port(address) else {
        return Ok(None);
    };
    let projects = crate::projects::read_projects(app)?;
    let owner = crate::session_monitor::live(app)?
        .into_iter()
        .filter(|session| session.status.is_active())
        .find(|session| {
            projects
                .iter()
                .find(|project| project.id == session.project_id)
                .and_then(|project| {
                    project
                        .profiles
                        .iter()
                        .find(|profile| profile.id == session.profile_id)
                })
                .is_some_and(|profile| url_port(&profile.browser_url) == Some(port))
        })
        .map(|session| format!("{} · {}", session.project_name, session.profile_name));
    let program = match owner {
        Some(_) => None,
        None => crate::port_owner::describe(port),
    };
    Ok(Some(PortConflict {
        port,
        owner,
        program,
    }))
}

pub fn describe(conflict: &PortConflict) -> String {
    match &conflict.owner {
        Some(owner) => format!(
            "Port {} is already in use by {owner}, which CodePad is running.",
            conflict.port
        ),
        None => format!(
            "Port {} is already in use by {}.",
            conflict.port,
            conflict.program.as_deref().unwrap_or("another program")
        ),
    }
}

pub fn url_port(address: &str) -> Option<u16> {
    local_target(address).map(|(_, port)| port)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::close_port;
    use std::net::TcpListener;

    #[test]
    fn only_loopback_urls_have_a_local_target() {
        assert_eq!(url_port("http://localhost:5173"), Some(5173));
        assert_eq!(url_port("http://LOCALHOST:3000/app"), Some(3000));
        assert_eq!(url_port("http://127.0.0.1:8080"), Some(8080));
        assert_eq!(url_port("http://[::1]:4200"), Some(4200));
        assert_eq!(url_port("http://localhost"), Some(80));
        assert_eq!(url_port("https://localhost"), Some(443));
        assert_eq!(url_port("https://example.com:5173"), None);
        assert_eq!(url_port("http://192.168.1.10:5173"), None);
        assert_eq!(url_port(""), None);
        assert_eq!(url_port("not a url"), None);
        let (addresses, _) = local_target("http://localhost:1").unwrap();
        assert_eq!(addresses.len(), 2);
    }

    #[test]
    fn a_listening_port_is_busy_and_a_closed_one_is_not() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        assert_eq!(busy_port(&format!("http://localhost:{port}")), Some(port));
        assert_eq!(busy_port(&format!("http://127.0.0.1:{port}/")), Some(port));
        close_port(listener);
        assert_eq!(busy_port(&format!("http://127.0.0.1:{port}")), None);
    }

    #[test]
    fn checking_a_free_port_is_quick() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        close_port(listener);
        let address = format!("http://localhost:{port}");
        let fastest = (0..5)
            .map(|_| {
                let started = std::time::Instant::now();
                assert_eq!(busy_port(&address), None);
                started.elapsed()
            })
            .min()
            .unwrap();
        assert!(fastest < CONNECT_TIMEOUT / 2, "{fastest:?}");
    }

    #[test]
    fn describes_conflicts_with_and_without_an_owner() {
        let mut conflict = PortConflict {
            program: None,
            port: 5173,
            owner: None,
        };
        assert_eq!(
            describe(&conflict),
            "Port 5173 is already in use by another program."
        );
        conflict.owner = Some("Atlas · Dev".into());
        assert_eq!(
            describe(&conflict),
            "Port 5173 is already in use by Atlas · Dev, which CodePad is running."
        );
    }

    #[test]
    fn localhost_finds_a_server_listening_only_on_ipv6() {
        let Ok(listener) = TcpListener::bind((Ipv6Addr::LOCALHOST, 0)) else {
            return;
        };
        let port = listener.local_addr().unwrap().port();
        assert_eq!(busy_port(&format!("http://localhost:{port}")), Some(port));
        assert_eq!(busy_port(&format!("http://[::1]:{port}")), Some(port));
    }
}
