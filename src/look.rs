//! How TagCraft looks, following the system's settings (Section 508 503.2: colour, contrast,
//! font type, font size and focus cursor; WCAG 1.4.3, 1.4.4, 1.4.11):
//!
//! - **High contrast**: Windows' contrast themes with their own colours; on Linux the desktop
//!   portal's `contrast` (GNOME and KDE both set it), then GNOME's own setting.
//! - **Dark mode**: on Linux the desktop portal's `color-scheme`; on Windows and macOS the system
//!   theme as the window system reports it.
//! - **Text size**: Windows' "Make text bigger", GNOME's text scaling, KDE's font size.
//! - **Font**: the system's interface font (Segoe UI on Windows, the desktop's font on Linux).
//! - **Text cursor**: as thick as Windows sets it.
//!
//! Reading takes a few milliseconds and runs on a thread every few seconds, so a change shows
//! without restarting. (Ported from the BlindCraft Launcher's `crates/native/src/appearance.rs`
//! and `crates/ui/src/theme.rs`.)
//!
//! Every colour TagCraft draws is in [`Palette`], in light, dark and high contrast. The tests
//! below check that each text colour reads at 4.5:1 (7:1 in high contrast) and each icon, control
//! edge and focus ring at 3:1 on every surface it is drawn on.

use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use egui::{Color32, FontData, FontDefinitions, FontFamily, Stroke, Theme};

// ---- what the system has set ---------------------------------------------------------------------

/// The system's appearance settings that TagCraft follows.
#[derive(Clone, Debug, PartialEq)]
pub struct SystemLook {
    /// High contrast is on, with the system's own colours when it gives them (Windows).
    pub high_contrast: Option<Option<SystemColors>>,
    /// Dark (`Some(true)`) or light, when the system says and the window system doesn't tell
    /// egui itself (Linux).
    pub dark: Option<bool>,
    /// The system's text size against its normal size (1.0 is normal, 2.25 is Windows' largest).
    pub text_scale: f32,
    /// The text cursor's width in pixels, when the system sets one wider than 1.
    pub caret_width: Option<f32>,
    /// The system's interface font file, when it can be found.
    pub font: Option<PathBuf>,
}

impl Default for SystemLook {
    fn default() -> Self {
        Self { high_contrast: None, dark: None, text_scale: 1.0, caret_width: None, font: None }
    }
}

/// A Windows contrast theme's colours, as (red, green, blue).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemColors {
    /// Window background.
    pub window: [u8; 3],
    /// Text on the window background.
    pub window_text: [u8; 3],
    /// Selected and focused items' background.
    pub highlight: [u8; 3],
    /// Text on `highlight`.
    pub highlight_text: [u8; 3],
    /// Links.
    pub hot_track: [u8; 3],
    /// Disabled text.
    pub gray_text: [u8; 3],
    /// Button background.
    pub button_face: [u8; 3],
    /// Button text.
    pub button_text: [u8; 3],
}

/// Reads the system's appearance settings now.
pub fn read() -> SystemLook {
    #[cfg(windows)]
    {
        windows::read()
    }
    #[cfg(target_os = "linux")]
    {
        linux::read()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        SystemLook::default()
    }
}

/// "r g b" as the Windows registry keeps colours.
#[cfg_attr(not(windows), allow(dead_code))]
fn parse_rgb(text: &str) -> Option<[u8; 3]> {
    let mut parts = text.split_whitespace().map(|p| p.parse::<u8>().ok());
    let rgb = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(rgb)
}

/// A text size factor kept to what makes sense (Windows allows 100 to 225 percent).
#[cfg_attr(target_os = "macos", allow(dead_code))] // macOS has no text size setting to read
fn sane_scale(scale: f32) -> f32 {
    if scale.is_finite() { scale.clamp(1.0, 3.0) } else { 1.0 }
}

/// The number in a portal reply such as "(<uint32 1>,)".
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn portal_number(reply: &str) -> Option<u32> {
    reply.rsplit("uint32").next()?.trim().trim_end_matches([')', ',', '>']).trim().parse().ok()
}

