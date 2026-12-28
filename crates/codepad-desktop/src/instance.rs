use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const LOCK_FILE: &str = "codepad.lock";
const REQUEST_FILE: &str = "show-window";
pub const POLL: Duration = Duration::from_millis(250);
pub const ANSWER_TIMEOUT: Duration = Duration::from_secs(8);

pub enum Claim {
    First(Instance),
    Shown,
    Unresponsive,
}

pub struct Instance {
    _lock: Option<File>,
    request: PathBuf,
}

impl Instance {
    pub fn take_request(&self) -> bool {
        fs::remove_file(&self.request).is_ok()
    }
}

pub fn claim(folder: &Path, timeout: Duration) -> Claim {
    let request = folder.join(REQUEST_FILE);
    let first = |lock| {
        let _ = fs::remove_file(&request);
        Claim::First(Instance {
            _lock: lock,
            request: request.clone(),
        })
    };
    let file = fs::create_dir_all(folder).and_then(|()| {
        File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(folder.join(LOCK_FILE))
    });
    let Ok(file) = file else {
        return first(None);
    };
    let mut asked = false;
    let deadline = Instant::now() + timeout;
    loop {
        match file.try_lock() {
            Ok(()) => return first(Some(file)),
            Err(TryLockError::Error(_)) => return first(None),
            Err(TryLockError::WouldBlock) => {}
        }
        if !asked {
            allow_foreground();
            if fs::write(&request, []).is_err() {
                return Claim::Unresponsive;
            }
            asked = true;
        } else if !request.exists() {
            return Claim::Shown;
        }
        if Instant::now() >= deadline {
            let _ = fs::remove_file(&request);
            return Claim::Unresponsive;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn allow_foreground() {
    #[cfg(windows)]
    {
        const ASFW_ANY: u32 = u32::MAX;
        #[link(name = "user32")]
        unsafe extern "system" {
            fn AllowSetForegroundWindow(process: u32) -> i32;
        }
        unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(claim: Claim) -> Instance {
        match claim {
            Claim::First(instance) => instance,
            Claim::Shown => panic!("another copy answered"),
            Claim::Unresponsive => panic!("another copy holds the lock"),
        }
    }

    #[test]
    fn a_second_copy_asks_the_first_to_come_forward() {
        let folder = tempfile::tempdir().unwrap();
        let open = first(claim(folder.path(), Duration::ZERO));
        assert!(!open.take_request());
        let path = folder.path().to_owned();
        let second = std::thread::spawn(move || claim(&path, Duration::from_secs(10)));
        let deadline = Instant::now() + Duration::from_secs(10);
        while !open.take_request() {
            assert!(Instant::now() < deadline, "no request arrived");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(matches!(second.join().unwrap(), Claim::Shown));
        assert!(!open.take_request());
    }

    #[test]
    fn a_copy_that_does_not_answer_is_reported_and_closing_frees_the_library() {
        let folder = tempfile::tempdir().unwrap();
        let open = first(claim(folder.path(), Duration::ZERO));
        assert!(matches!(
            claim(folder.path(), Duration::from_millis(100)),
            Claim::Unresponsive
        ));
        assert!(!open.take_request(), "an abandoned request was left behind");
        drop(open);
        first(claim(folder.path(), Duration::ZERO));
    }

    #[test]
    fn a_stale_request_is_dropped_and_other_libraries_are_separate() {
        let folder = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        fs::write(folder.path().join(REQUEST_FILE), []).unwrap();
        let open = first(claim(folder.path(), Duration::ZERO));
        assert!(!open.take_request());
        first(claim(other.path(), Duration::ZERO));
    }
}
