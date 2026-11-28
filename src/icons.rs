//! TagCraft's toolbar icons: a symbol from the Phosphor icon font (MIT, assets/icons) with, where
//! it helps, a small coloured badge saying what the command does to it (add, remove, fix, edit).
//! The pairings are TagCraft's own; the ribbon draws them large above a caption, as the original's
//! ribbon does.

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

/// Frame colours of the tag tree's icons: tags green, page content orange (as the original
/// tells them apart).
pub const FRAME_TAG: Color32 = Color32::from_rgb(0x5b, 0x9a, 0x2c);
pub const FRAME_CONTENT: Color32 = Color32::from_rgb(0xe0, 0x7b, 0x1f);

/// A small framed icon for the tag tree, centred on `c`.
pub fn framed(p: &egui::Painter, c: Pos2, glyph: &str, frame: Color32) {
    let r = Rect::from_center_size(c, Vec2::splat(17.0));
    p.rect(r, 2.0, Color32::WHITE, Stroke::new(1.6, frame), egui::StrokeKind::Inside);
    p.text(c, egui::Align2::CENTER_CENTER, glyph, FontId::new(12.5, regular()), INK);
}

const CHECK_CIRCLE: &str = "\u{E184}";
const X_CIRCLE: &str = "\u{E4F8}";
const PLUS_CIRCLE: &str = "\u{E3D6}";
const WRENCH: &str = "\u{E5D4}";
const PENCIL: &str = "\u{E3B4}";
const TRASH: &str = "\u{E4A6}";

const INK: Color32 = Color32::from_rgb(0x26, 0x2b, 0x33);
const GREEN: Color32 = Color32::from_rgb(0x1e, 0x8a, 0x3c);
const RED: Color32 = Color32::from_rgb(0xc6, 0x28, 0x28);
const BLUE: Color32 = Color32::from_rgb(0x1f, 0x5f, 0xa8);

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
        match self {
            Badge::Add => (PLUS_CIRCLE, GREEN),
            Badge::Remove => (X_CIRCLE, RED),
            Badge::Delete => (TRASH, RED),
            Badge::Fix => (WRENCH, GREEN),
            Badge::Edit => (PENCIL, BLUE),
            Badge::Check => (CHECK_CIRCLE, GREEN),
            Badge::Refresh => (REFRESH, GREEN),
            Badge::Link => (LINK, BLUE),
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

/// Registers the icon fonts as their own font families (text never falls back to them).
pub fn install(ctx: &egui::Context) {
    for (name, data) in [("tc-icons", REGULAR), ("tc-icons-fill", FILL)] {
        ctx.add_font(egui::epaint::text::FontInsert {
            name: name.into(),
            data: egui::FontData::from_static(data),
            families: vec![egui::epaint::text::InsertFontFamily { family: FontFamily::Name(name.into()), priority: egui::epaint::text::FontPriority::Highest }],
        });
    }
}

/// Draws an icon centred on `c`, `size` points tall.
pub fn paint(ui: &Ui, c: Pos2, size: f32, icon: Icon, enabled: bool) {
    let p = ui.painter();
    let fade = |col: Color32| if enabled { col } else { col.gamma_multiply(0.35) };
    p.text(c, egui::Align2::CENTER_CENTER, icon.glyph, FontId::new(size, regular()), fade(INK));
    if let Some(b) = icon.badge {
        let (g, col) = b.glyph();
        let bs = (size * 0.55).round();
        let bc = c + Vec2::new(size * 0.32, size * 0.28);
        p.circle_filled(bc, bs * 0.5, Color32::WHITE);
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

fn frame(ui: &Ui, r: &Response, rect: Rect, selected: bool) {
    let (fill, stroke) = if selected {
        (Color32::from_rgb(0xd6, 0xe6, 0xf7), Color32::from_rgb(0x8a, 0xb4, 0xe0))
    } else if r.is_pointer_button_down_on() {
        (Color32::from_rgb(0xcf, 0xe0, 0xf3), Color32::from_rgb(0x8a, 0xb4, 0xe0))
    } else if r.hovered() || r.has_focus() {
        (Color32::from_rgb(0xe8, 0xf1, 0xfb), Color32::from_rgb(0xb5, 0xcf, 0xeb))
    } else {
        return;
    };
    ui.painter().rect(rect, 3.0, fill, Stroke::new(1.0, stroke), egui::StrokeKind::Inside);
    if r.has_focus() {
        ui.painter().rect_stroke(rect.shrink(1.0), 3.0, Stroke::new(1.0, BLUE), egui::StrokeKind::Inside);
    }
}

/// A large ribbon button: the icon above a caption of up to two lines.
pub fn big(ui: &mut Ui, icon: Icon, caption: &str, enabled: bool, selected: bool) -> Response {
    let text = two_lines(caption);
    let col = if enabled { INK } else { Color32::from_gray(160) };
    let mut job = egui::text::LayoutJob::simple(text, FontId::proportional(11.5), col, f32::INFINITY);
    job.halign = egui::Align::Center;
    let galley = ui.painter().layout_job(job);
    let w = (galley.size().x + 10.0).max(46.0);
    let (rect, r) = ui.allocate_exact_size(Vec2::new(w, 72.0), if enabled { Sense::click() } else { Sense::hover() });
    let label = caption.to_string();
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, selected, &label));
    if ui.is_rect_visible(rect) {
        frame(ui, &r, rect, selected);
        paint(ui, Pos2::new(rect.center().x, rect.top() + 20.0), 28.0, icon, enabled);
        ui.painter().galley(Pos2::new(rect.center().x, rect.top() + 39.0), galley, col);
    }
    r
}

/// A menu row: a small icon and the caption, the width of the menu.
pub fn menu_item(ui: &mut Ui, icon: Icon, caption: &str, enabled: bool) -> Response {
    let col = if enabled { INK } else { Color32::from_gray(160) };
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
