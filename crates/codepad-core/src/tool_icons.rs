use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IconFormat {
    Png,
    Ico,
    Svg,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolIcon {
    pub format: IconFormat,
    pub bytes: Vec<u8>,
}

#[cfg(any(windows, test))]
const PREFERRED_SIZE: u32 = 64;
const MAX_ICON_BYTES: u64 = 4 * 1024 * 1024;
const MAX_SCRIPT_BYTES: u64 = 64 * 1024;
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

pub(crate) fn find(command: &Path) -> Option<ToolIcon> {
    platform(command)
}

#[cfg(windows)]
fn platform(command: &Path) -> Option<ToolIcon> {
    let script = command
        .extension()
        .is_some_and(|kind| kind.eq_ignore_ascii_case("cmd") || kind.eq_ignore_ascii_case("bat"));
    if script {
        let program = batch_program(&read_script(command)?, command.parent()?)?;
        return windows::executable_icon(&program);
    }
    windows::executable_icon(command)
}

#[cfg(target_os = "macos")]
fn platform(command: &Path) -> Option<ToolIcon> {
    let real = command.canonicalize().ok()?;
    let app = enclosing_app(&real)
        .or_else(|| script_app(&read_script(&real)?).filter(|app| app.is_dir()))?;
    macos::app_icon(&app)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn platform(command: &Path) -> Option<ToolIcon> {
    desktop_icon(command, &data_folders())
}

fn read_limited(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let details = fs::metadata(path).ok()?;
    (details.is_file() && details.len() <= limit)
        .then(|| fs::read(path).ok())
        .flatten()
}

#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
fn read_script(path: &Path) -> Option<String> {
    let bytes = read_limited(path, MAX_SCRIPT_BYTES)?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(any(windows, test))]
fn batch_program(script: &str, folder: &Path) -> Option<PathBuf> {
    script
        .lines()
        .flat_map(|line| line.split('"').skip(1).step_by(2))
        .filter(|text| text.to_ascii_lowercase().ends_with(".exe"))
        .filter_map(|text| {
            let path = match text.strip_prefix("%~dp0") {
                Some(rest) => folder.join(rest.trim_start_matches(['\\', '/'])),
                None => PathBuf::from(text),
            };
            let runtime = path
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("node.exe"));
            (path.is_absolute() && !runtime && path.is_file()).then_some(path)
        })
        .next()
}

#[cfg(any(target_os = "macos", test))]
fn enclosing_app(path: &Path) -> Option<PathBuf> {
    path.ancestors()
        .filter(|folder| folder.extension().is_some_and(|kind| kind == "app"))
        .last()
        .map(Path::to_owned)
}

#[cfg(any(target_os = "macos", test))]
fn script_app(script: &str) -> Option<PathBuf> {
    script
        .split(['"', '\'', '\n'])
        .map(str::trim)
        .filter(|text| text.starts_with('/'))
        .find_map(|text| enclosing_app(Path::new(text)))
}

#[cfg(any(target_os = "macos", test))]
fn icns_png(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut rest = bytes.strip_prefix(b"icns")?.get(4..)?;
    let mut found: Option<(usize, &[u8])> = None;
    while let Some((header, _)) = rest.split_first_chunk::<8>() {
        let length = u32::from_be_bytes(header[4..].try_into().ok()?) as usize;
        let Some(data) = rest.get(8..length) else {
            break;
        };
        let order = [
            b"ic12", b"icp6", b"ic07", b"ic13", b"ic08", b"ic14", b"ic09", b"ic11", b"icp5",
            b"ic10",
        ]
        .iter()
        .position(|kind| header.starts_with(*kind));
        if let Some(order) = order
            && data.starts_with(PNG)
            && found.is_none_or(|(best, _)| order < best)
        {
            found = Some((order, data));
        }
        rest = &rest[length..];
    }
    found.map(|(_, data)| data.to_vec())
}

#[cfg(target_os = "macos")]
mod macos {
    use super::*;
    use std::process::{Command, Stdio};

    pub fn app_icon(app: &Path) -> Option<ToolIcon> {
        let contents = app.join("Contents");
        let name = icon_name(&contents.join("Info.plist")).unwrap_or_else(|| "AppIcon".into());
        let mut file = contents.join("Resources").join(&name);
        if !name.ends_with(".icns") {
            file.as_mut_os_string().push(".icns");
        }
        let bytes = read_limited(&file, MAX_ICON_BYTES)?;
        let bytes = icns_png(&bytes).or_else(|| convert(&file))?;
        Some(ToolIcon {
            format: IconFormat::Png,
            bytes,
        })
    }

    fn icon_name(plist: &Path) -> Option<String> {
        let output = Command::new("/usr/bin/plutil")
            .args(["-extract", "CFBundleIconFile", "raw", "-o", "-"])
            .arg(plist)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        let name = String::from_utf8(output.stdout).ok()?.trim().to_owned();
        (output.status.success() && !name.is_empty() && !name.contains('/')).then_some(name)
    }

    fn convert(file: &Path) -> Option<Vec<u8>> {
        let output = std::env::temp_dir().join(format!("codepad-{}.png", uuid::Uuid::new_v4()));
        let done = Command::new("/usr/bin/sips")
            .args(["-s", "format", "png", "-Z", "64"])
            .arg(file)
            .arg("--out")
            .arg(&output)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
        let bytes = done
            .then(|| read_limited(&output, MAX_ICON_BYTES))
            .flatten();
        let _ = fs::remove_file(&output);
        bytes.filter(|bytes| bytes.starts_with(PNG))
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn data_folders() -> Vec<PathBuf> {
    let set = |name| std::env::var_os(name).filter(|value| !value.is_empty());
    let home = set("HOME").map(PathBuf::from);
    let mut folders = Vec::new();
    folders.extend(
        set("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| home.as_ref().map(|home| home.join(".local/share"))),
    );
    let shared = set("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    folders.extend(std::env::split_paths(&shared));
    folders.extend(home.map(|home| home.join(".local/share/flatpak/exports/share")));
    folders.push("/var/lib/flatpak/exports/share".into());
    folders.push("/var/lib/snapd/desktop".into());
    folders
}

#[cfg(any(not(any(windows, target_os = "macos")), test))]
fn desktop_icon(command: &Path, folders: &[PathBuf]) -> Option<ToolIcon> {
    let mut best: Option<(u8, String)> = None;
    for folder in folders {
        let Ok(entries) = fs::read_dir(folder.join("applications")) else {
            continue;
        };
        let mut files: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
        files.sort();
        for file in files {
            if file.extension().is_none_or(|kind| kind != "desktop") {
                continue;
            }
            let Some(text) = read_limited(&file, MAX_SCRIPT_BYTES) else {
                continue;
            };
            let Some((program, icon)) = desktop_entry(&String::from_utf8_lossy(&text)) else {
                continue;
            };
            if let Some(rank) = same_program(command, Path::new(&program))
                && best.as_ref().is_none_or(|(found, _)| rank < *found)
            {
                best = Some((rank, icon));
            }
        }
    }
    let (_, icon) = best?;
    icon_file(&icon, folders)
}

#[cfg(any(not(any(windows, target_os = "macos")), test))]
fn desktop_entry(text: &str) -> Option<(String, String)> {
    let mut lines = text.lines().map(str::trim);
    lines.find(|line| *line == "[Desktop Entry]")?;
    let (mut program, mut icon) = (None, None);
    for line in lines.take_while(|line| !line.starts_with('[')) {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key.trim_end() {
            "Exec" => {
                program = shell_words::split(value)
                    .ok()?
                    .into_iter()
                    .find(|word| word != "env" && !word.contains('='));
            }
            "Icon" => icon = Some(value.trim().to_owned()),
            _ => {}
        }
    }
    Some((program?, icon.filter(|icon| !icon.is_empty())?))
}

#[cfg(any(not(any(windows, target_os = "macos")), test))]
fn same_program(command: &Path, program: &Path) -> Option<u8> {
    if command == program {
        return Some(0);
    }
    if program.is_absolute()
        && let (Ok(command), Ok(program)) = (command.canonicalize(), program.canonicalize())
        && command == program
    {
        return Some(1);
    }
    let name = |path: &Path| {
        let name = path.file_name()?.to_string_lossy().into_owned();
        Some(name.strip_suffix(".sh").unwrap_or(&name).to_owned())
    };
    (name(command)? == name(program)?).then_some(2)
}

#[cfg(any(not(any(windows, target_os = "macos")), test))]
fn icon_file(icon: &str, folders: &[PathBuf]) -> Option<ToolIcon> {
    if Path::new(icon).is_absolute() {
        return load_icon(Path::new(icon));
    }
    if icon.contains('/') {
        return None;
    }
    let themed = [
        "48x48", "64x64", "scalable", "128x128", "256x256", "512x512", "32x32",
    ];
    folders
        .iter()
        .flat_map(|folder| {
            let theme = folder.join("icons/hicolor");
            themed
                .map(|size| theme.join(size).join("apps"))
                .into_iter()
                .chain([folder.join("pixmaps")])
        })
        .flat_map(|folder| {
            ["png", "svg"].map(|kind| {
                let name = icon.strip_suffix(&format!(".{kind}")).unwrap_or(icon);
                folder.join(format!("{name}.{kind}"))
            })
        })
        .find_map(|file| load_icon(&file))
}

#[cfg(any(not(any(windows, target_os = "macos")), test))]
fn load_icon(path: &Path) -> Option<ToolIcon> {
    let format = match path.extension()?.to_str()? {
        "png" => IconFormat::Png,
        "svg" => IconFormat::Svg,
        _ => return None,
    };
    let bytes = read_limited(path, MAX_ICON_BYTES)?;
    (format != IconFormat::Png || bytes.starts_with(PNG)).then_some(ToolIcon { format, bytes })
}

#[cfg(any(windows, test))]
fn best_group_entry(group: &[u8]) -> Option<&[u8; 14]> {
    let count = u16::from_le_bytes(group.get(4..6)?.try_into().ok()?) as usize;
    let depth = |entry: &[u8; 14]| u16::from_le_bytes([entry[6], entry[7]]);
    let entries = || group[6..].as_chunks::<14>().0.iter().take(count);
    let deepest = entries().map(depth).max()?;
    entries()
        .filter(|entry| depth(entry) == deepest)
        .min_by_key(|entry| {
            let size = if entry[0] == 0 {
                256
            } else {
                u32::from(entry[0])
            };
            if size >= PREFERRED_SIZE {
                size
            } else {
                1000 - size
            }
        })
}

#[cfg(any(windows, test))]
fn group_image(entry: &[u8; 14], image: &[u8]) -> Option<ToolIcon> {
    if image.starts_with(PNG) {
        return Some(ToolIcon {
            format: IconFormat::Png,
            bytes: image.to_vec(),
        });
    }
    let mut bytes = vec![0, 0, 1, 0, 1, 0];
    bytes.extend_from_slice(&entry[..8]);
    bytes.extend_from_slice(&u32::try_from(image.len()).ok()?.to_le_bytes());
    bytes.extend_from_slice(&22_u32.to_le_bytes());
    bytes.extend_from_slice(image);
    Some(ToolIcon {
        format: IconFormat::Ico,
        bytes,
    })
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;

    type Module = *mut c_void;
    const AS_DATAFILE: u32 = 0x2;
    const AS_IMAGE_RESOURCE: u32 = 0x20;
    const RT_ICON: *const u16 = 3 as *const u16;
    const RT_GROUP_ICON: *const u16 = 14 as *const u16;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryExW(path: *const u16, reserved: *mut c_void, flags: u32) -> Module;
        fn FreeLibrary(module: Module) -> i32;
        fn EnumResourceNamesW(
            module: Module,
            kind: *const u16,
            visit: unsafe extern "system" fn(Module, *const u16, *const u16, isize) -> i32,
            context: isize,
        ) -> i32;
        fn FindResourceW(module: Module, name: *const u16, kind: *const u16) -> *mut c_void;
        fn SizeofResource(module: Module, resource: *mut c_void) -> u32;
        fn LoadResource(module: Module, resource: *mut c_void) -> *mut c_void;
        fn LockResource(data: *mut c_void) -> *const u8;
    }

    pub fn executable_icon(path: &Path) -> Option<ToolIcon> {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut icon: Option<ToolIcon> = None;
        unsafe {
            let module = LoadLibraryExW(
                wide.as_ptr(),
                std::ptr::null_mut(),
                AS_DATAFILE | AS_IMAGE_RESOURCE,
            );
            if module.is_null() {
                return None;
            }
            EnumResourceNamesW(module, RT_GROUP_ICON, first_group, &raw mut icon as isize);
            FreeLibrary(module);
        }
        icon
    }

    unsafe extern "system" fn first_group(
        module: Module,
        kind: *const u16,
        name: *const u16,
        context: isize,
    ) -> i32 {
        unsafe {
            *(context as *mut Option<ToolIcon>) = (|| {
                let entry = best_group_entry(resource(module, name, kind)?)?;
                let id = u16::from_le_bytes([entry[12], entry[13]]);
                let image = resource(module, id as usize as *const u16, RT_ICON)?;
                group_image(entry, image)
            })();
        }
        0
    }

    unsafe fn resource<'a>(module: Module, name: *const u16, kind: *const u16) -> Option<&'a [u8]> {
        unsafe {
            let found = FindResourceW(module, name, kind);
            if found.is_null() {
                return None;
            }
            let size = SizeofResource(module, found);
            let data = LoadResource(module, found);
            if data.is_null() || u64::from(size) > MAX_ICON_BYTES {
                return None;
            }
            let bytes = LockResource(data);
            (!bytes.is_null()).then(|| std::slice::from_raw_parts(bytes, size as usize))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    const ICNS: &[u8] = include_bytes!("../../../assets/icon.icns");
    const ICON_PNG: &[u8] = include_bytes!("../../../assets/icon.png");

    #[test]
    fn batch_launchers_lead_to_the_program_they_start() {
        let f = TempDir::new();
        let bin = f.path().join("bin");
        fs::create_dir(&bin).unwrap();
        for file in ["Code.exe", "bin/node.exe", "Studio 64.exe"] {
            fs::write(f.path().join(file), "").unwrap();
        }
        let separator = std::path::MAIN_SEPARATOR;
        let vscode = format!(
            "@echo off\r\nset VSCODE_DEV=\r\n\"%~dp0..{separator}Code.exe\" \"%~dp0..{separator}cli.js\" %*\r\n"
        );
        let found = batch_program(&vscode, &bin).unwrap();
        assert_eq!(
            found.canonicalize().unwrap(),
            f.path().join("Code.exe").canonicalize().unwrap()
        );
        let studio = f.path().join("Studio 64.exe");
        let toolbox = format!(
            "set \"wait=\" & start \"\" %wait% \"{}\" %* & exit /b",
            studio.display()
        );
        assert_eq!(batch_program(&toolbox, &bin), Some(studio));
        for script in [
            "\"%~dp0\\node.exe\" \"%~dp0\\cli.js\" %*",
            "\"%~dp0\\missing.exe\" %*",
            "start notepad.exe",
        ] {
            assert_eq!(batch_program(script, &bin), None, "{script}");
        }
    }

    #[test]
    fn mac_apps_are_found_from_inside_and_from_launcher_scripts() {
        let app = PathBuf::from("/Applications/Visual Studio Code.app");
        let cli = app.join("Contents/Resources/app/bin/code");
        assert_eq!(enclosing_app(&cli), Some(app.clone()));
        let helper = app.join("Contents/Frameworks/Code Helper.app/Contents/MacOS/Code Helper");
        assert_eq!(enclosing_app(&helper), Some(app));
        assert_eq!(enclosing_app(Path::new("/usr/bin/vim")), None);
        let script = "#!/bin/bash\n#Generated by JetBrains Toolbox\nopen -na \"/Users/me/Applications/CLion.app/Contents/MacOS/clion\" --args \"$@\"\n";
        assert_eq!(
            script_app(script),
            Some("/Users/me/Applications/CLion.app".into())
        );
        assert_eq!(script_app("#!/bin/sh\nexec \"/usr/bin/vim\"\n"), None);
    }

    #[test]
    fn icns_files_give_a_png_and_damaged_ones_give_nothing() {
        assert!(icns_png(ICNS).unwrap().starts_with(PNG));
        assert_eq!(icns_png(b"icns"), None);
        assert_eq!(icns_png(ICON_PNG), None);
        icns_png(&ICNS[..ICNS.len() / 2]);
        for length in [0_u32, 7, u32::MAX] {
            let mut bytes = b"icns\0\0\0\x20ic07".to_vec();
            bytes.extend(length.to_be_bytes());
            bytes.extend(PNG);
            assert_eq!(icns_png(&bytes), None);
        }
    }

    #[test]
    fn linux_tools_use_the_icon_from_their_app_menu_entry() {
        let f = TempDir::new();
        let share = f.path().join("share");
        let apps = share.join("applications");
        let icons = share.join("icons/hicolor/64x64/apps");
        fs::create_dir_all(&apps).unwrap();
        fs::create_dir_all(&icons).unwrap();
        fs::create_dir_all(share.join("pixmaps")).unwrap();
        fs::write(icons.join("vscode.png"), ICON_PNG).unwrap();
        fs::write(share.join("pixmaps/studio.svg"), "<svg/>").unwrap();
        fs::write(
            apps.join("code.desktop"),
            "[Desktop Entry]\nName=Code\nExec=/usr/share/code/code %F\nIcon=vscode\n[Desktop Action new]\nExec=other\nIcon=other\n",
        )
        .unwrap();
        fs::write(
            apps.join("studio.desktop"),
            "[Desktop Entry]\nIcon=studio\nExec=env HINT=1 \"/opt/My Studio/studio.sh\" %f\n",
        )
        .unwrap();
        fs::write(apps.join("broken.desktop"), "Exec=code\nIcon=vscode").unwrap();
        let folders = [f.path().join("missing"), share];
        let find = |command: &str| desktop_icon(Path::new(command), &folders);
        assert_eq!(find("/usr/bin/code").unwrap().bytes, ICON_PNG);
        assert_eq!(find("/home/me/bin/studio").unwrap().format, IconFormat::Svg);
        assert_eq!(find("/usr/bin/other"), None);
        assert_eq!(icon_file("../../secret", &folders), None);
    }

    #[test]
    fn icon_groups_prefer_a_full_color_image_of_a_useful_size() {
        let entry =
            |size: u8, depth: u8, id: u8| [size, size, 0, 0, 1, 0, depth, 0, 0, 0, 0, 0, id, 0];
        let group = |entries: &[[u8; 14]]| {
            let mut bytes = vec![0, 0, 1, 0, entries.len() as u8, 0];
            bytes.extend(entries.iter().flatten());
            bytes
        };
        let chosen = |entries: &[[u8; 14]]| best_group_entry(&group(entries)).map(|e| e[12]);
        assert_eq!(
            chosen(&[
                entry(0, 32, 1),
                entry(48, 8, 2),
                entry(64, 32, 3),
                entry(16, 32, 4)
            ]),
            Some(3)
        );
        assert_eq!(chosen(&[entry(16, 32, 1), entry(32, 32, 2)]), Some(2));
        assert_eq!(chosen(&[]), None);
        assert_eq!(best_group_entry(&[0, 0, 1]), None);
        assert_eq!(best_group_entry(&[0, 0, 1, 0, 9, 0, 1, 2]), None);
    }

    #[test]
    fn icon_group_images_become_files() {
        let entry = [32, 32, 0, 0, 1, 0, 32, 0, 9, 9, 9, 9, 7, 0];
        let icon = group_image(&entry, b"pixels").unwrap();
        assert_eq!(icon.format, IconFormat::Ico);
        let (header, image) = icon.bytes.split_at(22);
        assert_eq!(header[..6], [0, 0, 1, 0, 1, 0]);
        assert_eq!(header[6..14], entry[..8]);
        assert_eq!(header[14..], [6, 0, 0, 0, 22, 0, 0, 0]);
        assert_eq!(image, b"pixels");

        let icon = group_image(&entry, ICON_PNG).unwrap();
        assert_eq!((icon.format, &icon.bytes[..]), (IconFormat::Png, ICON_PNG));
    }

    #[cfg(windows)]
    #[test]
    fn windows_programs_give_their_own_icon() {
        let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        assert!(find(&system.join("explorer.exe")).is_some());
        let f = TempDir::new();
        let fake = f.path().join("fake.exe");
        fs::write(&fake, "not a program").unwrap();
        assert_eq!(find(&fake), None);
        assert_eq!(find(&f.path().join("missing.exe")), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_apps_give_their_own_icon() {
        use std::process::Command;
        let f = TempDir::new();
        let app = f.path().join("Test Editor.app");
        let contents = app.join("Contents");
        fs::create_dir_all(contents.join("Resources/bin")).unwrap();
        fs::write(contents.join("Resources/Editor.icns"), ICNS).unwrap();
        let cli = contents.join("Resources/bin/editor");
        fs::write(&cli, "").unwrap();
        let link = f.path().join("editor");
        std::os::unix::fs::symlink(&cli, &link).unwrap();
        let plist = contents.join("Info.plist");
        fs::write(&plist, "<?xml version=\"1.0\"?><plist version=\"1.0\"><dict><key>CFBundleIconFile</key><string>Editor</string></dict></plist>").unwrap();
        for form in ["xml1", "binary1"] {
            let status = Command::new("/usr/bin/plutil")
                .args(["-convert", form])
                .arg(&plist)
                .status();
            assert!(status.unwrap().success());
            for command in [&app, &link] {
                assert!(find(command).unwrap().bytes.starts_with(PNG), "{form}");
            }
        }
        assert_eq!(find(Path::new("/bin/ls")), None);
    }
}