#[cfg(windows)]
mod windows {
    use super::{parse_rgb, sane_scale, SystemColors, SystemLook};
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, REG_DWORD, REG_EXPAND_SZ, REG_SZ, RRF_RT_ANY};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// A value under HKEY_CURRENT_USER: its type and bytes.
    fn value(key: &str, name: &str) -> Option<(u32, Vec<u8>)> {
        let (key, name) = (wide(key), wide(name));
        let (mut kind, mut len) = (0u32, 0u32);
        // SAFETY: the strings are NUL-terminated; the first call only asks for the size.
        let first = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_ANY, &mut kind, std::ptr::null_mut(), &mut len) };
        if first != 0 || len == 0 || len > 4096 {
            return None;
        }
        let mut buf = vec![0u8; len as usize];
        // SAFETY: `buf` holds `len` bytes, as the first call asked for.
        let second = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_ANY, &mut kind, buf.as_mut_ptr().cast(), &mut len) };
        (second == 0).then(|| {
            buf.truncate(len as usize);
            (kind, buf)
        })
    }

    fn text(key: &str, name: &str) -> Option<String> {
        let (kind, bytes) = value(key, name)?;
        if kind != REG_SZ && kind != REG_EXPAND_SZ {
            return None;
        }
        let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|u| *u != 0).collect();
        Some(String::from_utf16_lossy(&units))
    }

    fn dword(key: &str, name: &str) -> Option<u32> {
        let (kind, bytes) = value(key, name)?;
        if kind == REG_DWORD && bytes.len() >= 4 {
            Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
        } else {
            text(key, name)?.trim().parse().ok()
        }
    }

    pub(super) fn read() -> SystemLook {
        // HCF_HIGHCONTRASTON is bit 1 of the Flags value (a string holding a number).
        let on = text(r"Control Panel\Accessibility\HighContrast", "Flags").and_then(|f| f.trim().parse::<u32>().ok()).is_some_and(|f| f & 1 == 1);
        let high_contrast = on.then(|| {
            let colour = |name: &str| text(r"Control Panel\Colors", name).and_then(|t| parse_rgb(&t));
            Some(SystemColors {
                window: colour("Window")?,
                window_text: colour("WindowText")?,
                highlight: colour("Hilight")?,
                highlight_text: colour("HilightText")?,
                hot_track: colour("HotTrackingColor").or_else(|| colour("Hilight"))?,
                gray_text: colour("GrayText")?,
                button_face: colour("ButtonFace")?,
                button_text: colour("ButtonText")?,
            })
        });
        let text_scale = dword(r"Software\Microsoft\Accessibility", "TextScaleFactor").map_or(1.0, |p| sane_scale(p as f32 / 100.0));
        let caret_width = dword(r"Control Panel\Desktop", "CaretWidth").filter(|w| *w > 1 && *w <= 20).map(|w| w as f32);
        let windir = std::env::var_os("WINDIR").map(std::path::PathBuf::from).unwrap_or_else(|| r"C:\Windows".into());
        let font = Some(windir.join("Fonts").join("segoeui.ttf")).filter(|p| p.is_file());
        // Dark mode comes from the window system (winit reads AppsUseLightTheme).
        SystemLook { high_contrast, dark: None, text_scale, caret_width, font }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::{portal_number, sane_scale, SystemLook};

    /// A program's output, quietly (this runs every few seconds; nothing is logged).
    fn output(program: &str, args: &[&str]) -> Option<String> {
        let out = std::process::Command::new(program).args(args).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    /// One of the desktop portal's appearance settings.
    fn portal(key: &str) -> Option<u32> {
        let reply = output(
            "gdbus",
            &[
                "call",
                "--session",
                "--dest",
                "org.freedesktop.portal.Desktop",
                "--object-path",
                "/org/freedesktop/portal/desktop",
                "--method",
                "org.freedesktop.portal.Settings.ReadOne",
                "org.freedesktop.appearance",
                key,
            ],
        )?;
        portal_number(&reply)
    }

    fn desktop_is(name: &str) -> bool {
        std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.split(':').any(|p| p.eq_ignore_ascii_case(name)))
    }

    /// KDE's interface font from kdeglobals: (family, size in points).
    fn kde_font() -> Option<(String, f32)> {
        let config = std::env::var_os("XDG_CONFIG_HOME").map(std::path::PathBuf::from).filter(|p| p.is_absolute()).or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config")))?;
        let text = std::fs::read_to_string(config.join("kdeglobals")).ok()?;
        let mut in_general = false;
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('[') {
                in_general = line == "[General]";
            } else if in_general {
                if let Some(value) = line.strip_prefix("font=") {
                    let mut parts = value.split(',');
                    let family = parts.next()?.trim().to_string();
                    let size = parts.next()?.trim().parse::<f32>().ok()?;
                    return Some((family, size));
                }
            }
        }
        None
    }

    pub(super) fn read() -> SystemLook {
        let gnome = desktop_is("GNOME") || desktop_is("Unity") || desktop_is("Cinnamon") || desktop_is("MATE");
        let high = portal("contrast")
            .map(|n| n == 1)
            .or_else(|| gnome.then(|| output("gsettings", &["get", "org.gnome.desktop.a11y.interface", "high-contrast"])).flatten().map(|v| v == "true"))
            .unwrap_or(false);
        // color-scheme: 1 prefers dark, 2 prefers light, 0 says nothing.
        let dark = match portal("color-scheme") {
            Some(1) => Some(true),
            Some(2) => Some(false),
            _ => gnome.then(|| output("gsettings", &["get", "org.gnome.desktop.interface", "color-scheme"])).flatten().map(|v| v.contains("dark")),
        };
        let kde = if desktop_is("KDE") { kde_font() } else { None };
        let text_scale = if let Some((_, size)) = &kde {
            // KDE's normal interface font is 10 points.
            sane_scale(size / 10.0)
        } else if gnome {
            output("gsettings", &["get", "org.gnome.desktop.interface", "text-scaling-factor"]).and_then(|v| v.parse::<f32>().ok()).map_or(1.0, sane_scale)
        } else {
            1.0
        };
        let pattern = kde.as_ref().map_or_else(|| "sans-serif".to_string(), |(family, _)| family.clone());
        let font = output("fc-match", &[&pattern, "--format=%{file}"]).map(std::path::PathBuf::from).filter(|p| p.is_file());
        SystemLook { high_contrast: high.then_some(None), dark, text_scale, caret_width: None, font }
    }
}

