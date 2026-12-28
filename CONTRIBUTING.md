# Contributing to CodePad

Bug reports and pull requests are welcome. For a larger change, open an issue first so we can agree on the approach. Report security problems privately, as [SECURITY.md](SECURITY.md) explains.

## Set up

Install [Rust](https://rustup.rs) 1.91 or newer. Linux also needs GPUI's system libraries, listed in [`ci.yml`](.github/workflows/ci.yml).

Run CodePad with its own settings folder, so you don't touch your library or meet the copy you already have open:

```sh
CODEPAD_CONFIG_DIR=/tmp/codepad-dev cargo run -p codepad-desktop
```

```powershell
$env:CODEPAD_CONFIG_DIR = "$env:TEMP\codepad-dev"; cargo run -p codepad-desktop
```

## Where things are

| Path | What it holds |
| --- | --- |
| `crates/codepad-core` | Storage, launching, sessions, detection and Git. No interface code. `commands.rs` is everything the interface can call. |
| `crates/codepad-desktop` | The interface, built with GPUI. Views are in `src/launcher/`. |
| `crates/codepad-core/tests` | End-to-end tests that run real programs. |
| `scripts`, `packaging` | Release packages and third-party notices. |

A few rules keep the app dependable:

- Commands that wait (files, Git, processes) run off the interface thread.
- New fields in saved files need a `#[serde(default)]`, so older libraries and backups still open.
- Error messages say what to do next, and never include environment values.
- `AppId` in `packaging/windows/codepad.iss` never changes. Windows uses it to recognize upgrades and the uninstaller.

## Before a pull request

CI runs these on Windows, macOS and Linux:

```sh
cargo fmt --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
```

To skip CI on a pull request that can't affect the code, put `#skip-ci` in its title.

Some changes need one more, which CI doesn't run:

- **Launching or stopping programs, on Windows:** `cargo test-terminals` opens real terminal windows. Run it from an ordinary terminal; some editors and tools start programs with Ctrl+C disabled, which fails the Ctrl+C test.
- **The interface, on Windows:** this saves a picture of every view to `target/native-renders`. Set `CODEPAD_VISUAL_NARROW=1` for the smallest window size.

  ```sh
  cargo test -p codepad-desktop -- --ignored offscreen_visuals --test-threads=1
  ```

- **Dependencies:** update the license notices. A pull request that changes `Cargo.lock` is also checked for known vulnerabilities.

  ```sh
  cargo install cargo-about --locked --version 0.9.3 --features cli
  python scripts/third-party-notices.py
  ```

By contributing, you agree that your work is released under the [GPL-3.0](LICENSE).
