use std::process::{Child, ExitStatus};

pub(crate) enum SessionChild {
    Standard(Child),
    #[cfg(windows)]
    Console(crate::windows_console::ConsoleProcess),
}
impl From<Child> for SessionChild {
    fn from(child: Child) -> Self {
        Self::Standard(child)
    }
}
impl SessionChild {
    #[cfg(windows)]
    pub(crate) fn id(&self) -> u32 {
        match self {
            Self::Standard(child) => child.id(),
            Self::Console(child) => child.id(),
        }
    }
    pub(crate) fn try_wait(&mut self) -> std::io::Result<Option<ExitStatus>> {
        match self {
            Self::Standard(child) => child.try_wait(),
            #[cfg(windows)]
            Self::Console(child) => child.try_wait(),
        }
    }
    #[cfg(windows)]
    pub(crate) fn wait(&mut self) -> std::io::Result<ExitStatus> {
        match self {
            Self::Standard(child) => child.wait(),
            Self::Console(child) => child.wait(),
        }
    }
    pub(crate) fn input(&mut self) -> Option<std::sync::mpsc::Sender<String>> {
        use std::io::Write;
        let stream = match self {
            Self::Standard(child) => child.stdin.take(),
            #[cfg(windows)]
            Self::Console(_) => None,
        };
        let mut stream = stream?;
        let (sender, lines) = std::sync::mpsc::channel::<String>();
        std::thread::spawn(move || {
            for line in lines {
                let sent = stream
                    .write_all(line.as_bytes())
                    .and_then(|()| stream.flush());
                if sent.is_err() {
                    break;
                }
            }
        });
        Some(sender)
    }
    pub(crate) fn capture(&mut self, output: &crate::session_output::OutputLog) {
        match self {
            Self::Standard(child) => output.attach(child, false),
            #[cfg(windows)]
            Self::Console(_) => {}
        }
    }
}
#[cfg(unix)]
impl std::ops::Deref for SessionChild {
    type Target = Child;
    fn deref(&self) -> &Child {
        match self {
            Self::Standard(child) => child,
        }
    }
}
