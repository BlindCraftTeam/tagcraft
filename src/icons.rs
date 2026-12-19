//! TagCraft's toolbar icons: a symbol from the Phosphor icon font (MIT, assets/icons) with, where
//! it helps, a small coloured badge saying what the command does to it (add, remove, fix, edit).
//! The pairings are TagCraft's own; the ribbon draws them large above a caption, as the original's
//! ribbon does.

use crate::look::pal;
use egui::{Color32, FontFamily, FontId, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2};

const REGULAR: &[u8] = include_bytes!("../assets/icons/Phosphor.ttf");
const FILL: &[u8] = include_bytes!("../assets/icons/Phosphor-Fill.ttf");

pub const FOLDER_OPEN: &str = "\u{E256}";
pub const FILE_X: &str = "\u{E23C}";
pub const FLOPPY_DISK: &str = "\u{E248}";
pub const INFO: &str = "\u{E2CE}";
pub const CERTIFICATE: &str = "\u{E766}";
pub const SIGN_OUT: &str = "\u{E42A}";
pub const UNDO: &str = "\u{E038}";
pub const TAG: &str = "\u{E478}";
pub const MASK: &str = "\u{E9F4}";
pub const NOTE: &str = "\u{E348}";
pub const LAYOUT: &str = "\u{E6D6}";
pub const LINK_BREAK: &str = "\u{E2E4}";
pub const KEY: &str = "\u{E2D6}";
pub const BUG: &str = "\u{E5F4}";
pub const TREE: &str = "\u{E67C}";
pub const EYE_SLASH: &str = "\u{E224}";
pub const BRACKETS: &str = "\u{E860}";
pub const TEXT_T: &str = "\u{E48A}";
pub const SPACE: &str = "\u{E534}";
pub const STACK: &str = "\u{E466}";
pub const TEXT_AA: &str = "\u{E6EE}";
pub const TRANSLATE: &str = "\u{E4A2}";
pub const FILE_PDF: &str = "\u{E702}";
pub const FLAG: &str = "\u{E244}";
pub const LINK: &str = "\u{E2E2}";
pub const BOOKMARK: &str = "\u{E0EA}";
pub const LIST_NUMBERS: &str = "\u{E2F6}";
pub const MAP_PIN: &str = "\u{E316}";
pub const MAGNIFIER: &str = "\u{E30C}";
pub const ZOOM_IN: &str = "\u{E310}";
pub const ZOOM_OUT: &str = "\u{E30E}";
pub const LIST_BULLETS: &str = "\u{E2F2}";
pub const IMAGE: &str = "\u{E2CA}";
pub const EXPAND: &str = "\u{E0A6}";
pub const ARROW_LEFT: &str = "\u{E058}";
pub const ARROW_RIGHT: &str = "\u{E06C}";
pub const SELECTION: &str = "\u{E69A}";
pub const TABLE: &str = "\u{E476}";
pub const QUESTION: &str = "\u{E3E8}";
pub const BOOK_OPEN: &str = "\u{E0E6}";
pub const REFRESH: &str = "\u{E094}";
pub const PAGE_WIDTH: &str = "\u{EB06}";
pub const SCAN: &str = "\u{EBB6}";
pub const DOC: &str = "\u{E230}";
pub const FOLDER: &str = "\u{E25A}";
pub const H1: &str = "\u{E6BC}";
pub const H2: &str = "\u{E6BE}";
pub const H3: &str = "\u{E6C0}";
pub const H4: &str = "\u{E6C2}";
pub const H5: &str = "\u{E6C4}";
pub const H6: &str = "\u{E6C6}";
pub const HEADING: &str = "\u{E6BA}";
pub const PARAGRAPH: &str = "\u{E960}";
pub const LIST_DASHES: &str = "\u{E2F4}";
pub const HASH: &str = "\u{E2A2}";
pub const INDENT: &str = "\u{EA1E}";
pub const ROWS: &str = "\u{E5A2}";
pub const CELL: &str = "\u{E45E}";
pub const TEXTBOX: &str = "\u{EB0A}";
pub const QUOTES: &str = "\u{E660}";
pub const CODE: &str = "\u{E1BC}";
pub const BRACKETS_SQUARE: &str = "\u{E85E}";
pub const TEXT_LINES: &str = "\u{E484}";
pub const PATH: &str = "\u{EB00}";
pub const GRADIENT: &str = "\u{EB42}";
pub const BROKEN: &str = "\u{E4F6}";