// ---- the colours ---------------------------------------------------------------------------------

/// Every colour TagCraft draws, for one appearance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    pub high_contrast: bool,
    /// Panels.
    pub bg: Color32,
    /// The ribbon, the status bar and the tab strip on the right.
    pub ribbon: Color32,
    /// Behind the page.
    pub canvas: Color32,
    /// Text fields and the boxes behind tree icons.
    pub field: Color32,
    /// Body text.
    pub ink: Color32,
    /// Secondary text (still 4.5:1).
    pub soft: Color32,
    /// Disabled text and icons (no contrast is required, WCAG 1.4.3 exception).
    pub disabled: Color32,
    /// Control edges: 3:1 on every surface (1.4.11).
    pub line: Color32,
    /// Hairlines round pictures and groups, which are decoration.
    pub hairline: Color32,
    /// The header, the File button, a selected tab and the main buttons.
    pub accent: Color32,
    /// Text on `accent`.
    pub on_accent: Color32,
    /// The subtitle on the header.
    pub on_accent_soft: Color32,
    /// Panel titles and section headings.
    pub title: Color32,
    pub link: Color32,
    /// The focus ring: 3:1 on every surface.
    pub focus: Color32,
    /// A selected row.
    pub sel_bg: Color32,
    /// Text on a selected row.
    pub sel_ink: Color32,
    /// The focus ring on a selected row.
    pub sel_focus: Color32,
    pub sel_line: Color32,
    /// A row or button under the mouse.
    pub hover_bg: Color32,
    pub hover_line: Color32,
    pub pressed_bg: Color32,
    pub fail: Color32,
    pub warn: Color32,
    pub pass: Color32,
    /// Icons.
    pub icon: Color32,
    /// Icon badges: add and fix, remove and delete, edit and link.
    pub green: Color32,
    pub red: Color32,
    pub blue: Color32,
    /// Frames of the tag tree's icons: tags and page content.
    pub frame_tag: Color32,
    pub frame_content: Color32,
    /// Code blocks in the manual viewer.
    pub code_bg: Color32,
    pub code_ink: Color32,
    /// Inline code in the manual viewer.
    pub inline_code_bg: Color32,
}

const fn hex(rgb: u32) -> Color32 {
    let [_, r, g, b] = rgb.to_be_bytes();
    Color32::from_rgb(r, g, b)
}

