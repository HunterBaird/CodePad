use crate::session_log::{LogFile, PlainText};
use crate::session_status::SessionStatus;
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::process::{Child, ExitStatus};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const LIMIT: usize = 64 * 1024;
#[derive(Clone, Default)]
pub(crate) struct OutputLog {
    tail: Arc<Mutex<VecDeque<u8>>>,
    readers: Arc<AtomicUsize>,
    file: Option<Arc<Mutex<LogFile>>>,
}
impl OutputLog {
    pub(crate) fn saving_to(file: LogFile) -> Self {
        Self {
            file: Some(Arc::new(Mutex::new(file))),
            ..Default::default()
        }
    }
    pub(crate) fn next(&self) -> Self {
        Self {
            file: self.file.clone(),
            ..Default::default()
        }
    }
    pub(crate) fn has_file(&self) -> bool {
        self.file
            .as_ref()
            .and_then(|file| file.lock().ok())
            .is_some_and(|file| file.has_output())
    }
    fn append(&self, bytes: &[u8]) {
        if let Ok(mut tail) = self.tail.lock() {
            let bytes = &bytes[bytes.len().saturating_sub(LIMIT)..];
            let remove = (tail.len() + bytes.len()).saturating_sub(LIMIT);
            tail.drain(..remove);
            tail.extend(bytes);
        }
    }
    pub(crate) fn echo(&self, line: &str) {
        let line = format!("{line}\n");
        self.append(line.as_bytes());
        if let Some(Ok(mut file)) = self.file.as_ref().map(|file| file.lock()) {
            file.write(line.as_bytes());
        }
    }
    pub(crate) fn text(&self) -> String {
        self.tail
            .lock()
            .map(|tail| {
                let bytes = tail.iter().copied().collect::<Vec<_>>();
                let start = bytes
                    .iter()
                    .take(3)
                    .take_while(|byte| (**byte & 0xC0) == 0x80)
                    .count();
                String::from_utf8_lossy(&bytes[start..]).into_owned()
            })
            .unwrap_or_default()
    }
    fn drain(&self, mut reader: impl Read + Send + 'static, stderr: bool, mirror: bool) {
        let log = self.clone();
        self.readers.fetch_add(1, Ordering::Relaxed);
        std::thread::spawn(move || {
            let mut buffer = [0u8; 4096];
            let mut plain = PlainText::default();
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(size) => {
                        log.append(&buffer[..size]);
                        if let Some(Ok(mut file)) = log.file.as_ref().map(|file| file.lock()) {
                            file.write(&plain.strip(&buffer[..size]));
                        }
                        if mirror {
                            if stderr {
                                let _ = std::io::stderr().write_all(&buffer[..size]);
                            } else {
                                let _ = std::io::stdout().write_all(&buffer[..size]);
                            }
                        }
                    }
                }
            }
            log.readers.fetch_sub(1, Ordering::Release);
        });
    }
    pub(crate) fn finish(&self) -> String {
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(150);
        while self.readers.load(Ordering::Acquire) != 0 && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        self.text()
    }
    pub(crate) fn attach(&self, child: &mut Child, mirror: bool) {
        if let Some(stream) = child.stdout.take() {
            self.drain(stream, false, mirror);
        }
        if let Some(stream) = child.stderr.take() {
            self.drain(stream, true, mirror);
        }
    }
}

pub(crate) fn interrupted(code: Option<i32>, output: &str) -> bool {
    if matches!(code, Some(130) | Some(-1073741510)) {
        return true;
    }
    if code != Some(1) {
        return false;
    }
    let mut text = output;
    if let Some((message, footer)) = output.rsplit_once("\nAt line:")
        && footer.contains("FullyQualifiedErrorId : NativeCommandError")
    {
        text = message;
    }
    text.lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .is_some_and(|line| {
            let line = line.trim();
            line == "KeyboardInterrupt"
                || (text.len() != output.len()
                    && line
                        .rsplit_once(" : ")
                        .is_some_and(|(_, message)| message.trim() == "KeyboardInterrupt"))
        })
}

pub(crate) fn completion(exit: &ExitStatus, requested_stop: bool, output: &str) -> SessionStatus {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if exit.signal() == Some(libc::SIGINT) {
            return SessionStatus::Stopped;
        }
    }
    if requested_stop || interrupted(exit.code(), output) {
        SessionStatus::Stopped
    } else if exit.success() {
        SessionStatus::Finished
    } else {
        SessionStatus::Failed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounds_output_and_recognizes_interrupts_without_hiding_other_errors() {
        let log = OutputLog::default();
        log.append(&vec![b'x'; LIMIT * 3]);
        log.append(b"\nLast error\n");
        assert_eq!(log.text().len(), LIMIT);
        assert!(log.text().ends_with("Last error\n"));
        let cut = OutputLog::default();
        cut.append(&"é".repeat(LIMIT).into_bytes());
        cut.append(b"x");
        assert!(!cut.text().contains('\u{FFFD}'));
        assert!(cut.text().ends_with("éx"));
        assert!(interrupted(Some(130), ""));
        assert!(interrupted(Some(-1073741510), ""));
        assert!(interrupted(Some(1), "Traceback...\nKeyboardInterrupt\n"));
        assert!(!interrupted(
            Some(1),
            "KeyboardInterrupt\nValueError: real failure"
        ));
        assert!(!interrupted(Some(2), "KeyboardInterrupt"));
        assert!(!interrupted(Some(1), "ValueError: failed"));
    }
}
