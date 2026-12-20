# TagCraft – PDF accessibility editor for Linux

A Linux rebuild of the core of a Windows PDF accessibility editor: open a PDF, see and edit its tag tree,
fix properties (alternative text, language, title…), run PDF/UA, WCAG and quality checks,
use the repair tools, and save.

**Compared with the original:** see [docs/FEATURES.md](docs/FEATURES.md) – every command of
the original and where it is in TagCraft.

**Accessibility:** how TagCraft works with screen readers and the keyboard, what is still
missing, and how to tell us about problems: [ACCESSIBILITY.md](ACCESSIBILITY.md).

**AI assistants:** `tagcraft --mcp` is an MCP server for Claude Code, Claude Desktop and other
MCP clients; see [docs/MCP.md](docs/MCP.md).

**New here? Read the Getting Started manual** – installation, a tour of the window and
step-by-step workflows with screenshots. Open `docs/MANUAL.html` (one file with every
picture inside; in the app: ? → User Manual). Its editable source is
[docs/MANUAL.md](docs/MANUAL.md); after changing it, run
`./target/release/tagcraft --write-manual docs/MANUAL.html docs/MANUAL.md`.

## Download

The [BlindCraft Launcher](https://github.com/BlindCraftTeam/blindcraft-launcher) installs and
updates TagCraft for you. Or take the file for your system from a
[release](https://github.com/BlindCraftTeam/tagcraft/releases):

| System | File |
|---|---|
| Any Linux (Flatpak) | `tagcraft-<version>-linux-x86_64.flatpak` |
| Debian, Ubuntu, Linux Mint | `tagcraft_<version>_amd64.deb` |
| Fedora, Red Hat, Rocky, Alma, openSUSE | `tagcraft-<version>-1.x86_64.rpm` |
| Arch Linux, EndeavourOS, Manjaro | `tagcraft-<version>-1-x86_64.pkg.tar.zst` |
| Windows (installer, no administrator rights needed) | `tagcraft-<version>-windows-x86_64-setup.exe` |
| Windows without installing: unzip and run `TagCraft.exe` | `tagcraft-<version>-windows-x86_64.zip` |
| macOS 11 or newer, Apple silicon and Intel | `tagcraft-<version>-macos-universal.dmg` |

`SHA256SUMS.txt` in each release lists every file's SHA-256. How to install each one is in the
manual's [Install and start](docs/MANUAL.md#1-install-and-start) chapter.

### How releases are built

GitHub builds every file ([.github/workflows/release.yml](.github/workflows/release.yml)):
pushing a version tag (`v0.1.1`) builds them all and attaches them to that tag's release, made
as a draft when it doesn't exist yet. Before a release, push the work to a `test/…` branch:
[platform-tests.yml](.github/workflows/platform-tests.yml) runs the tests on Linux, Windows
and macOS, builds every file as a release does, installs each one as a person would, has the
installed TagCraft read a scanned page with OCR, and removes it again.

The scripts behind each file are in `packaging/` (`debian`, `rpm`, `arch`, `flatpak`, `windows`,
`macos`). Two also run locally: `sh packaging/flatpak/build.sh` and `sh packaging/windows/build.sh`
(which cross-compiles on Linux with cargo-xwin; see the comments at the top of each script).

## Run

    ./target/release/tagcraft [file.pdf]

Build (uses the Rust toolchain kept in `.toolchain/`, run on the host system):

    ./cargo.sh build --release
    ./cargo.sh test

Install for your user (no sudo; builds first if needed): `sh packaging/install.sh` — then start
TagCraft from the application menu, use Open With on a PDF, or run `~/.local/bin/tagcraft file.pdf`.
Remove with `sh packaging/install.sh --uninstall`. `./run.sh [file.pdf]` starts the project's build
as you, outside the Craft Anything sandbox.

Other options: `--measure-mechanics` measures this build against every value in
mechanics.json and writes mechanics-measured.json (see MECHANICS.md); `--check file.pdf` prints the checker's findings; `--screenshot out.png`
draws the window (with the sample document when no file is given) and saves a picture.

## Screen readers

The interface is exposed to Orca through AccessKit/AT-SPI: buttons, check boxes, the
checker results, every tag in the tree ("H1 tag, level 2, collapsed: …") and the page view.
Keyboard: Tab moves between controls; in the tag tree Up/Down move, Right/Left open and
close, Enter or Space selects; Ctrl+O open, Ctrl+S save, Ctrl+Z undo, F5 re-check,
Page Up/Down change page.

## Where things are

- Top: the File menu, the ribbon tabs Logical Structure, Content, Font, Extras and Viewer
  with the original's groups and buttons in the original's order (each button a picture above
  its name), and the ? Help menu at the right.
- Left: Logical Structure Tree (search, insert, delete, move, indent, enclose, drag and drop,
  right-click menu).
- Right: one panel with tabs on its edge: Properties, Content (every page's content as a
  list, to read and tag from the keyboard), Settings (title, language, viewer options),
  Checker (PDF/UA, WCAG, Quality), Rolemap, Destinations.
- Bottom: Preview (reading order).
- Tag Selection tool (Viewer › Tools): draw a box on the page to tag or artifact what it touches.

Added in TagCraft: **OCR Text in Images** (Content tab) reads scanned pages and pictures of text
with the Tesseract OCR engine, which is compiled into TagCraft from `third_party/` (English
built in, other languages downloadable from the dialog), and tags the text. The first build
compiles Tesseract and Leptonica with CMake and a C++ compiler (a few minutes).

See MECHANICS.md for what came from the original and how it was checked: all 65 test PDFs
give the same checker results in the original (run under Wine) and in TagCraft, and all 16
tool results are the same.

## License

TagCraft is licensed under the Apache License 2.0 (see [LICENSE](LICENSE)). Bundled
third-party parts keep their own licenses: Tesseract (Apache-2.0) and Leptonica (BSD-2-Clause)
in `third_party/`, the Phosphor icon fonts (MIT, `assets/icons/LICENSE.txt`) and the English
Tesseract language data (Apache-2.0, `assets/tessdata/`). Where each came from is listed in
[third_party/README.md](third_party/README.md).
