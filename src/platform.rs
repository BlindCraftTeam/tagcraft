//! What differs between Linux (including Flatpak), Windows and macOS: where TagCraft keeps its
//! files, how it hands a file to another program, the fonts it can borrow, and the console.

use std::path::PathBuf;

/// macOS: a folder in ~/Library.
#[cfg(target_os = "macos")]
fn library(sub: &str) -> Option<PathBuf> {
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library").join(sub))
}

/// Where TagCraft keeps data it downloads (OCR languages): ~/.local/share (or $XDG_DATA_HOME,
/// which Flatpak points into ~/.var/app/<id>/data) on Linux, %LOCALAPPDATA% on Windows,
/// ~/Library/Application Support on macOS.
pub fn data_home() -> PathBuf {
    #[cfg(windows)]
    if let Some(p) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(p);
    }
    #[cfg(target_os = "macos")]
    if let Some(p) = library("Application Support") {
        return p;
    }
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Where TagCraft keeps its settings: ~/.config (or $XDG_CONFIG_HOME, which Flatpak points into
/// ~/.var/app/<id>/config) on Linux; with its data on Windows and macOS.
pub fn config_home() -> PathBuf {
    if cfg!(any(windows, target_os = "macos")) {
        return data_home();
    }
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Where TagCraft keeps files it can make again (the manual's web page): ~/.cache (or
/// $XDG_CACHE_HOME) on Linux, %LOCALAPPDATA% on Windows, ~/Library/Caches on macOS, else the
/// temporary folder.
pub fn cache_home() -> PathBuf {
    #[cfg(windows)]
    if let Some(p) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(p);
    }
    #[cfg(target_os = "macos")]
    if let Some(p) = library("Caches") {
        return p;
    }
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .unwrap_or_else(std::env::temp_dir)
}

/// The folder name TagCraft uses inside data_home() and cache_home().
pub const DIR_NAME: &str = if cfg!(any(windows, target_os = "macos")) { "TagCraft" } else { "tagcraft" };

/// The window's application id. On Wayland it must match the menu entry's file name so the
/// taskbar shows TagCraft's icon; every install (Flatpak, Debian, RPM, Arch, install.sh) names
/// its menu entry io.github.BlindCraftTeam.TagCraft.desktop.
pub fn app_id() -> String {
    std::env::var("FLATPAK_ID").unwrap_or_else(|_| "io.github.BlindCraftTeam.TagCraft".into())
}

/// Fonts that may be on the system, tried in order as a fallback for symbols egui's own fonts
/// don't have. The Flatpak runtime has DejaVu; the host's fonts are under /run/host/fonts.
pub fn fallback_fonts() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = vec![];
    #[cfg(windows)]
    {
        let windir = std::env::var_os("WINDIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("C:\\Windows"));
        v.push(windir.join("Fonts\\seguisym.ttf"));
        v.push(windir.join("Fonts\\arial.ttf"));
    }
    #[cfg(target_os = "macos")]
    for p in ["/System/Library/Fonts/Apple Symbols.ttf", "/System/Library/Fonts/Supplemental/Arial Unicode.ttf", "/Library/Fonts/Arial Unicode.ttf"] {
        v.push(PathBuf::from(p));
    }
    for p in ["/usr/share/fonts/dejavu/DejaVuSans.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", "/usr/share/fonts/TTF/DejaVuSans.ttf", "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf", "/run/host/fonts/dejavu/DejaVuSans.ttf"] {
        v.push(PathBuf::from(p));
    }
    v
}

/// Hands a file to the program the desktop opens it with (a web page to the web browser).
/// Linux: xdg-open (inside Flatpak it asks the desktop portal), kde-open or gio.
/// Windows: the shell's "start". macOS: open. Returns how it went, for the status line.
pub fn open_with_desktop(p: &std::path::Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        return match std::process::Command::new("open").arg(p).status() {
            Ok(s) if s.success() => Ok(()),
            Ok(s) => Err(format!("open failed ({s})")),
            Err(e) => Err(format!("open: {e}")),
        };
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // start's first quoted argument is the window title, so give it an empty one
        let mut cmd = std::process::Command::new("cmd");
        cmd.raw_arg(format!("/C start \"\" \"{}\"", p.display()));
        // CREATE_NO_WINDOW: don't flash a console window
        cmd.creation_flags(0x0800_0000);
        return match cmd.status() {
            Ok(s) if s.success() => Ok(()),
            Ok(s) => Err(format!("start failed ({s})")),
            Err(e) => Err(format!("start: {e}")),
        };
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let mut last = String::new();
        for opener in ["xdg-open", "kde-open", "gio"] {
            let mut cmd = std::process::Command::new(opener);
            if opener == "gio" {
                cmd.arg("open");
            }
            match cmd.arg(p).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::piped()).output() {
                Ok(o) if o.status.success() => return Ok(()),
                Ok(o) => last = format!("{opener} failed: {}", String::from_utf8_lossy(&o.stderr).trim()),
                Err(e) => last = format!("{opener}: {e}"),
            }
        }
        Err(last)
    }
}

/// Windows: TagCraft.exe is a windowed program, so it has no console of its own. For the
/// command-line modes (--check, --help, --mcp…) started from a terminal, write to the
/// terminal it was started from. When the output already goes somewhere (a pipe, as with an
/// MCP client, or a file), nothing changes.
#[cfg(windows)]
pub fn attach_parent_console() {
    use windows_sys::Win32::System::Console::{AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_OUTPUT_HANDLE};
    unsafe {
        let h = GetStdHandle(STD_OUTPUT_HANDLE);
        if h.is_null() || h == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

#[cfg(not(windows))]
pub fn attach_parent_console() {}