const fn pick(dark: bool, dark_rgb: u32, light_rgb: u32) -> Color32 {
    hex(if dark { dark_rgb } else { light_rgb })
}

/// What is drawn on the page itself: the page stays white, whatever the appearance, because it
/// shows the PDF as it prints.
pub const PAGE_MARK: Color32 = hex(0x1f5fa8);

impl Palette {
    pub const LIGHT: Self = Self::normal(false);
    pub const DARK: Self = Self::normal(true);

    /// TagCraft's own colours. Light keeps the colours TagCraft had; dark is new.
    const fn normal(dark: bool) -> Self {
        Self {
            dark,
            high_contrast: false,
            bg: pick(dark, 0x1e2026, 0xf8f8f8),
            ribbon: pick(dark, 0x262930, 0xf3f5f8),
            canvas: pick(dark, 0x131418, 0xe4e7eb),
            field: pick(dark, 0x14161a, 0xffffff),
            ink: pick(dark, 0xe6e8ec, 0x262b33),
            soft: pick(dark, 0xaab0bb, 0x5c616b),
            disabled: pick(dark, 0x6a707a, 0xa0a0a0),
            line: pick(dark, 0x78818f, 0x737c8c),
            hairline: pick(dark, 0x3a3e46, 0xc8c8c8),
            accent: pick(dark, 0x2a5d9e, 0x1f5fa8),
            on_accent: hex(0xffffff),
            on_accent_soft: pick(dark, 0xd6e4f5, 0xd6e4f5),
            title: pick(dark, 0x8fb8ff, 0x1f5fa8),
            link: pick(dark, 0x8fb8ff, 0x1f5fa8),
            focus: pick(dark, 0x8fb8ff, 0x1f5fa8),
            sel_bg: pick(dark, 0x2b3f5e, 0xd6e6fa),
            sel_ink: pick(dark, 0xe6e8ec, 0x262b33),
            sel_focus: pick(dark, 0x8fb8ff, 0x1f5fa8),
            sel_line: pick(dark, 0x5d86c0, 0x8ab4e0),
            hover_bg: pick(dark, 0x2d3139, 0xe8f1fb),
            hover_line: pick(dark, 0x4f5868, 0xb5cfeb),
            pressed_bg: pick(dark, 0x34445e, 0xcfe0f3),
            fail: pick(dark, 0xff8f86, 0xb71c1c),
            warn: pick(dark, 0xf2b54e, 0x8f5a00),
            pass: pick(dark, 0x7fd68e, 0x26702c),
            icon: pick(dark, 0xdfe3ea, 0x262b33),
            green: pick(dark, 0x6fd08c, 0x1e8a3c),
            red: pick(dark, 0xff8f86, 0xc62828),
            blue: pick(dark, 0x8fb8ff, 0x1f5fa8),
            frame_tag: pick(dark, 0x8cc85a, 0x5b9a2c),
            frame_content: pick(dark, 0xf0a050, 0xb85c00),
            code_bg: pick(dark, 0x0e1014, 0x1d2330),
            code_ink: pick(dark, 0xe6e8ec, 0xf0f3f8),
            inline_code_bg: pick(dark, 0x2d3139, 0xeaeef4),
        }
    }

    /// High contrast: the system's contrast theme colours when it gives them (Windows), or
    /// Windows' own High Contrast Black or White. All text, edges, icons and the focus ring are
    /// the theme's text or highlight colour on its window colour; nothing is shaded or faint.
    pub fn high_contrast(dark: bool, system: Option<SystemColors>) -> Self {
        let c = |rgb: [u8; 3]| Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
        let (window, text, highlight, highlight_text, link, gray) = match system {
            Some(s) => (c(s.window), c(s.window_text), c(s.highlight), c(s.highlight_text), c(s.hot_track), c(s.gray_text)),
            // High Contrast Black.
            None if dark => (hex(0x000000), hex(0xffffff), hex(0x1aebff), hex(0x000000), hex(0xffff00), hex(0x3ff23f)),
            // High Contrast White.
            None => (hex(0xffffff), hex(0x000000), hex(0x37006e), hex(0xffffff), hex(0x00009f), hex(0x600000)),
        };
        Self {
            dark: luminance(window) < 0.5,
            high_contrast: true,
            bg: window,
            ribbon: window,
            canvas: window,
            field: window,
            ink: text,
            soft: text,
            disabled: gray,
            line: text,
            hairline: text,
            accent: highlight,
            on_accent: highlight_text,
            on_accent_soft: highlight_text,
            title: text,
            link,
            focus: highlight,
            sel_bg: highlight,
            sel_ink: highlight_text,
            sel_focus: highlight_text,
            sel_line: highlight,
            hover_bg: window,
            hover_line: highlight,
            pressed_bg: window,
            fail: text,
            warn: text,
            pass: text,
            icon: text,
            green: text,
            red: text,
            blue: text,
            frame_tag: text,
            frame_content: text,
            code_bg: window,
            code_ink: text,
            inline_code_bg: window,
        }
    }

