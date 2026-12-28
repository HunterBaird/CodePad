# CodePad for Windows (portable)

Extract the ZIP anywhere, then run **CodePad.exe**. Nothing is installed; delete the folder to remove it. For Start Menu shortcuts and an uninstaller, use the `-setup.exe` download instead. It needs nothing else installed, but your projects still need their own tools (Node, Python, Rust and so on).

CodePad is free software under the GNU General Public License v3.0; see `LICENSE.txt`. `THIRD-PARTY-NOTICES.txt` covers the open source software it includes.

This build isn't code-signed. If SmartScreen warns about an unknown publisher, choose **More info → Run anyway**.

Your library is stored in `%APPDATA%\io.github.hunterbaird.codepad`, so it carries over between versions. Closing CodePad leaves launched programs running, and a newer copy can't stop them, so stop sessions before upgrading.

To try CodePad with an empty library, run this in PowerShell from the extracted folder:

    $env:CODEPAD_CONFIG_DIR = Join-Path $env:TEMP ("codepad-" + [guid]::NewGuid())
    .\CodePad.exe
