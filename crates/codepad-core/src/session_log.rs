use std::collections::HashSet;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

pub(crate) const FOLDER: &str = "logs";
const SEGMENT: u64 = 10 * 1024 * 1024;

pub(crate) fn log_file(folder: &Path, id: &str) -> PathBuf {
    folder.join(format!("{id}.log"))
}

fn previous_file(folder: &Path, id: &str) -> PathBuf {
    folder.join(format!("{id}.previous.log"))
}

pub(crate) struct LogFile {
    folder: PathBuf,
    id: String,
    file: Option<File>,
    size: u64,
    limit: u64,
    failed: bool,
}

impl LogFile {
    pub(crate) fn new(folder: &Path, id: &str) -> Self {
        Self {
            folder: folder.to_owned(),
            id: id.to_owned(),
            file: None,
            size: 0,
            limit: SEGMENT,
            failed: false,
        }
    }

    pub(crate) fn has_output(&self) -> bool {
        self.file.is_some()
    }

    pub(crate) fn write(&mut self, bytes: &[u8]) {
        if !bytes.is_empty() && !self.failed {
            self.failed = self.try_write(bytes).is_err();
        }
    }

    fn try_write(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        if self.file.is_some() && self.size + bytes.len() as u64 > self.limit {
            self.file = None;
            let previous = previous_file(&self.folder, &self.id);
            fs::rename(log_file(&self.folder, &self.id), &previous)?;
            let name = previous.file_name().unwrap_or_default().to_string_lossy();
            self.append(format!("[CodePad] Earlier output is in {name}\n\n").as_bytes())?;
        }
        self.append(bytes)
    }

    fn append(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        let file = match &mut self.file {
            Some(file) => file,
            None => {
                fs::create_dir_all(&self.folder)?;
                self.size = 0;
                self.file.insert(crate::storage::create_private(&log_file(
                    &self.folder,
                    &self.id,
                ))?)
            }
        };
        file.write_all(bytes)?;
        self.size += bytes.len() as u64;
        Ok(())
    }
}

pub(crate) fn remove(folder: &Path, id: &str) {
    let _ = fs::remove_file(log_file(folder, id));
    let _ = fs::remove_file(previous_file(folder, id));
}

pub(crate) fn remove_except(folder: &Path, keep: &HashSet<&str>) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(id) = name.strip_suffix(".log")
            && !keep.contains(id.strip_suffix(".previous").unwrap_or(id))
        {
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[derive(Default)]
pub(crate) struct PlainText(Escape);

#[derive(Default, Clone, Copy)]
enum Escape {
    #[default]
    None,
    Start,
    Control,
    Text,
    TextEnd,
}

impl PlainText {
    pub(crate) fn strip(&mut self, bytes: &[u8]) -> Vec<u8> {
        let mut plain = Vec::with_capacity(bytes.len());
        for &byte in bytes {
            self.0 = match (self.0, byte) {
                (Escape::Text, 0x1b) => Escape::TextEnd,
                (Escape::Text, 0x07) | (Escape::TextEnd, b'\\') => Escape::None,
                (Escape::Text | Escape::TextEnd, _) => Escape::Text,
                (_, 0x1b) => Escape::Start,
                (Escape::None, _) => {
                    plain.push(byte);
                    Escape::None
                }
                (Escape::Start, b'[') => Escape::Control,
                (Escape::Start, b']' | b'P' | b'X' | b'^' | b'_') => Escape::Text,
                (Escape::Start, 0x20..=0x2f) => Escape::Start,
                (Escape::Control, 0x20..=0x3f) => Escape::Control,
                (_, b'\n') => {
                    plain.push(byte);
                    Escape::None
                }
                _ => Escape::None,
            };
        }
        plain
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn escape_sequences_are_removed_wherever_the_stream_is_split() {
        let raw = "\x1b[1;31mred\x1b[0m é \x1b]0;title\x07x\x1b]8;;http://a\x1b\\link\x1b(B!\n";
        for size in 1..=raw.len() {
            let mut filter = PlainText::default();
            let plain: Vec<u8> = raw
                .as_bytes()
                .chunks(size)
                .flat_map(|part| filter.strip(part))
                .collect();
            assert_eq!(
                String::from_utf8(plain).unwrap(),
                "red é xlink!\n",
                "{size}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn only_the_owner_can_read_logs() {
        use std::os::unix::fs::PermissionsExt;
        let folder = TempDir::new();
        LogFile::new(folder.path(), "run").write(b"x");
        let log = fs::metadata(log_file(folder.path(), "run")).unwrap();
        assert_eq!(log.permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn long_logs_keep_the_latest_two_segments_and_old_sessions_are_removed() {
        let folder = TempDir::new();
        let mut log = LogFile::new(folder.path(), "run");
        assert!(!log.has_output());
        assert!(!log_file(folder.path(), "run").exists());
        log.limit = 100;
        for line in 0..40 {
            log.write(format!("line {line:02}\n").as_bytes());
        }
        let latest = fs::read_to_string(log_file(folder.path(), "run")).unwrap();
        assert!(latest.starts_with("[CodePad] Earlier output is in run.previous.log"));
        assert!(latest.ends_with("line 39\n"));
        let previous = fs::read_to_string(previous_file(folder.path(), "run")).unwrap();
        let first = latest.lines().nth(2).unwrap();
        let last: u32 = previous.lines().last().unwrap()[5..].parse().unwrap();
        assert_eq!(first, format!("line {:02}", last + 1), "nothing is lost");
        drop(log);
        LogFile::new(folder.path(), "other").write(b"x");
        remove_except(folder.path(), &["run"].into());
        assert!(previous_file(folder.path(), "run").exists());
        assert!(!log_file(folder.path(), "other").exists());
        remove(folder.path(), "run");
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
    }
}