    /// The colours for `theme` with the system's `look`.
    pub fn of(theme: Theme, look: &SystemLook) -> Self {
        let dark = theme == Theme::Dark;
        match look.high_contrast {
            Some(colours) => Self::high_contrast(dark, colours),
            None if dark => Self::DARK,
            None => Self::LIGHT,
        }
    }

    /// Every surface text is drawn on.
    #[cfg(test)]
    pub fn text_surfaces(&self) -> [(&'static str, Color32); 5] {
        [("bg", self.bg), ("ribbon", self.ribbon), ("canvas", self.canvas), ("field", self.field), ("hover", self.hover_bg)]
    }

    /// A tag type's colour (Preview's captions), made darker or lighter until it reads at 4.5:1
    /// on the panels; plain text in high contrast.
    pub fn type_ink(&self, c: Color32) -> Color32 {
        if self.high_contrast { self.ink } else { readable(c, &[self.bg, self.field], 4.5, self.dark) }
    }
}

static CURRENT: RwLock<Palette> = RwLock::new(Palette::LIGHT);

/// The colours in use now (one window, one appearance at a time).
pub fn pal() -> Palette {
    *CURRENT.read().unwrap_or_else(|e| e.into_inner())
}

fn visuals(p: &Palette, caret: Option<f32>) -> egui::Visuals {
    let mut v = if p.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = p.bg;
    v.window_fill = p.bg;
    v.extreme_bg_color = p.field;
    v.text_edit_bg_color = Some(p.field);
    v.faint_bg_color = if p.high_contrast { p.bg } else { v.faint_bg_color };
    v.code_bg_color = p.inline_code_bg;
    v.window_stroke = Stroke::new(1.0, p.line);
    v.hyperlink_color = p.link;
    v.selection.bg_fill = p.accent;
    v.selection.stroke = Stroke::new(1.0, p.on_accent);
    v.warn_fg_color = p.warn;
    v.error_fg_color = p.fail;
    // Text fields, check boxes and buttons are outlined at 3:1 (1.4.11).
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, if p.high_contrast { p.line } else { p.hairline });
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.ink);
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, p.line);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, p.ink);
    v.widgets.hovered.bg_fill = p.hover_bg;
    v.widgets.hovered.weak_bg_fill = p.hover_bg;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, p.focus);
    v.widgets.hovered.fg_stroke = Stroke::new(1.5, p.ink);
    v.widgets.active.bg_fill = p.pressed_bg;
    v.widgets.active.weak_bg_fill = p.pressed_bg;
    v.widgets.active.bg_stroke = Stroke::new(1.0, p.focus);
    v.widgets.active.fg_stroke = Stroke::new(2.0, p.ink);
    v.widgets.open.bg_stroke = Stroke::new(1.0, p.line);
    v.widgets.open.fg_stroke = Stroke::new(1.0, p.ink);
    if p.high_contrast {
        // Buttons and fields take the window colour; their edge is the text colour.
        for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.open] {
            w.bg_fill = p.bg;
            w.weak_bg_fill = p.bg;
        }
    }
    // The text cursor as thick as the system sets it (Section 508 503.2, focus cursor).
    if let Some(width) = caret {
        v.text_cursor.stroke.width = width;
    }
    v
}

/// Puts the light and dark styles in place for the system's `look`, and which of them to show.
pub fn install(ctx: &egui::Context, look: &SystemLook) {
    for theme in [Theme::Dark, Theme::Light] {
        let p = Palette::of(theme, look);
        let mut style = egui::Style { visuals: visuals(&p, look.caret_width), ..egui::Style::default() };
        style.spacing.item_spacing = egui::Vec2::new(6.0, 4.0);
        ctx.set_style_of(theme, style);
    }
    ctx.options_mut(|o| {
        o.theme_preference = match look.dark {
            Some(true) => egui::ThemePreference::Dark,
            Some(false) => egui::ThemePreference::Light,
            None => egui::ThemePreference::System,
        };
        // When nobody says (an X11 desktop without the portal), light, as TagCraft always was.
        o.fallback_theme = Theme::Light;
    });
    sync(ctx, look);
}