/// A small framed icon for the tag tree, centred on `c`. `frame` is the palette's `frame_tag`
/// (tags) or `frame_content` (page content), as the original tells them apart.
pub fn framed(p: &egui::Painter, c: Pos2, glyph: &str, frame: Color32) {
    let r = Rect::from_center_size(c, Vec2::splat(17.0));
    let pal = pal();
    p.rect(r, 2.0, pal.field, Stroke::new(1.6, frame), egui::StrokeKind::Inside);
    p.text(c, egui::Align2::CENTER_CENTER, glyph, FontId::new(12.5, regular()), pal.icon);
}

const CHECK_CIRCLE: &str = "\u{E184}";
const X_CIRCLE: &str = "\u{E4F8}";
const PLUS_CIRCLE: &str = "\u{E3D6}";
const WRENCH: &str = "\u{E5D4}";
const PENCIL: &str = "\u{E3B4}";
const TRASH: &str = "\u{E4A6}";

/// What a command does to the thing its symbol shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Badge {
    Add,
    Remove,
    Delete,
    Fix,
    Edit,
    Check,
    Refresh,
    Link,
}

impl Badge {
    fn glyph(self) -> (&'static str, Color32) {
        let p = pal();
        match self {
            Badge::Add => (PLUS_CIRCLE, p.green),
            Badge::Remove => (X_CIRCLE, p.red),
            Badge::Delete => (TRASH, p.red),
            Badge::Fix => (WRENCH, p.green),
            Badge::Edit => (PENCIL, p.blue),
            Badge::Check => (CHECK_CIRCLE, p.green),
            Badge::Refresh => (REFRESH, p.green),
            Badge::Link => (LINK, p.blue),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Icon {
    pub glyph: &'static str,
    pub badge: Option<Badge>,
}

pub const fn icon(glyph: &'static str) -> Icon {
    Icon { glyph, badge: None }
}

pub const fn with(glyph: &'static str, badge: Badge) -> Icon {
    Icon { glyph, badge: Some(badge) }
}

fn regular() -> FontFamily {
    FontFamily::Name("tc-icons".into())
}

fn filled() -> FontFamily {
    FontFamily::Name("tc-icons-fill".into())
}

/// Adds the icon fonts as their own font families (text never falls back to them).
pub fn add_fonts(fonts: &mut egui::FontDefinitions) {
    for (name, data) in [("tc-icons", REGULAR), ("tc-icons-fill", FILL)] {
        fonts.font_data.insert(name.into(), std::sync::Arc::new(egui::FontData::from_static(data)));
        fonts.families.insert(FontFamily::Name(name.into()), vec![name.into()]);
    }
}

/// Draws an icon centred on `c`, `size` points tall.
pub fn paint(ui: &Ui, c: Pos2, size: f32, icon: Icon, enabled: bool) {
    let p = ui.painter();
    let pal = pal();
    let fade = |col: Color32| if enabled { col } else { pal.disabled };
    p.text(c, egui::Align2::CENTER_CENTER, icon.glyph, FontId::new(size, regular()), fade(pal.icon));
    if let Some(b) = icon.badge {
        let (g, col) = b.glyph();
        let bs = (size * 0.55).round();
        let bc = c + Vec2::new(size * 0.32, size * 0.28);
        p.circle_filled(bc, bs * 0.5, pal.field);
        p.text(bc, egui::Align2::CENTER_CENTER, g, FontId::new(bs, filled()), fade(col));
    }
}

/// A caption split over at most two lines, as evenly as the words allow.
fn two_lines(caption: &str) -> String {
    let words: Vec<&str> = caption.split(' ').collect();
    if words.len() < 2 || caption.len() <= 8 {
        return caption.to_string();
    }
    let mut best = (usize::MAX, 1);
    for i in 1..words.len() {
        let (a, b) = (words[..i].join(" ").len(), words[i..].join(" ").len());
        if a.max(b) < best.0 {
            best = (a.max(b), i);
        }
    }
    format!("{}\n{}", words[..best.1].join(" "), words[best.1..].join(" "))
}

/// A button's background when it is on, pressed, under the mouse or focused. An "on" toggle in
/// high contrast is outlined twice instead of filled, so its icon keeps the text colour.
fn frame(ui: &Ui, r: &Response, rect: Rect, selected: bool) {
    let p = pal();
    let (fill, stroke) = if selected {
        (if p.high_contrast { p.bg } else { p.sel_bg }, Stroke::new(if p.high_contrast { 2.0 } else { 1.0 }, p.sel_line))
    } else if r.is_pointer_button_down_on() {
        (p.pressed_bg, Stroke::new(1.0, p.sel_line))
    } else if r.hovered() || r.has_focus() {
        (p.hover_bg, Stroke::new(1.0, p.hover_line))
    } else {
        return;
    };
    ui.painter().rect(rect, 3.0, fill, stroke, egui::StrokeKind::Inside);
    if r.has_focus() {
        ui.painter().rect_stroke(rect.shrink(if selected && p.high_contrast { 3.0 } else { 1.0 }), 3.0, Stroke::new(1.5, p.focus), egui::StrokeKind::Inside);
    }
}

/// A large ribbon button: the icon above a caption of up to two lines.
pub fn big(ui: &mut Ui, icon: Icon, caption: &str, enabled: bool) -> Response {
    big_button(ui, icon, caption, enabled, None)
}

/// A large ribbon button that is on or off (Tag Selection, Page Width): a toggle button.
pub fn big_toggle(ui: &mut Ui, icon: Icon, caption: &str, enabled: bool, on: bool) -> Response {
    big_button(ui, icon, caption, enabled, Some(on))
}

/// A disabled button stays in the Tab order, read as unavailable, so a keyboard or screen reader
/// user can still find out what it is.
fn big_button(ui: &mut Ui, icon: Icon, caption: &str, enabled: bool, toggle: Option<bool>) -> Response {
    let selected = toggle.unwrap_or(false);
    let text = two_lines(caption);
    let col = if enabled { pal().ink } else { pal().disabled };
    let mut job = egui::text::LayoutJob::simple(text, FontId::proportional(11.5), col, f32::INFINITY);
    job.halign = egui::Align::Center;
    let galley = ui.painter().layout_job(job);
    let w = (galley.size().x + 10.0).max(46.0);
    let (rect, r) = ui.allocate_exact_size(Vec2::new(w, 72.0), if enabled { Sense::click() } else { Sense::focusable_noninteractive() });
    let label = caption.to_string();
    match toggle {
        Some(on) => r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, on, &label)),
        None => r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &label)),
    }
    if ui.is_rect_visible(rect) {
        frame(ui, &r, rect, selected);
        paint(ui, Pos2::new(rect.center().x, rect.top() + 20.0), 28.0, icon, enabled);
        ui.painter().galley(Pos2::new(rect.center().x, rect.top() + 39.0), galley, col);
    }
    r
}

/// A menu row: a small icon and the caption, the width of the menu.
pub fn menu_item(ui: &mut Ui, icon: Icon, caption: &str, enabled: bool) -> Response {
    let col = if enabled { pal().ink } else { pal().disabled };
    let galley = ui.painter().layout_no_wrap(caption.to_string(), FontId::proportional(13.0), col);
    let w = (galley.size().x + 44.0).max(ui.available_width());
    let (rect, r) = ui.allocate_exact_size(Vec2::new(w, 28.0), if enabled { Sense::click() } else { Sense::hover() });
    let label = caption.to_string();
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MenuItem, enabled, &label));
    if ui.is_rect_visible(rect) {
        frame(ui, &r, rect, false);
        paint(ui, Pos2::new(rect.left() + 16.0, rect.center().y), 18.0, icon, enabled);
        ui.painter().galley(Pos2::new(rect.left() + 34.0, rect.center().y - galley.size().y / 2.0), galley, col);
    }
    r
}
