import json
import os
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parent.parent
OUTPUT = ROOT / "THIRD-PARTY-NOTICES.txt"
RULE = "=" * 78

EXTRA_FILES = re.compile(r"^(NOTICE|LICENSE-(THIRD-PARTY|LUCIDE|UNICODE|WHATWG))", re.I)
SKIP_FOLDERS = {"tests", "examples", "benches"}

INTRO = """CodePad third-party notices

CodePad is licensed under the GNU General Public License v3.0; see LICENSE.
It includes the open source software below, under each project's own license.
This file covers every platform, so some parts aren't in your download.

Crates are published at https://crates.io/crates/<name>, where their source
code is available. That includes the crates under the Mozilla Public License 2.0.
"""

RUST = """Copyright (c) The Rust Project Developers

The Rust standard library is available under the MIT license or the Apache
License 2.0. Both are included in this file. Its full list of copyright holders
is at https://github.com/rust-lang/rust/blob/master/COPYRIGHT."""

FREETYPE = """Portions of this software are copyright (c) {year} The FreeType Project
(www.freetype.org). All rights reserved.

FreeType is built into the Linux packages through the freetype-sys crate."""

PLASMA = """CodePad's Linux packages include code that the wayland-protocols-plasma crate
generates from these KDE protocol files. The files are in the crate's source."""


def read(path):
    lines = path.read_text(encoding="utf-8", errors="replace").lstrip("\ufeff").splitlines()
    return "\n".join(line.rstrip() for line in lines).strip("\n")


def section(title, *parts):
    return "\n\n".join([f"{RULE}\n{title}\n{RULE}", *parts])


def name(crate):
    return f"{crate['name']} {crate['version']}"


def credit(crate):
    authors = [re.sub(r"\s*<[^>]*>", "", author).strip() for author in crate["authors"]]
    people = ", ".join(author for author in authors if author) or "its contributors"
    source = f" ({crate['repository']})" if crate.get("repository") else ""
    return f"- {name(crate)}: copyright {people}{source}"


def about():
    subprocess.run(["cargo", "fetch", "--locked"], cwd=ROOT, check=True)
    result = subprocess.run(
        [os.environ.get("CARGO_ABOUT", "cargo-about"), "generate", "--locked", "--offline",
         "--format", "json", "--config", str(ROOT / "about.toml"),
         "--manifest-path", str(ROOT / "crates" / "codepad-desktop" / "Cargo.toml")],
        cwd=ROOT, check=True, stdout=subprocess.PIPE,
    )
    return json.loads(result.stdout)["licenses"]


def crate_licenses(licenses):
    shared = {}
    for entry in licenses:
        text = "\n".join(line.rstrip() for line in entry["text"].splitlines()).strip("\n")
        crates = shared.setdefault((entry["id"], entry["name"], text), {})
        for used in entry["used_by"]:
            crates[name(used["crate"])] = (used["crate"], entry["source_path"] is None)
    for (_, title, text), crates in sorted(shared.items(), key=lambda item: (item[0][0], min(item[1]), item[0][2])):
        listed = "Used by:\n" + "\n".join(
            credit(crate) if generic else f"- {name(crate)}"
            for _, (crate, generic) in sorted(crates.items())
        )
        yield section(title, listed, text)


def extra_licenses(folders):
    shared = {}
    for crate, folder in sorted(folders.items()):
        for path in sorted(folder.rglob("*")):
            if path.is_file() and EXTRA_FILES.match(path.name) \
                    and not SKIP_FOLDERS & set(path.relative_to(folder).parts):
                shared.setdefault(read(path), []).append(crate)
    for text, crates in shared.items():
        yield section("Third-party code or data in " + ", ".join(dict.fromkeys(crates)), text)


def bundled(folders):
    yield section("Rust standard library", RUST)
    for crate, folder in sorted(folders.items()):
        if crate.startswith("freetype-sys "):
            source = folder / "freetype2"
            header = read(source / "include" / "freetype" / "freetype.h")
            year = re.search(r"Copyright \(C\) \d+-(\d+)", header).group(1)
            yield section("FreeType", FREETYPE.format(year=year), read(source / "docs" / "FTL.TXT"),
                          *(read(source / "src" / part / "README") for part in ("bdf", "pcf")))
        elif crate.startswith("wayland-protocols-plasma "):
            source = folder / "plasma-wayland-protocols"
            holders = []
            for path in sorted((source / "src" / "protocols").glob("*.xml")):
                found = re.findall(r"SPDX-(?:FileCopyrightText|License-Identifier): (.+)", read(path))
                holders.append(f"{path.name}: " + "; ".join(line.strip() for line in found))
            yield section("KDE Plasma Wayland protocols", PLASMA, "\n".join(holders),
                          *(read(path) for path in sorted((source / "LICENSES").glob("*.txt"))
                            if path.name != "CC0-1.0.txt"))


def main():
    licenses = about()
    folders = {
        name(used["crate"]): Path(used["crate"]["manifest_path"]).parent
        for entry in licenses for used in entry["used_by"]
    }
    text = "\n\n\n".join([INTRO.strip(), *bundled(folders), *extra_licenses(folders),
                          *crate_licenses(licenses)]) + "\n"
    if "--check" in sys.argv[1:]:
        if not OUTPUT.exists() or OUTPUT.read_text(encoding="utf-8") != text:
            sys.exit(f"{OUTPUT.name} is out of date. Run: python scripts/third-party-notices.py")
        print(f"{OUTPUT.name} is up to date ({len(folders)} crates).")
    else:
        OUTPUT.write_text(text, encoding="utf-8", newline="\n")
        print(f"Wrote {OUTPUT.name} ({len(folders)} crates).")


if __name__ == "__main__":
    main()