/// Picks the palette for the theme showing now (the system can switch it while TagCraft runs).
pub fn sync(ctx: &egui::Context, look: &SystemLook) {
    let p = Palette::of(ctx.theme(), look);
    if pal() != p {
        *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = p;
        ctx.request_repaint();
    }
}

// ---- fonts ---------------------------------------------------------------------------------------

/// egui's fonts with the system's interface font (`system`) first for all text (Section 508 503.2,
/// font type), a common system font last for symbols egui's fonts lack, and the icon fonts.
pub fn install_fonts(ctx: &egui::Context, system: Option<&std::path::Path>) {
    let mut fonts = FontDefinitions::default();
    if let Some(bytes) = system.and_then(|p| std::fs::read(p).ok()) {
        fonts.font_data.insert("system".into(), Arc::new(FontData::from_owned(bytes)));
        if let Some(stack) = fonts.families.get_mut(&FontFamily::Proportional) {
            stack.insert(0, "system".into());
        }
    }
    if let Some(bytes) = crate::platform::fallback_fonts().into_iter().find_map(|p| std::fs::read(p).ok()) {
        fonts.font_data.insert("dejavu".into(), Arc::new(FontData::from_owned(bytes)));
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            if let Some(stack) = fonts.families.get_mut(&family) {
                stack.push("dejavu".into());
            }
        }
    }
    crate::icons::add_fonts(&mut fonts);
    ctx.set_fonts(fonts);
}

// ---- contrast ------------------------------------------------------------------------------------

