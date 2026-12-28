pub(crate) const CHOICES: [&str; 3] = ["Ctrl+Alt+Space", "Ctrl+Shift+Space", "Ctrl+Alt+K"];

#[cfg(windows)]
mod registered {
    use std::ffi::c_void;
    use std::thread::JoinHandle;

    const MOD_ALT: u32 = 0x1;
    const MOD_CONTROL: u32 = 0x2;
    const MOD_SHIFT: u32 = 0x4;
    const MOD_NOREPEAT: u32 = 0x4000;
    const WM_QUIT: u32 = 0x12;
    const WM_USER: u32 = 0x400;
    const WM_HOTKEY: u32 = 0x312;
    const ID: i32 = 1;

    #[repr(C)]
    struct Msg {
        window: *mut c_void,
        message: u32,
        wparam: usize,
        lparam: isize,
        time: u32,
        point: [i32; 2],
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn RegisterHotKey(window: *mut c_void, id: i32, modifiers: u32, key: u32) -> i32;
        fn UnregisterHotKey(window: *mut c_void, id: i32) -> i32;
        fn PeekMessageW(msg: *mut Msg, window: *mut c_void, min: u32, max: u32, remove: u32)
        -> i32;
        fn GetMessageW(msg: *mut Msg, window: *mut c_void, min: u32, max: u32) -> i32;
        fn PostThreadMessageW(thread: u32, message: u32, wparam: usize, lparam: isize) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThreadId() -> u32;
    }

    fn codes(shortcut: &str) -> Option<(u32, u32)> {
        let mut parts: Vec<_> = shortcut.split('+').collect();
        let key = match parts.pop()? {
            "Space" => 0x20,
            letter if letter.len() == 1 => u32::from(letter.as_bytes()[0].to_ascii_uppercase()),
            _ => return None,
        };
        let mut modifiers = MOD_NOREPEAT;
        for part in parts {
            modifiers |= match part {
                "Ctrl" => MOD_CONTROL,
                "Alt" => MOD_ALT,
                "Shift" => MOD_SHIFT,
                _ => return None,
            };
        }
        Some((modifiers, key))
    }

    pub(crate) struct Hotkey {
        thread: u32,
        handle: Option<JoinHandle<()>>,
    }

    impl Hotkey {
        pub(crate) fn register(
            shortcut: &str,
            pressed: impl Fn() + Send + 'static,
        ) -> Result<Self, String> {
            let (modifiers, key) = codes(shortcut)
                .ok_or_else(|| format!("{shortcut} isn't a shortcut CodePad supports."))?;
            let (ready, result) = std::sync::mpsc::channel();
            let handle = std::thread::Builder::new()
                .name("codepad-hotkey".into())
                .spawn(move || {
                    let none = std::ptr::null_mut();
                    unsafe {
                        let mut msg: Msg = std::mem::zeroed();
                        PeekMessageW(&mut msg, none, WM_USER, WM_USER, 0);
                        let registered = RegisterHotKey(none, ID, modifiers, key) != 0;
                        let _ = ready.send(registered.then(|| GetCurrentThreadId()));
                        if !registered {
                            return;
                        }
                        while GetMessageW(&mut msg, none, 0, 0) > 0 {
                            if msg.message == WM_HOTKEY {
                                pressed();
                            }
                        }
                        UnregisterHotKey(none, ID);
                    }
                })
                .map_err(|error| error.to_string())?;
            match result.recv() {
                Ok(Some(thread)) => Ok(Self {
                    thread,
                    handle: Some(handle),
                }),
                _ => Err(format!(
                    "Another program already uses {shortcut}. Choose a different global shortcut in Settings."
                )),
            }
        }
    }

    impl Drop for Hotkey {
        fn drop(&mut self) {
            unsafe { PostThreadMessageW(self.thread, WM_QUIT, 0, 0) };
            if let Some(handle) = self.handle.take() {
                let _ = handle.join();
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn every_offered_shortcut_is_supported() {
            for shortcut in crate::hotkey::CHOICES {
                assert!(codes(shortcut).is_some(), "{shortcut}");
            }
            assert_eq!(
                codes("Ctrl+Alt+K"),
                Some((MOD_NOREPEAT | MOD_CONTROL | MOD_ALT, 0x4b))
            );
            assert!(codes("Hyper+K").is_none());
            assert!(codes("Ctrl+").is_none());
        }

        #[test]
        fn a_shortcut_is_exclusive_until_released() {
            let shortcut = "Ctrl+Alt+Shift+9";
            let first = Hotkey::register(shortcut, || {}).unwrap();
            let error = Hotkey::register(shortcut, || {}).err().unwrap();
            assert!(error.contains("Another program"), "{error}");
            drop(first);
            assert!(Hotkey::register(shortcut, || {}).is_ok());
        }
    }
}
#[cfg(windows)]
pub(crate) use registered::Hotkey;
