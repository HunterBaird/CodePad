# CodePad Launcher

A desktop launcher for your own projects on Windows, macOS and Linux. Projects stay where they are; CodePad remembers how to run them.

![CodePad's project list, with a launch button and command for each project](assets/screenshot.png)

## Download

Get the latest version from [**Releases**](../../releases/latest).

| System | File | First run |
| --- | --- | --- |
| Windows 10/11 (x64) | `…-windows-x64-setup.exe` | Run it. No admin rights needed. |
| Windows, no install | `…-windows-x64-portable.zip` | Extract it and run `CodePad.exe`. |
| macOS 11+ (beta) | `…-macos-universal.dmg` | Drag CodePad to Applications and open it. |
| Ubuntu 22.04+, Debian 12+ (x64, beta) | `…-linux-x64.deb` | `sudo apt install ./CodePad-*.deb` |
| Other Linux (x64, beta) | `…-linux-x64.AppImage` or `.tar.gz` | Make the AppImage executable and run it, or extract the archive and run `./codepad`. |

**macOS and Linux are in beta.** They pass the automated tests, but the interface hasn't been tested by hand there yet. Bug reports help.

**Your system will warn you the first time**, because the downloads aren't code-signed yet:

- **Windows:** choose **More info → Run anyway**.
- **macOS:** go to **System Settings → Privacy & Security** and click **Open Anyway**.

To check a download, compare its SHA-256 hash with `SHA256SUMS.txt` on the release page.

## Features

- **Add projects quickly:** drop a folder, pick one or use **Scan workspace**. CodePad detects commands for Node, Python (with Django, Flask, FastAPI and Streamlit), Rust, Go, .NET, Java, Ruby on Rails, PHP, Deno, Docker Compose, Make, Just and Task, and you can type any other command.
- **Launch profiles:** give a project several commands, each with its own build step, environment variables or `.env` file, browser URL and terminal setting.
- **Activity:** see live status and output, type to programs that ask for input, stop or restart programs, and search past runs. **Open full log** has everything a background program printed.
- **Launch sets:** start several projects, or several profiles of one, in order. An entry can wait until the one before it opens its port or finishes.
- **Quick launch:** press **Ctrl+K** (**⌘K** on macOS). Press **?** for all shortcuts. On Windows, **Settings → Global shortcut** can open it from any program while CodePad is running.
- **Open with…** an editor, AI tool or custom command.
- **Git:** see each project's status, and use **Check updates** to compare with your branch's upstream and the remote's default branch. **Pull** fast-forwards your branch when that needs no merge, and never overwrites uncommitted work.
- **Warnings:** know which program has already taken a browser URL's port, and when a run fails or finishes while CodePad is in the background.
- **Locate folder** fixes a project you moved. Export and import your library as JSON.

## Good to know

- **Closing CodePad leaves programs running.** They reopen as **Untracked**.
- **One window:** starting CodePad again brings the open window forward.
- **Background or terminal:** background programs show live output in Activity. Turn on **Let me type to it in Activity** for programs that ask simple questions, and **Run in external terminal** for ones that need a real terminal; their output stays there.
- **Quoting:** commands are split without a shell, so quote paths with spaces. Windows backslashes are kept as typed.
- **Stop** ends the whole process tree. Programs that detach themselves may survive.
- **Only add folders you trust.** CodePad runs their commands, and Git runs each repository's own config. Imported projects can't launch until you review and save them.
- **Keep secrets out.** Environment variables, history, logs and backups are stored as plain text. Values in a `.env` file stay in that file, unless a program prints them.

[SECURITY.md](SECURITY.md) covers these limits and how to report a problem.

## Your data

Your library is in the `io.github.hunterbaird.codepad` folder inside your system's config folder; **Settings → Storage** shows it. Each save keeps a `.bak` copy, and uninstalling leaves your library in place.

Logs are in its `logs` folder: up to 20 MB for each of the last 100 finished runs, removed as runs leave the history or when you choose **Clear history**.

On Windows, CodePad also registers its name and icon for notifications under `HKCU\Software\Classes\AppUserModelId\CodePad.Launcher`. The uninstaller removes that.

## Build from source

You need [Rust](https://rustup.rs) 1.91 or newer. Linux also needs GPUI's system libraries, listed in [`ci.yml`](.github/workflows/ci.yml).

```sh
cargo run --release -p codepad-desktop
```

[CONTRIBUTING.md](CONTRIBUTING.md) covers the code layout, tests and pull requests.

## License

Copyright © 2026 Hunter Baird. CodePad is free software under the [GNU General Public License v3.0](LICENSE). You can use, change and share it. If you distribute it, changed or not, you must also provide the source code under the same license. It comes with no warranty.

CodePad includes other open source software; [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt) has its licenses. After changing dependencies, update it with `python scripts/third-party-notices.py`.