/// WCAG relative luminance.
pub fn luminance(c: Color32) -> f64 {
    let channel = |v: u8| {
        let s = f64::from(v) / 255.0;
        if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * channel(c.r()) + 0.7152 * channel(c.g()) + 0.0722 * channel(c.b())
}

/// WCAG contrast ratio between two colours (1 to 21).
pub fn contrast(a: Color32, b: Color32) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// `color` made darker (light appearance) or lighter (dark), in small steps, until it reads at
/// `ratio` on every one of `surfaces`, keeping its hue.
pub fn readable(color: Color32, surfaces: &[Color32], ratio: f64, dark: bool) -> Color32 {
    let mut c = color;
    for _ in 0..64 {
        if surfaces.iter().all(|s| contrast(c, *s) >= ratio) {
            return c;
        }
        let step = |v: u8| if dark { v.saturating_add(((255 - u16::from(v)) / 10 + 1) as u8) } else { v.saturating_sub(v / 10 + 1) };
        c = Color32::from_rgb(step(c.r()), step(c.g()), step(c.b()));
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(p: Palette, text_min: f64) {
        let name = match (p.high_contrast, p.dark) {
            (true, true) => "high contrast dark",
            (true, false) => "high contrast light",
            (false, true) => "dark",
            (false, false) => "light",
        };
        for (s_name, s) in p.text_surfaces() {
            // only the start page's two lines are written on the canvas
            let texts: &[(&str, Color32)] = if s_name == "canvas" {
                &[("ink", p.ink), ("soft", p.soft)]
            } else {
                &[("ink", p.ink), ("soft", p.soft), ("title", p.title), ("link", p.link), ("fail", p.fail), ("warn", p.warn), ("pass", p.pass)]
            };
            for &(c_name, c) in texts {
                let ratio = contrast(c, s);
                assert!(ratio >= text_min, "{name}: {c_name} on {s_name} is {ratio:.2}:1, needs {text_min}:1");
            }
            for (c_name, c) in [("focus ring", p.focus), ("control edge", p.line), ("icon", p.icon), ("green badge", p.green), ("red badge", p.red), ("blue badge", p.blue)] {
                let ratio = contrast(c, s);
                assert!(ratio >= 3.0, "{name}: {c_name} on {s_name} is {ratio:.2}:1, needs 3:1");
            }
        }
        // Selected rows: their text, the status colours on them, and the focus ring round them.
        for (c_name, c, min) in [("text", p.sel_ink, text_min), ("focus ring", p.sel_focus, 3.0)] {
            let ratio = contrast(c, p.sel_bg);
            assert!(ratio >= min, "{name}: {c_name} on a selected row is {ratio:.2}:1, needs {min}:1");
        }
        if !p.high_contrast {
            for (c_name, c) in [("fail", p.fail), ("warn", p.warn), ("pass", p.pass)] {
                let ratio = contrast(c, p.sel_bg);
                assert!(ratio >= 4.5, "{name}: {c_name} on a selected row is {ratio:.2}:1");
            }
        }
        // Tree icons: the icon and its frame on the box behind it.
        for (c_name, c, min) in [("icon", p.icon, 4.5), ("tag frame", p.frame_tag, 3.0), ("content frame", p.frame_content, 3.0)] {
            let ratio = contrast(c, p.field);
            assert!(ratio >= min, "{name}: {c_name} in the icon box is {ratio:.2}:1, needs {min}:1");
        }
        for (c_name, fg, bg) in [("header text", p.on_accent, p.accent), ("header subtitle", p.on_accent_soft, p.accent), ("manual code", p.code_ink, p.code_bg), ("inline code", p.ink, p.inline_code_bg), ("pressed button", p.ink, p.pressed_bg)] {
            let ratio = contrast(fg, bg);
            assert!(ratio >= text_min, "{name}: {c_name} is {ratio:.2}:1, needs {text_min}:1");
        }
    }

    /// The signs TagCraft writes are in the fonts it brings itself: the system's fonts
    /// don't have them all, and a missing one shows as an empty box.
    #[test]
    fn the_signs_have_letter_shapes() {
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |_| {});
        out.textures_delta.clear();
        let missing: String = "⏷⏵✖✔⚠⊗○↕↔…–—•“”’€".chars().filter(|c| !ctx.fonts_mut(|f| f.has_glyph(&egui::FontId::proportional(13.0), *c))).collect();
        assert_eq!(missing, "");
    }

    #[test]
    fn light_and_dark_meet_aa() {
        check(Palette::LIGHT, 4.5);
        check(Palette::DARK, 4.5);
    }

    #[test]
    fn high_contrast_meets_aaa() {
        let yellow_on_black = SystemColors {
            window: [0, 0, 0],
            window_text: [255, 255, 255],
            highlight: [26, 235, 255],
            highlight_text: [0, 0, 0],
            hot_track: [255, 255, 0],
            gray_text: [63, 242, 63],
            button_face: [0, 0, 0],
            button_text: [255, 255, 255],
        };
        for p in [Palette::high_contrast(true, None), Palette::high_contrast(false, None), Palette::high_contrast(false, Some(yellow_on_black))] {
            check(p, 7.0);
        }
        assert!(Palette::high_contrast(false, Some(yellow_on_black)).dark, "dark follows the system's window colour");
    }

    #[test]
    fn preview_type_colours_read_on_every_panel() {
        for p in [Palette::LIGHT, Palette::DARK] {
            for role in ["H1", "P", "LI", "TD", "Figure", "Link", "Sect", "TOC", "Unknown"] {
                let c = p.type_ink(crate::app::type_color(role));
                for s in [p.bg, p.field] {
                    assert!(contrast(c, s) >= 4.5, "{role}: {:.2}:1", contrast(c, s));
                }
            }
        }
    }

    #[test]
    fn registry_colours_portal_replies_and_scales() {
        assert_eq!(parse_rgb("255 255 0"), Some([255, 255, 0]));
        assert_eq!(parse_rgb("256 0 0"), None);
        assert_eq!(parse_rgb("1 2 3 4"), None);
        assert_eq!(portal_number("(<uint32 1>,)"), Some(1));
        assert_eq!(portal_number("(<<uint32 2>>,)"), Some(2));
        assert_eq!(portal_number("nothing"), None);
        assert_eq!(sane_scale(2.25), 2.25);
        assert_eq!(sane_scale(0.5), 1.0);
        assert_eq!(sane_scale(f32::NAN), 1.0);
    }

    #[test]
    fn reads_this_system_without_failing() {
        assert!(read().text_scale >= 1.0);
    }

    #[test]
    fn contrast_math() {
        assert!((contrast(Color32::BLACK, Color32::WHITE) - 21.0).abs() < 0.01);
    }
}
