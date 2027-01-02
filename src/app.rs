//! The main window: ribbon, logical structure tree, page view, side panels and dialogs.

use crate::checks::{self, Report, Sev, Summary};
use crate::model::{InsertPos, Kid, PdfDoc, STANDARD_TYPES};
use crate::render::{Job, Renderer};
use crate::tools::{self, BookmarkLevel, DestKinds, RemoveIn};
use crate::util::*;
use crate::look::pal;
use crate::tip::Tip;
use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2};
use lopdf::{Object, ObjectId};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

/// Zoom steps offered in the Zoom menu (percent).
pub const ZOOM_STEPS: &[f32] = &[10.0, 25.0, 50.0, 75.0, 100.0, 125.0, 150.0, 200.0, 400.0, 500.0];
/// Screen pixels per PDF point at 100 % (96 dpi / 72 pt per inch).
/// Screen pixels per PDF point at 100 % zoom: 1 (a 595 pt wide
/// page is 595 px wide at 100 %, before the display's own scaling).
pub(crate) const PX_PER_PT: f32 = 1.0;


/// What Tag Text Automatically does, asked before it runs.
const TAG_TEXT_ASK: &str = "Tag Text Automatically gives every untagged text a tag: neighbouring lines become one paragraph (P), clearly larger text a heading (H1, H2, H3), bullets and numbered items a list, rows of cells a table, and links go in Link tags; blank filler becomes an artifact. Pictures and drawings are left for you to tag. It goes by how the page looks and can be wrong: check the tags and their order in Preview. Undo takes it back.\n\nTag the text now?";

/// File > License Information: TagCraft's licence and the parts it is built from.
const LICENSE_INFO: &str = "TagCraft is open-source software, licensed under the Apache License, Version 2.0. \
You may use, copy, change and share it, also commercially, under that licence's terms. \
It comes with no warranty of any kind.\n\
Source code and the full licence text: https://github.com/BlindCraftTeam/tagcraft\n\n\
There is no licence key, no trial period and no watermark: TagCraft never asks to be activated and works offline.\n\n\
It is built with these open-source parts, each under its own licence:\n\
- egui and eframe (user interface): MIT or Apache-2.0\n\
- lopdf (reading and writing PDF files): MIT\n\
- hayro (drawing PDF pages, standard font widths): Apache-2.0 or MIT\n\
- read-fonts (reading installed fonts for Embed Fonts): MIT or Apache-2.0\n\
- WordCraft and its craft-libs libraries (reading Word files, laying out their pages, writing the PDF), copyright ArtCraft Team and the WordCraft contributors, with Krilla (writing PDF): MIT or Apache-2.0\n\
- Hyphenation lists for Word files: English (Moby Hyphenator II, Grady Ward), public domain; German (Deutschsprachige Trennmustermannschaft), Italian (Claudio Beccari) and Polish (Hanna Kołodziejska, Bogusław Jackowski, Marek Ryćko), MIT; Portuguese (Pedro J. de Rezende, J. Joao Dias Almeida, Leonardo Araujo, Aline Benevides), BSD 3-clause\n\
- TeX hyphenation patterns (hyphenation.org) for 41 more languages, by their authors: MIT, LPPL, BSD-style and free notices; Hungarian (Bence Nagy), MPL 1.1; Latvian (Janis Vilims), LGPL 2.1\n\
- Map outlines from Natural Earth (naturalearthdata.com): public domain\n\
- Czech hyphenation patterns (Petr and Ondřej Sojka): MIT\n\
- Armenian, Indonesian, Macedonian, Malay and Romanian hyphenation patterns, made from the words of the English Wiktionary by its authors: CC BY-SA 4.0\n\
- Carlito (Łukasz Dziedzic), for Word files set in Calibri on a computer without it: SIL Open Font License 1.1\n\
- Caladea (Huerta Tipográfica), the same for Cambria: Apache-2.0\n\
- resvg, usvg and tiny-skia (drawing the SVG pictures of Word files): MIT or Apache-2.0, BSD 3-clause\n\
- Source Sans 3, Source Serif 4, Inter and JetBrains Mono (fonts built in with WordCraft, for text whose own font this computer lacks): SIL Open Font License 1.1\n\
- Phosphor Icons (toolbar icons): MIT\n\
- Tesseract OCR 5.5.4, built in, with its English language file and GlyphLessFont: Apache-2.0\n\
- Leptonica 1.87.0 (image library used by Tesseract): BSD 2-clause\n\
- ureq, rustls and ring (downloading more OCR languages): MIT, Apache-2.0, ISC\n\
- pulldown-cmark (User Manual): MIT\n\
- serde_json, image, rfd and their dependencies: MIT or Apache-2.0\n\n\
The full licence texts come with each part's source code.";

#[derive(Clone, Copy, PartialEq)]
enum Zoom {
    Percent(f32),
    FitPage,
    FitWidth,
}

/// A Word file being made into a tagged PDF in the background.
struct WordJob {
    path: PathBuf,
    rx: std::sync::mpsc::Receiver<Result<crate::word::Made, crate::word::WordError>>,
}

/// How long opening a Word file waits for the PDF before it shows that it is working: a short
/// file opens with no progress window.
const WORD_AT_ONCE: std::time::Duration = std::time::Duration::from_millis(150);

/// OCR running in the background: what it reads and how far it got.
struct OcrJob {
    regions: Vec<crate::ocr::Region>,
    notes: Vec<String>,
    mode: crate::ocr::Mode,
    total: usize,
    done: Arc<std::sync::atomic::AtomicUsize>,
    cancel: Arc<std::sync::atomic::AtomicBool>,
    rx: std::sync::mpsc::Receiver<Result<(Vec<Vec<crate::ocr::Para>>, usize), String>>,
    /// the document's revision when it started: a changed document isn't written to
    rev: u64,
    /// where focus goes back to when it is done (the progress window takes it), and the
    /// Content list entry it was started from (page, first item), if any
    back: Option<egui::Id>,
    from_list: Option<(usize, usize)>,
}

#[derive(Clone, Copy, PartialEq)]
enum RibbonTab {
    Structure,
    Content,
    Font,
    Extras,
    Viewer,
}

#[derive(Clone, Copy, PartialEq)]
enum RightTab {
    Properties,
    Content,
    Settings,
    Checker,
    Rolemap,
    Destinations,
}


#[derive(Clone)]
enum After {
    Open,
    OpenPath(PathBuf),
    Sample,
    Close,
    Quit,
}

enum Dialog {
    Insert { target: Option<ObjectId>, pos: InsertPos, s: String },
    Enclose { s: String, selection_order: bool },
    ChangeType { id: ObjectId, s: String },
    DeleteEmpty { types: BTreeSet<String>, non_standard: bool, keep_alt: bool, keep_actual: bool },
    Rename { rows: Vec<(String, String)> },
    FixRoles { rows: Vec<(String, String)> },
    RemoveProp { key: &'static str, title: &'static str, opt: RemoveIn },
    Bookmarks { levels: [BookmarkLevel; 6] },
    Destinations { kinds: DestKinds },
    Confirm { title: String, text: String, action: ConfirmAction },
    NotSaved { then: After },
    Message { title: String, text: String },
    About,
    /// Tag Selection: the content inside a box drawn on the page, or (items) entries chosen in
    /// the Content list.
    TagRegion { page: usize, rect: [f64; 4], s: String, artifact: bool, place: Place, items: Option<Vec<(usize, Vec<usize>)>> },
    InsertSpaces { opt: crate::spaces::SpaceOptions },
    /// OCR: what to read (0 selected tags, 1 this page, 2 all pages), language, result, installed
    /// languages, Tesseract's version or why it can't run, language to download
    Ocr { scope: u8, lang: String, mode: crate::ocr::Mode, langs: Vec<(String, PathBuf)>, tess: Result<String, String>, get: String, redo: bool },
    Table { table: ObjectId },
    /// TOCI, its text, chosen heading, already linked, include
    LinkToc { rows: Vec<(ObjectId, String, Option<ObjectId>, bool, bool)>, heads: Vec<(ObjectId, String)> },
    Unicode { fonts: Vec<crate::extra::FontCodes>, sel: usize, edits: BTreeMap<u32, String>, only_unmapped: bool },
    /// Embed Fonts: the fonts used without being embedded, the installed font each gets (None:
    /// left as it is), the font looked at, the search text, and the fonts offered for it
    /// (installed font, how it fits) with the font and search they were found for.
    EmbedFonts { needs: Vec<crate::fontembed::Need>, choices: crate::fontembed::Choices, sel: usize, search: String, offered: Vec<(usize, String)>, offered_for: Option<(usize, String)> },
    /// Alternative text for a Figure just tagged.
    AltText { id: ObjectId, text: String },
    /// The password of a Word file being opened, and whether one was tried that did not open it.
    WordPassword { path: PathBuf, password: String, wrong: bool },
    /// A form field's name for screen readers, and whether it is required (the Content list
    /// entry's key).
    Field { key: (usize, usize), name: String, required: bool },
    /// Making form fields from blanks (Content list keys): the name (one blank), a check box
    /// rather than a text field (one blank), and fillable or of a printed form.
    Blanks { keys: Vec<(usize, usize)>, name: String, check: bool, fillable: bool },
}

#[derive(Clone, Copy)]
enum ConfirmAction {
    RemoveStructure,
    DeleteLinks,
    DeleteWithContent(ObjectId),
    TagText,
}

#[derive(Default, Clone)]
struct PropBuf {
    id: Option<ObjectId>,
    rev: u64,
    t: String,
    lang: String,
    alt: String,
    actual: String,
    e: String,
    idstr: String,
    headers: String,
    summary: String,
    bbox: [f64; 4],
}

#[derive(Default, Clone)]
struct SettingsBuf {
    rev: u64,
    loaded: bool,
    title: String,
    lang: String,
}

#[derive(Clone)]
/// One row of the Logical Structure Tree: tags, their "Marked
/// Content (…)" sections, and the page objects inside those.
enum Row {
    Elem(ObjectId, usize),
    /// an annotation reference or a broken reference: (tag, its kid index, depth)
    Content(ObjectId, usize, usize),
    /// a marked-content section: (tag, its kid index, depth)
    Marked(ObjectId, usize, usize),
    /// a page object inside a marked-content section: (tag, kid index, object number, depth)
    Item(ObjectId, usize, usize, usize),
}

/// "1 page", "2 pages".
pub(crate) fn counted(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

pub struct App {
    doc: Option<PdfDoc>,
    doc_gen: u64,
    rev: u64,
    renderer: Renderer,
    textures: HashMap<usize, (egui::TextureHandle, f32)>,
    requested: Option<(u64, usize, f32)>,
    /// The page view in the window's colours (Viewer tab), not its own.
    page_colours: bool,
    /// The window is narrower than MIN_LAYOUT (very large text, or a small window): its parts are
    /// stacked one under the other at the window's width, and the window scrolls down only.
    narrow: bool,
    /// The height of everything above and below the page view when the parts are stacked.
    stack_h: f32,
    /// The widths the side panels were given (at first, or by their dividers): they are taken
    /// again, as far as there is room, when the room changes.
    side_w: [Option<f32>; 2],
    /// The room changed in this frame (another text size or window size, or the parts are side
    /// by side again): the side panels take those widths.
    unstacked: bool,
    page_error: Option<String>,
    page: usize,
    page_box: String,
    zoom: Zoom,
    show_tags: bool,
    selected: Vec<ObjectId>,
    expanded: HashSet<ObjectId>,
    /// opened "Marked Content" rows: (tag, kid index)
    expanded_mc: HashSet<(ObjectId, usize)>,
    search: String,
    scroll_tree_to: Option<ObjectId>,
    ribbon: RibbonTab,
    right: RightTab,
    /// The Preview strip at the bottom is open.
    preview_open: bool,
    /// Checker rows whose open/closed state differs from the default (sets open, the rest closed).
    check_toggled: HashSet<String>,
    report: Option<Arc<Report>>,
    /// The checker's list of `report`, built once for each run of the checks.
    check_rows: Arc<Vec<crate::checktree::Row>>,
    report_rev: u64,
    check_opts: checks::Options,
    cycle: HashMap<String, usize>,
    status: String,
    manual: crate::manual::Viewer,
    dialog: Option<Dialog>,
    props: PropBuf,
    settings: SettingsBuf,
    rolemap_rows: Option<(u64, Vec<(String, String)>)>,
    screenshot: Option<PathBuf>,
    frames: u32,
    shot_requested: bool,
    allow_close: bool,
    hover_elem: Option<ObjectId>,
    tag_tool: bool,
    /// a running OCR job and a language download
    ocr_job: Option<OcrJob>,
    word_job: Option<WordJob>,
    ocr_dl: Option<(String, std::sync::mpsc::Receiver<Result<PathBuf, String>>)>,
    /// the File menu is open
    file_menu: bool,
    /// the Help (?) menu is open
    help_menu: bool,
    drag_from: Option<Pos2>,
    last_title: String,
    focus_row: Option<egui::Id>,
    /// A dialog is showing (so the next one that appears is new), and the control that had focus
    /// when it opened, to give focus back to when it closes.
    dialog_open: bool,
    /// Frames the open dialog has been shown (focus is moved into it in its first two: egui
    /// measures a new dialog in its first frame, when its controls can't take focus yet).
    dialog_frames: u8,
    dialog_back: Option<egui::Id>,
    /// The control that last had focus outside a dialog (a click or a screen reader's action can
    /// clear focus before the dialog it opens appears).
    last_focus: Option<egui::Id>,
    /// The control focused while no drop-down list was open: where focus goes back to when a
    /// choice in a list closes it.
    focus_outside_popup: Option<egui::Id>,
    /// Focus to give back after a dialog closed, and for how many more frames to ask.
    focus_back: Option<(egui::Id, u8)>,
    /// The tag tree's one Tab stop: the row that last had focus.
    tree_stop: Option<egui::Id>,
    /// The checker's one Tab stop, and the row an arrow key moved to (focused next frame).
    check_stop: Option<egui::Id>,
    check_focus: Option<egui::Id>,
    /// The system's appearance settings as last read, the next reading on its way, and when the
    /// last one was asked for.
    look: crate::look::SystemLook,
    look_rx: Option<std::sync::mpsc::Receiver<crate::look::SystemLook>>,
    look_at: std::time::Instant,
    /// The size chosen with Ctrl and plus or minus, on top of the system's text size (1 is normal).
    user_zoom: f32,
    /// Heights of the status bar's, the closed Preview bar's and Search Tag's contents, measured
    /// when they were last filled (they are shown empty first; see `reserve`).
    status_h: f32,
    previewbar_h: f32,
    /// The open Preview's height, changed with its divider.
    preview_h: f32,
    search_h: f32,
    /// The panel dividers: their ids, and the arrow keys that make their panel larger and smaller.
    dividers: Vec<(egui::Id, egui::Key, egui::Key)>,
    /// The Content tab's list, and a spot on the page to scroll into view next frame.
    clist: ClistState,
    page_scroll_to: Option<[f64; 4]>,
    /// The room the window's contents are laid out in: the window's, or MIN_LAYOUT when that's more.
    layout: Vec2,
    /// Whether the window's first size has been looked at (see `fit_screen`).
    fitted: bool,
    /// Areas for OCR from the entries chosen in the Content list (OCR's fourth "Read" choice).
    ocr_areas: Vec<crate::ocr::Region>,
}

/// Which entries the Content list shows.
#[derive(Clone, Copy, Default, PartialEq)]
enum ClistFilter {
    #[default]
    All,
    Untagged,
    Artifacts,
    Fields,
}

/// The Content list's entries, worked out again when the document changes.
struct ClistCache {
    rev: u64,
    list: crate::contentlist::Listing,
}

impl std::ops::Deref for ClistCache {
    type Target = crate::contentlist::Listing;
    fn deref(&self) -> &Self::Target {
        &self.list
    }
}

/// The Content tab's state: its entries, the pages and entries opened in it (entries by page and
/// first item), what it shows, its
/// one Tab stop and the row an arrow key moved to (focused next frame), the entry outlined on
/// the page, and the tag it last followed from the tag tree.
#[derive(Default)]
struct ClistState {
    cache: Option<ClistCache>,
    open: HashSet<usize>,
    parts: HashSet<(usize, usize)>,
    filter: ClistFilter,
    shapes: bool,
    /// Top to bottom, column by column, instead of the file's order.
    by_columns: bool,
    stop: Option<egui::Id>,
    focus: Option<egui::Id>,
    mark: Option<(usize, [f64; 4])>,
    followed: Option<ObjectId>,
    /// The chosen entries (page, first item), where a Shift run starts, and where the last
    /// tagging ended (the list moves on from there).
    sel: Vec<(usize, usize)>,
    anchor: Option<(usize, usize)>,
    after_tag: Option<(usize, usize)>,
    /// The height of what is under the list, measured when it was last drawn.
    footer_h: f32,
    /// OCR started from the list: the entry it was started on (page, first item), and once OCR
    /// is done, where to look for the text it found.
    ocr_from: Option<(usize, usize)>,
    after_ocr: Option<(usize, usize)>,
    /// A field was just named: move on from it to the next field without a name.
    after_field: Option<(usize, usize)>,
    /// From the Checker: the field a problem is about (its page, and its name when the
    /// message gives one; else the page's first field without a tag).
    goto_field: Option<(usize, Option<String>)>,
}

/// What a quick key in the Content list tags its entries as.
type QuickTag = crate::contentlist::QuickTag<'static>;

/// A panel shown empty, holding its place on the screen, to be filled later with `fill`: its
/// controls then come later in the Tab order than the panels drawn in between (egui's Tab order
/// is the order controls are made in, and panels have to be made from the outside in). Returns
/// the rect its content goes in.
fn reserve(ui: &mut egui::Ui, panel: egui::Panel) -> Rect {
    panel.show(ui, |ui| ui.max_rect()).inner
}

/// A side panel: at the window's side, as wide as it was dragged; or, with the window's parts
/// stacked, across the window at a set height. Both have one name, so what is in the panel keeps
/// its identity (and focus) when the window goes from one to the other; `back` is the width the
/// side panel was given, taken again (as far as `range` lets it) in a frame in which the room
/// changed: a panel made narrower by large text is as wide as before when the text is small again.
fn side_panel(side: egui::Panel, across: egui::Panel, stacked: bool, back: Option<f32>, height: f32, default: f32, range: std::ops::RangeInclusive<f32>) -> egui::Panel {
    if stacked {
        return across.resizable(false).exact_size(height);
    }
    match back {
        Some(w) => side.resizable(true).exact_size(w.clamp(*range.start(), *range.end())),
        None => side.resizable(true).default_size(default).size_range(range),
    }
}

/// Fills a rect kept by `reserve`; returns the content's height.
fn fill(ui: &mut egui::Ui, rect: Rect, salt: &str, add: impl FnOnce(&mut egui::Ui)) -> f32 {
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt(salt).max_rect(rect).layout(egui::Layout::top_down(egui::Align::Min)));
    // a little past its edges, in the panel's margin: letters that reach under the line, and the
    // line under text that has focus
    child.set_clip_rect(rect.expand2(Vec2::new(0.0, 3.0)).intersect(ui.clip_rect()));
    add(&mut child);
    child.min_rect().height()
}

/// Keeps a measured height, asking for one more frame when it changed.
fn keep_height(ctx: &egui::Context, h: &mut f32, measured: f32) {
    let measured = measured.ceil().max(12.0);
    if (*h - measured).abs() > 0.5 {
        *h = measured;
        ctx.request_repaint();
    }
}

fn preview_divider_id() -> egui::Id {
    egui::Id::unique("tagcraft-preview-divider")
}

/// The open Preview's divider, along the top edge of `rect` (the Preview's content): dragged, or
/// with the Up and Down arrows when it has focus (turned into increase and decrease, as a screen
/// reader sends them, in `raw_input_hook`). Returns the Preview's new height.
fn preview_divider(ui: &mut egui::Ui, rect: Rect, height: f32, available: f32) -> f32 {
    let id = preview_divider_id();
    let top = rect.top() + 2.0;
    let strip = Rect::from_x_y_ranges(rect.x_range(), rect.top()..=(rect.top() + 6.0));
    let r = ui.interact(strip, id, Sense::click_and_drag());
    let step = ui.spacing().interact_size.y;
    let mut h = height;
    if r.dragged() {
        h -= r.drag_delta().y;
    }
    let (up, down) = ui.input(|i| (i.num_accesskit_action_requests(id, egui::accesskit::Action::Increment), i.num_accesskit_action_requests(id, egui::accesskit::Action::Decrement)));
    h += (up as f32 - down as f32) * step;
    let h = h.clamp(100.0, (available * 0.7).max(100.0));
    if r.hovered() || r.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    let p = pal();
    if r.has_focus() {
        ui.painter().line_segment([Pos2::new(rect.left(), top), Pos2::new(rect.right(), top)], Stroke::new(3.0, p.focus));
    } else if r.hovered() || r.dragged() {
        ui.painter().line_segment([Pos2::new(rect.left(), top), Pos2::new(rect.right(), top)], Stroke::new(2.0, p.line));
    }
    r.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::Role::Splitter, true, "Preview height");
        info.value = Some(f64::from(h / available.max(1.0) * 100.0).round());
        info
    });
    ui.ctx().accesskit_node_builder(id, |node| {
        node.set_description("Up and Down arrows make the Preview taller or shorter");
        node.set_orientation(egui::accesskit::Orientation::Horizontal);
        node.add_action(egui::accesskit::Action::Increment);
        node.add_action(egui::accesskit::Action::Decrement);
    });
    if (h - height).abs() > 0.1 {
        ui.ctx().request_repaint();
    }
    h
}

/// A small button that stays in the Tab order when it can't be used, read as unavailable (as
/// the ribbon's do), so a keyboard or screen reader user can find out what it is.
fn small_tool(ui: &mut egui::Ui, label: &str, enabled: bool, tip: &str) -> egui::Response {
    let text = if enabled { RichText::new(label) } else { RichText::new(label).color(pal().disabled) };
    let button = egui::Button::new(text).small();
    let r = if enabled { ui.add(button) } else { ui.add(button.sense(Sense::focusable_noninteractive())) };
    let r = r.tip(tip);
    let name = label.to_string();
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &name));
    if !enabled {
        focus_ring(ui, &r);
    }
    r
}

/// The focus ring, for a control egui draws none for: one without a frame, or that can't be used.
pub fn focus_ring(ui: &egui::Ui, r: &egui::Response) {
    if r.has_focus() {
        ui.painter().rect_stroke(r.rect.expand(2.0), CornerRadius::same(4), Stroke::new(1.5, pal().focus), StrokeKind::Inside);
    }
}

/// How often the system's appearance settings are read again.
const LOOK_EVERY: std::time::Duration = std::time::Duration::from_secs(3);
/// Ctrl and minus or plus go from half to three times the system's text size (my choice).
const MIN_ZOOM: f32 = 0.5;
/// The least room the window's contents are laid out in, in points. With large text a window holds
/// fewer points than this, and then all of it scrolls, to the control that has focus too.
const MIN_LAYOUT: Vec2 = Vec2::new(600.0, 420.0);
/// With the window's parts stacked: the heights of the tag tree, the panel and the page view.
const STACKED_TREE: f32 = 320.0;
const STACKED_PANEL: f32 = 420.0;
const STACKED_PAGE: f32 = 420.0;
const MAX_ZOOM: f32 = 3.0;

#[derive(Clone, Copy, PartialEq)]
enum Place {
    /// Where the content belongs among what is already tagged (see contentlist.rs).
    ReadingOrder,
    InsideSelected,
    AfterSelected,
    EndOfDocument,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, open: Option<PathBuf>, screenshot: Option<PathBuf>, look: crate::look::SystemLook) -> App {
        let ctx = cc.egui_ctx.clone();
        if cfg!(target_os = "macos") {
            ctx.add_plugin(crate::voiceover::VoiceOver::default());
        }
        #[cfg(target_os = "macos")]
        crate::macquit::install(&ctx);
        // the system's colours, dark mode, high contrast, font and text size
        crate::look::install(&ctx, &look);
        crate::look::install_fonts(&ctx, look.font.as_deref());
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        // a screenshot is always taken at the normal size
        let user_zoom = if screenshot.is_some() { 1.0 } else { crate::settings::size().clamp(MIN_ZOOM, MAX_ZOOM) };
        ctx.set_zoom_factor(user_zoom * look.text_scale);
        let mut app = App {
            doc: None,
            doc_gen: 0,
            rev: 0,
            renderer: Renderer::new(ctx),
            textures: HashMap::new(),
            requested: None,
            page_colours: screenshot.is_none() && crate::settings::page_colours(),
            narrow: false,
            stack_h: 1200.0,
            side_w: [None, None],
            unstacked: false,
            page_error: None,
            page: 0,
            page_box: "1".into(),
            zoom: Zoom::FitWidth,
            show_tags: false,
            selected: vec![],
            expanded: HashSet::new(),
            expanded_mc: HashSet::new(),
            search: String::new(),
            scroll_tree_to: None,
            ribbon: RibbonTab::Structure,
            right: RightTab::Properties,
            preview_open: false,
            check_toggled: HashSet::new(),
            report: None,
            check_rows: Default::default(),
            report_rev: 0,
            check_opts: checks::Options::default(),
            cycle: HashMap::new(),
            status: "Open a PDF or Word document to begin.".into(),
            dialog: None,
            props: PropBuf::default(),
            settings: SettingsBuf::default(),
            rolemap_rows: None,
            screenshot,
            frames: 0,
            shot_requested: false,
            allow_close: false,
            hover_elem: None,
            tag_tool: false,
            ocr_job: None,
            word_job: None,
            ocr_dl: None,
            file_menu: false,
            help_menu: false,
            drag_from: None,
            last_title: String::new(),
            focus_row: None,
            dialog_open: false,
            dialog_frames: 0,
            dialog_back: None,
            last_focus: None,
            focus_outside_popup: None,
            focus_back: None,
            tree_stop: None,
            check_stop: None,
            check_focus: None,
            manual: Default::default(),
            look,
            look_rx: None,
            look_at: std::time::Instant::now(),
            user_zoom,
            status_h: 16.0,
            previewbar_h: 22.0,
            preview_h: 220.0,
            search_h: 44.0,
            dividers: vec![],
            clist: ClistState { open: [0].into(), ..Default::default() },
            page_scroll_to: None,
            layout: MIN_LAYOUT,
            fitted: false,
            ocr_areas: vec![],
        };
        match open {
            Some(p) => app.open_path(p),
            None if app.screenshot.is_some() => app.load_bytes(crate::sample::sample_pdf(), None),
            None => {}
        }
        // TAGCRAFT_DEMO picks a view for screenshots (used to test the panels)
        if let (Some(_), Ok(demo)) = (&app.screenshot, std::env::var("TAGCRAFT_DEMO")) {
            app.demo(&demo);
        }
        app
    }

    fn demo(&mut self, what: &str) {
        let find = |d: &PdfDoc, s: &str| d.tree.order.iter().copied().find(|i| d.tree.nodes[i].s == s);
        for w in what.split(',') {
            match w {
                "figure" | "table" | "list" => {
                    let s = match w { "figure" => "Figure", "table" => "TH", _ => "L" };
                    if let Some(id) = self.doc.as_ref().and_then(|d| find(d, s)) {
                        self.select(id);
                    }
                }
                "tags" => self.show_tags = true,
                "settings" => self.right = RightTab::Settings,
                "contentlist" => self.right = RightTab::Content,
                "rolemap" => self.right = RightTab::Rolemap,
                "dests" => {
                    self.right = RightTab::Destinations;
                    if let Some(d) = self.doc.as_mut() {
                        let m = tools::create_destinations(d, tools::DestKinds { headings: true, ..Default::default() });
                        self.changed(m);
                    }
                }
                "preview" => self.preview_open = true,
                "checker" => self.right = RightTab::Checker,
                "wcag" => {
                    self.right = RightTab::Checker;
                    self.check_toggled.insert("PDF/UA".into());
                    self.check_toggled.insert("WCAG/1 Perceivable".into());
                    self.check_toggled.insert("WCAG/1 Perceivable/1.1 Text Alternatives".into());
                    self.check_toggled.insert("WCAG/1 Perceivable/1.1 Text Alternatives/1.1.1 Non-text Content".into());
                }
                "quality" => {
                    self.right = RightTab::Checker;
                    self.check_toggled.insert("PDF/UA".into());
                    self.check_toggled.insert("WCAG".into());
                }
                "structure" => self.ribbon = RibbonTab::Structure,
                "content" => self.ribbon = RibbonTab::Content,
                "page2" => self.set_page(1),
                "expand" => {
                    if let Some(d) = &self.doc {
                        self.expanded.extend(d.tree.order.iter().copied());
                        for id in &d.tree.order {
                            for (i, k) in d.tree.nodes[id].kids.iter().enumerate() {
                                if matches!(k, Kid::Mcr { .. }) {
                                    self.expanded_mc.insert((*id, i));
                                }
                            }
                        }
                    }
                }
                "bookmarks" => {
                    let mut levels = [BookmarkLevel::default(); 6];
                    levels[0].bold = true;
                    self.dialog = Some(Dialog::Bookmarks { levels });
                }
                "empty" => self.do_after(After::Close),
                "extras" => self.ribbon = RibbonTab::Extras,
                "help" => self.help_menu = true,
                "filemenu" => self.file_menu = true,
                "autotag" => {
                    if let Some(d) = self.doc.as_mut() {
                        let m = d.one_step(crate::autotag::tag_text);
                        self.changed(m);
                        self.run_checks();
                    }
                    if let Some(d) = &self.doc {
                        self.expanded.extend(d.tree.order.iter().copied());
                    }
                }
                "ocr" => {
                    self.ribbon = RibbonTab::Content;
                    self.open_ocr();
                }
                "viewer" => self.ribbon = RibbonTab::Viewer,
                "font" => self.ribbon = RibbonTab::Font,
                "spaces" => self.dialog = Some(Dialog::InsertSpaces { opt: crate::spaces::SpaceOptions::default() }),
                "embedfonts" => {
                    self.ribbon = RibbonTab::Font;
                    self.open_embed_fonts();
                }
                "unicode" => {
                    if let Some(d) = &self.doc {
                        let fonts = crate::extra::fonts_and_codes(d);
                        self.dialog = Some(Dialog::Unicode { fonts, sel: 0, edits: BTreeMap::new(), only_unmapped: false });
                    }
                }
                "tableedit" => {
                    let t = self.doc.as_ref().and_then(|d| d.tree.order.iter().find(|i| d.tree.nodes[i].role() == "Table").copied());
                    if let Some(t) = t {
                        self.select(t);
                        self.ribbon = RibbonTab::Viewer;
                        self.dialog = Some(Dialog::Table { table: t });
                    }
                }
                "manual" => self.manual.show_window(),
                "tagtool" => {
                    self.ribbon = RibbonTab::Viewer;
                    self.tag_tool = true;
                }
                "tagregion" => {
                    self.ribbon = RibbonTab::Viewer;
                    self.tag_tool = true;
                    self.dialog = Some(Dialog::TagRegion { page: self.page, rect: [50.0, 390.0, 420.0, 420.0], s: "P".into(), artifact: false, place: Place::EndOfDocument, items: None });
                }
                "insert" => {
                    let target = self.selected.last().copied();
                    self.dialog = Some(Dialog::Insert { target, pos: InsertPos::After, s: "P".into() });
                }
                "deleteempty" => {
                    self.dialog = Some(Dialog::DeleteEmpty { types: STANDARD_TYPES.iter().filter(|t| !["Figure", "Formula", "Form", "Annot", "Link", "Document"].contains(t)).map(|s| s.to_string()).collect(), non_standard: true, keep_alt: true, keep_actual: true });
                }
                "fixroles" => self.open_fix_roles(),
                "removelang" => self.dialog = Some(Dialog::RemoveProp { key: "Lang", title: "Remove Language Assignments", opt: RemoveIn { structure: true, tagged_content: true, untagged_content: true } }),
                // the other dialogs, to see each in a narrow window
                "enclose" => self.dialog = Some(Dialog::Enclose { s: "Sect".into(), selection_order: false }),
                "rename" => {
                    if let Some(d) = &self.doc {
                        let names: Vec<String> = d.tree.nodes.values().map(|n| n.s.clone()).collect::<BTreeSet<_>>().into_iter().collect();
                        self.dialog = Some(Dialog::Rename { rows: names.into_iter().map(|n| (n.clone(), n)).collect() });
                    }
                }
                "destsdialog" => self.dialog = Some(Dialog::Destinations { kinds: DestKinds { headings: true, ..Default::default() } }),
                "confirm" => self.dialog = Some(Dialog::Confirm { title: "Tag Text Automatically".into(), text: TAG_TEXT_ASK.into(), action: ConfirmAction::TagText }),
                "notsaved" => self.dialog = Some(Dialog::NotSaved { then: After::Close }),
                "license" => self.dialog = Some(Dialog::Message { title: "License Information".into(), text: LICENSE_INFO.into() }),
                "about" => self.dialog = Some(Dialog::About),
                "alttext" => {
                    if let Some(id) = self.primary() {
                        self.dialog = Some(Dialog::AltText { id, text: String::new() });
                    }
                }
                "field" => self.dialog = Some(Dialog::Field { key: (0, 0), name: "Your first name and middle initial".into(), required: false }),
                "blanks" => self.dialog = Some(Dialog::Blanks { keys: vec![(0, 0)], name: "Date of birth".into(), check: false, fillable: true }),
                "changetype" => {
                    if let Some(id) = self.primary() {
                        self.dialog = Some(Dialog::ChangeType { id, s: "P".into() });
                    }
                }
                // (the dialog's rows made from the headings, for a document with no table of contents)
                "linktoc" => {
                    if let Some(d) = &self.doc {
                        let heads: Vec<(ObjectId, String)> = d.tree.order.iter().filter(|i| d.tree.nodes[i].role().starts_with('H')).map(|i| (*i, d.full_text(*i))).collect();
                        let rows = heads.iter().map(|(i, t)| (*i, format!("{t} . . . . 1"), Some(*i), false, true)).collect();
                        self.dialog = Some(Dialog::LinkToc { rows, heads });
                    }
                }
                "alt" => {
                    if let Some(id) = self.primary() {
                        if let Some(d) = self.doc.as_mut() {
                            d.set_text(id, "Alt", Some("Green hills behind the garden beds"));
                        }
                        self.changed("Alternative text set.");
                        self.run_checks();
                    }
                }
                _ => {}
            }
        }
    }

    // ---------- documents ----------

    fn load_bytes(&mut self, bytes: Vec<u8>, path: Option<PathBuf>) {
        match PdfDoc::load(bytes, path.clone()) {
            Ok(d) => {
                self.doc_gen += 1;
                self.rev += 1;
                self.textures.clear();
                self.requested = None;
                self.page = 0;
                self.page_box = "1".into();
                self.selected.clear();
                self.expanded = d.tree.roots.iter().copied().collect();
                self.set_status(format!("Opened {} ({}, {}).", d.title_for_window(), counted(d.pages.len(), "page"), counted(d.tree.nodes.len(), "tag")));
                self.doc = Some(d);
                self.settings.loaded = false;
                self.rolemap_rows = None;
                self.clist = ClistState { open: [0].into(), filter: self.clist.filter, shapes: self.clist.shapes, ..Default::default() };
                self.run_checks();
            }
            Err(e) => {
                self.dialog = Some(Dialog::Message { title: "Error".into(), text: format!("An error occurred while opening the document.\n\n{e}") });
            }
        }
    }

    fn open_path(&mut self, p: PathBuf) {
        if crate::word::is_word(&p) {
            if let Some(d) = self.open_word(p, None) {
                self.dialog = Some(d);
            }
            return;
        }
        match std::fs::read(&p) {
            Ok(b) => self.load_bytes(b, Some(p)),
            Err(e) => self.dialog = Some(Dialog::Message { title: "Error".into(), text: format!("The file could not be read.\n\n{e}") }),
        }
    }

    /// Opens a Word file as the tagged PDF made from it: a document with no file of its own yet,
    /// that Save offers to put beside the Word file. The PDF is made in the background, so the
    /// window stays alive and says that it is working on a long file (see `word_poll`). Gives
    /// the dialog to show when there is one at once: the one that asks for the file's password,
    /// what went wrong, or the fonts that had to be replaced.
    fn open_word(&mut self, p: PathBuf, password: Option<String>) -> Option<Dialog> {
        let error = |text: String| Some(Dialog::Message { title: "Error".into(), text });
        let bytes = match std::fs::read(&p) {
            Ok(b) => b,
            Err(e) => return error(format!("The file could not be read.\n\n{e}")),
        };
        // known from the file's first bytes: asked before any work is done
        if password.is_none() && crate::word::needs_password(&bytes) {
            return Some(Dialog::WordPassword { path: p, password: String::new(), wrong: false });
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let from = p.clone();
        std::thread::spawn(move || {
            let _ = tx.send(crate::word::make_at(&bytes, password.as_deref(), Some(&from)));
        });
        // a picture of the window (--screenshot) waits for the PDF, so it always shows it
        let first = if self.screenshot.is_some() { rx.recv().map_err(|_| std::sync::mpsc::RecvTimeoutError::Disconnected) } else { rx.recv_timeout(WORD_AT_ONCE) };
        match first {
            Ok(made) => self.word_made(p, made),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                self.set_status(format!("Making a tagged PDF from {}…", file_name(&p)));
                self.word_job = Some(WordJob { path: p, rx });
                None
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => error(WORD_FAILED.into()),
        }
    }

    /// Follows a Word file being made into a PDF: a progress window with Cancel, then the PDF.
    fn word_poll(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.word_job else { return };
        match job.rx.try_recv() {
            Ok(made) => {
                let job = self.word_job.take().unwrap();
                if let Some(d) = self.word_made(job.path, made) {
                    self.dialog = Some(d);
                }
            }
            // the work stopped without an answer
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.word_job = None;
                self.dialog = Some(Dialog::Message { title: "Error".into(), text: WORD_FAILED.into() });
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                let name = file_name(&job.path);
                let mut cancel = false;
                // a modal dialog while the PDF is made, with focus on Cancel
                let pid = egui::Id::unique("tagcraft-word-progress");
                egui::Modal::new(pid).area(egui::Modal::default_area(pid).accessible_name("Opening Word file")).show(ctx, |ui| {
                    dialog_heading(ui, "Opening Word file");
                    ui.label(format!("Making a tagged PDF from {name}…"));
                    let c = ui.button("Cancel");
                    if !c.has_focus() {
                        c.request_focus();
                    }
                    cancel = c.clicked();
                });
                if cancel {
                    // the work goes on unseen until it ends; its PDF is dropped
                    self.word_job = None;
                    self.set_status(format!("Stopped: {name} was not opened."));
                }
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
    }

    /// The PDF made from a Word file, opened; or the dialog that says why there is none.
    fn word_made(&mut self, p: PathBuf, made: Result<crate::word::Made, crate::word::WordError>) -> Option<Dialog> {
        use crate::word::WordError;
        let error = |text: String| Some(Dialog::Message { title: "Error".into(), text });
        let made = match made {
            Ok(made) => made,
            Err(WordError::Password) => return Some(Dialog::WordPassword { path: p, password: String::new(), wrong: false }),
            Err(WordError::WrongPassword) => {
                // said at once, and the dialog that asks again is titled "Wrong password"
                self.set_status("That password did not open the file.");
                return Some(Dialog::WordPassword { path: p, password: String::new(), wrong: true });
            }
            Err(WordError::Other(e)) => return error(format!("{WORD_FAILED}\n\n{e}")),
        };
        // Fonts of other widths change the lines and pages: said in a message of its own. Fonts of
        // the same widths only look a little different: said in the status bar.
        // So are the parts of a master document, which are files of their own, and the characters no
        // font here has.
        let fonts = [made.missing_message(), made.fonts_message().filter(|_| made.lines_may_differ())].into_iter().flatten().collect::<Vec<_>>().join("\n\n");
        let notice = match (made.files_message(), fonts.is_empty()) {
            (Some(files), false) => Some(("Parts in other files, and fonts not on this computer", format!("{files}\n\n{fonts}"))),
            (Some(files), true) => Some(("Parts in other files", files)),
            (None, false) => Some(("Fonts not on this computer", fonts)),
            (None, true) => None,
        };
        let fonts_line = if made.lines_may_differ() { None } else { made.fonts_line() };
        let before = self.doc_gen;
        self.load_bytes(made.pdf, None);
        if self.doc_gen == before {
            // the PDF did not open: load_bytes has said why
            return self.dialog.take();
        }
        if let Some(d) = self.doc.as_mut() {
            let from = file_name(&p);
            // the PDF is new and saved nowhere: closing it asks first
            d.made_from = Some(p);
            d.dirty = true;
            let mut made = format!("Made a tagged PDF from {from} ({}, {}). It is not saved yet: Save puts it beside the Word file.", counted(d.pages.len(), "page"), counted(d.tree.nodes.len(), "tag"));
            if let Some(line) = fonts_line {
                made.push(' ');
                made.push_str(&line);
            }
            self.set_status(made);
        }
        notice.map(|(title, text)| Dialog::Message { title: title.into(), text })
    }

    fn guarded(&mut self, then: After) {
        if self.doc.as_ref().map(|d| d.dirty).unwrap_or(false) {
            self.dialog = Some(Dialog::NotSaved { then });
        } else {
            self.do_after(then);
        }
    }

    fn do_after(&mut self, then: After) {
        match then {
            After::Open => {
                if let Some(p) = rfd::FileDialog::new().set_title("Open PDF or Word file").add_filter("PDF and Word documents", &open_endings()).add_filter("PDF documents", &["pdf", "PDF"]).pick_file() {
                    self.open_path(p);
                }
            }
            After::OpenPath(p) => self.open_path(p),
            After::Sample => self.load_bytes(crate::sample::sample_pdf(), None),
            After::Close => {
                self.doc = None;
                self.report = None;
                self.textures.clear();
                self.selected.clear();
                self.set_status("Document closed.");
            }
            After::Quit => {
                self.allow_close = true;
            }
        }
    }

    fn save(&mut self, save_as: bool) -> bool {
        let Some(d) = self.doc.as_mut() else { return false };
        let path = if save_as || d.path.is_none() {
            let mut dlg = rfd::FileDialog::new().set_title("Save PDF").add_filter("PDF documents", &["pdf"]);
            if let Some(p) = &d.path {
                if let Some(dir) = p.parent() {
                    dlg = dlg.set_directory(dir);
                }
                if let Some(f) = p.file_name() {
                    dlg = dlg.set_file_name(f.to_string_lossy());
                }
            } else if let Some(offer) = d.save_as_offer() {
                // a PDF made from a Word file: beside the Word file, under its name
                if let Some(dir) = offer.parent() {
                    dlg = dlg.set_directory(dir);
                }
                if let Some(f) = offer.file_name() {
                    dlg = dlg.set_file_name(f.to_string_lossy());
                }
            } else {
                dlg = dlg.set_file_name("document.pdf");
            }
            match dlg.save_file() {
                Some(p) => p,
                None => return false,
            }
        } else {
            d.path.clone().unwrap()
        };
        match d.save(path.clone()) {
            Ok(()) => {
                self.set_status(format!("Saved {}.", path.display()));
                self.doc_gen += 1;
                self.textures.clear();
                self.requested = None;
                true
            }
            Err(e) => {
                self.dialog = Some(Dialog::Message { title: "Error".into(), text: e });
                false
            }
        }
    }

    /// Sets the status line, which screen readers announce (a live region). The same message
    /// again gets "(again)", so it is announced again.
    fn set_status(&mut self, text: impl Into<String>) {
        let text = text.into();
        // a third time is plain again, so the text always changes
        self.status = if text == self.status { format!("{text} (again)") } else { text };
    }

    fn changed(&mut self, msg: impl Into<String>) {
        self.rev += 1;
        self.set_status(msg);
        if let Some(d) = &self.doc {
            self.selected.retain(|s| d.tree.nodes.contains_key(s));
        }
        self.rolemap_rows = None;
        // page content changed: draw the pages again from a fresh copy of the file
        if let Some(d) = self.doc.as_mut() {
            if d.render_dirty {
                if let Ok(b) = d.to_bytes() {
                    d.bytes = std::sync::Arc::new(b);
                    d.render_dirty = false;
                    self.doc_gen += 1;
                    self.textures.clear();
                    self.requested = None;
                }
            }
        }
    }

    /// Runs the checks and adds their verdict to the status line, so it is announced with the
    /// message before it ("Alternative text set. This PDF contains errors: …").
    fn run_checks(&mut self) {
        let base = self.status_without_verdict();
        self.run_checks_saying(&base);
    }

    /// Runs the checks; the status line becomes `base` followed by the verdict.
    fn run_checks_saying(&mut self, base: &str) {
        if let Some(d) = &self.doc {
            let r = checks::run(d, self.check_opts);
            let verdict = r.summary.text();
            self.check_rows = Arc::new(crate::checktree::rows(&r, false).0);
            self.report = Some(Arc::new(r));
            self.report_rev = self.rev;
            self.cycle.clear();
            let msg = if base.is_empty() { verdict.to_string() } else { format!("{base} {verdict}") };
            self.set_status(msg);
        }
    }

    /// The status message without "(again)" or a verdict at its end.
    fn status_without_verdict(&self) -> String {
        let mut s = self.status.trim_end_matches(" (again)").to_string();
        for v in [checks::Summary::Passed, checks::Summary::Warnings, checks::Summary::Errors, checks::Summary::NoTags, checks::Summary::ParseErrors] {
            if let Some(rest) = s.strip_suffix(v.text()) {
                s = rest.trim_end().to_string();
            }
        }
        s
    }

    fn select(&mut self, id: ObjectId) {
        self.selected = vec![id];
        if let Some(d) = &self.doc {
            let mut cur = d.tree.nodes.get(&id).and_then(|n| n.parent);
            while let Some(p) = cur {
                self.expanded.insert(p);
                cur = d.tree.nodes.get(&p).and_then(|n| n.parent);
            }
            if let Some(pg) = d.first_page_of(id) {
                self.set_page(pg);
            }
        }
        self.scroll_tree_to = Some(id);
        self.right = RightTab::Properties;
    }

    fn set_page(&mut self, p: usize) {
        if let Some(d) = &self.doc {
            self.page = p.min(d.pages.len().saturating_sub(1));
            self.page_box = format!("{}", self.page + 1);
        }
    }

    fn primary(&self) -> Option<ObjectId> {
        self.selected.last().copied()
    }

    // ---------- frame ----------

    /// Names the panel dividers after what they resize (egui calls them all "Resize panel") and
    /// notes the arrow keys that move them.
    fn name_dividers(&mut self, ui: &egui::Ui) {
        use egui::Key;
        let divider = |salt: &str| ui.scope_id().with_salt(egui::IdSalt::new(salt)).with("__resize");
        let mut list = vec![(divider("tree"), Key::ArrowRight, Key::ArrowLeft, "Tag tree width", "Left and Right arrows make the tag tree narrower or wider")];
        list.push((divider("right"), Key::ArrowLeft, Key::ArrowRight, "Panel width", "Left and Right arrows make the panel on the right wider or narrower"));
        for (id, _, _, name, how) in &list {
            ui.ctx().accesskit_node_builder(*id, |node| {
                node.set_label(*name);
                node.set_description(*how);
                // egui gives fractions of the window, which are read as "0"
                let percent = |v: f64| (v * 100.0).round();
                if let Some(v) = node.numeric_value() {
                    node.set_numeric_value(percent(v));
                }
                if let Some(v) = node.min_numeric_value() {
                    node.set_min_numeric_value(percent(v));
                }
                if let Some(v) = node.max_numeric_value() {
                    node.set_max_numeric_value(percent(v));
                }
                if let Some(v) = node.numeric_value_step() {
                    node.set_numeric_value_step(percent(v).max(1.0));
                }
            });
        }
        // (stacked, the side panels have no dividers)
        if self.narrow {
            list.clear();
        }
        self.dividers = list.into_iter().map(|(id, grow, shrink, _, _)| (id, grow, shrink)).collect();
        if self.preview_open {
            self.dividers.push((preview_divider_id(), Key::ArrowUp, Key::ArrowDown));
        }
    }

    /// Follows new system appearance settings (read on a thread every few seconds): colours,
    /// cursor, font and text size, saying when high contrast or the text size changed.
    fn follow_look(&mut self, ctx: &egui::Context) {
        crate::look::sync(ctx, &self.look);
        if let Some(rx) = &self.look_rx {
            match rx.try_recv() {
                Ok(look) => {
                    self.look_rx = None;
                    if look != self.look {
                        self.apply_look(ctx, look);
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.look_rx = None,
            }
        } else if self.look_at.elapsed() >= LOOK_EVERY && self.screenshot.is_none() {
            self.look_at = std::time::Instant::now();
            let (tx, rx) = std::sync::mpsc::channel();
            let wake = ctx.clone();
            let spawned = std::thread::Builder::new().name("system-look".into()).spawn(move || {
                let _ = tx.send(crate::look::read());
                wake.request_repaint();
            });
            if spawned.is_ok() {
                self.look_rx = Some(rx);
            }
        }
        ctx.request_repaint_after(LOOK_EVERY);
    }

    /// The page view in the window's colours or its own; kept for the next start.
    fn set_page_colours(&mut self, on: bool) {
        self.page_colours = on;
        self.textures.clear();
        self.requested = None;
        let kept = if self.screenshot.is_none() { crate::settings::keep_page_colours(on) } else { Ok(()) };
        let said = if on { "The page is shown in the window's colours." } else { "The page is shown in its own colours." };
        match kept {
            Ok(()) => self.set_status(said),
            Err(e) => self.set_status(format!("{said} That could not be kept for the next start: {e}")),
        }
    }

    fn apply_look(&mut self, ctx: &egui::Context, look: crate::look::SystemLook) {
        let old = std::mem::replace(&mut self.look, look);
        if old.high_contrast != self.look.high_contrast || old.caret_width != self.look.caret_width || old.dark != self.look.dark {
            crate::look::install(ctx, &self.look);
            // the page follows, where it is shown in the window's colours
            if self.page_colours {
                self.textures.clear();
                self.requested = None;
            }
            if old.high_contrast.is_some() != self.look.high_contrast.is_some() {
                self.set_status(if self.look.high_contrast.is_some() { "High contrast is on." } else { "High contrast is off." });
            }
        }
        if old.font != self.look.font {
            crate::look::install_fonts(ctx, self.look.font.as_deref());
        }
        if (old.text_scale - self.look.text_scale).abs() > 0.001 {
            ctx.set_zoom_factor(self.user_zoom * self.look.text_scale);
            self.set_status(format!("Following the system's text size: {:.0} percent.", self.look.text_scale * 100.0));
        }
    }

    /// Ctrl and plus or minus make the whole window larger or smaller, and Ctrl+0 goes back to
    /// the system's text size, in every part of the window and in dialogs. The size is kept for
    /// the next start.
    fn zoom_keys(&mut self, ctx: &egui::Context) {
        use egui::gui_zoom::kb_shortcuts as k;
        let (reset, bigger, smaller) = ctx.input_mut(|i| {
            (i.consume_shortcut(&k::ZOOM_RESET), i.consume_shortcut(&k::ZOOM_IN) || i.consume_shortcut(&k::ZOOM_IN_SECONDARY), i.consume_shortcut(&k::ZOOM_OUT))
        });
        let zoom = if reset {
            1.0
        } else if bigger {
            self.user_zoom + 0.1
        } else if smaller {
            self.user_zoom - 0.1
        } else {
            return;
        };
        let zoom = ((zoom * 10.0).round() / 10.0).clamp(MIN_ZOOM, MAX_ZOOM);
        self.user_zoom = zoom;
        ctx.set_zoom_factor(zoom * self.look.text_scale);
        let kept = if self.screenshot.is_none() { crate::settings::keep_size(zoom) } else { Ok(()) };
        let why = kept.err().map(|e| format!(" It can't be kept for next time: {e}.")).unwrap_or_default();
        self.set_status(format!("Size {:.0} percent.{why}", zoom * 100.0));
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        use egui::{Key, Modifiers};
        // with focus in the manual, Page Up and Page Down scroll it
        let pages = !self.manual.inside;
        let (open, save_as, save, undo, check, pgup, pgdn) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::COMMAND, Key::O),
                // before plain Save, which would also take the key with Shift held
                i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::S),
                i.consume_key(Modifiers::COMMAND, Key::S),
                i.consume_key(Modifiers::COMMAND, Key::Z),
                i.consume_key(Modifiers::NONE, Key::F5),
                pages && i.consume_key(Modifiers::NONE, Key::PageUp),
                pages && i.consume_key(Modifiers::NONE, Key::PageDown),
            )
        });
        // not behind a dialog, nor while a Word file is being opened
        if self.dialog.is_some() || self.word_job.is_some() {
            return;
        }
        if open {
            self.guarded(After::Open);
        }
        if save_as {
            self.save(true);
        }
        if save {
            self.save(false);
        }
        if undo {
            self.undo();
        }
        if check {
            self.run_checks_saying("Checked again.");
        }
        if pgup && self.page > 0 {
            self.set_page(self.page - 1);
        }
        if pgdn {
            self.set_page(self.page + 1);
        }
    }

    fn undo(&mut self) {
        if let Some(d) = self.doc.as_mut() {
            if d.undo() {
                self.changed("Last change undone.");
            } else {
                self.set_status("Nothing to undo.");
            }
        }
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        egui::Panel::top("header").frame(egui::Frame::NONE.fill(pal().accent).inner_margin(egui::Margin::symmetric(10, 6))).show(ui, |ui| {
            row(ui, self.narrow, |ui| {
                caption(ui, RichText::new("TagCraft").color(pal().on_accent).strong().size(16.0));
                caption(ui, RichText::new("PDF accessibility editor").color(pal().on_accent_soft));
                if let Some(d) = &self.doc {
                    ui.separator();
                    let t = format!("{}{}", d.title_for_window(), if d.dirty { " •" } else { "" });
                    caption(ui, RichText::new(t).color(pal().on_accent));
                }
            });
        });
    }

    /// A menu that closed takes the focused item with it: focus goes back to the button that
    /// opened the menu, unless a click has put it somewhere else.
    fn menu_closed(&mut self, button: &egui::Response, closed: bool) {
        let elsewhere = button.ctx.input(|i| i.pointer.any_click()) && !button.has_focus();
        if closed && !elsewhere {
            button.request_focus();
            self.last_focus = Some(button.id);
        }
    }

    fn ribbon(&mut self, ui: &mut egui::Ui) {
        use crate::icons::{self as ic, icon, with, Badge};
        egui::Panel::top("ribbon").frame(egui::Frame::NONE.fill(pal().ribbon).inner_margin(egui::Margin { left: 6, right: 6, top: 4, bottom: 2 })).show(ui, |ui| {
            row(ui, self.narrow, |ui| {
                // File opens a menu; the other tabs switch the ribbon
                let file = ui.add(egui::Button::new(RichText::new("File").color(pal().on_accent)).fill(pal().accent).min_size(Vec2::new(54.0, 22.0)));
                menu_button_info(ui, &file, self.file_menu);
                if file.clicked() {
                    self.file_menu = !self.file_menu;
                }
                let mut open = self.file_menu;
                let has = self.doc.is_some();
                let can_undo = self.doc.as_ref().map(|d| !d.undo.is_empty()).unwrap_or(false);
                let mut pick: Option<&'static str> = None;
                egui::Popup::from_response(&file)
                    .kind(egui::PopupKind::Menu)
                    .layout(egui::Layout::top_down_justified(egui::Align::Min))
                    .gap(2.0)
                    .open_bool(&mut open)
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                    .show(|ui| {
                        ui.set_min_width(230.0);
                        ui.set_max_width(250.0);
                        let mut items = vec![];
                        for (ico, name, enabled) in [
                            (icon(ic::FOLDER_OPEN), "Open", true),
                            (icon(ic::FILE_X), "Close", has),
                            (icon(ic::FLOPPY_DISK), "Save", has),
                            (with(ic::FLOPPY_DISK, Badge::Edit), "Save as...", has),
                            (icon(ic::UNDO), "Undo", can_undo),
                            (icon(ic::INFO), "Product Information", true),
                            (icon(ic::CERTIFICATE), "License Information", true),
                            (icon(ic::SIGN_OUT), "Quit", true),
                        ] {
                            if name == "Undo" || name == "Product Information" || name == "Quit" {
                                ui.separator();
                            }
                            let r = ic::menu_item(ui, ico, name, enabled);
                            if r.clicked() {
                                pick = Some(name);
                            }
                            if enabled {
                                items.push(r);
                            }
                        }
                        crate::keys::menu_arrows(ui, &file, &items);
                    });
                if pick.is_some() {
                    open = false;
                }
                self.menu_closed(&file, self.file_menu && !open);
                self.file_menu = open;
                match pick {
                    Some("Open") => self.guarded(After::Open),
                    Some("Close") => self.guarded(After::Close),
                    Some("Save") => {
                        self.save(false);
                    }
                    Some("Save as...") => {
                        self.save(true);
                    }
                    Some("Undo") => self.undo(),
                    Some("Product Information") => self.dialog = Some(Dialog::About),
                    Some("License Information") => self.dialog = Some(Dialog::Message { title: "License Information".into(), text: LICENSE_INFO.into() }),
                    Some("Quit") => self.guarded(After::Quit),
                    _ => {}
                }
                // one Tab stop, on the selected tab; the arrow keys, Home and End choose another
                let tabs = [(RibbonTab::Structure, "Logical Structure"), (RibbonTab::Content, "Content"), (RibbonTab::Font, "Font"), (RibbonTab::Extras, "Extras"), (RibbonTab::Viewer, "Viewer")];
                let current = tabs.iter().position(|(t, _)| *t == self.ribbon).unwrap_or(0);
                let group = crate::keys::Roving::new(egui::Id::unique("ribbon-tabs"), tabs.len(), current);
                ui.scope_builder(egui::UiBuilder::new().accessibility_role(egui::accesskit::Role::TabList).accessibility_label("Ribbon"), |ui| {
                    row(ui, self.narrow, |ui| {
                        for (i, (t, label)) in tabs.iter().enumerate() {
                            let sel = self.ribbon == *t;
                            let txt = if sel { RichText::new(*label).strong().color(pal().on_accent) } else { RichText::new(*label) };
                            let r = ui.add(egui::Button::selectable(sel, txt).sense(group.sense(ui, i)));
                            tab_info(ui, &r, label, sel);
                            if let Some(to) = group.item(ui, i, &r) {
                                self.ribbon = tabs[to].0;
                            }
                            if r.clicked() {
                                self.ribbon = *t;
                            }
                        }
                    });
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let help = ui.add(egui::Button::new(RichText::new(ic::QUESTION).family(egui::FontFamily::Name("tc-icons".into())).size(18.0)).frame(false)).tip("Help: User Manual, Product Information, sample document");
                    help.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Help"));
                    menu_button_info(ui, &help, self.help_menu);
                    focus_ring(ui, &help);
                    if help.clicked() {
                        self.help_menu = !self.help_menu;
                    }
                    let mut hopen = self.help_menu;
                    let mut hpick: Option<&'static str> = None;
                    egui::Popup::from_response(&help)
                        .kind(egui::PopupKind::Menu)
                        .layout(egui::Layout::top_down_justified(egui::Align::Min))
                        .gap(2.0)
                        .open_bool(&mut hopen)
                        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                        .show(|ui| {
                            ui.set_min_width(220.0);
                            ui.set_max_width(240.0);
                            let mut items = vec![];
                            for (ico, name) in [(icon(ic::BOOK_OPEN), "User Manual"), (icon(ic::INFO), "Product Information"), (icon(ic::FILE_PDF), "Open sample document")] {
                                let r = ic::menu_item(ui, ico, name, true);
                                if r.clicked() {
                                    hpick = Some(name);
                                }
                                items.push(r);
                            }
                            crate::keys::menu_arrows(ui, &help, &items);
                        });
                    if hpick.is_some() {
                        hopen = false;
                    }
                    self.menu_closed(&help, self.help_menu && !hopen);
                    self.help_menu = hopen;
                    match hpick {
                        Some("User Manual") => {
                            self.manual.show_window();
                            self.manual.back = Some(help.id);
                            self.set_status("User Manual opened.");
                        }
                        Some("Product Information") => self.dialog = Some(Dialog::About),
                        Some("Open sample document") => self.guarded(After::Sample),
                        _ => {}
                    }
                });
            });
            ui.add_space(2.0);
            let has = self.doc.is_some();
            // side by side, scrolling sideways when they don't fit; stacked, a group under a group,
            // each with its buttons in as many rows as it needs
            let room = ui.available_width();
            let narrow = self.narrow;
            egui::ScrollArea::horizontal().id_salt("ribbonscroll").show(ui, |ui| {
                if narrow {
                    ui.set_max_width(room);
                }
                let groups = |ui: &mut egui::Ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    match self.ribbon {
                        RibbonTab::Structure => {
                            group(ui, "Tags & Roles", |ui| {
                                if ic::big(ui, with(ic::TAG, Badge::Edit), "Rename Tags", has).tip("Give tags new names").clicked() {
                                    if let Some(d) = &self.doc {
                                        let mut names: Vec<String> = d.tree.nodes.values().map(|n| n.s.clone()).collect::<BTreeSet<_>>().into_iter().collect();
                                        names.sort();
                                        self.dialog = Some(Dialog::Rename { rows: names.into_iter().map(|n| (n.clone(), n)).collect() });
                                    }
                                }
                                if ic::big(ui, with(ic::MASK, Badge::Fix), "Fix Roles", has).tip("Map custom tag names to standard types").clicked() {
                                    self.open_fix_roles();
                                }
                                if ic::big(ui, with(ic::TAG, Badge::Check), "Apply Standard Tags", has).tip("Replace custom tag names by the standard type they are mapped to").clicked() {
                                    self.tool(tools::apply_standard_tags);
                                }
                                if ic::big(ui, with(ic::TAG, Badge::Remove), "Delete Empty Tags", has).tip("Take out tags that hold no content").clicked() {
                                    self.dialog = Some(Dialog::DeleteEmpty { types: STANDARD_TYPES.iter().filter(|t| !["Figure", "Formula", "Form", "Annot", "Link", "Document"].contains(t)).map(|s| s.to_string()).collect(), non_standard: true, keep_alt: true, keep_actual: true });
                                }
                            });
                            group(ui, "Properties", |ui| {
                                if ic::big(ui, with(ic::NOTE, Badge::Add), "Add Note IDs", has).tip("Give every Note tag a unique ID").clicked() {
                                    self.tool(tools::add_note_ids);
                                }
                                if ic::big(ui, with(ic::LAYOUT, Badge::Fix), "Fix Placement", has).tip("Set Placement Block on figures, formulas, forms and notes inside grouping tags").clicked() {
                                    self.tool(tools::fix_placement);
                                }
                            });
                            group(ui, "Advanced", |ui| {
                                if ic::big(ui, icon(ic::LINK_BREAK), "Remove broken MCRs", has).tip("Take out marked-content references that point to nothing").clicked() {
                                    self.tool(tools::remove_broken_mcrs);
                                }
                                if ic::big(ui, with(ic::KEY, Badge::Fix), "Repair Parent Keys", has).tip("Repair the parent keys of structure elements").clicked() {
                                    self.tool(tools::repair_parent_keys);
                                }
                                if ic::big(ui, with(ic::BUG, Badge::Remove), "Remove Corrupt Elements", has).tip("Take out structure elements that are damaged").clicked() {
                                    self.tool(tools::remove_corrupt_elements);
                                }
                                if ic::big(ui, with(ic::TREE, Badge::Refresh), "Rebuild Structural Parent Tree", has).tip("Rebuild the table that links page content to its tags").clicked() {
                                    self.tool(tools::rebuild_parent_tree);
                                }
                                if ic::big(ui, with(ic::TREE, Badge::Delete), "Remove Logical Structure", has).tip("Take out every tag; the content stays").clicked() {
                                    self.dialog = Some(Dialog::Confirm { title: "Remove Logical Structure".into(), text: "This process removes all tags from the document; the content stays as it is.\n\nDo you want to continue?".into(), action: ConfirmAction::RemoveStructure });
                                }
                            });
                        }
                        RibbonTab::Content => {
                            group(ui, "Content", |ui| {
                                if ic::big(ui, with(ic::EYE_SLASH, Badge::Add), "Artifact non-tagged content", has).tip("Mark all untagged page content as artifacts").clicked() {
                                    self.tool(tools::artifact_untagged_content);
                                }
                                if ic::big(ui, with(ic::EYE_SLASH, Badge::Remove), "Remove Artifacts", has).tip("Unmark artifacts so their content can be tagged").clicked() {
                                    self.tool(tools::remove_artifacts);
                                }
                                if ic::big(ui, with(ic::BRACKETS, Badge::Remove), "Remove All Containers", has).tip("Unwrap every marked-content container on the pages, keeping the content").clicked() {
                                    self.tool(tools::remove_all_containers);
                                }
                                if ic::big(ui, with(ic::SPACE, Badge::Add), "Insert Spaces", has).tip("Add real space characters where words are separated only by a gap").clicked() {
                                    self.dialog = Some(Dialog::InsertSpaces { opt: crate::spaces::SpaceOptions::default() });
                                }
                                if ic::big(ui, icon(ic::STACK), "Flatten FormXObjects", has).tip("Put the drawing of form XObjects into the page content").clicked() {
                                    self.tool(crate::extra::flatten_forms);
                                }
                            });
                            group(ui, "Recognition", |ui| {
                                if ic::big(ui, with(ic::SCAN, Badge::Add), "OCR Text in Images", has && self.ocr_job.is_none()).tip("Read the text in scanned pages and pictures of text, and tag it (TagCraft addition)").clicked() {
                                    self.open_ocr();
                                }
                                if ic::big(ui, with(ic::TEXT_T, Badge::Add), "Tag Text Automatically", has).tip("Give every untagged text a tag: headings, paragraphs, lists, tables and links (TagCraft addition)").clicked() {
                                    self.dialog = Some(Dialog::Confirm { title: "Tag Text Automatically".into(), text: TAG_TEXT_ASK.into(), action: ConfirmAction::TagText });
                                }
                            });
                        }
                        RibbonTab::Font => {
                            group(ui, "Font", |ui| {
                                if ic::big(ui, with(ic::TEXT_AA, Badge::Add), "Embed Fonts", has).tip("Embed the fonts the pages use without carrying them, from the fonts on this computer").clicked() {
                                    self.open_embed_fonts();
                                }
                                if ic::big(ui, with(ic::TEXT_AA, Badge::Fix), "Fix CID to GID Mapping", has).tip("Give embedded Type 2 CID fonts the CIDToGIDMap PDF/UA requires").clicked() {
                                    self.tool(crate::extra::fix_cid_to_gid);
                                }
                                if ic::big(ui, with(ic::TEXT_AA, Badge::Fix), "Fix Font Glyph Lists", has).tip("Remove each font's CIDSet or CharSet that doesn't list exactly the glyphs its embedded font has").clicked() {
                                    self.tool(crate::fontembed::fix_glyph_lists);
                                }
                                if ic::big(ui, with(ic::TRANSLATE, Badge::Edit), "Edit Unicode Mapping", has).tip("See and correct the Unicode text each character code of a font stands for").clicked() {
                                    if let Some(d) = &self.doc {
                                        let fonts = crate::extra::fonts_and_codes(d);
                                        let sel = fonts.iter().position(|f| f.unmapped() > 0).unwrap_or(0);
                                        self.dialog = Some(if fonts.is_empty() {
                                            Dialog::Message { title: "Edit Unicode Mapping".into(), text: "The pages show no text.".into() }
                                        } else {
                                            Dialog::Unicode { fonts, sel, edits: BTreeMap::new(), only_unmapped: false }
                                        });
                                    }
                                }
                            });
                        }
                        RibbonTab::Extras => {
                            group(ui, "Metadata", |ui| {
                                if ic::big(ui, with(ic::FILE_PDF, Badge::Add), "Add PDF/UA identifier", has).tip("Write the PDF/UA identifier into the XMP metadata").clicked() {
                                    if let Some(d) = self.doc.as_mut() {
                                        d.snapshot();
                                        d.add_pdfua_identifier();
                                    }
                                    self.changed("PDF/UA identifier added to the XMP metadata.");
                                }
                                if ic::big(ui, with(ic::FLAG, Badge::Remove), "Remove Suspect Flag", has).tip("Clear the flag that says the tags may be wrong").clicked() {
                                    self.tool(tools::remove_suspect_flag);
                                }
                                if ic::big(ui, with(ic::FLAG, Badge::Check), "Flag as tagged", has).tip("Mark the document as a tagged PDF").clicked() {
                                    self.tool(tools::flag_as_tagged);
                                }
                            });
                            group(ui, "Annotations", |ui| {
                                if ic::big(ui, with(ic::LINK, Badge::Add), "Tag Links", has).tip("Put every link in a Link tag, inside the tag holding its text (tag the text first)").clicked() {
                                    self.tool(tools::tag_links);
                                }
                                if ic::big(ui, with(ic::LINK, Badge::Edit), "Set Contents key of Link annotations", has).tip("Give every link annotation a description from its text").clicked() {
                                    self.tool(tools::set_link_contents);
                                }
                                if ic::big(ui, with(ic::LINK, Badge::Delete), "Delete Non-Referenced Link Annotations", has).tip("Take out link annotations that aren't in the tag tree").clicked() {
                                    self.dialog = Some(Dialog::Confirm { title: "Warning".into(), text: "This task removes all link annotations that are not referenced in the logical structure. This can't be undone after saving.\n\nDo you want to continue?".into(), action: ConfirmAction::DeleteLinks });
                                }
                            });
                            group(ui, "Navigation", |ui| {
                                if ic::big(ui, with(ic::BOOKMARK, Badge::Add), "Add Bookmarks", has).tip("Make bookmarks from the headings").clicked() {
                                    let mut levels = [BookmarkLevel::default(); 6];
                                    levels[0].bold = true;
                                    self.dialog = Some(Dialog::Bookmarks { levels });
                                }
                                if ic::big(ui, with(ic::LIST_NUMBERS, Badge::Fix), "Set Tab Order", has).tip("Set every page's tab order to follow the structure").clicked() {
                                    self.tool(tools::set_tab_order);
                                }
                                if ic::big(ui, with(ic::MAP_PIN, Badge::Add), "Create Destinations", has).tip("Make named destinations for headings, tables and more").clicked() {
                                    self.dialog = Some(Dialog::Destinations { kinds: DestKinds { headings: true, ..Default::default() } });
                                }
                                if ic::big(ui, with(ic::MAGNIFIER, Badge::Refresh), "Reset Zooms", has).tip("Make links keep the reader's zoom: set the zoom of every link destination to 0").clicked() {
                                    self.tool(tools::reset_zooms);
                                }
                                if ic::big(ui, with(ic::LIST_BULLETS, Badge::Link), "Add Links to Table of Content", has).tip("Link each table of contents entry (TOCI) to its heading").clicked() {
                                    if let Some(d) = &self.doc {
                                        let (rows, heads) = crate::extra::toc_rows(d);
                                        self.dialog = Some(if rows.is_empty() {
                                            Dialog::Message { title: "Add Links to Table of Content".into(), text: "This document has no table of contents entries (TOCI tags). Tag the table of contents as TOC with one TOCI per entry first.".into() }
                                        } else {
                                            Dialog::LinkToc { rows: rows.into_iter().map(|r| (r.toci, r.text, r.target, r.linked, !r.linked && r.target.is_some())).collect(), heads }
                                        });
                                    }
                                }
                            });
                            group(ui, "Accessibility Support Properties", |ui| {
                                for (key, title, ico) in [("Lang", "Remove Language Assignments", ic::TRANSLATE), ("Alt", "Remove Alternate Descriptions", ic::IMAGE), ("ActualText", "Remove Replacement Text", ic::TEXT_T), ("E", "Remove Expansion Text", ic::EXPAND)] {
                                    if ic::big(ui, with(ico, Badge::Remove), title, has).clicked() {
                                        self.dialog = Some(Dialog::RemoveProp { key, title, opt: RemoveIn { structure: true, tagged_content: true, untagged_content: true } });
                                    }
                                }
                            });
                        }
                        RibbonTab::Viewer => {
                            let n = self.doc.as_ref().map(|d| d.pages.len()).unwrap_or(0);
                            group(ui, "Navigation", |ui| {
                                if ic::big(ui, icon(ic::ARROW_LEFT), "Previous", has && self.page > 0).clicked() {
                                    self.set_page(self.page - 1);
                                }
                                ui.vertical(|ui| {
                                    ui.add_space(22.0);
                                    ui.horizontal(|ui| {
                                        let r = ui.add_enabled(has, egui::TextEdit::singleline(&mut self.page_box).desired_width(36.0)).tip("Page number");
                                        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Page number"));
                                        if r.lost_focus() {
                                            if let Ok(p) = self.page_box.trim().parse::<usize>() {
                                                self.set_page(p.max(1) - 1);
                                            } else {
                                                self.page_box = format!("{}", self.page + 1);
                                            }
                                        }
                                        ui.label(format!("/ {n}"));
                                    });
                                });
                                if ic::big(ui, icon(ic::ARROW_RIGHT), "Next", has && self.page + 1 < n).clicked() {
                                    self.set_page(self.page + 1);
                                }
                            });
                            group(ui, "Zoom", |ui| {
                                if ic::big(ui, icon(ic::ZOOM_OUT), "Zoom Out", has).clicked() {
                                    self.zoom = Zoom::Percent(step_zoom(self.current_zoom_percent(), -1));
                                }
                                if ic::big(ui, icon(ic::ZOOM_IN), "Zoom In", has).clicked() {
                                    self.zoom = Zoom::Percent(step_zoom(self.current_zoom_percent(), 1));
                                }
                                let label = match self.zoom {
                                    Zoom::Percent(p) => format!("Zoom {p:.0}%"),
                                    Zoom::FitPage => "Zoom: Fit Page".into(),
                                    Zoom::FitWidth => "Zoom: Fit Page Width".into(),
                                };
                                let zr = ic::big(ui, icon(ic::MAGNIFIER), "Zoom", has).tip(label);
                                egui::Popup::menu(&zr).show(|ui| {
                                    let radio = egui::accesskit::Role::MenuItemRadio;
                                    for z in ZOOM_STEPS {
                                        if option(ui, self.zoom == Zoom::Percent(*z), format!("{z:.0}%"), radio).clicked() {
                                            self.zoom = Zoom::Percent(*z);
                                            chosen(ui);
                                        }
                                    }
                                    if option(ui, self.zoom == Zoom::FitPage, "Fit Page", radio).clicked() {
                                        self.zoom = Zoom::FitPage;
                                        chosen(ui);
                                    }
                                    if option(ui, self.zoom == Zoom::FitWidth, "Fit Page Width", radio).clicked() {
                                        self.zoom = Zoom::FitWidth;
                                        chosen(ui);
                                    }
                                });
                                if ic::big_toggle(ui, icon(ic::PAGE_WIDTH), "Page Width", has, self.zoom == Zoom::FitWidth).clicked() {
                                    self.zoom = Zoom::FitWidth;
                                }
                            });
                            group(ui, "Colours", |ui| {
                                if ic::big_toggle(ui, icon(ic::CIRCLE_HALF), "Window Colours", true, self.page_colours).tip("Show the page in the window's colours, as with high contrast or dark mode: its text in the text colour on the background colour. The PDF is not changed").clicked() {
                                    self.set_page_colours(!self.page_colours);
                                }
                            });
                            group(ui, "Tools", |ui| {
                                if ic::big_toggle(ui, with(ic::SELECTION, Badge::Add), "Tag Selection", has, self.tag_tool).tip("Draw a box on the page to tag or artifact what it touches").clicked() {
                                    self.tag_tool = !self.tag_tool;
                                }
                                let table = self.doc.as_ref().and_then(|d| {
                                    let mut cur = self.primary();
                                    while let Some(id) = cur {
                                        let n = d.tree.nodes.get(&id)?;
                                        if n.role() == "Table" {
                                            return Some(id);
                                        }
                                        cur = n.parent;
                                    }
                                    None
                                });
                                if ic::big(ui, with(ic::TABLE, Badge::Edit), "Table", table.is_some()).tip("Edit the header and data cells of the selected table").disabled_tip("Select a Table tag (or a tag inside one) first").clicked() {
                                    if let Some(t) = table {
                                        self.dialog = Some(Dialog::Table { table: t });
                                    }
                                }
                                ui.vertical(|ui| {
                                    ui.add_space(24.0);
                                    ui.add_enabled(has, egui::Checkbox::new(&mut self.show_tags, "Show tags on page"));
                                });
                            });
                        }
                    }
                };
                if narrow {
                    ui.vertical(groups);
                } else {
                    ui.horizontal(groups);
                }
            });
        });
    }

    // ---------- OCR (a TagCraft addition) ----------

    fn open_ocr(&mut self) {
        self.ocr_areas.clear();
        let Some(d) = &self.doc else { return };
        let langs = crate::ocr::installed();
        let want = crate::ocr::language_for(d.lang().as_deref()).to_string();
        // the document's language, even when it still has to be downloaded (offered first)
        let lang = want.clone();
        let figure_selected = self.selected.iter().any(|s| d.tree.nodes.get(s).map(|n| n.role() == "Figure").unwrap_or(false));
        self.dialog = Some(Dialog::Ocr { scope: if figure_selected { 0 } else { 1 }, lang, mode: crate::ocr::Mode::TextTags, langs, tess: crate::ocr::tesseract(), get: want, redo: false });
    }

    fn start_ocr(&mut self, scope: u8, lang: String, mode: crate::ocr::Mode, dir: PathBuf, redo: bool) {
        let target = match scope {
            0 => crate::ocr::Target::Elements(self.selected.clone()),
            1 => crate::ocr::Target::Page(self.page),
            _ => crate::ocr::Target::AllPages,
        };
        let areas = std::mem::take(&mut self.ocr_areas);
        let Some(d) = self.doc.as_mut() else { return };
        let (regions, notes) = if scope == 3 { (areas, vec![]) } else { crate::ocr::plan(d, &target, redo) };
        if regions.is_empty() {
            // real text, no picture: what such a file needs is tags, not OCR
            let pages: Vec<usize> = match scope {
                1 => vec![self.page],
                _ => (0..d.pages.len()).collect(),
            };
            let untagged_text = pages.iter().any(|p| d.content.get(*p).map(|pc| pc.items.iter().any(|it| it.kind == crate::content::Kind::Text && it.mcid.is_none() && !it.in_artifact && it.text.chars().any(|c| c.is_alphanumeric()))).unwrap_or(false));
            if scope != 0 && untagged_text {
                self.dialog = Some(Dialog::Confirm {
                    title: "OCR Text in Images".into(),
                    text: format!("There is no picture of text to read here: the text on {} is real text already (as a word processor makes it), so OCR isn't needed.\n\nWhat it lacks is tags, so screen readers can't follow it. {TAG_TEXT_ASK}", if scope == 1 { "this page" } else { "these pages" }),
                    action: ConfirmAction::TagText,
                });
                return;
            }
            let mut t = match scope {
                0 => String::from("The selected tags cover no area to read."),
                1 => format!("Nothing to read was found on page {}: it has no picture, or the pictures are too small (under 20 points) or already have tagged text. Pages with text and no picture aren't read.", self.page + 1),
                _ => String::from("Nothing to read was found on any page: no page has a picture, or a page without any text."),
            };
            for n in &notes {
                t.push(' ');
                t.push_str(n);
            }
            self.dialog = Some(Dialog::Message { title: "OCR Text in Images".into(), text: t });
            return;
        }
        let bytes = match d.to_bytes() {
            Ok(b) => Arc::new(b),
            Err(e) => {
                self.dialog = Some(Dialog::Message { title: "OCR Text in Images".into(), text: format!("The document couldn't be prepared for OCR.\n\n{e}") });
                return;
            }
        };
        let boxes = crate::ocr::page_boxes(d);
        let done = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel();
        let (r2, d2, c2) = (regions.clone(), done.clone(), cancel.clone());
        std::thread::spawn(move || {
            let _ = tx.send(crate::ocr::recognize(bytes, &boxes, &r2, &lang, &dir, &d2, &c2));
        });
        self.set_status(format!("Reading text in {} pictures…", regions.len()));
        let from_list = if scope == 3 { self.clist.ocr_from.take() } else { None };
        self.ocr_job = Some(OcrJob { total: regions.len(), regions, notes, mode, done, cancel, rx, rev: self.rev, back: self.dialog_back.or(self.last_focus), from_list });
    }

    /// Follows a running OCR job and language download: progress window, then the result.
    fn ocr_poll(&mut self, ctx: &egui::Context) {
        if let Some((code, rx)) = &self.ocr_dl {
            match rx.try_recv() {
                Ok(r) => {
                    let name = crate::ocr::language_name(code);
                    let code = code.clone();
                    self.ocr_dl = None;
                    match r {
                        Ok(_) => {
                            self.set_status(format!("{name} OCR language downloaded."));
                            if let Some(Dialog::Ocr { langs, lang, .. }) = self.dialog.as_mut() {
                                *langs = crate::ocr::installed();
                                *lang = code;
                            }
                        }
                        Err(e) => self.set_status(e),
                    }
                }
                Err(_) => ctx.request_repaint_after(std::time::Duration::from_millis(200)),
            }
        }
        let Some(job) = &self.ocr_job else { return };
        match job.rx.try_recv() {
            Ok(res) => {
                let job = self.ocr_job.take().unwrap();
                match res {
                    Err(e) => self.dialog = Some(Dialog::Message { title: "OCR Text in Images".into(), text: e }),
                    Ok(_) if self.rev != job.rev => {
                        self.dialog = Some(Dialog::Message { title: "OCR Text in Images".into(), text: "The document changed while the text was being read, so nothing was added. Run OCR again.".into() });
                    }
                    Ok((results, undrawn)) => {
                        let mut notes = job.notes.clone();
                        if undrawn > 0 {
                            notes.push(format!("{undrawn} pictures couldn't be drawn for reading."));
                        }
                        if let Some(d) = self.doc.as_mut() {
                            let msg = d.one_step(|d| crate::ocr::apply(d, &job.regions, &results, job.mode, &notes));
                            self.changed(msg);
                        }
                        // focus back where OCR was started (the progress window had it); from
                        // the Content list, on to the text OCR found
                        self.focus_back = job.back.map(|b| (b, 2));
                        self.clist.after_ocr = job.from_list;
                    }
                }
            }
            Err(_) => {
                let (n, total) = (job.done.load(std::sync::atomic::Ordering::Relaxed), job.total);
                let cancel = job.cancel.clone();
                // a modal dialog while OCR runs, with focus on Cancel
                let pid = egui::Id::unique("tagcraft-ocr-progress");
                egui::Modal::new(pid).area(egui::Modal::default_area(pid).accessible_name("Reading text (OCR)")).show(ctx, |ui| {
                    dialog_heading(ui, "Reading text (OCR)");
                    ui.label(format!("Reading text: {n} of {total} pictures done."));
                    ui.add(egui::ProgressBar::new(n as f32 / total.max(1) as f32).desired_width(260.0));
                    let c = ui.button("Cancel");
                    if !c.has_focus() {
                        c.request_focus();
                    }
                    if c.clicked() {
                        cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                });
                ctx.request_repaint_after(std::time::Duration::from_millis(200));
            }
        }
    }

    fn tool(&mut self, f: fn(&mut PdfDoc) -> String) {
        if let Some(d) = self.doc.as_mut() {
            let msg = d.one_step(f);
            self.changed(msg);
        }
    }

    fn open_embed_fonts(&mut self) {
        let Some(d) = &self.doc else { return };
        let needs = crate::fontembed::needs(d);
        self.dialog = Some(if needs.is_empty() {
            Dialog::Message { title: "Embed Fonts".into(), text: "Every font the pages use is embedded already.".into() }
        } else {
            let faces = crate::fontembed::installed();
            let choices = crate::fontembed::default_choices(&needs, faces);
            Dialog::EmbedFonts { needs, choices, sel: 0, search: String::new(), offered: vec![], offered_for: None }
        });
    }

    fn open_fix_roles(&mut self) {
        if let Some(d) = &self.doc {
            let mut rows: Vec<(String, String)> = vec![];
            let used: BTreeSet<String> = d.tree.nodes.values().map(|n| n.s.clone()).filter(|s| !crate::model::is_standard(s)).collect();
            for u in used {
                let role = d.tree.resolve(&u).unwrap_or_default();
                rows.push((u, role));
            }
            for (a, b) in &d.tree.role_map {
                if !rows.iter().any(|(x, _)| x == a) && !crate::model::is_standard(a) {
                    rows.push((a.clone(), d.tree.resolve(b).unwrap_or_default()));
                }
            }
            self.dialog = Some(Dialog::FixRoles { rows });
        }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let h = fill(ui, rect, "status-fill", |ui| {
            // the verdict on the right first, then the message in the room that is left (cut
            // off with "…", the whole of it on hover and for screen readers)
            // the whole message (wrapped, not cut off), a live region: every new message
            // is announced without moving focus
            let status = self.status.clone();
            let message = |ui: &mut egui::Ui| {
                let r = ui.add(egui::Label::new(RichText::new(&status).small()).wrap());
                ui.ctx().accesskit_node_builder(r.id, |node| {
                    node.set_role(egui::accesskit::Role::Status);
                    node.set_live(egui::accesskit::Live::Polite);
                    node.clear_value();
                    node.clear_description();
                    node.set_label(status.clone());
                });
            };
            let verdict = self.report.as_ref().filter(|_| self.doc.is_some()).map(|r| (r.summary.text(), summary_color(r.summary).0));
            // with the window's parts stacked: the message, and the verdict under it
            if self.narrow {
                message(ui);
                if let Some((text, c)) = verdict {
                    ui.add(egui::Label::new(RichText::new(text).small().color(c)).wrap());
                }
                return;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some((text, c)) = verdict {
                    ui.label(RichText::new(text).small().color(c));
                    ui.add_space(12.0);
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), message);
            });
        });
        keep_height(ui.ctx(), &mut self.status_h, h);
    }

    // ---------- tree ----------

    /// Notes the width a side panel was given: its first width, or one from its divider. A width
    /// it only has because there is less room (large text) is not noted, so it gets the width it
    /// was given back when there is room again.
    fn keep_side_width(&mut self, which: usize, now: f32, range: std::ops::RangeInclusive<f32>) {
        if self.narrow || self.unstacked {
            return;
        }
        let given = self.side_w[which].map(|w| w.clamp(*range.start(), *range.end()));
        if given.is_none_or(|g| (g - now).abs() > 0.5) {
            self.side_w[which] = Some(now);
        }
    }

    fn tree_panel(&mut self, ui: &mut egui::Ui) {
        // widths in proportion to the window, so large text (where a point is bigger and the
        // window holds fewer of them) still leaves room for the page between the panels
        let w = self.layout.x;
        let range = 220.0f32.min(w * 0.2)..=(w * 0.32).max(120.0);
        let side = side_panel(egui::Panel::left("tree"), egui::Panel::top("tree"), self.narrow, self.unstacked.then_some(self.side_w[0]).flatten(), STACKED_TREE, 340.0f32.min(w * 0.28), range.clone());
        let shown = side.show(ui, |ui| {
            ui.add_space(4.0);
            let h = ui.label(RichText::new("Logical Structure Tree").strong());
            heading_info(ui, &h, "Logical Structure Tree", 2);
            let Some(_) = &self.doc else {
                ui.label("No document open.");
                // else the panel shrinks to these words, and stays that narrow
                ui.take_available_width();
                return;
            };
            // Search Tag at the bottom of the panel; placed now, filled after
            // the tree, so Tab reaches it after the tree
            let search_rect = reserve(ui, egui::Panel::bottom("treesearch").exact_size(self.search_h + 12.0).frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(0, 4))));
            let sel = self.primary();
            ui.horizontal_wrapped(|ui| {
                let ins = ui.small_button("+ Insert").tip("Insert new tag after the selection");
                name_widget(ui, &ins, "Insert");
                if ins.clicked() {
                    self.dialog = Some(Dialog::Insert { target: sel, pos: if sel.is_some() { InsertPos::After } else { InsertPos::Inside }, s: "P".into() });
                }
                if small_tool(ui, "Delete", sel.is_some(), "Delete tag (keep its content)").clicked() {
                    if let (Some(id), Some(d)) = (sel, self.doc.as_mut()) {
                        d.delete(id, true);
                        self.changed("Tag deleted; its content moved up.");
                    }
                }
                if small_tool(ui, "Up", sel.is_some(), "Move up").clicked() {
                    if let (Some(id), Some(d)) = (sel, self.doc.as_mut()) {
                        d.move_sibling(id, -1);
                        self.changed("Moved up.");
                    }
                }
                if small_tool(ui, "Down", sel.is_some(), "Move down").clicked() {
                    if let (Some(id), Some(d)) = (sel, self.doc.as_mut()) {
                        d.move_sibling(id, 1);
                        self.changed("Moved down.");
                    }
                }
                if small_tool(ui, "Indent", sel.is_some(), "Move into the previous tag").clicked() {
                    if let (Some(id), Some(d)) = (sel, self.doc.as_mut()) {
                        d.indent(id);
                        self.changed("Moved into the previous tag.");
                    }
                }
                if small_tool(ui, "Outdent", sel.is_some(), "Move out of the parent tag").clicked() {
                    if let (Some(id), Some(d)) = (sel, self.doc.as_mut()) {
                        d.outdent(id);
                        self.changed("Moved out of the parent tag.");
                    }
                }
                if small_tool(ui, "Enclose", !self.selected.is_empty(), "Put the selected tags inside a new tag").clicked() {
                    self.dialog = Some(Dialog::Enclose { s: "Sect".into(), selection_order: false });
                }
            });
            ui.separator();
            if self.doc.as_ref().map(|d| d.tree.roots.is_empty()).unwrap_or(false) {
                // what an untagged document needs first: its text tagged, or (a scan) read; it
                // scrolls, so large text doesn't push it under Search Tag
                let help_h = (ui.available_height() * 0.6).max(60.0);
                egui::ScrollArea::vertical().id_salt("tree-untagged-help").max_height(help_h).auto_shrink([false, true]).show(ui, |ui| {
                let has_text = self.doc.as_ref().map(|d| d.content.iter().any(|pc| pc.items.iter().any(|it| it.kind == crate::content::Kind::Text && !it.in_artifact && it.text.chars().any(|c| c.is_alphanumeric())))).unwrap_or(false);
                if has_text {
                    ui.label(RichText::new("This document has text, but no tags yet.").strong());
                    ui.label("Screen readers need tags to follow it. TagCraft can tag all the text for you: paragraphs, and headings for larger text. You can check and change the result afterwards; Undo takes it back.");
                    ui.add_space(4.0);
                    if ui.add(egui::Button::new(RichText::new("Tag the text automatically").strong().color(pal().on_accent)).fill(pal().accent).min_size(Vec2::new(0.0, 30.0))).tip("Content tab → Tag Text Automatically").clicked() {
                        if let Some(d) = self.doc.as_mut() {
                            let m = d.one_step(crate::autotag::tag_text);
                            self.changed(m);
                            self.run_checks();
                        }
                    }
                    ui.add_space(4.0);
                    ui.label(RichText::new("Or tag it piece by piece: from the keyboard in the Content tab's list, or by drawing boxes on the page with Tag Selection.").small());
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Tag from the Content list").clicked() {
                            self.right = RightTab::Content;
                        }
                        if ui.button("Tag by drawing boxes").clicked() {
                            self.ribbon = RibbonTab::Viewer;
                            self.tag_tool = true;
                        }
                    });
                } else {
                    ui.label(RichText::new("This document has no tags and no text yet.").strong());
                    ui.label("Its pages are probably scanned pictures. TagCraft can read the text in them (OCR) and tag it.");
                    ui.add_space(4.0);
                    if ui.add(egui::Button::new(RichText::new("Read the text (OCR)").strong().color(pal().on_accent)).fill(pal().accent).min_size(Vec2::new(0.0, 30.0))).tip("Content tab → OCR Text in Images").clicked() {
                        self.ribbon = RibbonTab::Content;
                        self.open_ocr();
                    }
                    ui.add_space(4.0);
                    if ui.button("Tag by drawing boxes").clicked() {
                        self.ribbon = RibbonTab::Viewer;
                        self.tag_tool = true;
                    }
                }
                });
            }
            let rows = self.visible_rows();
            let row_h = 20.0;
            if let Some(row) = crate::voiceover::wanted_row(ui.ctx(), rows.iter().map(row_id)) {
                self.focus_row = Some(row);
            }
            let focus_idx = self.focus_row.and_then(|f| rows.iter().position(|r| row_id(r) == f));
            let focus_scroll = focus_idx.filter(|i| !crate::voiceover::stays(ui.ctx(), "tags", *i));
            let scroll_idx = self.scroll_tree_to.take().and_then(|t| rows.iter().position(|r| matches!(r, Row::Elem(i, _) if *i == t))).or(focus_scroll);
            let mut sa = egui::ScrollArea::both().auto_shrink([false, false]).id_salt("treescroll");
            if let Some(i) = scroll_idx {
                sa = sa.vertical_scroll_offset((i as f32 * (row_h + ui.spacing().item_spacing.y) - 120.0).max(0.0));
            }
            let mut actions: Vec<TreeAction> = vec![];
            let ids: Vec<egui::Id> = rows.iter().map(row_id).collect();
            // The tree is one Tab stop: the row that last had focus, else the selected tag, else
            // the first row in view. The arrow keys, Home and End move inside it.
            let stop_pref = self.tree_stop.filter(|s| ids.contains(s)).or_else(|| self.selected.first().map(|s| tree_row_id(*s)).filter(|s| ids.contains(s)));
            let ends = (ids.first().copied(), ids.last().copied());
            let parents = tree_parents(&rows.iter().map(row_depth).collect::<Vec<_>>());
            let positions = tree_positions(&parents);
            ui.scope_builder(egui::UiBuilder::new().accessibility_role(egui::accesskit::Role::Tree).accessibility_label("Logical Structure Tree"), |ui| {
                sa.show_rows(ui, row_h, rows.len(), |ui, range| {
                    crate::voiceover::in_view(ui.ctx(), "tags", &range);
                    let stop = stop_pref.filter(|s| ids[range.clone()].contains(s)).or_else(|| ids.get(range.start).copied());
                    // rows scrolled out of view above, that the rows in view sit inside
                    tree_stand_ins(ui, range.start, rows.len(), |k| parents[k], |k| (ids[k], row_depth(&rows[k]), self.doc.as_ref().and_then(|d| match &rows[k] { Row::Elem(e, _) => d.tree.nodes.get(e).map(|n| format!("{} tag", n.s)), _ => None }).unwrap_or_else(|| "Marked content".into())));
                    for i in range {
                        let prev = if i > 0 { Some(ids[i - 1]) } else { None };
                        let next = ids.get(i + 1).copied();
                        let parent = parents[i].map(|p| ids[p]);
                        tree_row_under(ui, parent, |ui| {
                            self.tree_row(ui, &rows[i], row_h, &mut actions, (prev, next), ends, stop == Some(ids[i]));
                            set_tree_position(ui, ids[i], positions[i]);
                        });
                    }
                });
            });
            for a in actions {
                self.apply_tree_action(a);
            }
            let mut search = std::mem::take(&mut self.search);
            let h = fill(ui, search_rect, "treesearch-fill", |ui| {
                let l = caption(ui, "Search Tag");
                ui.add(egui::TextEdit::singleline(&mut search).hint_text("tag type or text").desired_width(f32::INFINITY)).labelled_by(l.id);
            });
            self.search = search;
            keep_height(ui.ctx(), &mut self.search_h, h);
        });
        self.keep_side_width(0, shown.response.rect.width(), range);
    }

    /// The page objects (page, item index) a tag's marked-content kid shows.
    fn marked_items(&self, id: ObjectId, kid: usize) -> Vec<(usize, usize)> {
        let Some(d) = &self.doc else { return vec![] };
        let Some(n) = d.tree.nodes.get(&id) else { return vec![] };
        match n.kids.get(kid) {
            Some(Kid::Mcr { mcid, pg, stm, .. }) => {
                let Some(p) = d.page_of_mcr(n, *pg) else { return vec![] };
                d.content[p].by_mcid.get(&(*stm, *mcid)).map(|v| v.iter().map(|i| (p, *i)).collect()).unwrap_or_default()
            }
            _ => vec![],
        }
    }

    fn visible_rows(&self) -> Vec<Row> {
        let Some(d) = &self.doc else { return vec![] };
        let mut out = vec![];
        let q = self.search.trim().to_lowercase();
        if !q.is_empty() {
            for id in &d.tree.order {
                let n = &d.tree.nodes[id];
                if n.s.to_lowercase().contains(&q) || n.role().to_lowercase() == q || d.direct_text(n).to_lowercase().contains(&q) || n.alt.as_deref().unwrap_or("").to_lowercase().contains(&q) {
                    out.push(Row::Elem(*id, 0));
                }
            }
            return out;
        }
        let mut stack: Vec<Row> = d.tree.roots.iter().rev().map(|r| Row::Elem(*r, 0)).collect();
        while let Some(r) = stack.pop() {
            if let Row::Elem(id, depth) = &r {
                if self.expanded.contains(id) {
                    if let Some(n) = d.tree.nodes.get(id) {
                        for (i, k) in n.kids.iter().enumerate().rev() {
                            match k {
                                Kid::Elem(c) => stack.push(Row::Elem(*c, depth + 1)),
                                Kid::Mcr { .. } => {
                                    // the section's page objects follow it when it is open
                                    if self.expanded_mc.contains(&(*id, i)) {
                                        for j in (0..self.marked_items(*id, i).len()).rev() {
                                            stack.push(Row::Item(*id, i, j, depth + 2));
                                        }
                                    }
                                    stack.push(Row::Marked(*id, i, depth + 1));
                                }
                                _ => stack.push(Row::Content(*id, i, depth + 1)),
                            }
                        }
                    }
                }
            }
            out.push(r);
            if out.len() > 200000 {
                break;
            }
        }
        out
    }

    /// One row of the tag tree. `around` is the rows before and after it, `ends` the first and
    /// last rows, `stop` whether it is the tree's Tab stop.
    fn tree_row(&mut self, ui: &mut egui::Ui, row: &Row, h: f32, actions: &mut Vec<TreeAction>, around: (Option<egui::Id>, Option<egui::Id>), ends: (Option<egui::Id>, Option<egui::Id>), stop: bool) {
        let (prev, next) = around;
        let Some(d) = &self.doc else { return };
        let width = ui.available_width().max(260.0);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, h), Sense::hover());
        let rid = row_id(row);
        // only the Tab stop (or the row an arrow key just moved to) takes Tab
        let sense = if stop || self.focus_row == Some(rid) || crate::keys::just_clicked(ui.ctx(), rid) { Sense::click_and_drag() } else { Sense::CLICK | Sense::DRAG };
        let resp = ui.interact(rect, rid, sense);
        if self.focus_row == Some(rid) {
            resp.request_focus();
            resp.scroll_to_me(None);
            self.focus_row = None;
        }
        if crate::keys::focus_on_click(&resp) {
            // a right click opens the row's menu: focus comes back here after it
            self.focus_outside_popup = Some(rid);
        }
        // keyboard: Up/Down move, Home/End to the first and last row, Right/Left open/close,
        // Enter/Space select, Ctrl+Space add to or take out of the selection
        let mut key_select = false;
        let mut key_add = false;
        let mut key_toggle: Option<bool> = None;
        if resp.has_focus() && !egui::Popup::is_any_open(ui.ctx()) {
            use egui::Key;
            self.tree_stop = Some(rid);
            crate::keys::claim_arrows(ui, rid);
            let (up, down, right, left, enter) = ui.input_mut(|i| (
                i.consume_key(egui::Modifiers::NONE, Key::ArrowUp),
                i.consume_key(egui::Modifiers::NONE, Key::ArrowDown),
                i.consume_key(egui::Modifiers::NONE, Key::ArrowRight),
                i.consume_key(egui::Modifiers::NONE, Key::ArrowLeft),
                i.consume_key(egui::Modifiers::NONE, Key::Enter) || i.consume_key(egui::Modifiers::NONE, Key::Space),
            ));
            let (home, end) = ui.input_mut(|i| (i.consume_key(egui::Modifiers::NONE, Key::Home), i.consume_key(egui::Modifiers::NONE, Key::End)));
            key_add = ui.input_mut(crate::keys::control_space);
            if up {
                self.focus_row = prev;
            }
            if down {
                self.focus_row = next;
            }
            if home {
                self.focus_row = ends.0;
            }
            if end {
                self.focus_row = ends.1;
            }
            if right {
                key_toggle = Some(true);
            }
            if left {
                key_toggle = Some(false);
            }
            key_select = enter;
        }
        let painter = ui.painter_at(rect.expand(1.0));
        let pal = pal();
        // the focus ring goes on top of the row's fill (drawn below, so it is never covered)
        let focus_ring = |painter: &egui::Painter, selected: bool| {
            if resp.has_focus() {
                painter.rect_stroke(rect, CornerRadius::same(3), Stroke::new(2.0, if selected { pal.sel_focus } else { pal.focus }), StrokeKind::Inside);
            }
        };
        match row {
            Row::Elem(id, depth) => {
                let Some(n) = d.tree.nodes.get(id) else { return };
                let selected = self.selected.contains(id);
                let hovered_page = self.hover_elem == Some(*id);
                if selected {
                    painter.rect_filled(rect, CornerRadius::same(3), pal.sel_bg);
                } else if resp.hovered() || hovered_page {
                    painter.rect_filled(rect, CornerRadius::same(3), pal.hover_bg);
                    if pal.high_contrast {
                        painter.rect_stroke(rect, CornerRadius::same(3), Stroke::new(1.0, pal.hover_line), StrokeKind::Inside);
                    }
                }
                focus_ring(&painter, selected);
                let row_ink = |c: Color32| if selected && pal.high_contrast { pal.sel_ink } else { c };
                let x0 = rect.min.x + 4.0 + *depth as f32 * 16.0;
                let has_kids = !n.kids.is_empty();
                let tri = Rect::from_min_size(Pos2::new(x0, rect.min.y), Vec2::new(14.0, h));
                if has_kids {
                    let open = self.expanded.contains(id);
                    painter.text(tri.center(), Align2::CENTER_CENTER, if open { "⏷" } else { "⏵" }, FontId::proportional(13.0), row_ink(pal.ink));
                }
                // a framed icon and the tag type; the text is in the
                // tooltip and in what a screen reader says
                crate::icons::framed(&painter, Pos2::new(x0 + 25.0, rect.center().y), tag_glyph(n.role()), pal.frame_tag);
                let mut text = n.t.clone().or_else(|| n.alt.clone().map(|a| format!("Alt: {a}"))).unwrap_or_default();
                if text.is_empty() {
                    text = d.direct_text(n);
                    if text.trim().is_empty() {
                        text = n.elem_kids().next().and_then(|c| d.tree.nodes.get(&c)).map(|c| d.direct_text(c)).unwrap_or_default();
                    }
                }
                let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                painter.text(Pos2::new(x0 + 38.0, rect.center().y), Align2::LEFT_CENTER, &n.s, FontId::proportional(12.5), row_ink(if n.std.is_none() { pal.fail } else { pal.ink }));
                let mut tip = n.s.clone();
                if n.std.as_deref().map(|s| s != n.s).unwrap_or(false) {
                    tip.push_str(&format!(" (role {})", n.role()));
                } else if n.std.is_none() {
                    tip.push_str(" (no role: map it in Rolemap)");
                }
                if !text.trim().is_empty() {
                    tip.push_str(&format!("\n{}", short(&text, 200)));
                }
                let resp = resp.tip(tip);
                let open = self.expanded.contains(id);
                // level and open or closed are states (below), read by the screen reader itself
                let spoken = format!(
                    "{} tag{}{}",
                    n.s,
                    match n.std.as_deref() {
                        Some(r) if r != n.s => format!(" mapped to {r}"),
                        Some(_) => String::new(),
                        None => ", no role".into(),
                    },
                    if text.trim().is_empty() { String::new() } else { format!(": {}", short(&text, 300)) }
                );
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::TreeItem, true, selected, spoken.clone()));
                let level = *depth; // AccessKit counts levels from 0
                ui.ctx().accesskit_node_builder(resp.id, |node| {
                    // selected, not checked (egui's `selected` becomes "toggled"); level and
                    // open or closed as states; the name says it all, so no description (the
                    // tooltip would repeat it)
                    node.clear_description();
                    node.clear_toggled();
                    node.set_selected(selected);
                    if cfg!(target_os = "macos") {
                        crate::voiceover::keep_in(node, ui.clip_rect());
                    }
                    node.set_level(level);
                    if has_kids {
                        node.set_expanded(open);
                    }
                });
                if key_select {
                    actions.push(TreeAction::Select(*id));
                }
                if key_add {
                    actions.push(TreeAction::ToggleSelect(*id));
                }
                if let Some(o) = key_toggle {
                    if has_kids && o != open {
                        actions.push(TreeAction::Toggle(*id));
                    } else if !o {
                        if let Some(p) = n.parent {
                            self.focus_row = Some(tree_row_id(p));
                        }
                    }
                }
                // Enter and Space also count as a click on the focused row: handled above, so
                // not twice (Ctrl+Space would add the tag and take it out again)
                if resp.clicked() && !(key_select || key_add) {
                    if let Some(p) = resp.interact_pointer_pos() {
                        if tri.contains(p) && has_kids {
                            actions.push(TreeAction::Toggle(*id));
                            return;
                        }
                    }
                    let ctrl = ui.input(|i| i.modifiers.command || i.modifiers.ctrl);
                    actions.push(if ctrl { TreeAction::ToggleSelect(*id) } else { TreeAction::Select(*id) });
                }
                if resp.double_clicked() && has_kids {
                    actions.push(TreeAction::Toggle(*id));
                }
                resp.dnd_set_drag_payload(*id);
                if let Some(src) = resp.dnd_hover_payload::<ObjectId>() {
                    if *src != *id {
                        let y = ui.input(|i| i.pointer.hover_pos()).map(|p| p.y).unwrap_or(rect.center().y);
                        let pos = drop_pos(rect, y);
                        let line = match pos {
                            InsertPos::Before => Some(rect.min.y),
                            InsertPos::After => Some(rect.max.y),
                            InsertPos::Inside => None,
                        };
                        match line {
                            Some(y) => {
                                painter.line_segment([Pos2::new(x0, y), Pos2::new(rect.max.x, y)], Stroke::new(2.0, pal.focus));
                            }
                            None => {
                                painter.rect_stroke(rect, CornerRadius::same(3), Stroke::new(1.5, pal.focus), StrokeKind::Inside);
                            }
                        }
                    }
                }
                if let Some(src) = resp.dnd_release_payload::<ObjectId>() {
                    let y = ui.input(|i| i.pointer.hover_pos()).map(|p| p.y).unwrap_or(rect.center().y);
                    if *src != *id {
                        actions.push(TreeAction::Move(*src, *id, drop_pos(rect, y)));
                    }
                }
                let idc = *id;
                resp.context_menu(|ui| {
                    if !self.selected.contains(&idc) {
                        actions.push(TreeAction::Select(idc));
                    }
                    ui.menu_button("Insert new tag", |ui| {
                        if ui.button("Before").clicked() {
                            actions.push(TreeAction::Dialog(Dialog::Insert { target: Some(idc), pos: InsertPos::Before, s: "P".into() }));
                            ui.close();
                        }
                        if ui.button("After").clicked() {
                            actions.push(TreeAction::Dialog(Dialog::Insert { target: Some(idc), pos: InsertPos::After, s: "P".into() }));
                            ui.close();
                        }
                        if ui.button("Subordinated").clicked() {
                            actions.push(TreeAction::Dialog(Dialog::Insert { target: Some(idc), pos: InsertPos::Inside, s: "Span".into() }));
                            ui.close();
                        }
                    });
                    ui.menu_button("Delete", |ui| {
                        if ui.button("Upmost tags").tip("Delete the tag, keep its content and child tags").clicked() {
                            actions.push(TreeAction::Delete(idc, true));
                            ui.close();
                        }
                        if ui.button("Tags and content").tip("Delete the tag with everything inside it from the structure").clicked() {
                            actions.push(TreeAction::Dialog(Dialog::Confirm { title: "Delete".into(), text: "This process removes content unrecoverably from the logical structure.\n\nDo you want to continue?".into(), action: ConfirmAction::DeleteWithContent(idc) }));
                            ui.close();
                        }
                    });
                    ui.menu_button("Enclose elements", |ui| {
                        if ui.button("Based on tag order").clicked() {
                            actions.push(TreeAction::Dialog(Dialog::Enclose { s: "Sect".into(), selection_order: false }));
                            ui.close();
                        }
                        if ui.button("Based on selection order").clicked() {
                            actions.push(TreeAction::Dialog(Dialog::Enclose { s: "Sect".into(), selection_order: true }));
                            ui.close();
                        }
                    });
                    if ui.button("Change type…").clicked() {
                        actions.push(TreeAction::Dialog(Dialog::ChangeType { id: idc, s: n.s.clone() }));
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Expand all below").clicked() {
                        actions.push(TreeAction::ExpandAll(idc));
                        ui.close();
                    }
                    if ui.button("Collapse").clicked() {
                        actions.push(TreeAction::Collapse(idc));
                        ui.close();
                    }
                });
            }
            Row::Content(parent, idx, depth) | Row::Marked(parent, idx, depth) | Row::Item(parent, idx, _, depth) => {
                let Some(n) = d.tree.nodes.get(parent) else { return };
                let Some(k) = n.kids.get(*idx) else { return };
                let x0 = rect.min.x + 4.0 + *depth as f32 * 16.0;
                let mut can_open = false;
                let open = self.expanded_mc.contains(&(*parent, *idx));
                let (glyph, text): (&str, String) = match (row, k) {
                    (Row::Marked(..), Kid::Mcr { mcid, pg, stm, .. }) => {
                        // named after the tag written in the page content
                        let pi = d.page_of_mcr(n, *pg);
                        let tag = pi.and_then(|p| d.content[p].sections.iter().find(|s| s.mcid == Some(*mcid)).map(|s| s.tag.clone())).unwrap_or_else(|| n.s.clone());
                        can_open = pi.map(|p| d.content[p].by_mcid.get(&(*stm, *mcid)).map(|v| !v.is_empty()).unwrap_or(false)).unwrap_or(false);
                        (crate::icons::BRACKETS_SQUARE, format!("Marked Content ({tag})"))
                    }
                    (Row::Item(_, _, j, _), _) => {
                        let items = self.marked_items(*parent, *idx);
                        let Some((p, i)) = items.get(*j).copied() else { return };
                        let it = &d.content[p].items[i];
                        match it.kind {
                            crate::content::Kind::Text => (crate::icons::TEXT_LINES, format!("\"{}\"", short(&it.text.split_whitespace().collect::<Vec<_>>().join(" "), 60))),
                            crate::content::Kind::Image => (crate::icons::IMAGE, "Image".into()),
                            crate::content::Kind::Shading => (crate::icons::GRADIENT, "Shading".into()),
                            crate::content::Kind::Path => (crate::icons::PATH, "Path".into()),
                        }
                    }
                    (_, Kid::Objr { obj, .. }) => {
                        let sub = obj.and_then(|o| d.doc.get_dictionary(o).ok()).and_then(|a| get_name(&d.doc, a, b"Subtype")).unwrap_or_else(|| "Object".into());
                        (crate::icons::LINK, format!("{sub} Annotation"))
                    }
                    (_, Kid::BadMcr) => (crate::icons::BROKEN, "Broken content reference".into()),
                    _ => return,
                };
                if resp.hovered() {
                    painter.rect_filled(rect, CornerRadius::same(3), pal.hover_bg);
                }
                focus_ring(&painter, false);
                let tri = Rect::from_min_size(Pos2::new(x0, rect.min.y), Vec2::new(14.0, h));
                if can_open {
                    painter.text(tri.center(), Align2::CENTER_CENTER, if open { "⏷" } else { "⏵" }, FontId::proportional(13.0), pal.ink);
                }
                crate::icons::framed(&painter, Pos2::new(x0 + 25.0, rect.center().y), glyph, pal.frame_content);
                painter.text(Pos2::new(x0 + 38.0, rect.center().y), Align2::LEFT_CENTER, &text, FontId::proportional(12.0), pal.ink);
                let spoken = text.clone();
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TreeItem, true, spoken.clone()));
                let level = *depth;
                ui.ctx().accesskit_node_builder(resp.id, |node| {
                    if cfg!(target_os = "macos") {
                        crate::voiceover::keep_in(node, ui.clip_rect());
                    }
                    node.set_level(level);
                    if can_open {
                        node.set_expanded(open);
                    }
                });
                if key_select || key_add {
                    actions.push(TreeAction::Select(*parent));
                }
                match key_toggle {
                    Some(o) if can_open && o != open => actions.push(TreeAction::ToggleMarked(*parent, *idx)),
                    Some(false) => self.focus_row = Some(tree_row_id(*parent)),
                    _ => {}
                }
                if resp.clicked() && !(key_select || key_add) {
                    let on_tri = resp.interact_pointer_pos().map(|p| tri.contains(p)).unwrap_or(false);
                    if on_tri && can_open {
                        actions.push(TreeAction::ToggleMarked(*parent, *idx));
                    } else {
                        actions.push(TreeAction::Select(*parent));
                    }
                }
                if resp.double_clicked() && can_open {
                    actions.push(TreeAction::ToggleMarked(*parent, *idx));
                }
            }
        }
    }

    fn apply_tree_action(&mut self, a: TreeAction) {
        match a {
            TreeAction::Toggle(id) => {
                if !self.expanded.remove(&id) {
                    self.expanded.insert(id);
                }
            }
            TreeAction::Select(id) => {
                let name = self.doc.as_ref().and_then(|d| d.tree.nodes.get(&id)).map(|n| n.s.clone()).unwrap_or_default();
                self.set_status(format!("{name} tag selected."));
                self.selected = vec![id];
                if let Some(pg) = self.doc.as_ref().and_then(|d| d.first_page_of(id)) {
                    self.set_page(pg);
                }
                self.right = RightTab::Properties;
            }
            TreeAction::ToggleSelect(id) => {
                let name = self.doc.as_ref().and_then(|d| d.tree.nodes.get(&id)).map(|n| n.s.clone()).unwrap_or_default();
                let added = if let Some(i) = self.selected.iter().position(|x| *x == id) {
                    self.selected.remove(i);
                    false
                } else {
                    self.selected.push(id);
                    true
                };
                let n = self.selected.len();
                let count = if n == 1 { "1 tag selected".to_string() } else { format!("{n} tags selected") };
                self.set_status(format!("{name} tag {}: {count}.", if added { "added to the selection" } else { "taken out of the selection" }));
            }
            TreeAction::Move(src, dst, pos) => {
                if let Some(d) = self.doc.as_mut() {
                    d.move_to(src, dst, pos);
                    if pos == InsertPos::Inside {
                        self.expanded.insert(dst);
                    }
                    self.changed("Tag moved.");
                }
            }
            TreeAction::Delete(id, keep) => {
                if let Some(d) = self.doc.as_mut() {
                    d.delete(id, keep);
                    self.changed(if keep { "Tag deleted; its content moved up." } else { "Tag and its content deleted from the structure." });
                }
            }
            TreeAction::Dialog(dl) => self.dialog = Some(dl),
            TreeAction::ToggleMarked(id, i) => {
                if !self.expanded_mc.remove(&(id, i)) {
                    self.expanded_mc.insert((id, i));
                }
            }
            TreeAction::ExpandAll(id) => {
                if let Some(d) = &self.doc {
                    let mut st = vec![id];
                    while let Some(x) = st.pop() {
                        self.expanded.insert(x);
                        if let Some(n) = d.tree.nodes.get(&x) {
                            st.extend(n.elem_kids());
                            for (i, k) in n.kids.iter().enumerate() {
                                if matches!(k, Kid::Mcr { .. }) {
                                    self.expanded_mc.insert((x, i));
                                }
                            }
                        }
                    }
                }
            }
            TreeAction::Collapse(id) => {
                self.expanded.remove(&id);
            }
        }
    }

    // ---------- right panel ----------

    /// The tab strip down the right edge of the window: Properties, Settings,
    /// Checker, Rolemap, Destinations, written sideways. Tabs that don't fit in the window's
    /// height (large text) go in another strip beside it, so all of them show.
    fn right_tabs(&mut self, ui: &mut egui::Ui) {
        // one Tab stop, on the selected tab; the arrow keys, Home and End choose another
        let tabs = [(RightTab::Properties, "Properties"), (RightTab::Content, "Content"), (RightTab::Settings, "Settings"), (RightTab::Checker, "Checker"), (RightTab::Rolemap, "Rolemap"), (RightTab::Destinations, "Destinations")];
        let current = tabs.iter().position(|(t, _)| *t == self.right).unwrap_or(0);
        let group = crate::keys::Roving::new(egui::Id::unique("right-tabs"), tabs.len(), current);
        let words: Vec<_> = tabs.iter().enumerate().map(|(i, (_, l))| {
            let color = if i == current { pal().on_accent } else { ui.visuals().text_color() };
            (ui.painter().layout_no_wrap(l.to_string(), egui::FontId::proportional(13.0), color), color)
        }).collect();
        let gap = 4.0;
        let lengths: Vec<f32> = words.iter().map(|(g, _)| g.size().x + 16.0).collect();
        // down the window's right edge, the words turned; or, with the window's parts stacked, in
        // rows across it
        let narrow = self.narrow;
        let strips = strips(&lengths, gap, if narrow { ui.available_width() } else { ui.available_height() } - 6.0);
        let count = strips.iter().max().map_or(1, |s| s + 1);
        let panel = if narrow { egui::Panel::top("righttabs") } else { egui::Panel::right("righttabs") };
        panel.resizable(false).exact_size(28.0 * count as f32).frame(egui::Frame::NONE.fill(pal().ribbon)).show(ui, |ui| {
            let area = ui.max_rect();
            ui.scope_builder(egui::UiBuilder::new().accessibility_role(egui::accesskit::Role::TabList).accessibility_label("Panels"), |ui| {
            // along the strip, from its start
            let mut y = 6.0;
            for (i, (t, l)) in tabs.into_iter().enumerate() {
                let sel = i == current;
                let (galley, color) = words[i].clone();
                if i > 0 && strips[i] != strips[i - 1] {
                    y = 6.0;
                }
                let across = 2.0 + 28.0 * strips[i] as f32;
                let rect = if narrow {
                    Rect::from_min_size(Pos2::new(area.left() + y, area.top() + across), Vec2::new(lengths[i], 24.0))
                } else {
                    Rect::from_min_size(Pos2::new(area.left() + across, area.top() + y), Vec2::new(24.0, lengths[i]))
                };
                y += lengths[i] + gap;
                let resp = ui.interact(rect, egui::Id::unique(("right-tab", l)), group.sense(ui, i));
                tab_info(ui, &resp, l, sel);
                if let Some(to) = group.item(ui, i, &resp) {
                    self.right = tabs[to].0;
                }
                let fill = if sel { pal().accent } else if resp.hovered() { pal().hover_bg } else { Color32::TRANSPARENT };
                ui.painter().rect_filled(rect.shrink(1.0), CornerRadius::same(3), fill);
                if resp.has_focus() {
                    // on the selected (filled) tab the ring sits just outside the fill
                    let kind = if sel { StrokeKind::Outside } else { StrokeKind::Inside };
                    ui.painter().rect_stroke(rect.shrink(1.0), CornerRadius::same(3), Stroke::new(1.5, pal().focus), kind);
                }
                if narrow {
                    ui.painter().galley(Pos2::new(rect.min.x + 8.0, rect.center().y - galley.size().y / 2.0), galley, color);
                } else {
                    // text turned a quarter clockwise, reading top to bottom
                    let pos = Pos2::new(rect.center().x + galley.size().y / 2.0, rect.min.y + 8.0);
                    ui.painter().add(egui::epaint::TextShape::new(pos, galley, color).with_angle(std::f32::consts::FRAC_PI_2));
                }
                if resp.clicked() {
                    self.right = t;
                }
            }
            });
        });
    }

    fn right_panel(&mut self, ui: &mut egui::Ui) {
        // see tree_panel: in proportion to the window
        let w = self.layout.x;
        let range = 250.0f32.min(w * 0.22)..=(w * 0.36).max(140.0);
        let side = side_panel(egui::Panel::right("right"), egui::Panel::top("right"), self.narrow, self.unstacked.then_some(self.side_w[1]).flatten(), STACKED_PANEL, 340.0f32.min(w * 0.3), range.clone());
        let shown = side.show(ui, |ui| {
            ui.add_space(4.0);
            let title = match self.right {
                RightTab::Properties => "Properties",
                RightTab::Content => "Content",
                RightTab::Settings => "Settings",
                RightTab::Checker => "Checker",
                RightTab::Rolemap => "Rolemap",
                RightTab::Destinations => "Destinations",
            };
            let h = ui.label(RichText::new(title).size(15.0).color(pal().title));
            heading_info(ui, &h, title, 2);
            ui.separator();
            if self.doc.is_none() {
                ui.label("No document open.");
                return;
            }
            if self.right == RightTab::Checker {
                self.checker(ui);
                return;
            }
            if self.right == RightTab::Content {
                self.content_list(ui);
                return;
            }
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.right {
                RightTab::Properties => self.properties(ui),
                RightTab::Rolemap => self.rolemap(ui),
                RightTab::Settings => self.settings_panel(ui),
                RightTab::Destinations => self.destinations(ui),
                RightTab::Checker | RightTab::Content => {}
            });
        });
        self.keep_side_width(1, shown.response.rect.width(), range);
    }

    fn properties(&mut self, ui: &mut egui::Ui) {
        let Some(id) = self.primary() else {
            ui.label("Select a tag in the tree or click on the page to see its properties.");
            return;
        };
        let Some(d) = self.doc.as_ref() else { return };
        let Some(n) = d.tree.nodes.get(&id).cloned() else { return };
        if self.props.id != Some(id) || self.props.rev != self.rev {
            let bbox = d.bbox_attr(id).unwrap_or_else(|| d.element_boxes(id).values().next().copied().unwrap_or([0.0; 4]));
            self.props = PropBuf {
                id: Some(id),
                rev: self.rev,
                t: n.t.clone().unwrap_or_default(),
                lang: n.lang.clone().unwrap_or_default(),
                alt: n.alt.clone().unwrap_or_default(),
                actual: n.actual.clone().unwrap_or_default(),
                e: n.e.clone().unwrap_or_default(),
                idstr: n.idstr.clone().unwrap_or_default(),
                headers: cell_headers(d, id),
                summary: table_summary(d, id),
                bbox,
            };
        }
        let role = n.role().to_string();
        let mut commit: Vec<(&'static str, String)> = vec![];
        let mut attr_commit: Vec<(&'static str, &'static str, Option<Object>)> = vec![];
        let mut new_type: Option<String> = None;
        section(ui, "General");
        egui::Grid::new("props").num_columns(2).spacing([8.0, 6.0]).striped(false).show(ui, |ui| {
            caption(ui, "Structure Type");
            let mut s = n.s.clone();
            let cb = egui::ComboBox::from_id_salt("stype").selected_text(&s).width(170.0).show_ui(ui, |ui| {
                for t in STANDARD_TYPES {
                    choose(ui, &mut s, t.to_string(), *t);
                }
                for (a, _) in &d.tree.role_map {
                    choose(ui, &mut s, a.clone(), a.as_str());
                }
            });
            name_widget(ui, &cb.response, "Structure Type");
            if s != n.s {
                new_type = Some(s);
            }
            ui.end_row();
            caption(ui, "Role");
            let role_text = n.std.clone().unwrap_or_else(|| "(not mapped to a standard type)".into());
            let r = caption(ui, RichText::new(&role_text).color(if n.std.is_some() { pal().soft } else { pal().fail }));
            readable_over(ui, r.rect, "role-pair", format!("Role: {role_text}"));
            ui.end_row();
            for (label, key, buf, multi) in [
                ("Title", "T", &mut self.props.t, false),
                ("ID", "ID", &mut self.props.idstr, false),
                ("Language", "Lang", &mut self.props.lang, false),
                ("Alternative Text", "Alt", &mut self.props.alt, true),
                ("Actual Text", "ActualText", &mut self.props.actual, true),
                ("Expansion Text", "E", &mut self.props.e, false),
            ] {
                let l = caption(ui, label);
                let te = if multi { egui::TextEdit::multiline(buf).desired_rows(2) } else { egui::TextEdit::singleline(buf) };
                let r = ui.add(te.desired_width(180.0)).labelled_by(l.id);
                if r.lost_focus() {
                    commit.push((key, buf.clone()));
                }
                ui.end_row();
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Common languages:").small());
            for l in ["en-US", "en-GB", "de-DE", "fr-FR", "es-ES"] {
                if ui.small_button(l).clicked() {
                    self.props.lang = l.into();
                    commit.push(("Lang", l.into()));
                }
            }
        });
        if role == "Figure" || role == "Formula" {
            if self.props.alt.trim().is_empty() {
                ui.label(RichText::new("⚠ This element needs alternative text.").color(pal().fail));
            }
        }

        section(ui, "Layout");
        egui::Grid::new("layout").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
            caption(ui, "Placement");
            let cur = d.attr(id, "Layout", b"Placement").and_then(|o| name_of(&o)).unwrap_or_default();
            let mut v = cur.clone();
            let cb = egui::ComboBox::from_id_salt("placement").selected_text(if v.is_empty() { "(none)".to_string() } else { v.clone() }).show_ui(ui, |ui| {
                choose(ui, &mut v, String::new(), "(none)");
                for p in ["Block", "Inline", "Before", "Start", "End"] {
                    choose(ui, &mut v, p.to_string(), p);
                }
            });
            name_widget(ui, &cb.response, "Placement");
            if v != cur {
                attr_commit.push(("Layout", "Placement", if v.is_empty() { None } else { Some(name_obj(&v)) }));
            }
            ui.end_row();
            caption(ui, "Writing Mode");
            let cur = d.attr(id, "Layout", b"WritingMode").and_then(|o| name_of(&o)).unwrap_or_default();
            let mut v = cur.clone();
            let cb = egui::ComboBox::from_id_salt("wmode").selected_text(if v.is_empty() { "(none)".to_string() } else { v.clone() }).show_ui(ui, |ui| {
                choose(ui, &mut v, String::new(), "(none)");
                for p in ["LrTb", "RlTb", "TbRl"] {
                    choose(ui, &mut v, p.to_string(), p);
                }
            });
            name_widget(ui, &cb.response, "Writing Mode");
            if v != cur {
                attr_commit.push(("Layout", "WritingMode", if v.is_empty() { None } else { Some(name_obj(&v)) }));
            }
            ui.end_row();
            ui.label("Bounding Box");
            ui.vertical(|ui| {
                let has = d.bbox_attr(id).is_some();
                ui.horizontal(|ui| {
                    for (i, l) in ["Left", "Bottom", "Right", "Top"].iter().enumerate() {
                        ui.add(egui::DragValue::new(&mut self.props.bbox[i]).speed(1.0).max_decimals(1)).tip(*l);
                    }
                });
                ui.horizontal(|ui| {
                    if ui.small_button(if has { "Update" } else { "Set" }).clicked() {
                        let b = self.props.bbox;
                        attr_commit.push(("Layout", "BBox", Some(Object::Array(b.iter().map(|v| Object::Real(*v as f32)).collect()))));
                    }
                    if ui.small_button("From content").clicked() {
                        if let Some(b) = d.element_boxes(id).values().next() {
                            self.props.bbox = *b;
                        }
                    }
                    if has && ui.small_button("Remove").clicked() {
                        attr_commit.push(("Layout", "BBox", None));
                    }
                });
            });
            ui.end_row();
        });

        if ["Table", "TR", "TH", "TD", "THead", "TBody", "TFoot"].contains(&role.as_str()) {
            section(ui, "Table");
            egui::Grid::new("table").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
                if role == "TH" {
                    caption(ui, "Scope");
                    let cur = d.attr(id, "Table", b"Scope").and_then(|o| name_of(&o)).unwrap_or_default();
                    let mut v = cur.clone();
                    let cb = egui::ComboBox::from_id_salt("scope").selected_text(if v.is_empty() { "(none)".to_string() } else { v.clone() }).show_ui(ui, |ui| {
                        choose(ui, &mut v, String::new(), "(none)");
                        for p in ["Row", "Column", "Both"] {
                            choose(ui, &mut v, p.to_string(), p);
                        }
                    });
                    name_widget(ui, &cb.response, "Scope");
                    if v != cur {
                        attr_commit.push(("Table", "Scope", if v.is_empty() { None } else { Some(name_obj(&v)) }));
                    }
                    ui.end_row();
                }
                if role == "TH" || role == "TD" {
                    for (label, key) in [("Row Span ↕", "RowSpan"), ("Column Span ↔", "ColSpan")] {
                        caption(ui, label);
                        let cur = d.attr(id, "Table", key.as_bytes()).and_then(|o| num_of(&o)).unwrap_or(1.0) as i64;
                        let mut v = cur;
                        let r = ui.add(egui::DragValue::new(&mut v).range(1..=100));
                        name_widget(ui, &r, label.trim_end_matches([' ', '↕', '↔']));
                        if v != cur {
                            attr_commit.push(("Table", key, if v <= 1 { None } else { Some(Object::Integer(v)) }));
                        }
                        ui.end_row();
                    }
                    let l = caption(ui, "Headers");
                    let r = ui.add(egui::TextEdit::singleline(&mut self.props.headers).hint_text("IDs of header cells, comma separated").desired_width(180.0)).labelled_by(l.id);
                    if r.lost_focus() && self.props.headers != cell_headers(d, id) {
                        let ids: Vec<Object> = self.props.headers.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()).map(text_obj).collect();
                        attr_commit.push(("Table", "Headers", if ids.is_empty() { None } else { Some(Object::Array(ids)) }));
                    }
                    ui.end_row();
                }
                if role == "Table" {
                    let l = caption(ui, "Summary");
                    let r = ui.add(egui::TextEdit::multiline(&mut self.props.summary).desired_rows(2).desired_width(180.0)).labelled_by(l.id);
                    if r.lost_focus() && self.props.summary != table_summary(d, id) {
                        attr_commit.push(("Table", "Summary", if self.props.summary.is_empty() { None } else { Some(text_obj(&self.props.summary)) }));
                    }
                    ui.end_row();
                }
            });
        }
        if role == "L" {
            section(ui, "List");
            let cur = d.attr(id, "List", b"ListNumbering").and_then(|o| name_of(&o)).unwrap_or_default();
            let mut v = cur.clone();
            ui.horizontal(|ui| {
                caption(ui, "Numbering");
                let cb = egui::ComboBox::from_id_salt("numbering").selected_text(if v.is_empty() { "(none)".to_string() } else { v.clone() }).show_ui(ui, |ui| {
                    choose(ui, &mut v, String::new(), "(none)");
                    for p in ["None", "Disc", "Circle", "Square", "Decimal", "UpperRoman", "LowerRoman", "UpperAlpha", "LowerAlpha"] {
                        choose(ui, &mut v, p.to_string(), p);
                    }
                });
                name_widget(ui, &cb.response, "Numbering");
            });
            if v != cur {
                attr_commit.push(("List", "ListNumbering", if v.is_empty() { None } else { Some(name_obj(&v)) }));
            }
        }
        section(ui, "Content");
        let pages: Vec<String> = d.element_boxes(id).keys().map(|p| (p + 1).to_string()).collect();
        ui.label(format!("Pages: {}", if pages.is_empty() { "–".into() } else { pages.join(", ") }));
        ui.label(format!("Child tags: {}   Content items: {}", n.elem_kids().count(), n.kids.iter().filter(|k| !matches!(k, Kid::Elem(_))).count()));
        let txt = d.full_text(id);
        if !txt.trim().is_empty() {
            ui.label(RichText::new(short(&txt, 400)).italics().color(pal().soft));
        }

        // apply edits after reading
        if let Some(d) = self.doc.as_mut() {
            let mut any = false;
            if let Some(s) = new_type {
                d.set_type(id, &s);
                any = true;
            }
            for (key, val) in commit {
                let cur = match key {
                    "T" => n.t.clone(),
                    "ID" => n.idstr.clone(),
                    "Lang" => n.lang.clone(),
                    "Alt" => n.alt.clone(),
                    "ActualText" => n.actual.clone(),
                    _ => n.e.clone(),
                }
                .unwrap_or_default();
                if cur != val {
                    d.set_text(id, key, Some(val.as_str()));
                    any = true;
                }
            }
            for (owner, key, val) in attr_commit {
                d.set_attr(id, owner, key, val);
                any = true;
            }
            if any {
                self.changed("Properties changed.");
            }
        }
    }

    fn rolemap(&mut self, ui: &mut egui::Ui) {
        let Some(d) = &self.doc else { return };
        if self.rolemap_rows.as_ref().map(|(r, _)| *r != self.rev).unwrap_or(true) {
            self.rolemap_rows = Some((self.rev, d.tree.role_map.clone()));
        }
        let used: HashSet<String> = d.tree.nodes.values().map(|n| n.s.clone()).collect();
        let (_, rows) = self.rolemap_rows.as_mut().unwrap();
        ui.label(RichText::new("Custom structure types and the standard role each one stands for.").small());
        let mut remove = None;
        let grid = egui::Grid::new("rolemap").striped(true).spacing([8.0, 4.0]);
        crate::table::Table::show(ui, "Role map", &["Structure Type", "Role", "Remove"], grid, |ui, t| {
            for (i, (a, b)) in rows.iter_mut().enumerate() {
                t.row(ui);
                t.cell(ui, |ui| {
                    let r = ui.add(egui::TextEdit::singleline(a).desired_width(110.0));
                    name_widget(ui, &r, "Structure type");
                });
                t.cell(ui, |ui| {
                    let cb = egui::ComboBox::from_id_salt(("role", i)).selected_text(b.as_str()).width(110.0).show_ui(ui, |ui| {
                        for t in STANDARD_TYPES {
                            choose(ui, b, t.to_string(), *t);
                        }
                    });
                    name_widget(ui, &cb.response, format!("Role for {a}"));
                });
                t.cell(ui, |ui| {
                    ui.horizontal(|ui| {
                        let x = ui.small_button("✖").tip("Remove this mapping");
                        name_widget(ui, &x, format!("Remove {a}"));
                        if x.clicked() {
                            remove = Some(i);
                        }
                        if !used.contains(a.as_str()) {
                            ui.label(RichText::new("unused").small().color(pal().soft));
                        }
                    });
                });
            }
        });
        if let Some(i) = remove {
            rows.remove(i);
        }
        let mut apply = false;
        let mut fix = false;
        ui.horizontal(|ui| {
            let add = ui.button("+ Add");
            name_widget(ui, &add, "Add a mapping");
            if add.clicked() {
                rows.push(("MyTag".into(), "P".into()));
            }
            if ui.button("Apply").clicked() {
                apply = true;
            }
            if ui.button("Fix Roles…").clicked() {
                fix = true;
            }
        });
        if fix {
            self.rolemap_rows = None;
            self.open_fix_roles();
            return;
        }
        if apply {
            let rows = self.rolemap_rows.as_ref().map(|(_, r)| r.clone()).unwrap_or_default();
            if let Some(d) = self.doc.as_mut() {
                d.set_role_map(&rows);
                self.changed("Role map updated.");
            }
        }
    }

    fn settings_panel(&mut self, ui: &mut egui::Ui) {
        let Some(d) = self.doc.as_ref() else { return };
        if !self.settings.loaded || self.settings.rev != self.rev {
            self.settings = SettingsBuf { rev: self.rev, loaded: true, title: d.title().or_else(|| d.info_title()).unwrap_or_default(), lang: d.lang().unwrap_or_default() };
        }
        let mut ops: Vec<SettingOp> = vec![];
        section(ui, "Metadata");
        egui::Grid::new("meta").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
            let l = caption(ui, "Title");
            let r = ui.add(egui::TextEdit::singleline(&mut self.settings.title).desired_width(190.0)).labelled_by(l.id);
            if r.lost_focus() && self.settings.title != d.title().unwrap_or_default() {
                ops.push(SettingOp::Title(self.settings.title.clone()));
            }
            ui.end_row();
            let l = caption(ui, "Document language");
            let r = ui.add(egui::TextEdit::singleline(&mut self.settings.lang).hint_text("e.g. en-US").desired_width(190.0)).labelled_by(l.id);
            if r.lost_focus() && self.settings.lang != d.lang().unwrap_or_default() {
                ops.push(SettingOp::Lang(self.settings.lang.clone()));
            }
            ui.end_row();
        });
        // outside the grid: a wrapped row inside a grid cell overlaps the next row
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Common languages:").small());
            for l in ["en-US", "en-GB", "de-DE", "fr-FR", "es-ES", "it-IT", "nl-NL"] {
                if ui.small_button(l).clicked() {
                    self.settings.lang = l.into();
                    ops.push(SettingOp::Lang(l.into()));
                }
            }
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            caption(ui, "PDF/UA");
            let r = match d.pdfua_part() {
                Some(p) => caption(ui, format!("identifier present (part {p})")),
                None => caption(ui, RichText::new("identifier missing").color(pal().fail)),
            };
            let words = match d.pdfua_part() {
                Some(p) => format!("PDF/UA: identifier present (part {p})"),
                None => "PDF/UA: identifier missing".to_string(),
            };
            readable_over(ui, r.rect, "pdfua-pair", words);
        });
        if !self.settings.lang.is_empty() && !lang_syntax_ok(&self.settings.lang) {
            ui.label(RichText::new("This language tag doesn't look valid (expected e.g. en-US).").color(pal().fail).small());
        }
        section(ui, "User Interface");
        let ddt = d.viewer_pref(b"DisplayDocTitle").map(|o| matches!(o, Object::Boolean(true))).unwrap_or(false);
        egui::Grid::new("ui").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
            caption(ui, "Display in window title");
            let mut v = ddt;
            let cb = egui::ComboBox::from_id_salt("ddt").selected_text(if v { "Document title" } else { "File name" }).show_ui(ui, |ui| {
                choose(ui, &mut v, false, "File name");
                choose(ui, &mut v, true, "Document title");
            });
            name_widget(ui, &cb.response, "Display in window title");
            if v != ddt {
                ops.push(SettingOp::Pref("DisplayDocTitle", v));
            }
            ui.end_row();
            caption(ui, "Navigation Tab");
            let cur = tools::page_mode(d);
            let mut v = if cur == "FullScreen" { get_name(&d.doc, &d.catalog(), b"NonFullScreenPageMode").unwrap_or_else(|| "UseNone".into()) } else { cur.clone() };
            let before = v.clone();
            let label = |m: &str| match m {
                "UseOutlines" => "Bookmarks",
                "UseThumbs" => "Pages",
                "UseOC" => "Layers",
                "UseAttachments" => "Attachments",
                _ => "Page only",
            };
            let cb = egui::ComboBox::from_id_salt("pagemode").selected_text(label(&v)).show_ui(ui, |ui| {
                for m in ["UseNone", "UseOutlines", "UseThumbs", "UseOC", "UseAttachments"] {
                    choose(ui, &mut v, m.to_string(), label(m));
                }
            });
            name_widget(ui, &cb.response, "Navigation Tab");
            if v != before {
                ops.push(SettingOp::PageMode(v, cur == "FullScreen"));
            }
            ui.end_row();
            caption(ui, "Page Layout");
            let cur = tools::page_layout(d);
            let mut v = cur.clone();
            let cb = egui::ComboBox::from_id_salt("layout").selected_text(&v).show_ui(ui, |ui| {
                for m in ["SinglePage", "OneColumn", "TwoColumnLeft", "TwoColumnRight", "TwoPageLeft", "TwoPageRight"] {
                    choose(ui, &mut v, m.to_string(), m);
                }
            });
            name_widget(ui, &cb.response, "Page Layout");
            if v != cur {
                ops.push(SettingOp::Catalog("PageLayout", Some(name_obj(&v))));
            }
            ui.end_row();
        });
        section(ui, "Window");
        for (label, key) in [("Resize window to initial page", "FitWindow"), ("Center window on screen", "CenterWindow"), ("Hide menu bar", "HideMenubar"), ("Hide tool bars", "HideToolbar"), ("Hide window controls", "HideWindowUI")] {
            let cur = d.viewer_pref(key.as_bytes()).map(|o| matches!(o, Object::Boolean(true))).unwrap_or(false);
            let mut v = cur;
            ui.checkbox(&mut v, label);
            if v != cur {
                ops.push(SettingOp::Pref(key, v));
            }
        }
        let fs = tools::page_mode(d) == "FullScreen";
        let mut v = fs;
        ui.checkbox(&mut v, "Open in fullscreen mode");
        if v != fs {
            ops.push(SettingOp::FullScreen(v));
        }
        ui.add_space(6.0);
        if ui.button("Defaults").tip("Show the document title, page only, single page, no window options").clicked() {
            ops.push(SettingOp::Defaults);
        }
        if ops.is_empty() {
            return;
        }
        let Some(d) = self.doc.as_mut() else { return };
        d.snapshot();
        for op in ops {
            match op {
                SettingOp::Title(t) => {
                    if t.trim().is_empty() {
                        self.dialog = Some(Dialog::Message { title: "Error".into(), text: "The title can't be empty.".into() });
                    } else {
                        d.set_title(t.trim());
                    }
                }
                SettingOp::Lang(l) => d.set_catalog_entry("Lang", if l.trim().is_empty() { None } else { Some(text_obj(l.trim())) }),
                SettingOp::Pref(k, v) => d.set_viewer_pref(k, if v { Some(Object::Boolean(true)) } else { None }),
                SettingOp::Catalog(k, v) => d.set_catalog_entry(k, v),
                SettingOp::PageMode(m, fullscreen) => {
                    if fullscreen {
                        d.set_viewer_pref("NonFullScreenPageMode", Some(name_obj(&m)));
                    } else {
                        d.set_catalog_entry("PageMode", Some(name_obj(&m)));
                    }
                }
                SettingOp::FullScreen(on) => {
                    if on {
                        let cur = tools::page_mode(d);
                        d.set_viewer_pref("NonFullScreenPageMode", Some(name_obj(&cur)));
                        d.set_catalog_entry("PageMode", Some(name_obj("FullScreen")));
                    } else {
                        let back = d.viewer_pref(b"NonFullScreenPageMode").and_then(|o| name_of(&o)).unwrap_or_else(|| "UseNone".into());
                        d.set_catalog_entry("PageMode", Some(name_obj(&back)));
                        d.set_viewer_pref("NonFullScreenPageMode", None);
                    }
                }
                SettingOp::Defaults => {
                    d.set_viewer_pref("DisplayDocTitle", Some(Object::Boolean(true)));
                    for k in ["FitWindow", "CenterWindow", "HideMenubar", "HideToolbar", "HideWindowUI", "NonFullScreenPageMode"] {
                        d.set_viewer_pref(k, None);
                    }
                    d.set_catalog_entry("PageMode", Some(name_obj("UseNone")));
                    d.set_catalog_entry("PageLayout", Some(name_obj("SinglePage")));
                }
            }
        }
        d.dirty = true;
        self.changed("Document settings changed.");
    }

    fn destinations(&mut self, ui: &mut egui::Ui) {
        let Some(d) = &self.doc else { return };
        let dests = tools::named_dests(d);
        ui.horizontal(|ui| {
            if ui.button("Create Destinations…").clicked() {
                self.dialog = Some(Dialog::Destinations { kinds: DestKinds { headings: true, ..Default::default() } });
            }
            ui.label(format!("{} destinations", dests.len()));
        });
        let mut goto = None;
        let mut delete = None;
        let grid = egui::Grid::new("dests").striped(true).spacing([8.0, 4.0]);
        crate::table::Table::show(ui, "Destinations", &["Name", "Page", "Type", "Delete"], grid, |ui, t| {
            for (name, v) in dests.iter().take(2000) {
                let arr = match v {
                    Object::Array(a) => a.clone(),
                    Object::Dictionary(dd) => get(&d.doc, dd, b"D").map(|x| as_list(&d.doc, x)).unwrap_or_default(),
                    _ => vec![],
                };
                let page = arr.first().and_then(|p| if let Object::Reference(r) = p { d.page_index.get(r).copied() } else { None });
                let ty = arr.get(1).and_then(name_of).unwrap_or_default();
                t.row(ui);
                if t.row_header(ui, name, |ui| ui.link(name).clicked()) {
                    goto = page;
                }
                t.text(ui, page.map(|p| (p + 1).to_string()).unwrap_or_else(|| "–".into()));
                t.text(ui, ty);
                t.cell(ui, |ui| {
                    let x = ui.small_button("✖").tip("Delete this destination");
                    name_widget(ui, &x, format!("Delete {name}"));
                    if x.clicked() {
                        delete = Some(name.clone());
                    }
                });
            }
        });
        if let Some(p) = goto {
            self.set_page(p);
        }
        if let (Some(n), Some(d)) = (delete, self.doc.as_mut()) {
            tools::delete_destination(d, &n);
            self.changed(format!("Destination {n} deleted."));
        }
    }

    // ---------- bottom panel ----------

    // ---------- bottom: the Preview strip ----------

    /// The Content tab: every page's content as a list, read, chosen and tagged with the
    /// keyboard (see contentlist.rs). It is one Tab stop and uses the tag tree's keys: Up and
    /// Down, Home and End, Right opens a page or an entry's lines, Left closes it or goes up.
    /// Space chooses an entry, Ctrl+Space adds or takes one out, Shift with Up or Down chooses a
    /// run. Enter opens Tag as… for the chosen entries (on a tagged entry with nothing chosen, it
    /// selects its tag in the tag tree); 1 to 6, P, L, F and A tag them at once.
    fn content_list(&mut self, ui: &mut egui::Ui) {
        use crate::contentlist::{self as cl, State, What};
        let Some(d) = &self.doc else { return };
        if self.clist.cache.as_ref().map(|c| c.rev != self.rev || c.shapes != self.clist.shapes).unwrap_or(true) {
            self.clist.cache = Some(ClistCache { rev: self.rev, list: cl::Listing::new(d, self.clist.shapes) });
        }
        let names = ["All content", "Untagged content", "Artifacts", "Form fields"];
        ui.horizontal(|ui| {
            caption(ui, "Show");
            let mut f = self.clist.filter;
            let cb = egui::ComboBox::from_id_salt("clist-filter").selected_text(names[f as usize]).show_ui(ui, |ui| {
                choose(ui, &mut f, ClistFilter::All, names[0]);
                choose(ui, &mut f, ClistFilter::Untagged, names[1]);
                choose(ui, &mut f, ClistFilter::Artifacts, names[2]);
                choose(ui, &mut f, ClistFilter::Fields, names[3]);
            });
            name_widget(ui, &cb.response, "Show");
            self.clist.filter = f;
        });
        ui.horizontal(|ui| {
            caption(ui, "Order");
            let orders = ["As the file draws it", "Top to bottom, column by column"];
            let mut b = usize::from(self.clist.by_columns);
            let cb = egui::ComboBox::from_id_salt("clist-order").selected_text(orders[b]).show_ui(ui, |ui| {
                choose(ui, &mut b, 0, orders[0]);
                choose(ui, &mut b, 1, orders[1]);
            });
            name_widget(ui, &cb.response, "Order");
            self.clist.by_columns = b == 1;
        });
        ui.checkbox(&mut self.clist.shapes, "List lines and shapes").tip("Show drawn lines and shapes where they come, instead of as one entry per page");
        ui.separator();
        let c = self.clist.cache.as_ref().unwrap();
        let n = c.pages.len();
        let filter = self.clist.filter;
        let keep = |e: &cl::Entry| match filter {
            ClistFilter::All => true,
            ClistFilter::Untagged => e.state.untagged(),
            ClistFilter::Artifacts => e.state == State::Artifact,
            ClistFilter::Fields => matches!(e.what, What::Field | What::Blank),
        };
        // an entry's rows inside it: its lines, or for a single line its pieces
        let parts_of = |e: &cl::Entry| -> Vec<Vec<usize>> {
            if e.lines.len() > 1 {
                e.lines.clone()
            } else if e.what == What::Text {
                let pc = &d.content[e.page];
                let pieces: Vec<Vec<usize>> = e.items.iter().filter(|i| !pc.items[**i].text.trim().is_empty()).map(|i| vec![*i]).collect();
                if pieces.len() > 1 { pieces } else { vec![] }
            } else {
                vec![]
            }
        };
        // entries are known by their page and first item, which stay the same when content
        // around them is tagged
        let key = |e: &cl::Entry| (e.page, e.items[0]);
        let page_id = |p: usize| egui::Id::unique(("clist-page", p));
        let entry_id = |k: (usize, usize)| egui::Id::unique(("clist-entry", k));
        // after tagging: on to the next untagged entry (or the tagged one, when none is left)
        if let Some((p, it)) = self.clist.after_tag.take() {
            let by_columns = self.clist.by_columns;
            let order_of = |q: usize| -> Vec<usize> { if by_columns { c.visual[q].clone() } else { (0..c.pages[q].len()).collect() } };
            // where the tagged content sits in the order shown, then what comes after it
            let at = order_of(p).iter().position(|i| c.pages[p][*i].items.contains(&it)).unwrap_or(0);
            let next = order_of(p).into_iter().skip(at + 1).map(|i| &c.pages[p][i]).find(|e| keep(e) && e.state.untagged()).map(key)
                .or_else(|| (p + 1..n).find_map(|q| order_of(q).into_iter().map(|i| &c.pages[q][i]).find(|e| keep(e) && e.state.untagged()).map(key)));
            let here = c.pages.get(p).and_then(|es| es.iter().find(|e| e.items.contains(&it)).map(key));
            if let Some(k) = next.or(here) {
                self.clist.open.insert(k.0);
                self.clist.stop = Some(entry_id(k));
                if self.dialog.is_some() {
                    // a dialog that follows (Alternative Text) gives focus here when it closes
                    self.dialog_back = Some(entry_id(k));
                } else {
                    self.clist.focus = Some(entry_id(k));
                }
                // a dialog that closed gives focus back to where it was opened: here instead
                if self.focus_back.is_some() {
                    self.focus_back = Some((entry_id(k), 2));
                }
            }
        }
        // after naming a field: on to the next field without a name (else stay on it)
        if let Some((p, it)) = self.clist.after_field.take() {
            let by_columns = self.clist.by_columns;
            let order_of = |q: usize| -> Vec<usize> { if by_columns { c.visual[q].clone() } else { (0..c.pages[q].len()).collect() } };
            let unnamed = |e: &cl::Entry| e.blank.is_some() || e.field.as_ref().is_some_and(|f| f.tu.is_none());
            let at = order_of(p).iter().position(|i| c.pages[p][*i].items[0] == it);
            let next = order_of(p).into_iter().skip(at.map(|a| a + 1).unwrap_or(0)).map(|i| &c.pages[p][i]).find(|e| keep(e) && unnamed(e)).map(key)
                .or_else(|| (p + 1..n).find_map(|q| order_of(q).into_iter().map(|i| &c.pages[q][i]).find(|e| keep(e) && unnamed(e)).map(key)))
                .or_else(|| at.filter(|a| keep(&c.pages[p][order_of(p)[*a]])).map(|_| (p, it)))
                .or_else(|| (0..n).find_map(|q| c.pages[q].iter().find(|e| keep(e) && e.what == What::Field).map(key)));
            if let Some(k) = next {
                self.clist.open.insert(k.0);
                self.clist.stop = Some(entry_id(k));
                if self.dialog.is_some() {
                    self.dialog_back = Some(entry_id(k));
                } else {
                    self.clist.focus = Some(entry_id(k));
                }
                if self.focus_back.is_some() {
                    self.focus_back = Some((entry_id(k), 2));
                }
            }
        }
        // from the Checker: on to the field the problem is about
        if let Some((p, name)) = self.clist.goto_field.take() {
            let fields = || c.pages.get(p).into_iter().flatten().filter(|e| e.field.is_some());
            let found = match &name {
                Some(nm) => fields().find(|e| e.field.as_ref().is_some_and(|f| f.name == *nm || f.name.ends_with(&format!(".{nm}")))),
                None => fields().find(|e| e.field.as_ref().is_some_and(|f| f.owner.is_none())),
            }
            .or_else(|| fields().next())
            .map(key);
            if let Some(k) = found {
                self.clist.filter = ClistFilter::All;
                self.clist.open.insert(k.0);
                self.clist.stop = Some(entry_id(k));
                self.clist.focus = Some(entry_id(k));
            }
        }
        // after OCR from the list: on to the first text it found (added after what it read)
        if let Some((p, it)) = self.clist.after_ocr.take() {
            let found = c.pages.get(p).and_then(|es| es.iter().find(|e| e.items[0] > it && matches!(e.state, State::Tagged(_))).or_else(|| es.iter().find(|e| e.items.contains(&it))).map(key));
            if let Some(k) = found {
                self.clist.open.insert(k.0);
                self.clist.stop = Some(entry_id(k));
                self.clist.focus = Some(entry_id(k));
                if self.focus_back.is_some() {
                    self.focus_back = Some((entry_id(k), 2));
                }
            }
        }
        // follow the tag chosen in the tag tree: the list's Tab stop moves to its first entry
        let primary = self.selected.last().copied();
        let mut follow: Option<egui::Id> = None;
        if primary != self.clist.followed {
            self.clist.followed = primary;
            if let Some(t) = primary {
                let under = |e: ObjectId| {
                    let mut cur = Some(e);
                    for _ in 0..400 {
                        match cur {
                            Some(x) if x == t => return true,
                            Some(x) => cur = d.tree.nodes.get(&x).and_then(|n| n.parent),
                            None => break,
                        }
                    }
                    false
                };
                if let Some(k) = (0..n).find_map(|p| c.pages[p].iter().find(|e| keep(e) && matches!(e.state, State::Tagged(x) if under(x))).map(key)) {
                    self.clist.open.insert(k.0);
                    self.clist.stop = Some(entry_id(k));
                    follow = Some(entry_id(k));
                }
            }
        }
        // the rows showing
        struct CRow {
            page: usize,
            entry: Option<usize>,
            part: Option<Vec<usize>>,
            depth: usize,
            id: egui::Id,
            parent: Option<egui::Id>,
            expandable: bool,
            open: bool,
        }
        let mut rows: Vec<CRow> = vec![];
        for p in 0..n {
            let open = self.clist.open.contains(&p);
            rows.push(CRow { page: p, entry: None, part: None, depth: 0, id: page_id(p), parent: None, expandable: true, open });
            if !open {
                continue;
            }
            let order: Vec<usize> = if self.clist.by_columns { c.visual[p].clone() } else { (0..c.pages[p].len()).collect() };
            for (i, e) in order.into_iter().map(|i| (i, &c.pages[p][i])).filter(|(_, e)| keep(e)) {
                let parts = parts_of(e);
                let eopen = !parts.is_empty() && self.clist.parts.contains(&key(e));
                let eid = entry_id(key(e));
                rows.push(CRow { page: p, entry: Some(i), part: None, depth: 1, id: eid, parent: Some(page_id(p)), expandable: !parts.is_empty(), open: eopen });
                if eopen {
                    for (j, part) in parts.into_iter().enumerate() {
                        rows.push(CRow { page: p, entry: Some(i), part: Some(part), depth: 2, id: egui::Id::unique(("clist-part", key(e), j)), parent: Some(eid), expandable: false, open: false });
                    }
                }
            }
        }
        let ids: Vec<egui::Id> = rows.iter().map(|r| r.id).collect();
        let index: HashMap<egui::Id, usize> = ids.iter().enumerate().map(|(i, id)| (*id, i)).collect();
        let positions = tree_positions(&rows.iter().map(|r| r.parent.and_then(|p| index.get(&p).copied())).collect::<Vec<_>>());
        // the entry a row belongs to (a line inside an entry belongs to it), by key
        let row_key = |r: &CRow| r.entry.map(|i| key(&c.pages[r.page][i]));
        let row_h = 20.0;
        if let Some(row) = crate::voiceover::wanted_row(ui.ctx(), ids.iter().copied()) {
            self.clist.focus = Some(row);
        }
        let focus_idx = self.clist.focus.and_then(|f| ids.iter().position(|i| *i == f));
        let focus_scroll = focus_idx.filter(|i| !crate::voiceover::stays(ui.ctx(), "content", *i));
        let scroll_idx = follow.and_then(|f| ids.iter().position(|i| *i == f)).or(focus_scroll);
        // the list, with room under it for what is below it (as tall as it was last frame)
        let list_h = (ui.available_height() - self.clist.footer_h - 8.0).max(60.0);
        let mut sa = egui::ScrollArea::both().auto_shrink([false, false]).max_height(list_h).id_salt("clist-scroll");
        if let Some(i) = scroll_idx {
            sa = sa.vertical_scroll_offset((i as f32 * (row_h + ui.spacing().item_spacing.y) - 120.0).max(0.0));
        }
        enum Act {
            Toggle(usize),
            TogglePart((usize, usize)),
            Focused(usize, Option<[f64; 4]>),
            SelectTag(ObjectId),
            Choose((usize, usize)),
            ChooseToggle((usize, usize)),
            ChooseRun(usize, usize),
            /// a run worked out: its entries, and where it started
            ChooseKeys(Vec<(usize, usize)>, Option<(usize, usize)>),
            TagAs(Vec<(usize, usize)>),
            Suggested(Vec<(usize, usize)>),
            Ocr(Vec<(usize, usize)>),
            NameFields(Vec<(usize, usize)>),
            MakeFields(Vec<(usize, usize)>, bool),
            RemoveXfa,
            BlankDialog(Vec<(usize, usize)>),
            FieldDialog((usize, usize)),
            NameAll,
            AllCopies(Vec<(usize, usize)>),
            Quick(Vec<(usize, usize)>, QuickTag),
        }
        let mut acts: Vec<Act> = vec![];
        let stop_pref = self.clist.stop.filter(|s| ids.contains(s));
        let mut new_stop: Option<egui::Id> = None;
        let mut new_focus: Option<egui::Id> = None;
        let pending_focus = self.clist.focus;
        let chosen = &self.clist.sel;
        // what a key acts on: the chosen entries, else the one with focus
        let targets = |k: Option<(usize, usize)>| if chosen.is_empty() { k.into_iter().collect::<Vec<_>>() } else { chosen.clone() };
        ui.scope_builder(egui::UiBuilder::new().accessibility_role(egui::accesskit::Role::Tree).accessibility_label("Page content"), |ui| {
            sa.show_rows(ui, row_h, rows.len(), |ui, range| {
                crate::voiceover::in_view(ui.ctx(), "content", &range);
                let stop = stop_pref.filter(|s| ids[range.clone()].contains(s)).or_else(|| ids.get(range.start).copied());
                // rows scrolled out of view above, that the rows in view sit inside
                tree_stand_ins(ui, range.start, rows.len(), |k| rows[k].parent.and_then(|p| ids.iter().position(|x| *x == p)), |k| (ids[k], rows[k].depth, match rows[k].entry { None => format!("Page {}", rows[k].page + 1), Some(e) => c.pages[rows[k].page][e].text.clone() }));
                for j in range {
                    let parent = rows[j].parent;
                    tree_row_under(ui, parent, |ui| {
                        let row = &rows[j];
                        let width = ui.available_width();
                        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, row_h), Sense::hover());
                        let sense = if Some(row.id) == stop || pending_focus == Some(row.id) || crate::keys::just_clicked(ui.ctx(), row.id) { Sense::click() } else { Sense::CLICK };
                        let resp = ui.interact(rect, row.id, sense);
                        crate::keys::focus_on_click(&resp);
                        if pending_focus == Some(row.id) {
                            resp.request_focus();
                            resp.scroll_to_me(None);
                        }
                        let entry = row.entry.map(|i| &c.pages[row.page][i]);
                        let rk = row_key(row);
                        let selected = row.part.is_none() && rk.is_some_and(|k| chosen.contains(&k));
                        // what it says
                        let label = match (entry, &row.part) {
                            (None, _) => {
                                let es = &c.pages[row.page];
                                let untagged = es.iter().filter(|e| e.state.untagged()).count();
                                let items = if es.len() == 1 { "1 item".to_string() } else { format!("{} items", es.len()) };
                                let un = if es.is_empty() { String::new() } else if untagged == 0 { ", none untagged".to_string() } else { format!(", {untagged} untagged") };
                                let warn = if c.scrambled[row.page] && !self.clist.by_columns { ", drawn out of reading order (Order can read it top to bottom)" } else { "" };
                                format!("Page {} of {n}: {items}{un}{warn}", row.page + 1)
                            }
                            (Some(e), None) => cl::label(d, e, &c.hints, &c.boxes[row.page]),
                            (Some(_), Some(part)) => cl::items_text(d, row.page, part),
                        };
                        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TreeItem, true, &label));
                        set_tree_position(ui, row.id, positions[j]);
                        let (level, expandable, open) = (row.depth, row.expandable, row.open);
                        ui.ctx().accesskit_node_builder(resp.id, |node| {
                            node.set_level(level);
                            if expandable {
                                node.set_expanded(open);
                            }
                            // only chosen entries say so, so the others don't all say "not selected"
                            if selected {
                                node.set_selected(true);
                            }
                        });
                        if resp.gained_focus() {
                            acts.push(Act::Focused(row.page, entry.map(|e| match &row.part {
                                Some(part) => part.iter().fold(None, |r, i| Some(crate::content::union(r, d.content[row.page].items[*i].bbox))).unwrap_or(e.bbox),
                                None => e.bbox,
                            })));
                        }
                        // Enter and Space on a focused row also count as a click: the keys below do
                        // their work, so such a click is left alone
                        let mut key_used = false;
                        if resp.has_focus() {
                            use egui::{Key, Modifiers};
                            new_stop = Some(row.id);
                            crate::keys::claim_arrows(ui, row.id);
                            let none = Modifiers::NONE;
                            // with modifiers first: a key asked for with none also matches it with Shift
                            let (shift_up, shift_down, ctrl_space, up, down, home, end, right, left, enter, space) = ui.input_mut(|i| (
                                i.consume_key(Modifiers::SHIFT, Key::ArrowUp),
                                i.consume_key(Modifiers::SHIFT, Key::ArrowDown),
                                crate::keys::control_space(i),
                                i.consume_key(none, Key::ArrowUp),
                                i.consume_key(none, Key::ArrowDown),
                                i.consume_key(none, Key::Home),
                                i.consume_key(none, Key::End),
                                i.consume_key(none, Key::ArrowRight),
                                i.consume_key(none, Key::ArrowLeft),
                                i.consume_key(none, Key::Enter),
                                i.consume_key(none, Key::Space),
                            ));
                            key_used = enter || space || ctrl_space;
                            // Shift+A before A: a key asked for with no modifiers also matches it with Shift
                            let all_copies = ui.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::A));
                            let quick = ui.input_mut(|i| {
                                let keys = [(Key::Num1, QuickTag::Role("H1")), (Key::Num2, QuickTag::Role("H2")), (Key::Num3, QuickTag::Role("H3")), (Key::Num4, QuickTag::Role("H4")), (Key::Num5, QuickTag::Role("H5")), (Key::Num6, QuickTag::Role("H6")), (Key::P, QuickTag::Role("P")), (Key::F, QuickTag::Role("Figure")), (Key::L, QuickTag::List), (Key::T, QuickTag::Table), (Key::A, QuickTag::Artifact)];
                                keys.into_iter().find(|(k, _)| i.consume_key(none, *k)).map(|(_, q)| q)
                            });
                            let suggested = ui.input_mut(|i| i.consume_key(none, Key::S));
                            let ocr = ui.input_mut(|i| i.consume_key(none, Key::O));
                            let name_key = ui.input_mut(|i| i.consume_key(none, Key::N));
                            let make_key = ui.input_mut(|i| i.consume_key(none, Key::M));
                            let at = |k: usize| ids.get(k).copied();
                            if up && j > 0 {
                                new_focus = at(j - 1);
                            }
                            if down {
                                new_focus = at(j + 1);
                            }
                            if home {
                                new_focus = at(0);
                            }
                            if end {
                                new_focus = at(ids.len().saturating_sub(1));
                            }
                            let toggle = |acts: &mut Vec<Act>| match rk {
                                None => acts.push(Act::Toggle(row.page)),
                                Some(k) => acts.push(Act::TogglePart(k)),
                            };
                            if right && row.expandable {
                                if row.open {
                                    new_focus = at(j + 1);
                                } else {
                                    toggle(&mut acts);
                                }
                            }
                            if left {
                                if row.expandable && row.open {
                                    toggle(&mut acts);
                                } else if let Some(p) = row.parent {
                                    new_focus = Some(p);
                                }
                            }
                            // Shift+Up/Down: choose the entries from here to the next one up or down
                            let step = if shift_down { Some(true) } else if shift_up { Some(false) } else { None };
                            if let Some(dn) = step {
                                let mut k = j;
                                loop {
                                    k = if dn { k + 1 } else { match k.checked_sub(1) { Some(x) => x, None => break } };
                                    match rows.get(k) {
                                        Some(r) if r.entry.is_some() && r.part.is_none() => {
                                            new_focus = Some(r.id);
                                            acts.push(Act::ChooseRun(j, k));
                                            break;
                                        }
                                        Some(_) => continue,
                                        None => break,
                                    }
                                }
                            }
                            if let Some(k) = rk {
                                if space {
                                    acts.push(Act::Choose(k));
                                }
                                if ctrl_space {
                                    acts.push(Act::ChooseToggle(k));
                                }
                                if let Some(q) = quick {
                                    acts.push(Act::Quick(targets(Some(k)), q));
                                }
                                if suggested {
                                    acts.push(Act::Suggested(targets(Some(k))));
                                }
                                if ocr {
                                    acts.push(Act::Ocr(targets(Some(k))));
                                }
                                if name_key {
                                    acts.push(Act::NameFields(targets(Some(k))));
                                }
                                if make_key {
                                    acts.push(Act::MakeFields(targets(Some(k)), true));
                                }
                                if all_copies {
                                    acts.push(Act::AllCopies(targets(Some(k))));
                                }
                            }
                            if enter && entry.is_some_and(|e| e.what == What::Field) {
                                acts.push(Act::FieldDialog(rk.unwrap()));
                            } else if enter && entry.is_some_and(|e| e.what == What::Blank) {
                                acts.push(Act::BlankDialog(targets(rk)));
                            } else if enter {
                                match (entry.map(|e| e.state), chosen.is_empty()) {
                                    (None, _) => acts.push(Act::Toggle(row.page)),
                                    (Some(State::Tagged(t)), true) => acts.push(Act::SelectTag(t)),
                                    _ => acts.push(Act::TagAs(targets(rk))),
                                }
                            }
                        }
                        if resp.clicked() && !key_used {
                            resp.request_focus();
                            match rk {
                                None => acts.push(Act::Toggle(row.page)),
                                Some(k) => {
                                    let m = ui.input(|i| i.modifiers);
                                    if m.command {
                                        acts.push(Act::ChooseToggle(k));
                                    } else if m.shift {
                                        if let Some(a) = self.clist.anchor.and_then(|a| rows.iter().position(|r| row_key(r) == Some(a) && r.part.is_none())) {
                                            acts.push(Act::ChooseRun(a, j));
                                        }
                                    } else {
                                        acts.push(Act::Choose(k));
                                    }
                                }
                            }
                        }
                        if resp.double_clicked() {
                            if let Some(k) = rk {
                                acts.push(Act::TagAs(targets(Some(k))));
                            }
                        }
                        // drawing
                        let pl = pal();
                        let p = ui.painter_at(rect);
                        if selected {
                            p.rect_filled(rect, CornerRadius::same(2), pl.sel_bg);
                        } else if resp.hovered() || resp.has_focus() {
                            p.rect_filled(rect, CornerRadius::same(2), pl.hover_bg);
                        }
                        if resp.has_focus() {
                            p.rect_stroke(rect, CornerRadius::same(2), Stroke::new(2.0, if selected { pl.sel_focus } else { pl.focus }), StrokeKind::Inside);
                        }
                        let ink = |col: Color32| if selected { pl.sel_ink } else { col };
                        let x0 = rect.min.x + 4.0 + row.depth as f32 * 14.0;
                        if row.expandable {
                            p.text(Pos2::new(x0 + 5.0, rect.center().y), Align2::CENTER_CENTER, if row.open { "⏷" } else { "⏵" }, FontId::proportional(13.0), ink(pl.ink));
                        }
                        let mut x = x0 + 16.0;
                        let text = match (entry, &row.part) {
                            (None, _) => RichText::new(label.clone()).strong(),
                            (Some(e), None) => {
                                let (badge, col) = match e.state {
                                    State::Tagged(t) => {
                                        let n = &d.tree.nodes[&t];
                                        (n.s.clone(), type_color(n.role()))
                                    }
                                    State::Artifact => ("⊗".to_string(), pl.soft),
                                    _ => ("○".to_string(), pl.warn),
                                };
                                let col = if selected && pl.high_contrast { pl.sel_ink } else { col };
                                let g = p.layout_no_wrap(badge, FontId::proportional(12.0), col);
                                p.galley(Pos2::new(x, rect.center().y - g.size().y / 2.0), g.clone(), col);
                                x += g.size().x + 6.0;
                                let words = match e.what {
                                    What::Text if e.unreadable => "(text that can't be read)".to_string(),
                                    What::Text => e.text.clone(),
                                    What::Picture => "Picture".to_string(),
                                    What::Blank => e.blank.as_ref().map(|b| format!("{}{}", if b.kind == crate::forms::BlankKind::Box { "Box to tick" } else { "Blank to fill in" }, e.label.as_ref().map(|l| format!(" (next to \u{201c}{l}\u{201d})")).unwrap_or_default())).unwrap_or_default(),
                                    What::Field => e.field.as_ref().map(|f| match &f.tu { Some(tu) => format!("{}: {tu}", f.kind.words()), None => format!("{}, no name{}", f.kind.words(), e.label.as_ref().map(|l| format!(" (next to \u{201c}{l}\u{201d})")).unwrap_or_default()) }).unwrap_or_default(),
                                    What::Shapes(k) => if k == 1 { "1 line or shape".to_string() } else { format!("{k} lines and shapes") },
                                    What::Drawing(_) => cl::alt_of(d, e).map(|a| format!("Drawing: {a}")).unwrap_or_else(|| cl::drawing_words(e, 80)),
                                    };
                                if e.what == What::Text { RichText::new(words) } else { RichText::new(words).italics() }
                            }
                            (Some(_), Some(part)) => RichText::new(cl::items_text(d, row.page, part)),
                        };
                        let galley = egui::WidgetText::from(text).into_galley(ui, Some(egui::TextWrapMode::Truncate), (rect.max.x - x - 4.0).max(10.0), egui::TextStyle::Body);
                        p.galley(Pos2::new(x, rect.center().y - galley.size().y / 2.0), galley, ink(ui.visuals().text_color()));
                    });
                }
            });
        });
        // the buttons, for the chosen entries (else the one with focus)
        let focus_key = self.clist.stop.and_then(|s| rows.iter().find(|r| r.id == s)).and_then(row_key);
        let count = if chosen.is_empty() { usize::from(focus_key.is_some()) } else { chosen.len() };
        let has_fields = c.pages.iter().flatten().any(|e| e.what == What::Field);
        let blank_keys: Vec<(usize, usize)> = c.pages.iter().flatten().filter(|e| e.what == What::Blank).map(key).collect();
        let has_blanks = !blank_keys.is_empty();
        let xfa = crate::forms::xfa_kind(d);
        let footer_top = ui.cursor().min.y;
        ui.separator();
        let chosen_words = match chosen.len() {
            0 => "Nothing chosen: the buttons act on the entry with focus.".to_string(),
            1 => "1 entry chosen.".to_string(),
            k => format!("{k} entries chosen."),
        };
        ui.label(RichText::new(chosen_words).small());
        ui.horizontal(|ui| {
            if ui.add_enabled(count > 0, egui::Button::new("Tag as…")).tip("Tag the chosen entries (Enter)").clicked() {
                acts.push(Act::TagAs(targets(focus_key)));
            }
            if ui.add_enabled(count > 0, egui::Button::new("Mark as artifact")).tip("For decoration, page numbers, running headers and footers (A)").clicked() {
                acts.push(Act::Quick(targets(focus_key), QuickTag::Artifact));
            }
            if has_fields && ui.button("Name every field").tip("Name every form field that has no name, from what the form offers or the text beside it, and put every field that is in no Form tag in one").clicked() {
                acts.push(Act::NameAll);
            }
            if has_blanks && ui.button("Make fields from every blank").tip("Lines to write on and boxes to tick that aren't form fields: make them fields (fillable, or of a printed form)").clicked() {
                acts.push(Act::BlankDialog(blank_keys.clone()));
            }
        });
        match xfa {
            Some(true) => {
                ui.label(RichText::new("This form also has an XFA part, a format that can't meet PDF/UA. Acrobat may fill the form in from it, so it may not read the names set here. Keep only the regular form removes it, with any calculations or scripts it holds and the scripts that ask for a newer Adobe program; fields without a name take their names from it first.").small());
                if ui.button("Keep only the regular form").clicked() {
                    acts.push(Act::RemoveXfa);
                }
            }
            Some(false) => {
                ui.label(RichText::new("This is an XFA form: its fields exist only in a format that can't meet PDF/UA, and TagCraft can't turn it into a regular form. It needs to be made again as a regular form, for example in the program it came from.").small());
            }
            None => {}
        }
        let footer_h = ui.cursor().min.y - footer_top;
        if (footer_h - self.clist.footer_h).abs() > 0.5 {
            self.clist.footer_h = footer_h;
            ui.ctx().request_repaint();
        }
        if new_stop.is_some() {
            self.clist.stop = new_stop;
        }
        self.clist.focus = new_focus;
        // a Shift run goes from the anchor (else where it started) to where it ends
        let anchor_row = self.clist.anchor.and_then(|a| rows.iter().position(|r| r.part.is_none() && row_key(r) == Some(a)));
        let acts: Vec<Act> = acts.into_iter().map(|a| match a {
            Act::ChooseRun(from, to) => {
                let start = anchor_row.unwrap_or(from);
                let (a, b) = (start.min(to), start.max(to));
                Act::ChooseKeys(rows[a..=b].iter().filter(|r| r.part.is_none()).filter_map(row_key).collect(), row_key(&rows[from]))
            }
            other => other,
        }).collect();
        for a in acts {
            match a {
                Act::Toggle(p) => {
                    if !self.clist.open.remove(&p) {
                        self.clist.open.insert(p);
                    }
                }
                Act::TogglePart(k) => {
                    if !self.clist.parts.remove(&k) {
                        self.clist.parts.insert(k);
                    }
                }
                Act::Focused(p, mark) => {
                    self.clist.mark = mark.map(|b| (p, b));
                    if self.page != p {
                        self.set_page(p);
                    }
                    self.page_scroll_to = mark;
                }
                Act::SelectTag(t) => {
                    self.clist.followed = Some(t);
                    self.select(t);
                    self.right = RightTab::Content;
                    let s = self.doc.as_ref().and_then(|d| d.tree.nodes.get(&t)).map(|n| n.s.clone()).unwrap_or_default();
                    self.set_status(format!("{s} tag selected in the tag tree."));
                }
                Act::Choose(k) => {
                    self.clist.sel = vec![k];
                    self.clist.anchor = Some(k);
                    self.set_status("Chosen: 1 entry.");
                }
                Act::ChooseToggle(k) => {
                    let added = if let Some(i) = self.clist.sel.iter().position(|x| *x == k) {
                        self.clist.sel.remove(i);
                        false
                    } else {
                        self.clist.sel.push(k);
                        true
                    };
                    self.clist.anchor = Some(k);
                    let n = self.clist.sel.len();
                    let total = if n == 1 { "1 entry chosen".to_string() } else { format!("{n} entries chosen") };
                    self.set_status(format!("{}: {total}.", if added { "Added" } else { "Taken out" }));
                }
                Act::ChooseRun(..) => {}
                Act::ChooseKeys(keys, start) => {
                    self.clist.sel = keys;
                    if self.clist.anchor.is_none() {
                        self.clist.anchor = start;
                    }
                    let n = self.clist.sel.len();
                    self.set_status(if n == 1 { "1 entry chosen.".to_string() } else { format!("{n} entries chosen.") });
                }
                Act::TagAs(keys) => self.clist_tag_dialog(keys),
                Act::Quick(keys, q) => self.clist_tag(keys, q),
                Act::Ocr(keys) => self.clist_ocr(keys),
                Act::NameFields(keys) => self.clist_name_fields(keys, false),
                Act::MakeFields(keys, fillable) => self.clist_make_fields(keys, fillable, None),
                Act::RemoveXfa => {
                    if let Some(d) = self.doc.as_mut() {
                        let gone = d.one_step(|d| {
                            d.snapshot();
                            crate::forms::remove_xfa(d)
                        });
                        self.changed(&crate::forms::xfa_removed(gone));
                    }
                }
                Act::BlankDialog(keys) => {
                    let es = self.clist_entries(&keys);
                    let blanks: Vec<&crate::contentlist::Entry> = es.iter().filter(|e| e.blank.is_some()).collect();
                    if let Some(first) = blanks.first() {
                        let name = if blanks.len() == 1 { first.label.clone().unwrap_or_default() } else { String::new() };
                        let check = first.blank.as_ref().is_some_and(|b| b.kind == crate::forms::BlankKind::Box);
                        self.dialog = Some(Dialog::Blanks { keys: blanks.iter().map(|e| (e.page, e.items[0])).collect(), name, check, fillable: true });
                    }
                }
                Act::NameAll => {
                    let keys: Vec<(usize, usize)> = self.clist.cache.as_ref().map(|c| c.pages.iter().flatten().filter(|e| e.what == What::Field).map(|e| (e.page, e.items[0])).collect()).unwrap_or_default();
                    self.clist_name_fields(keys, true);
                }
                Act::FieldDialog(k) => {
                    if let Some(e) = self.clist_entries(&[k]).into_iter().next() {
                        if let Some(f) = &e.field {
                            let name = f.tu.clone().or_else(|| crate::forms::offer(f, e.label.as_deref())).unwrap_or_default();
                            self.dialog = Some(Dialog::Field { key: k, name, required: f.required });
                        }
                    }
                }
                Act::Suggested(keys) => {
                    // the first chosen entry's suggestion, for all of them
                    let s = self.clist_entries(&keys).first().and_then(|e| self.clist.cache.as_ref().map(|c| c.suggest(e).0));
                    if let Some(s) = s {
                        self.clist_tag(keys, crate::contentlist::quick_for(s));
                    }
                }
                Act::AllCopies(keys) => {
                    // every copy of a repeated header or footer, on every page
                    let mut all: Vec<(usize, usize)> = vec![];
                    if let Some(c) = &self.clist.cache {
                        for e in self.clist_entries(&keys) {
                            all.extend(c.hints.repeats_of(&e).iter().copied());
                        }
                    }
                    if all.is_empty() {
                        self.set_status("This text doesn't repeat on other pages.");
                    } else {
                        all.sort_unstable();
                        all.dedup();
                        let mut on: Vec<usize> = all.iter().map(|k| k.0).collect();
                        on.dedup();
                        let pages = on.len();
                        self.clist_tag(all, QuickTag::Artifact);
                        if let Some(rest) = self.status.strip_prefix("Marked as an artifact.") {
                            let rest = rest.to_string();
                            self.set_status(format!("Marked as an artifact on {pages} pages.{rest}"));
                        }
                    }
                }
            }
        }
    }

    /// Where a new tag for the entry with this key belongs: among the entries in the order the
    /// list shows them (column by column when chosen), else by the file's order.
    fn clist_place(&self, k: (usize, usize)) -> (Option<ObjectId>, InsertPos) {
        let (Some(d), Some(c)) = (&self.doc, &self.clist.cache) else { return (None, InsertPos::Inside) };
        c.place(d, k, self.clist.by_columns)
    }

    /// The Content list's entries with these keys (page, first item), in list order.
    fn clist_entries(&self, keys: &[(usize, usize)]) -> Vec<crate::contentlist::Entry> {
        self.clist.cache.as_ref().map(|c| c.entries(keys)).unwrap_or_default()
    }

    /// The chosen entries, and their items a page at a time (in reading order).
    fn clist_parts(&self, keys: &[(usize, usize)]) -> Result<(Vec<(usize, Vec<usize>)>, Vec<crate::contentlist::Entry>), String> {
        self.clist.cache.as_ref().ok_or_else(|| "Choose an entry first.".to_string())?.parts(keys)
    }

    /// OCR for the chosen entries: pictures, and text whose font has no character map. The
    /// OCR dialog opens with them as what to read; the picture (or the unreadable text) becomes
    /// an artifact under the text OCR finds, as OCR does for pictures.
    fn clist_ocr(&mut self, keys: Vec<(usize, usize)>) {
        use crate::contentlist::{State, What};
        let es = self.clist_entries(&keys);
        let Some(d) = &self.doc else { return };
        let mut areas = vec![];
        let mut skipped = 0;
        for e in &es {
            let pc = &d.content[e.page];
            match (e.what, e.state) {
                (What::Picture, State::Untagged) => {
                    let it = &pc.items[e.items[0]];
                    let inside = |b: &[f64; 4]| { let (x, y) = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0); x >= e.bbox[0] && x <= e.bbox[2] && y >= e.bbox[1] && y <= e.bbox[3] };
                    let old: Vec<usize> = pc.items.iter().filter(|t| t.kind == crate::content::Kind::Text && t.mcid.is_none() && !t.in_artifact && !t.text.trim().is_empty() && inside(&t.bbox)).filter_map(|t| t.ops.map(|o| o.0)).collect();
                    let in_form = match (it.ops, it.form) {
                        (None, Some(f)) => Some((e.items[0], f)),
                        _ => None,
                    };
                    areas.push(crate::ocr::Region { page: e.page, rect: e.bbox, owner: None, mcids: vec![], untagged_op: it.ops.map(|o| o.0), old_text: old, in_form });
                }
                (What::Picture, State::Tagged(t)) => {
                    let mcids: Vec<i64> = e.items.iter().filter_map(|i| pc.items[*i].mcid.filter(|k| k.0.is_none()).map(|k| k.1)).collect();
                    areas.push(crate::ocr::Region { page: e.page, rect: e.bbox, owner: Some(t), mcids, untagged_op: None, old_text: vec![], in_form: None });
                }
                (What::Text, State::Untagged) if e.unreadable => {
                    let b = e.bbox;
                    let old: Vec<usize> = e.items.iter().filter_map(|i| pc.items[*i].ops.map(|o| o.0)).collect();
                    areas.push(crate::ocr::Region { page: e.page, rect: [b[0] - 2.0, b[1] - 2.0, b[2] + 2.0, b[3] + 2.0], owner: None, mcids: vec![], untagged_op: None, old_text: old, in_form: None });
                }
                _ => skipped += 1,
            }
        }
        if areas.is_empty() {
            self.set_status(if skipped > 0 { "OCR reads pictures and untagged text that can't be read; this entry is neither." } else { "Choose an entry first." });
            return;
        }
        self.open_ocr();
        if let Some(Dialog::Ocr { scope, .. }) = &mut self.dialog {
            *scope = 3;
        }
        self.ocr_areas = areas;
        self.clist.ocr_from = es.first().map(|e| (e.page, e.items[0]));
    }

    /// Names a field and puts it in a Form tag if it isn't in one, as one undo step.
    fn clist_set_field(&mut self, k: (usize, usize), name: &str, required: Option<bool>) {
        let (Some(d), Some(c)) = (self.doc.as_mut(), &self.clist.cache) else { return };
        let Some(tagged) = c.set_field(d, k, name, required, self.clist.by_columns) else { return };
        let what = if name.trim().is_empty() { "Name taken off.".to_string() } else { with_stop(&format!("Named: {}", name.trim())) };
        self.after_field(k, format!("{what}{}", if tagged { " It is in a Form tag now." } else { "" }));
    }

    /// After a field was named: the list moves on to the next field without a name.
    fn after_field(&mut self, k: (usize, usize), msg: String) {
        self.clist.after_field = Some(k);
        self.changed(msg);
    }

    /// N: names the chosen fields (or, for Name every field, all fields without a name) from
    /// what the form offers, else the text beside them, and puts each in a Form tag, with the
    /// fields that had a name and no Form tag. One undo step.
    fn clist_name_fields(&mut self, keys: Vec<(usize, usize)>, all: bool) {
        let (Some(d), Some(c)) = (self.doc.as_mut(), &self.clist.cache) else { return };
        let r = c.name_fields(d, &keys, all, self.clist.by_columns);
        if r.no_fields {
            return self.set_status("N names form fields; this entry isn't one.");
        }
        if r.named.is_empty() && r.placed == 0 && r.alike.is_empty() && r.apart.is_empty() {
            return self.set_status(if r.nothing > 0 { "No name was found for this field: Enter types one." } else { "Every field here has a name already." });
        }
        let last = r.named.last().map(|(e, _)| (e.page, e.items[0])).unwrap_or(keys[0]);
        let mut msg = if r.named.is_empty() { "Every field here has a name already.".to_string() } else if r.named.len() == 1 { with_stop(&format!("Named: {}", r.named[0].1)) } else { format!("{} fields named.", r.named.len()) };
        if r.tagged > 0 {
            msg.push_str(&if r.tagged == 1 { " It is in a Form tag now.".to_string() } else { format!(" {} of them put in Form tags.", r.tagged) });
        }
        if r.renamed > 0 {
            msg.push_str(&format!(" {} radio button choices named after the text beside them.", r.renamed));
        }
        if r.nothing > 0 {
            msg.push_str(&format!(" {} had nothing to name them from: Enter types a name.", r.nothing));
        }
        if r.placed > 0 {
            msg.push_str(&if r.placed == 1 { " 1 that had a name was in no Form tag and is in one now.".to_string() } else { format!(" {} that had a name were in no Form tag and are in one now.", r.placed) });
        }
        if !r.apart.is_empty() {
            msg.push_str(&if r.apart.len() == 1 { " 1 field that shared its name with another got a name of its own.".to_string() } else { format!(" {} fields that shared a name with another got names of their own.", r.apart.len()) });
        }
        if !r.alike.is_empty() {
            msg.push_str(&if r.alike.len() == 1 { format!(" More than one field has the name “{}”: give each a name of its own.", r.alike[0].1.trim()) } else { format!(" {} names are each used for more than one field of a page: give each field a name of its own.", r.alike.len()) });
        }
        if all {
            if r.kept > 0 {
                msg.push_str(&format!(" {} already had a name.", r.kept));
            }
            msg.push_str(" The list now shows the form fields, to check each name.");
            self.clist.filter = ClistFilter::Fields;
        }
        self.after_field(if all { (0, 0) } else { last }, msg);
    }

    /// Makes form fields from blanks: fillable fields, or fields of a printed form; each named
    /// from the text beside it (or, for one blank from its dialog, the name and kind given), in
    /// a Form tag after its label's. One undo step.
    fn clist_make_fields(&mut self, keys: Vec<(usize, usize)>, fillable: bool, one: Option<(String, bool)>) {
        let (Some(d), Some(c)) = (self.doc.as_mut(), &self.clist.cache) else { return };
        let r = c.make_fields(d, &keys, fillable, one, self.clist.by_columns);
        if r.made.is_empty() {
            return self.set_status("M makes form fields from blanks (lines to write on, boxes to tick); this entry isn't one.");
        }
        let kinds = r.kinds();
        let mut msg = if fillable { format!("Made {kinds}") } else { format!("Tagged {kinds} of a printed form") };
        if r.made.len() == 1 && !r.made[0].1.trim().is_empty() {
            msg.push_str(&format!(": {}", r.made[0].1.trim()));
        }
        let mut msg = with_stop(&msg);
        if r.unnamed > 0 {
            msg.push_str(&format!(" {} had no text beside them to name them from: Enter on each gives it a name.", r.unnamed));
        }
        if r.errors > 0 {
            msg.push_str(&format!(" {} couldn't be tagged.", r.errors));
        }
        let first = (r.made[0].0.page, 0);
        self.after_field(first, msg);
    }

    fn clist_tag_dialog(&mut self, keys: Vec<(usize, usize)>) {
        match self.clist_parts(&keys) {
            Err(e) => self.set_status(e),
            Ok((parts, es)) => {
                let page = parts[0].0;
                let suggested = self.clist.cache.as_ref().and_then(|c| es.first().filter(|e| e.state.untagged()).map(|e| c.suggest(e).0));
                let s = match suggested {
                    Some(crate::contentlist::Suggest::Role(r)) => r.to_string(),
                    Some(crate::contentlist::Suggest::List) => "LI".to_string(),
                    _ => "P".to_string(),
                };
                let rect = es.iter().filter(|e| e.page == page).fold(None, |r, e| Some(crate::content::union(r, e.bbox))).unwrap_or([0.0; 4]);
                let artifact = suggested == Some(crate::contentlist::Suggest::Artifact);
                self.dialog = Some(Dialog::TagRegion { page, rect, s, artifact, place: Place::ReadingOrder, items: Some(parts) });
            }
        }
    }

    /// Tags the chosen entries at once (a quick key): in reading order, then on to the next
    /// untagged entry.
    fn clist_tag(&mut self, keys: Vec<(usize, usize)>, how: QuickTag) {
        let shapes = self.clist.shapes;
        let (Some(d), Some(c)) = (self.doc.as_mut(), &self.clist.cache) else { return };
        match c.tag(d, &keys, how, self.clist.by_columns) {
            Ok(t) => {
                self.after_clist_tag(t.last.0, t.last.1, t.id, shapes, t.what);
                if let (Some(id), QuickTag::Role("Figure")) = (t.id, how) {
                    self.dialog = Some(Dialog::AltText { id, text: String::new() });
                }
                // the table's cells right away, to check which are headers
                if let (Some(table), QuickTag::Table) = (t.id, how) {
                    self.dialog = Some(Dialog::Table { table });
                }
            }
            Err(e) => self.set_status(e),
        }
    }

    /// After content was tagged from the Content list (or its dialog): the new tag is selected
    /// in the tag tree, nothing is chosen any more, the list moves on to the next untagged entry,
    /// and the result is announced with how much is left untagged on the page.
    fn after_clist_tag(&mut self, page: usize, last: usize, id: Option<ObjectId>, shapes: bool, what: String) {
        if let Some(id) = id {
            self.selected = vec![id];
            self.scroll_tree_to = Some(id);
        }
        self.clist.followed = id;
        self.clist.sel.clear();
        self.clist.anchor = None;
        self.clist.after_tag = Some((page, last));
        let left = self.doc.as_ref().map(|d| crate::contentlist::all_entries(d, &crate::contentlist::owners(d), shapes).get(page).map(|es| es.iter().filter(|e| e.state.untagged()).count()).unwrap_or(0)).unwrap_or(0);
        self.changed(format!("{what} {}", crate::contentlist::left_words(left)));
    }

    fn bottom_panel(&mut self, ui: &mut egui::Ui, rect: Rect) {
        if !self.preview_open {
            let mut open = false;
            let h = fill(ui, rect, "preview-fill", |ui| {
                open = ui.selectable_label(false, "Preview").tip("Show how assistive technology reads the document").clicked();
            });
            keep_height(ui.ctx(), &mut self.previewbar_h, h);
            self.preview_open |= open;
            return;
        }
        let mut height = self.preview_h;
        fill(ui, rect, "preview-fill", |ui| {
            // room for the divider along the top
            ui.add_space(7.0);
            if ui.selectable_label(true, "Preview").tip("Hide the preview").clicked() {
                self.preview_open = false;
            }
            height = preview_divider(ui, rect, height, self.layout.y);
            ui.separator();
            if self.doc.is_none() {
                ui.label("No document open.");
                return;
            }
            self.preview(ui);
        });
        self.preview_h = height;
    }

    // ---------- the checker ----------

    fn checker(&mut self, ui: &mut egui::Ui) {
        let controls_h = 92.0;
        let Some(r) = self.report.clone() else {
            ui.label("Press Refresh to check the document.");
            self.checker_controls(ui);
            return;
        };
        let rows = self.check_rows.clone();
        // worst severity below each row: 2 error, 1 warning, 0 passed
        let sev_of = |k: usize| if r.issues[k].sev == Sev::Fail { 2u8 } else { 1u8 };
        let mut worst = vec![0u8; rows.len()];
        for i in (0..rows.len()).rev() {
            let mut w = rows[i].findings.iter().map(|f| sev_of(f.issue)).max().unwrap_or(0);
            for j in i + 1..rows.len() {
                if rows[j].depth <= rows[i].depth {
                    break;
                }
                w = w.max(worst[j]);
            }
            worst[i] = w;
        }
        if self.report_rev != self.rev {
            ui.label(RichText::new("The document changed: press Refresh to check it again.").small().color(pal().warn));
        }
        let mut jump: Option<(String, Vec<usize>, usize)> = None;
        let mut toggle: Option<String> = None;
        // The rows that are showing, first, so the arrow keys know what is before and after
        // each one. (row, finding, path key, depth, open)
        struct Shown {
            row: usize,
            finding: Option<usize>,
            key: String,
            depth: usize,
            expandable: bool,
            open: bool,
            id: egui::Id,
            parent: Option<egui::Id>,
        }
        let mut shown: Vec<Shown> = vec![];
        {
            let mut path: Vec<&str> = vec![];
            let mut group_ids: Vec<egui::Id> = vec![];
            let mut closed_at: Option<usize> = None;
            for (i, row) in rows.iter().enumerate() {
                path.truncate(row.depth);
                path.push(&row.caption);
                group_ids.truncate(row.depth);
                if let Some(d) = closed_at {
                    if row.depth > d {
                        continue;
                    }
                    closed_at = None;
                }
                let key = path.join("/");
                let expandable = !row.leaf || !row.findings.is_empty();
                let open = expandable && ((row.depth == 0) != self.check_toggled.contains(&key));
                let id = egui::Id::unique(("check-row", &key));
                shown.push(Shown { row: i, finding: None, key: key.clone(), depth: row.depth, expandable, open, id, parent: group_ids.last().copied() });
                group_ids.push(id);
                if !open {
                    if expandable {
                        closed_at = Some(row.depth);
                    }
                    continue;
                }
                for n in 0..row.findings.len() {
                    shown.push(Shown { row: i, finding: Some(n), key: key.clone(), depth: row.depth + 1, expandable: false, open: false, id: egui::Id::unique(("check-finding", &key, n)), parent: Some(id) });
                }
            }
        }
        let index: HashMap<egui::Id, usize> = shown.iter().enumerate().map(|(i, r)| (r.id, i)).collect();
        let positions = tree_positions(&shown.iter().map(|r| r.parent.and_then(|p| index.get(&p).copied())).collect::<Vec<_>>());
        if let Some(row) = crate::voiceover::wanted_row(ui.ctx(), shown.iter().map(|r| r.id)) {
            self.check_focus = Some(row);
        }
        // one Tab stop: the row that last had focus, else the first
        let stop = self.check_stop.filter(|s| shown.iter().any(|r| r.id == *s)).or_else(|| shown.first().map(|r| r.id));
        let width_of = |ui: &egui::Ui| ui.available_width();
        let grid = ui.scope_builder(egui::UiBuilder::new().accessibility_role(egui::accesskit::Role::TreeGrid).accessibility_label("Checker results"), |ui| {
        crate::table::header_row(ui, |ui, header| {
            header(ui, 0, "Issue");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| header(ui, 1, "Count"));
        });
        ui.separator();
        let height = (ui.available_height() - controls_h).max(80.0);
        egui::ScrollArea::vertical().max_height(height).auto_shrink([false, false]).id_salt("checkscroll").show(ui, |ui| {
            // On Linux each row is a table row and the control that takes focus is its first cell:
            // Orca's table commands start from the cell that has focus, and it takes a row's
            // level from the level it is given (NVDA counts the rows a row sits inside).
            let in_cell = cfg!(target_os = "linux");
            for (j, sh) in shown.iter().enumerate() {
                tree_row_under(ui, sh.parent.filter(|_| !in_cell), |ui| {
                    let row = &rows[sh.row];
                    let width = width_of(ui);
                    let h = if sh.finding.is_some() { 20.0 } else { 22.0 };
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, h), Sense::hover());
                    let sense = if Some(sh.id) == stop || self.check_focus == Some(sh.id) || crate::keys::just_clicked(ui.ctx(), sh.id) { Sense::click() } else { Sense::CLICK };
                    let resp = if in_cell {
                        let row_ui = ui.new_child(egui::UiBuilder::new().scope_id(sh.id.with("row")).max_rect(rect).accessibility_role(egui::accesskit::Role::Row));
                        row_ui.interact(rect, sh.id, sense)
                    } else {
                        ui.interact(rect, sh.id, sense)
                    };
                    if self.check_focus == Some(sh.id) {
                        resp.request_focus();
                        resp.scroll_to_me(None);
                        self.check_focus = None;
                    }
                    crate::keys::focus_on_click(&resp);
                    // keyboard: Up/Down move, Home/End to the first and last row, Right opens a
                    // group (or goes into an open one), Left closes it (or goes to its group),
                    // Enter or Space opens and closes a group and shows a problem
                    let mut activate = false;
                    if resp.has_focus() {
                        use egui::Key;
                        self.check_stop = Some(sh.id);
                        crate::keys::claim_arrows(ui, sh.id);
                        let none = egui::Modifiers::NONE;
                        let (up, down, home, end, right, left, enter) = ui.input_mut(|i| (
                            i.consume_key(none, Key::ArrowUp),
                            i.consume_key(none, Key::ArrowDown),
                            i.consume_key(none, Key::Home),
                            i.consume_key(none, Key::End),
                            i.consume_key(none, Key::ArrowRight),
                            i.consume_key(none, Key::ArrowLeft),
                            i.consume_key(none, Key::Enter) || i.consume_key(none, Key::Space),
                        ));
                        let at = |k: usize| shown.get(k).map(|r| r.id);
                        if up && j > 0 {
                            self.check_focus = at(j - 1);
                        }
                        if down {
                            self.check_focus = at(j + 1).or(self.check_focus);
                        }
                        if home {
                            self.check_focus = at(0);
                        }
                        if end {
                            self.check_focus = at(shown.len().saturating_sub(1));
                        }
                        if right && sh.expandable {
                            if sh.open {
                                self.check_focus = at(j + 1);
                            } else {
                                toggle = Some(sh.key.clone());
                            }
                        }
                        if left {
                            if sh.expandable && sh.open {
                                toggle = Some(sh.key.clone());
                            } else if let Some(p) = sh.parent {
                                self.check_focus = Some(p);
                            }
                        }
                        activate = enter;
                    }
                    // its cells for a screen reader's table commands, under their column headers
                    let cells = |ui: &mut egui::Ui, words: &[&str]| if in_cell { crate::table::row_cells_after(ui, sh.id.with("row"), sh.id, rect, j + 1, words) } else { crate::table::row_cells(ui, sh.id, rect, j + 1, words) };
                    match sh.finding {
                        None => {
                            let (icon, col) = match worst[sh.row] {
                                2 => ("✖", pal().fail),
                                1 => ("⚠", pal().warn),
                                _ => ("✔", pal().pass),
                            };
                            let verdict = match (worst[sh.row], row.count) {
                                (0, _) => "passed".to_string(),
                                (2, 1) => "1 error".to_string(),
                                (2, n) => format!("{n} errors"),
                                (_, 1) => "1 warning".to_string(),
                                (_, n) => format!("{n} warnings"),
                            };
                            // (where the row's first cell has focus, the screen reader reads the Count cell after it)
                            let label = if in_cell { row.caption.clone() } else { format!("{}: {verdict}", row.caption) };
                            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TreeItem, true, &label));
                            set_tree_position(ui, sh.id, positions[j]);
                            let (level, expandable, open) = (sh.depth, sh.expandable, sh.open);
                            ui.ctx().accesskit_node_builder(resp.id, |node| {
                                node.set_level(level);
                                if expandable {
                                    node.set_expanded(open);
                                }
                            });
                            cells(ui, &[&row.caption, &verdict]);
                            let p = ui.painter_at(rect);
                            if resp.hovered() || resp.has_focus() {
                                p.rect_filled(rect, CornerRadius::same(2), pal().hover_bg);
                            }
                            if resp.has_focus() {
                                p.rect_stroke(rect, CornerRadius::same(2), Stroke::new(2.0, pal().focus), StrokeKind::Inside);
                            }
                            let x0 = rect.min.x + 4.0 + sh.depth as f32 * 14.0;
                            if sh.expandable {
                                p.text(Pos2::new(x0 + 5.0, rect.center().y), Align2::CENTER_CENTER, if sh.open { "⏷" } else { "⏵" }, FontId::proportional(13.0), pal().ink);
                            }
                            p.text(Pos2::new(x0 + 18.0, rect.center().y), Align2::LEFT_CENTER, icon, FontId::proportional(13.0), col);
                            let txt = if sh.depth == 0 { RichText::new(&row.caption).strong() } else { RichText::new(&row.caption) };
                            let galley = egui::WidgetText::from(txt).into_galley(ui, Some(egui::TextWrapMode::Truncate), rect.max.x - x0 - 70.0, egui::TextStyle::Body);
                            p.galley(Pos2::new(x0 + 34.0, rect.center().y - galley.size().y / 2.0), galley, ui.visuals().text_color());
                            p.text(Pos2::new(rect.max.x - 8.0, rect.center().y), Align2::RIGHT_CENTER, row.count.to_string(), FontId::proportional(13.0), ui.visuals().text_color());
                            if (resp.clicked() || activate) && sh.expandable {
                                toggle = Some(sh.key.clone());
                            }
                        }
                        Some(n) => {
                            // a check's findings: click one to show where it is
                            let f = &row.findings[n];
                            let iss = &r.issues[f.issue];
                            let (ic, fc) = if iss.sev == Sev::Fail { ("✖", pal().fail) } else { ("⚠", pal().warn) };
                            let resp = resp.tip("Click to show where");
                            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TreeItem, true, &f.msg));
                            set_tree_position(ui, sh.id, positions[j]);
                            let level = sh.depth;
                            ui.ctx().accesskit_node_builder(resp.id, |node| {
                                node.set_level(level);
                                node.set_description(if iss.sev == Sev::Fail { "Error. Enter shows where" } else { "Warning. Enter shows where" });
                            });
                            cells(ui, &[&f.msg]);
                            let fp = ui.painter_at(rect);
                            if resp.hovered() || resp.has_focus() {
                                fp.rect_filled(rect, CornerRadius::same(2), pal().hover_bg);
                            }
                            if resp.has_focus() {
                                fp.rect_stroke(rect, CornerRadius::same(2), Stroke::new(2.0, pal().focus), StrokeKind::Inside);
                            }
                            let fx = rect.min.x + 4.0 + (sh.depth - 1) as f32 * 14.0 + 32.0;
                            fp.text(Pos2::new(fx, rect.center().y), Align2::LEFT_CENTER, ic, FontId::proportional(12.0), fc);
                            let g = egui::WidgetText::from(RichText::new(&f.msg).color(fc)).into_galley(ui, Some(egui::TextWrapMode::Truncate), rect.max.x - fx - 20.0, egui::TextStyle::Body);
                            fp.galley(Pos2::new(fx + 16.0, rect.center().y - g.size().y / 2.0), g, fc);
                            if resp.clicked() || activate {
                                jump = Some((sh.key.clone(), row.findings.iter().map(|x| x.issue).collect(), n));
                            }
                        }
                    }
                });
            }
        });
        });
        crate::table::size(ui, grid.response.id, shown.len() + 1, 2);
        if let Some(k) = toggle {
            if !self.check_toggled.remove(&k) {
                self.check_toggled.insert(k);
            }
        }
        if let Some((_, list, n)) = jump {
            let issue = r.issues[list[n]].clone();
            if let Some(e) = issue.elem {
                if self.doc.as_ref().map(|d| d.tree.nodes.contains_key(&e)).unwrap_or(false) {
                    self.select(e);
                }
            }
            if let Some(p) = issue.page {
                self.set_page(p);
            }
            self.set_status(format!("{} ({} of {})", issue.msg, n + 1, list.len()));
            // a form field's problem: on to the field in the Content list
            if matches!(issue.check, "Form fields" | "Widget annotations in Form elements") {
                if let Some(p) = issue.page {
                    let name = issue.msg.split('"').nth(1).map(str::to_string);
                    self.clist.goto_field = Some((p, name));
                    self.right = RightTab::Content;
                }
            }
        }
        self.checker_controls(ui);
    }

    /// The check boxes and Refresh button under the checker tree.
    fn checker_controls(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.checkbox(&mut self.check_opts.pdfua, "PDF/UA");
                ui.checkbox(&mut self.check_opts.quality, "Quality");
                ui.add_enabled(false, egui::Checkbox::new(&mut false, "AI")).disabled_tip("The AI-assisted check isn't part of TagCraft.");
            });
            ui.separator();
            ui.vertical(|ui| {
                ui.checkbox(&mut self.check_opts.wcag, "WCAG");
                let l = if self.check_opts.contrast { "With Contrast" } else { "Without Contrast" };
                ui.add_enabled_ui(self.check_opts.wcag, |ui| {
                    let cb = egui::ComboBox::from_id_salt("contrast").selected_text(l).width(120.0).show_ui(ui, |ui| {
                        choose(ui, &mut self.check_opts.contrast, true, "With Contrast");
                        choose(ui, &mut self.check_opts.contrast, false, "Without Contrast");
                    });
                    name_widget(ui, &cb.response, "Contrast check");
                });
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let has = self.doc.is_some();
                if egui::Frame::NONE.stroke(Stroke::new(1.0, pal().line)).corner_radius(CornerRadius::same(3)).show(ui, |ui| crate::icons::big(ui, crate::icons::icon(crate::icons::REFRESH), "Refresh", has)).inner.tip("Run the checks again (F5)").clicked() {
                    self.run_checks_saying("Checked again.");
                }
            });
        });
        // the verdict is in the status bar below
    }

    fn preview(&mut self, ui: &mut egui::Ui) {
        let Some(d) = &self.doc else { return };
        ui.label(RichText::new("How assistive technology reads the document, in tag order.").small());
        let mut click = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).id_salt("preview").show(ui, |ui| {
            let mut shown = 0;
            for id in &d.tree.order {
                let n = &d.tree.nodes[id];
                let role = n.role();
                let leafish = !n.kids.iter().any(|k| matches!(k, Kid::Elem(_))) || ["P", "H", "H1", "H2", "H3", "H4", "H5", "H6", "Figure", "Formula", "Lbl", "LBody", "TH", "TD", "Caption", "Link"].contains(&role);
                if !leafish {
                    continue;
                }
                // skip if an ancestor was already rendered as a leaf
                let mut anc = n.parent;
                let mut covered = false;
                while let Some(a) = anc {
                    let ar = d.tree.nodes[&a].role();
                    if ["P", "H", "H1", "H2", "H3", "H4", "H5", "H6", "Figure", "Formula", "Lbl", "LBody", "TH", "TD", "Caption", "Link"].contains(&ar) {
                        covered = true;
                        break;
                    }
                    anc = d.tree.nodes[&a].parent;
                }
                if covered {
                    continue;
                }
                let text = match role {
                    "Figure" | "Formula" => n.alt.clone().or(n.actual.clone()).map(|a| format!("[{role}: {a}]")).unwrap_or_else(|| format!("[{role} without alternative text]")),
                    _ => n.actual.clone().unwrap_or_else(|| d.full_text(*id)),
                };
                if text.trim().is_empty() {
                    continue;
                }
                let indent = (n.depth as f32 * 8.0).min(120.0);
                let piece_text = text.clone();
                let rt = match role {
                    "H1" | "H" => RichText::new(text).size(20.0).strong(),
                    "H2" => RichText::new(text).size(17.0).strong(),
                    "H3" => RichText::new(text).size(15.0).strong(),
                    "H4" | "H5" | "H6" => RichText::new(text).size(14.0).strong(),
                    "Figure" | "Formula" => RichText::new(text).italics().color(if n.alt.is_some() { pal().soft } else { pal().fail }),
                    "Link" => RichText::new(text).underline().color(pal().link),
                    "TH" => RichText::new(format!("▦ {text}")).strong(),
                    "TD" => RichText::new(format!("▦ {text}")),
                    "Lbl" => RichText::new(format!("• {text}")),
                    _ => RichText::new(text),
                };
                ui.horizontal(|ui| {
                    ui.add_space(indent);
                    caption(ui, RichText::new(&n.s).monospace().small().color(pal().type_ink(type_color(role))));
                    // read with its tag type: "H1: Spring at the Garden"
                    let piece = ui.add(egui::Label::new(rt).wrap().sense(Sense::CLICK));
                    readable_over(ui, piece.rect, ("piece", *id), format!("{}: {}", n.s, piece_text));
                    if piece.clicked() {
                        click = Some(*id);
                    }
                });
                shown += 1;
                if shown > 3000 {
                    ui.label("… (preview shortened)");
                    break;
                }
            }
            if shown == 0 {
                ui.label("No tagged text found.");
            }
        });
        if let Some(c) = click {
            self.select(c);
        }
    }

    // ---------- page view ----------

    fn current_zoom_percent(&self) -> f32 {
        match self.zoom {
            Zoom::Percent(p) => p,
            _ => 100.0,
        }
    }

    fn page_view(&mut self, ui: &mut egui::Ui) {
        let scroll_to = self.page_scroll_to.take();
        let mark = self.clist.mark.filter(|_| self.right == RightTab::Content);
        let chosen: Vec<(usize, [f64; 4])> = if self.right == RightTab::Content { self.clist_entries(&self.clist.sel).iter().map(|e| (e.page, e.bbox)).collect() } else { vec![] };
        egui::CentralPanel::default_margins().frame(egui::Frame::NONE.fill(pal().canvas)).show(ui, |ui| {
            let Some(d) = &self.doc else {
                ui.vertical_centered(|ui| {
                    ui.add_space(ui.available_height() * 0.3);
                    ui.label(RichText::new("Open a PDF to check and repair its accessibility").size(20.0).color(pal().soft));
                    ui.add_space(10.0);
                    if ui.button(RichText::new("Open PDF or Word file…").size(16.0)).clicked() {
                        self.guarded(After::Open);
                    }
                    if ui.button("Open the sample document").clicked() {
                        self.guarded(After::Sample);
                    }
                    ui.add_space(8.0);
                    ui.label(RichText::new("A Word file opens as the tagged PDF TagCraft makes from it.").small().color(pal().soft));
                    ui.label(RichText::new("Tip: drop a PDF or Word file onto this window.").small().color(pal().soft));
                });
                return;
            };
            if d.pages.is_empty() {
                ui.label("This document has no pages.");
                return;
            }
            let page = self.page.min(d.pages.len() - 1);
            let pd = d.doc.get_dictionary(d.pages[page]).ok().cloned().unwrap_or_default();
            let crop = checks::inherited_rect(d, &pd, b"CropBox").or_else(|| checks::inherited_rect(d, &pd, b"MediaBox")).unwrap_or([0.0, 0.0, 612.0, 792.0]);
            let rot = (get_int(&d.doc, &pd, b"Rotate").unwrap_or(0).rem_euclid(360)) as i32;
            let (w, h) = ((crop[2] - crop[0]) as f32, (crop[3] - crop[1]) as f32);
            let (dw, dh) = if rot == 90 || rot == 270 { (h, w) } else { (w, h) };
            let avail = ui.available_size() - Vec2::splat(24.0);
            let scale = match self.zoom {
                Zoom::Percent(p) => p / 100.0 * PX_PER_PT,
                Zoom::FitWidth => (avail.x / dw).max(0.05),
                Zoom::FitPage => (avail.x / dw).min(avail.y / dh).max(0.05),
            };
            let size = Vec2::new(dw * scale, dh * scale);
            let ppp = ui.ctx().pixels_per_point();
            let want = scale * ppp;
            // texture management
            let have = self.textures.get(&page).map(|(_, s)| *s);
            let need = have.map(|s| (s - want).abs() / want > 0.15).unwrap_or(true);
            if need && self.requested != Some((self.doc_gen, page, want)) {
                self.renderer.request(Job { doc_gen: self.doc_gen, bytes: d.bytes.clone(), page, scale: want });
                self.requested = Some((self.doc_gen, page, want));
            }
            while let Ok(done) = self.renderer.rx.try_recv() {
                if done.doc_gen != self.doc_gen {
                    continue;
                }
                match done.error {
                    Some(e) => self.page_error = Some(e),
                    None => {
                        let mut done = done;
                        if self.page_colours {
                            let p = pal();
                            crate::render::in_colours(&mut done.rgba, [p.field.r(), p.field.g(), p.field.b()], [p.ink.r(), p.ink.g(), p.ink.b()]);
                        }
                        let img = egui::ColorImage::from_rgba_premultiplied([done.width, done.height], &done.rgba);
                        let tex = ui.ctx().load_texture(format!("page{}", done.page), img, egui::TextureOptions::LINEAR);
                        self.textures.insert(done.page, (tex, done.scale));
                        self.page_error = None;
                    }
                }
            }
            let geom = PageGeom { crop, rot };
            let mut clicked_at: Option<(f64, f64)> = None;
            let mut region: Option<[f64; 4]> = None;
            let mut hover_at: Option<(f64, f64)> = None;
            egui::ScrollArea::both().auto_shrink([false, false]).id_salt("pagescroll").show(ui, |ui| {
                let total = Vec2::new(size.x.max(ui.available_width()), size.y + 24.0);
                let (outer, _) = ui.allocate_exact_size(total, Sense::hover());
                let rect = Rect::from_min_size(Pos2::new(outer.center().x - size.x / 2.0, outer.min.y + 12.0), size);
                if let Some(b) = scroll_to {
                    ui.scroll_to_rect(geom.rect(rect, b).expand(30.0), Some(egui::Align::Center));
                }
                let resp = ui.interact(rect, ui.scope_id().with("page"), if self.tag_tool { Sense::click_and_drag() } else { Sense::click() });
                {
                    let sel = self.selected.last().and_then(|s| d.tree.nodes.get(s)).map(|n| format!(" Selected tag: {}.", n.s)).unwrap_or_default();
                    let label = format!("Page {} of {}.{}{}", page + 1, d.pages.len(), sel, if self.tag_tool { " Tag Selection tool is on: drag to draw a box." } else { "" });
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, label.clone()));
                    focus_ring(ui, &resp);
                }
                if self.tag_tool {
                    if resp.drag_started() {
                        self.drag_from = resp.interact_pointer_pos();
                    }
                    if let (Some(a), Some(b)) = (self.drag_from, ui.input(|i| i.pointer.hover_pos())) {
                        if resp.dragged() || resp.drag_stopped() {
                            let r = Rect::from_two_pos(a, b).intersect(rect);
                            ui.painter().rect_filled(r, 0.0, crate::look::PAGE_MARK.gamma_multiply(0.16));
                            ui.painter().rect_stroke(r, 0.0, Stroke::new(1.5, crate::look::PAGE_MARK), StrokeKind::Inside);
                            if resp.drag_stopped() {
                                let (x0, y0) = geom.to_pdf(rect, r.min);
                                let (x1, y1) = geom.to_pdf(rect, r.max);
                                if r.width() > 3.0 && r.height() > 3.0 {
                                    region = Some([x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)]);
                                }
                                self.drag_from = None;
                            }
                        }
                    }
                }
                let painter = ui.painter_at(outer);
                painter.rect_filled(rect.translate(Vec2::new(3.0, 3.0)), 0.0, Color32::from_black_alpha(40));
                painter.rect_filled(rect, 0.0, if self.page_colours { pal().field } else { Color32::WHITE });
                if let Some((tex, _)) = self.textures.get(&page) {
                    painter.image(tex.id(), rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                } else {
                    painter.text(rect.center(), Align2::CENTER_CENTER, self.page_error.clone().unwrap_or_else(|| "Drawing page…".into()), FontId::proportional(14.0), if self.page_colours { pal().ink } else { Color32::from_gray(0x6a) });
                }
                // overlays
                if self.show_tags {
                    for id in &d.tree.order {
                        let n = &d.tree.nodes[id];
                        if n.kids.iter().all(|k| matches!(k, Kid::Elem(_))) {
                            continue;
                        }
                        if let Some(b) = d.element_boxes(*id).get(&page) {
                            let r = geom.rect(rect, *b);
                            let c = type_color(n.role());
                            painter.rect_stroke(r, 1.0, Stroke::new(1.0, c.gamma_multiply(0.8)), StrokeKind::Outside);
                            painter.text(r.left_top() + Vec2::new(1.0, -1.0), Align2::LEFT_BOTTOM, &n.s, FontId::monospace(9.0), c);
                        }
                    }
                }
                for (i, id) in self.selected.iter().enumerate() {
                    if let Some(b) = d.element_boxes(*id).get(&page) {
                        let r = geom.rect(rect, *b).expand(2.0);
                        let primary = i + 1 == self.selected.len();
                        painter.rect_filled(r, 2.0, crate::look::PAGE_MARK.gamma_multiply(if primary { 0.18 } else { 0.1 }));
                        painter.rect_stroke(r, 2.0, Stroke::new(2.0, crate::look::PAGE_MARK), StrokeKind::Outside);
                    }
                }
                // the Content list's chosen entries, and the one with focus
                for (cp, b) in &chosen {
                    if *cp == page {
                        painter.rect_filled(geom.rect(rect, *b).expand(2.0), 2.0, crate::look::PAGE_MARK.gamma_multiply(0.16));
                    }
                }
                if let Some((mp, b)) = mark {
                    if mp == page {
                        let r = geom.rect(rect, b).expand(3.0);
                        painter.rect_stroke(r, 2.0, Stroke::new(2.5, crate::look::PAGE_MARK), StrokeKind::Outside);
                    }
                }
                if let Some(hv) = self.hover_elem {
                    if !self.selected.contains(&hv) {
                        if let Some(b) = d.element_boxes(hv).get(&page) {
                            let r = geom.rect(rect, *b).expand(1.0);
                            painter.rect_stroke(r, 2.0, Stroke::new(1.0, crate::look::PAGE_MARK.gamma_multiply(0.6)), StrokeKind::Outside);
                        }
                    }
                }
                if let Some(p) = resp.hover_pos() {
                    hover_at = Some(geom.to_pdf(rect, p));
                }
                if resp.clicked() {
                    if let Some(p) = resp.interact_pointer_pos() {
                        clicked_at = Some(geom.to_pdf(rect, p));
                    }
                }
            });
            self.hover_elem = hover_at.and_then(|(x, y)| d.element_at(page, x, y));
            if let Some(r) = region {
                self.dialog = Some(Dialog::TagRegion { page, rect: r, s: "P".into(), artifact: false, place: if self.selected.is_empty() { Place::EndOfDocument } else { Place::AfterSelected }, items: None });
            }
            if let Some((x, y)) = clicked_at {
                match d.element_at(page, x, y) {
                    Some(e) => self.select(e),
                    None => self.set_status("No tagged content at this spot."),
                }
            }
        });
    }

    // ---------- dialogs ----------

    fn dialogs(&mut self, ctx: &egui::Context) {
        let Some(dlg) = self.dialog.take() else { return };
        let mut keep = true;
        let mut next: Option<Dialog> = None;
        let mut dlg = dlg;
        let title: String = match &dlg {
            Dialog::Insert { .. } => "Insert new tag".into(),
            Dialog::Enclose { .. } => "Enclose elements".into(),
            Dialog::ChangeType { .. } => "Change type".into(),
            Dialog::DeleteEmpty { .. } => "Delete Empty Tags".into(),
            Dialog::Rename { .. } => "Rename Tags".into(),
            Dialog::FixRoles { .. } => "Fix Rolemapping".into(),
            Dialog::RemoveProp { title, .. } => title.to_string(),
            Dialog::Bookmarks { .. } => "Create Bookmarks".into(),
            Dialog::Destinations { .. } => "Create Destinations".into(),
            Dialog::Confirm { title, .. } => title.clone(),
            Dialog::NotSaved { .. } => "TagCraft".into(),
            Dialog::Message { title, .. } => title.clone(),
            Dialog::AltText { .. } => "Alternative Text".into(),
            // The dialog that asks again says why in its title, which every screen reader says
            // when it opens (VoiceOver does not say the status line as the dialog opens).
            Dialog::WordPassword { wrong, .. } => if *wrong { "Wrong password" } else { "Password" }.into(),
            Dialog::Field { .. } => "Form Field".into(),
            Dialog::Blanks { keys, .. } => if keys.len() == 1 { "Make a Form Field".into() } else { "Make Form Fields".into() },
            Dialog::About => "Product Information".into(),
            Dialog::TagRegion { .. } => "Tag Selection".into(),
            Dialog::InsertSpaces { .. } => "Insert Spaces".into(),
            Dialog::Ocr { .. } => "OCR Text in Images".into(),
            Dialog::Table { .. } => "Table".into(),
            Dialog::LinkToc { .. } => "Add Links to Table of Content".into(),
            Dialog::Unicode { .. } => "Edit Unicode Mapping".into(),
            Dialog::EmbedFonts { .. } => "Embed Fonts".into(),
        };
        // A modal dialog (the window behind can't be reached), named by its heading. When it
        // opens, focus goes to its first control; Escape closes it like Cancel; when it closes,
        // focus goes back to the control that opened it.
        let first = !self.dialog_open;
        if first {
            self.dialog_open = true;
            self.dialog_frames = 0;
            // a dialog that follows another goes back to where the first one came from
            if self.dialog_back.is_none() {
                self.dialog_back = ctx.memory(|m| m.focused()).or(self.last_focus);
            }
        }
        if self.dialog_frames < 2 {
            // into the dialog: with nothing focused, egui gives focus to the first control that
            // asks for it after this, which is the dialog's first control
            self.dialog_frames += 1;
            ctx.request_repaint();
            ctx.memory_mut(|m| {
                if let Some(f) = m.focused() {
                    m.surrender_focus(f);
                }
                m.move_focus(egui::FocusDirection::Next);
            });
        }
        // in a narrow window (its parts stacked) a dialog is as wide as the window: what stands
        // side by side goes on lines of its own, and a drop-down list's words wrap
        let narrow = self.narrow;
        let modal = crate::dialogs::show(ctx, &title, |ui| {
            let full = ui.available_width();
            match &mut dlg {
                Dialog::Insert { target, pos, s } => {
                    ui.label(match pos {
                        InsertPos::Before => "A new tag is inserted before the selected tag.",
                        InsertPos::After => "A new tag is inserted after the selected tag.",
                        InsertPos::Inside => "A new tag is inserted inside the selected tag (as its last child).",
                    });
                    type_picker(ui, s, self.doc.as_ref());
                    if ok_cancel(ui, &mut keep) {
                        if let Some(d) = self.doc.as_mut() {
                            let id = d.insert(*target, *pos, s);
                            if let Some(t) = target {
                                self.expanded.insert(*t);
                            }
                            self.selected = vec![id];
                            self.changed(format!("New {s} tag inserted."));
                        }
                    }
                }
                Dialog::Enclose { s, selection_order } => {
                    ui.label(format!("The {} selected tags are put inside one new tag.", self.selected.len()));
                    ui.checkbox(selection_order, "Keep the order they were selected in (otherwise tag order)");
                    type_picker(ui, s, self.doc.as_ref());
                    if ok_cancel(ui, &mut keep) {
                        let sel = self.selected.clone();
                        if let Some(d) = self.doc.as_mut() {
                            if let Some(id) = d.enclose(&sel, s, *selection_order) {
                                self.expanded.insert(id);
                                self.selected = vec![id];
                                self.changed(format!("{} tags enclosed in a new {s} tag.", sel.len()));
                            }
                        }
                    }
                }
                Dialog::ChangeType { id, s } => {
                    type_picker(ui, s, self.doc.as_ref());
                    if ok_cancel(ui, &mut keep) {
                        if let Some(d) = self.doc.as_mut() {
                            d.set_type(*id, s);
                            self.changed(format!("Type changed to {s}."));
                        }
                    }
                }
                Dialog::DeleteEmpty { types, non_standard, keep_alt, keep_actual } => {
                    ui.label("Delete tags of these types that hold no content:");
                    // six in a row, or as many as the dialog has room for
                    let per_row = ((full / 100.0) as usize).clamp(2, 6);
                    egui::Grid::new("det").num_columns(per_row).show(ui, |ui| {
                        for (i, t) in STANDARD_TYPES.iter().enumerate() {
                            let mut on = types.contains(*t);
                            if ui.checkbox(&mut on, *t).changed() {
                                if on {
                                    types.insert(t.to_string());
                                } else {
                                    types.remove(*t);
                                }
                            }
                            if i % per_row == per_row - 1 {
                                ui.end_row();
                            }
                        }
                    });
                    ui.checkbox(non_standard, "Non-Standard Tag");
                    ui.horizontal(|ui| {
                        if ui.small_button("Select all").clicked() {
                            *types = STANDARD_TYPES.iter().map(|s| s.to_string()).collect();
                        }
                        if ui.small_button("Deselect all").clicked() {
                            types.clear();
                        }
                    });
                    ui.separator();
                    ui.checkbox(keep_alt, "Keep Tags With Alternative Text");
                    ui.checkbox(keep_actual, "Keep Tags With Actual Text");
                    if ok_cancel(ui, &mut keep) {
                        if let Some(d) = self.doc.as_mut() {
                            let msg = tools::delete_empty_tags(d, types, *non_standard, *keep_alt, *keep_actual);
                            self.changed(msg);
                        }
                    }
                }
                Dialog::Rename { rows } => {
                    crate::dialogs::list(ui, table_area(narrow, full).max_height(360.0), |ui| {
                        let grid = egui::Grid::new("ren").striped(true);
                        crate::table::Table::show(ui, "Tag names", &["Current Tag Name", "New Tag Name"], grid, |ui, t| {
                            for (a, b) in rows.iter_mut() {
                                t.row(ui);
                                t.row_header(ui, a, |ui| ui.label(a.as_str()));
                                t.cell(ui, |ui| {
                                    let r = ui.add(egui::TextEdit::singleline(b).desired_width(140.0));
                                    name_widget(ui, &r, format!("New name for {a}"));
                                });
                            }
                        });
                    });
                    if ok_cancel(ui, &mut keep) {
                        if let Some(d) = self.doc.as_mut() {
                            let msg = tools::rename_tags(d, rows);
                            self.changed(msg);
                        }
                    }
                }
                Dialog::FixRoles { rows } => {
                    ui.label("Choose the standard role for each custom tag. Standard tags that were remapped get their mapping removed.");
                    let grid = egui::Grid::new("fixroles").striped(true);
                    crate::table::Table::show(ui, "Roles", &["Tag", "Role"], grid, |ui, t| {
                        for (i, (a, b)) in rows.iter_mut().enumerate() {
                            t.row(ui);
                            t.row_header(ui, a, |ui| ui.label(a.as_str()));
                            t.cell(ui, |ui| {
                                let cb = egui::ComboBox::from_id_salt(("fr", i)).selected_text(if b.is_empty() { "(choose)" } else { b.as_str() }).show_ui(ui, |ui| {
                                    for t in STANDARD_TYPES {
                                        choose(ui, b, t.to_string(), *t);
                                    }
                                });
                                name_widget(ui, &cb.response, format!("Role for {a}"));
                            });
                        }
                    });
                    if rows.is_empty() {
                        ui.label("All tags already use standard types.");
                    }
                    if ok_cancel(ui, &mut keep) {
                        let map: Vec<(String, String)> = rows.iter().filter(|(a, b)| !b.is_empty() && !crate::model::is_standard(a)).cloned().collect();
                        if let Some(d) = self.doc.as_mut() {
                            d.set_role_map(&map);
                            self.changed(format!("Role map now has {} entries.", map.len()));
                        }
                    }
                }
                Dialog::RemoveProp { key, title, opt } => {
                    ui.label("Remove in:");
                    ui.checkbox(&mut opt.structure, "Logical Structure");
                    ui.checkbox(&mut opt.tagged_content, "Tagged content");
                    ui.checkbox(&mut opt.untagged_content, "Untagged content");
                    if ok_cancel(ui, &mut keep) {
                        if let Some(d) = self.doc.as_mut() {
                            let msg = tools::remove_property(d, key, *opt);
                            self.changed(format!("{title}: {msg}"));
                        }
                    }
                }
                Dialog::Table { table } => {
                    // rows: TR elements directly in the table or in THead / TBody / TFoot
                    let mut rows: Vec<Vec<(ObjectId, String, String, String)>> = vec![];
                    if let Some(d) = self.doc.as_ref() {
                        let mut trs = vec![];
                        if let Some(t) = d.tree.nodes.get(table) {
                            for k in t.elem_kids() {
                                match d.tree.nodes.get(&k).map(|n| n.role().to_string()).as_deref() {
                                    Some("TR") => trs.push(k),
                                    Some("THead") | Some("TBody") | Some("TFoot") => trs.extend(d.tree.nodes[&k].elem_kids().filter(|r| d.tree.nodes.get(r).map(|n| n.role() == "TR").unwrap_or(false))),
                                    _ => {}
                                }
                            }
                        }
                        for tr in trs {
                            let cells = d.tree.nodes[&tr]
                                .elem_kids()
                                .filter_map(|c| {
                                    let n = d.tree.nodes.get(&c)?;
                                    let r = n.role().to_string();
                                    if r != "TH" && r != "TD" {
                                        return None;
                                    }
                                    let scope = d.attr(c, "Table", b"Scope").and_then(|o| name_of(&o)).unwrap_or_default();
                                    Some((c, r, scope, short(d.full_text(c).trim(), 24)))
                                })
                                .collect();
                            rows.push(cells);
                        }
                    }
                    ui.label("Each cell of the table. Header cells (TH) need a scope: Column for headers above their column, Row for headers at the start of their row.");
                    let mut ops: Vec<(ObjectId, Option<&'static str>, Option<&'static str>)> = vec![];
                    row(ui, narrow, |ui| {
                        if ui.button("First row is column headers").clicked() {
                            for (c, ..) in rows.first().into_iter().flatten() {
                                ops.push((*c, Some("TH"), Some("Column")));
                            }
                        }
                        if ui.button("First column is row headers").clicked() {
                            for r in rows.iter().skip(1) {
                                if let Some((c, ..)) = r.first() {
                                    ops.push((*c, Some("TH"), Some("Row")));
                                }
                            }
                        }
                    });
                    if rows.is_empty() {
                        ui.label(RichText::new("This table has no rows (TR tags) yet.").color(pal().fail));
                    }
                    let area = if narrow { egui::ScrollArea::both().max_width(full) } else { egui::ScrollArea::both() };
                    crate::dialogs::list(ui, area.max_height(380.0), |ui| {
                        let widest = rows.iter().map(Vec::len).max().unwrap_or(0);
                        let heads: Vec<String> = std::iter::once("Row".to_string()).chain((1..=widest).map(|c| format!("Cell {c}"))).collect();
                        let heads: Vec<&str> = heads.iter().map(String::as_str).collect();
                        crate::table::Table::show(ui, "Cells", &heads, egui::Grid::new("tablegrid").spacing([6.0, 6.0]), |ui, t| {
                            for (ri, r) in rows.iter().enumerate() {
                                t.row(ui);
                                let row = format!("Row {}", ri + 1);
                                t.row_header(ui, &row, |ui| ui.label(RichText::new(&row).small()));
                                for (ci, (c, role, scope, text)) in r.iter().enumerate() {
                                    t.cell(ui, |ui| egui::Frame::new().stroke(Stroke::new(1.0, if role == "TH" { pal().title } else { pal().hairline })).inner_margin(4.0).corner_radius(3.0).show(ui, |ui| {
                                        ui.set_width(150.0);
                                        ui.vertical(|ui| {
                                            ui.label(if text.is_empty() { RichText::new("(empty)").italics() } else { RichText::new(text) });
                                            ui.horizontal(|ui| {
                                                let mut is_th = role == "TH";
                                                let hc = ui.checkbox(&mut is_th, "Header").tip(format!("Row {}, cell {}: header cell (TH) or data cell (TD)", ri + 1, ci + 1));
                                                name_widget(ui, &hc, format!("Row {}, cell {}: header", ri + 1, ci + 1));
                                                if hc.changed() {
                                                    ops.push((*c, Some(if is_th { "TH" } else { "TD" }), None));
                                                }
                                                if role == "TH" {
                                                    let cb = egui::ComboBox::from_id_salt(("scope", ri, ci)).selected_text(if scope.is_empty() { "no scope" } else { scope.as_str() }).width(70.0).show_ui(ui, |ui| {
                                                        for v in ["Column", "Row", "Both"] {
                                                            if option(ui, scope == v, v, egui::accesskit::Role::ListBoxOption).clicked() {
                                                                chosen(ui);
                                                                ops.push((*c, None, Some(v)));
                                                            }
                                                        }
                                                    });
                                                    name_widget(ui, &cb.response, format!("Scope of row {}, cell {}", ri + 1, ci + 1));
                                                }
                                            });
                                        });
                                    }));
                                }
                            }
                        });
                    });
                    if !ops.is_empty() {
                        if let Some(d) = self.doc.as_mut() {
                            let n = ops.len();
                            for (c, role, scope) in ops {
                                if let Some(r) = role {
                                    d.set_type(c, r);
                                }
                                if let Some(sc) = scope {
                                    d.set_attr(c, "Table", "Scope", Some(name_obj(sc)));
                                }
                            }
                            self.changed(format!("{n} table cells changed."));
                            self.run_checks();
                        }
                    }
                    ui.add_space(6.0);
                    if ui.button("Close").clicked() {
                        keep = false;
                    }
                }
                Dialog::InsertSpaces { opt } => {
                    ui.label("Add a space character between pieces of tagged text that are separated only by a gap or a line break, so screen readers and copying see separate words.");
                    let fields = |ui: &mut egui::Ui| {
                        let rows: [(&str, &mut f64, f64, &str); 4] = [
                            ("Missing space width (% of height)", &mut opt.missing_width, crate::spaces::LIMITS[0], "The width of a space for fonts that have none"),
                            ("Acceptable base line displacement (% of height)", &mut opt.baseline, crate::spaces::LIMITS[1], "Text further above or below than this is on a new line: a space is added"),
                            ("Max. truncation of space (% of space width)", &mut opt.truncation, crate::spaces::LIMITS[2], "A gap narrower than a space still counts when it is at least this wide"),
                            ("Max. extent of space (% of space width)", &mut opt.extent, crate::spaces::LIMITS[3], "A gap wider than a space counts up to a space plus this much"),
                        ];
                        for (label, v, max, tip) in rows {
                            let l = caption(ui, label).tip(tip);
                            ui.add(egui::DragValue::new(v).range(0.0..=max).speed(1.0).suffix("%")).labelled_by(l.id).tip(tip);
                            if !narrow {
                                ui.end_row();
                            }
                        }
                    };
                    // each number beside its name, or under it
                    if narrow {
                        ui.vertical(fields);
                    } else {
                        egui::Grid::new("spaceopts").num_columns(2).spacing([10.0, 6.0]).show(ui, fields);
                    }
                    ui.checkbox(&mut opt.force_font, "Force use of built-in space font").tip("Write every space with TagCraft's own invisible space font instead of the text's font");
                    ui.label(RichText::new("Untagged text and artifacts are left as they are.").small());
                    if ok_cancel(ui, &mut keep) {
                        if let Some(d) = self.doc.as_mut() {
                            let msg = crate::spaces::insert_spaces(d, *opt);
                            self.changed(msg);
                        }
                    }
                }
                Dialog::Ocr { scope, lang, mode, langs, tess, get, redo } => {
                    ui.label("Read the text in pictures (scanned pages, text drawn as an image) with TagCraft's built-in OCR engine, so screen readers and searching can use it.");
                    match tess {
                        Err(e) => {
                            ui.label(RichText::new(e.as_str()).color(pal().fail));
                            ui.add_space(6.0);
                            if ui.button("Close").clicked() {
                                keep = false;
                            }
                        }
                        Ok(v) => {
                            ui.label(RichText::new(format!("Using {v}.")).small());
                            section(ui, "Read");
                            let nsel = self.selected.len();
                            let page = self.page;
                            let nareas = self.ocr_areas.len();
                            let mut read = vec![
                                (0, format!("The selected tags ({nsel}): the area their content covers"), nsel > 0),
                                (1, format!("The pictures on this page (page {})", page + 1), true),
                                (2, "The pictures on all pages".to_string(), true),
                            ];
                            if nareas > 0 {
                                read.insert(0, (3, format!("The entries chosen in the Content list ({nareas})"), true));
                            }
                            radio_group(ui, "Read", scope, &read);
                            ui.checkbox(redo, "Read again: also pictures that already have a text layer (often a scanner's own OCR); that old text becomes an artifact")
                                .tip("For scans whose hidden text is missing, wrong or untagged");
                            section(ui, "Language");
                            if langs.is_empty() {
                                ui.label("No OCR language is installed yet: download one below.");
                            } else {
                                let shown = format!("{} ({lang})", crate::ocr::language_name(lang));
                                let r = fitted(egui::ComboBox::from_id_salt("ocrlang"), 240.0, full, narrow).selected_text(shown).show_ui(ui, |ui| {
                                    for (c, _) in langs.iter() {
                                        choose(ui, lang, c.clone(), format!("{} ({c})", crate::ocr::language_name(c)));
                                    }
                                });
                                name_widget(ui, &r.response, "OCR language");
                                if !langs.iter().any(|(c, _)| c == lang) {
                                    ui.label(RichText::new(format!("{} isn't installed: download it below or choose another.", crate::ocr::language_name(lang))).color(pal().warn));
                                }
                            }
                            let missing: Vec<(&str, &str)> = crate::ocr::LANGUAGES.iter().filter(|l| !langs.iter().any(|(c, _)| c == l.0)).map(|l| (l.0, l.1)).collect();
                            if !missing.is_empty() {
                                if !missing.iter().any(|l| l.0 == get.as_str()) {
                                    *get = missing[0].0.to_string();
                                }
                                ui.horizontal(|ui| {
                                    let r = fitted(egui::ComboBox::from_id_salt("ocrget"), 180.0, full, narrow).selected_text(crate::ocr::language_name(get)).show_ui(ui, |ui| {
                                        for (c, n) in &missing {
                                            choose(ui, get, c.to_string(), *n);
                                        }
                                    });
                                    name_widget(ui, &r.response, "Language to download");
                                    let busy = self.ocr_dl.is_some();
                                    if ui.add_enabled(!busy, egui::Button::new("Download")).tip("Get this language from Tesseract's official collection").clicked() {
                                        let code = get.clone();
                                        let (tx, rx) = std::sync::mpsc::channel();
                                        let c2 = code.clone();
                                        std::thread::spawn(move || {
                                            let _ = tx.send(crate::ocr::download(&c2));
                                        });
                                        self.ocr_dl = Some((code, rx));
                                    }
                                });
                                if let Some((c, _)) = &self.ocr_dl {
                                    ui.label(format!("Downloading {}…", crate::ocr::language_name(c)));
                                }
                                ui.label(RichText::new(format!("Downloads come from Tesseract's official \"tessdata_fast\" collection on GitHub and are kept in {}.", crate::ocr::user_dir().display())).small());
                            }
                            section(ui, "Result");
                            radio_group(ui, "Result", mode, &[
                                (crate::ocr::Mode::TextTags, "Tag the text: invisible text over the picture, one P tag per paragraph; the picture becomes an artifact".into(), true),
                                (crate::ocr::Mode::AltText, "Use the text as the alternative text of the picture's Figure tag".into(), true),
                            ]);
                            ui.label(RichText::new("OCR makes mistakes: read the result in Preview. Undo takes it back.").small());
                            ui.add_space(6.0);
                            let dir = langs.iter().find(|(c, _)| c == lang).map(|x| x.1.clone());
                            ui.horizontal(|ui| {
                                if ui.add_enabled(dir.is_some() && self.ocr_job.is_none(), egui::Button::new("OK")).clicked() {
                                    keep = false;
                                    if let Some(dir) = dir.clone() {
                                        self.start_ocr(*scope, lang.clone(), *mode, dir, *redo);
                                    }
                                }
                                if ui.button("Cancel").clicked() {
                                    keep = false;
                                }
                            });
                        }
                    }
                }
                Dialog::LinkToc { rows, heads } => {
                    ui.label("Each ticked entry gets a link to the heading chosen for it. Entries were matched to headings by their text.");
                    crate::dialogs::list(ui, table_area(narrow, full).max_height(360.0), |ui| {
                        let grid = egui::Grid::new("toc").striped(true).spacing([10.0, 6.0]);
                        crate::table::Table::show(ui, "Table of contents entries", &["Link", "Table of contents entry", "Goes to heading"], grid, |ui, t| {
                            for (i, (_, text, target, linked, on)) in rows.iter_mut().enumerate() {
                                t.row(ui);
                                t.cell(ui, |ui| {
                                    let c = ui.add_enabled(!*linked && target.is_some(), egui::Checkbox::without_text(on)).tip(if *linked { "Already has a link" } else { "Link this entry" });
                                    name_widget(ui, &c, format!("Link {}", short(text, 50)));
                                });
                                let entry = if *linked { format!("{} (already linked)", short(text, 50)) } else { short(text, 50) };
                                t.row_header(ui, &entry, |ui| ui.label(&entry));
                                t.cell(ui, |ui| {
                                    let cur = target.and_then(|t| heads.iter().find(|h| h.0 == t)).map(|h| short(&h.1, 45)).unwrap_or_else(|| "(choose a heading)".into());
                                    let cb = fitted(egui::ComboBox::from_id_salt(("tochead", i)), 260.0, full, narrow).selected_text(cur).show_ui(ui, |ui| {
                                        for h in heads.iter() {
                                            if option(ui, *target == Some(h.0), short(&h.1, 60), egui::accesskit::Role::ListBoxOption).clicked() {
                                                chosen(ui);
                                                *target = Some(h.0);
                                                if !*linked {
                                                    *on = true;
                                                }
                                            }
                                        }
                                    });
                                    name_widget(ui, &cb.response, format!("Heading for {}", short(text, 50)));
                                });
                            }
                        });
                    });
                    if ok_cancel(ui, &mut keep) {
                        let pairs: Vec<(ObjectId, ObjectId)> = rows.iter().filter(|r| r.4 && !r.3).filter_map(|r| r.2.map(|h| (r.0, h))).collect();
                        if let Some(d) = self.doc.as_mut() {
                            let msg = if pairs.is_empty() { "No entries were chosen.".to_string() } else { crate::extra::link_toc(d, &pairs) };
                            self.changed(msg);
                            self.run_checks();
                        }
                    }
                }
                Dialog::Unicode { fonts, sel, edits, only_unmapped } => {
                    row(ui, narrow, |ui| {
                        caption(ui, "Font:");
                        let names: Vec<String> = fonts.iter().map(|f| format!("{} ({} codes, {} without Unicode)", f.name, f.codes.len(), f.unmapped())).collect();
                        let before = *sel;
                        let cb = fitted(egui::ComboBox::from_id_salt("ufont"), 420.0, full, narrow).selected_text(names.get(*sel).cloned().unwrap_or_default()).show_ui(ui, |ui| {
                            for (i, n) in names.iter().enumerate() {
                                choose(ui, sel, i, n);
                            }
                        });
                        name_widget(ui, &cb.response, "Font");
                        if *sel != before {
                            *edits = BTreeMap::new();
                        }
                    });
                    ui.checkbox(only_unmapped, "Show only codes without a Unicode mapping");
                    ui.label(RichText::new("Type the text each code should be read as (for example a letter, or \"fi\" for a ligature). Empty fields stay as they are.").small());
                    if let Some(f) = fonts.get(*sel) {
                        // (a table: in a narrow window it scrolls sideways inside the dialog)
                        crate::dialogs::list(ui, table_area(narrow, full).max_height(380.0), |ui| {
                            let grid = egui::Grid::new("ucodes").striped(true).spacing([10.0, 4.0]);
                            crate::table::Table::show(ui, "Codes", &["Code", "Now reads as", "New text", "Used in"], grid, |ui, t| {
                                for (code, cur, used) in &f.codes {
                                    let missing = cur.as_deref().map(|t| t.is_empty() || t.contains('\u{FFFD}')).unwrap_or(true);
                                    if *only_unmapped && !missing {
                                        continue;
                                    }
                                    t.row(ui);
                                    let hex = if f.two_byte { format!("{code:04X}") } else { format!("{code:02X}") };
                                    t.row_header(ui, &hex, |ui| ui.label(RichText::new(&hex).monospace()));
                                    t.cell(ui, |ui| match cur {
                                        Some(t) if !missing => {
                                            let r = ui.label(format!("{t:?}"));
                                            if let Some(name) = spoken_char(t) {
                                                ui.ctx().accesskit_node_builder(r.id, |n| n.set_value(name));
                                            }
                                            r
                                        }
                                        _ => ui.label(RichText::new("no mapping").color(pal().fail)),
                                    });
                                    let e = edits.entry(*code).or_default();
                                    t.cell(ui, |ui| {
                                        let r = ui.add(egui::TextEdit::singleline(e).desired_width(80.0));
                                        name_widget(ui, &r, format!("New text for code {code:X}"));
                                    });
                                    t.text(ui, RichText::new(short(used, 50)).small());
                                }
                            });
                        });
                    }
                    if ok_cancel(ui, &mut keep) {
                        let changes: Vec<(u32, String)> = edits.iter().filter(|(_, t)| !t.is_empty()).map(|(c, t)| (*c, t.clone())).collect();
                        if let (Some(f), Some(d)) = (fonts.get(*sel), self.doc.as_mut()) {
                            let msg = if changes.is_empty() { "No codes were changed.".to_string() } else { crate::extra::set_unicode(d, f.id, &changes) };
                            self.changed(msg);
                            self.run_checks();
                        }
                    }
                }
                Dialog::EmbedFonts { needs, choices, sel, search, offered, offered_for } => {
                    use crate::fontembed as fe;
                    let faces = fe::installed();
                    ui.label("These fonts are used without being embedded, so a reader's computer shows other fonts in their place. Each one is embedded from the fonts on this computer: the font itself when it's installed, or a font you choose in its place.");
                    let line = |n: &fe::Need, c: Option<usize>| -> String {
                        let own = fe::find(faces, n.plain_name());
                        let what = match (c, &n.problem) {
                            (_, Some(p)) => format!("can't be embedded: {p}"),
                            (Some(i), _) if own == Some(i) => "embed it, found on this computer".to_string(),
                            (Some(i), _) => format!("embed {} in its place", faces[i].label()),
                            (None, _) if own.is_some() => "leave it as it is".to_string(),
                            (None, _) => "not on this computer".to_string(),
                        };
                        format!("{}: {what}", n.label())
                    };
                    row(ui, narrow, |ui| {
                        caption(ui, "Font:");
                        let names: Vec<String> = needs.iter().map(|n| line(n, choices.get(&n.id).copied().flatten())).collect();
                        let cb = fitted(egui::ComboBox::from_id_salt("efont"), 520.0, full, narrow).selected_text(names.get(*sel).cloned().unwrap_or_default()).show_ui(ui, |ui| {
                            for (i, n) in names.iter().enumerate() {
                                choose(ui, sel, i, n);
                            }
                        });
                        name_widget(ui, &cb.response, "Font");
                    });
                    if let Some(n) = needs.get(*sel) {
                        let shown = if n.used.len() == 1 { "1 character".to_string() } else { format!("{} characters", n.used.len()) };
                        let whole = if n.whole { " Form fields type with it, so it's embedded whole." } else { "" };
                        ui.label(format!("The pages show {shown} in it.{whole}"));
                        let own = fe::find(faces, n.plain_name());
                        if let Some(p) = &n.problem {
                            ui.label(format!("TagCraft can't embed it: {p}."));
                        } else {
                            match own {
                                Some(i) => match faces[i].not_allowed() {
                                    Some(why) => ui.label(format!("{} is on this computer, but {why}. Choose a font to use in its place.", faces[i].label())),
                                    None => ui.label(format!("On this computer: {}, in {}.", faces[i].label(), faces[i].path.display())),
                                },
                                None => ui.label(format!("{} isn't on this computer. Install it and open Embed Fonts again, or choose a font to use in its place.", n.plain_name())),
                            };
                            row(ui, narrow, |ui| {
                                let l = caption(ui, "Search the installed fonts:");
                                ui.add(egui::TextEdit::singleline(search).desired_width(240.0f32.min(full - 8.0))).labelled_by(l.id);
                            });
                            let key = (*sel, search.trim().to_string());
                            if offered_for.as_ref() != Some(&key) {
                                *offered = vec![];
                                if let Some(i) = own.filter(|i| faces[*i].not_allowed().is_none()) {
                                    if key.1.is_empty() || fe::key(&faces[i].label()).contains(&fe::key(&key.1)) {
                                        if let Some(l) = fe::Loaded::light(&faces[i], n.kind) {
                                            offered.push((i, format!("the font itself, {}", fe::fit(n, &faces[i], &l).words(n))));
                                        }
                                    }
                                }
                                for (i, f) in fe::suggest(n, faces, &key.1, 15) {
                                    if Some(i) != own {
                                        offered.push((i, f.words(n)));
                                    }
                                }
                                *offered_for = Some(key);
                            }
                            let cur = choices.get(&n.id).copied().flatten();
                            let text = |c: Option<usize>| -> String {
                                match c {
                                    None => "Don't embed it".into(),
                                    Some(i) => match offered.iter().find(|o| o.0 == i) {
                                        Some(o) => format!("{}: {}", faces[i].label(), o.1),
                                        None => faces[i].label(),
                                    },
                                }
                            };
                            let mut v = cur;
                            row(ui, narrow, |ui| {
                                caption(ui, "Embed with:");
                                let cb = fitted(egui::ComboBox::from_id_salt("eface"), 520.0, full, narrow).selected_text(text(cur)).show_ui(ui, |ui| {
                                    choose(ui, &mut v, None, "Don't embed it");
                                    if let Some(c) = cur.filter(|c| !offered.iter().any(|o| o.0 == *c)) {
                                        choose(ui, &mut v, Some(c), faces[c].label());
                                    }
                                    for (i, w) in offered.iter() {
                                        choose(ui, &mut v, Some(*i), format!("{}: {w}", faces[*i].label()));
                                    }
                                });
                                name_widget(ui, &cb.response, "Embed with");
                            });
                            if v != cur {
                                choices.insert(n.id, v);
                            }
                            if offered.is_empty() {
                                ui.label(if search.trim().is_empty() { "No installed font fits it." } else { "No installed font with that name fits it." });
                            } else {
                                ui.label(RichText::new("Fonts are listed best fit first: a font whose widths match keeps the text exactly where it is.").small());
                            }
                        }
                    }
                    let count = needs.iter().filter(|n| choices.get(&n.id).copied().flatten().is_some()).count();
                    ui.label(format!("{count} of {} {} will be embedded.", needs.len(), if needs.len() == 1 { "font" } else { "fonts" }));
                    if ok_cancel(ui, &mut keep) {
                        if let Some(d) = self.doc.as_mut() {
                            let msg = fe::embed(d, choices, faces);
                            self.changed(msg);
                            self.run_checks();
                        }
                    }
                }
                Dialog::Bookmarks { levels } => {
                    ui.label("Create bookmarks from the headings of these levels:");
                    egui::Grid::new("bm").num_columns(6).show(ui, |ui| {
                        for (i, l) in levels.iter_mut().enumerate() {
                            ui.checkbox(&mut l.on, format!("H{}", i + 1));
                            // the names say which level's they are, as the row does on screen
                            let name = |ui: &egui::Ui, r: egui::Response, what: &str| {
                                ui.ctx().accesskit_node_builder(r.id, |n| n.set_label(format!("H{}: {what}", i + 1)));
                            };
                            let r = ui.checkbox(&mut l.bold, "Bold");
                            name(ui, r, "Bold");
                            let r = ui.checkbox(&mut l.italic, "Italic");
                            name(ui, r, "Italic");
                            ui.label("Color:");
                            let r = ui.color_edit_button_rgb(&mut l.color);
                            name(ui, r, "Color");
                            let r = ui.checkbox(&mut l.open, "Open");
                            name(ui, r, "Open");
                            ui.end_row();
                        }
                    });
                    ui.label(RichText::new("Existing bookmarks are replaced. Unnumbered H headings count as level 1.").small());
                    if ok_cancel(ui, &mut keep) {
                        if let Some(d) = self.doc.as_mut() {
                            let msg = tools::create_bookmarks(d, levels);
                            self.changed(msg);
                        }
                    }
                }
                Dialog::Destinations { kinds } => {
                    ui.label("Create named destinations for:");
                    egui::Grid::new("dk").num_columns(2).show(ui, |ui| {
                        ui.checkbox(&mut kinds.headings, "Headings");
                        ui.checkbox(&mut kinds.captions, "Captions");
                        ui.end_row();
                        ui.checkbox(&mut kinds.links, "Links");
                        ui.checkbox(&mut kinds.lists, "Lists");
                        ui.end_row();
                        ui.checkbox(&mut kinds.notes, "Notes");
                        ui.checkbox(&mut kinds.pages, "Pages");
                        ui.end_row();
                        ui.checkbox(&mut kinds.references, "References");
                        ui.checkbox(&mut kinds.tables, "Tables");
                        ui.end_row();
                    });
                    if ok_cancel(ui, &mut keep) {
                        if let Some(d) = self.doc.as_mut() {
                            let msg = tools::create_destinations(d, *kinds);
                            self.right = RightTab::Destinations;
                            self.changed(msg);
                        }
                    }
                }
                Dialog::Confirm { text, action, .. } => {
                    ui.label(text.as_str());
                    ui.horizontal(|ui| {
                        if ui.button("Yes").clicked() {
                            keep = false;
                            let a = *action;
                            if let Some(d) = self.doc.as_mut() {
                                match a {
                                    ConfirmAction::RemoveStructure => {
                                        let m = tools::remove_logical_structure(d);
                                        self.changed(m);
                                    }
                                    ConfirmAction::TagText => {
                                        let m = d.one_step(crate::autotag::tag_text);
                                        self.changed(m);
                                    }
                                    ConfirmAction::DeleteLinks => {
                                        let m = tools::delete_unreferenced_link_annots(d);
                                        self.changed(m);
                                    }
                                    ConfirmAction::DeleteWithContent(id) => {
                                        d.delete(id, false);
                                        self.changed("Tag and its content deleted from the structure.");
                                    }
                                }
                            }
                        }
                        if ui.button("No").clicked() {
                            keep = false;
                        }
                    });
                }
                Dialog::NotSaved { then } => {
                    ui.label("Do you want to save changes you made to this document before closing?");
                    ui.horizontal(|ui| {
                        if ui.button("Save").clicked() {
                            keep = false;
                            let t = then.clone();
                            if self.save(false) {
                                self.do_after(t);
                            }
                        }
                        if ui.button("Don't Save").clicked() {
                            keep = false;
                            if let Some(d) = self.doc.as_mut() {
                                d.dirty = false;
                            }
                            let t = then.clone();
                            self.do_after(t);
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                }
                Dialog::Message { text, .. } => {
                    ui.label(text.as_str());
                    ui.horizontal(|ui| {
                        if ui.button("OK").clicked() {
                            keep = false;
                        }
                        if ui.button("Copy").clicked() {
                            ui.ctx().copy_text(text.clone());
                        }
                    });
                }
                Dialog::TagRegion { page, rect, s, artifact, place, items } => {
                    let sel = self.selected.last().copied();
                    let sel_name = sel.and_then(|i| self.doc.as_ref().and_then(|d| d.tree.nodes.get(&i)).map(|n| n.s.clone()));
                    match items {
                        None => ui.label("Tag the content inside the box you drew."),
                        Some(parts) => {
                            let text = self.doc.as_ref().map(|d| parts.iter().map(|(p, its)| crate::contentlist::items_text(d, *p, its)).collect::<Vec<_>>().join(" ")).unwrap_or_default();
                            let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
                            let short = if text.chars().count() > 80 { format!("{}…", text.chars().take(80).collect::<String>()) } else { text };
                            let what = if short.is_empty() { "Tag the chosen content.".to_string() } else { format!("Tag the chosen content: \u{201c}{short}\u{201d}") };
                            ui.label(what)
                        }
                    };
                    radio_group(ui, "Tag or artifact", artifact, &[
                        (false, "Tag it as a structure element".into(), true),
                        (true, "Mark it as an artifact (decoration, headers, footers)".into(), true),
                    ]);
                    if !*artifact {
                        type_picker(ui, s, self.doc.as_ref());
                        caption(ui, "Put the new tag:");
                        let inside = format!("inside the selected tag{}", sel_name.as_ref().map(|n| format!(" ({n})")).unwrap_or_default());
                        radio_group(ui, "Put the new tag", place, &[
                            (Place::ReadingOrder, "where it belongs in reading order".into(), true),
                            (Place::InsideSelected, inside, sel.is_some()),
                            (Place::AfterSelected, "after the selected tag".into(), sel.is_some()),
                            (Place::EndOfDocument, "at the end of the document".into(), true),
                        ]);
                        ui.label(RichText::new("Content that is already tagged moves into the new tag.").small());
                    }
                    if ok_cancel(ui, &mut keep) {
                        let (pg, r, st, art, its) = (*page, *rect, s.clone(), *artifact, items.clone());
                        // the items to tag: the chosen entries', else those the box touches
                        let first = its.as_ref().and_then(|v| v.first()).and_then(|(_, items)| items.iter().min().copied()).or_else(|| {
                            self.doc.as_ref().and_then(|d| d.content.get(pg)).and_then(|pc| pc.items.iter().position(|b| b.bbox[0] <= r[2] && b.bbox[2] >= r[0] && b.bbox[1] <= r[3] && b.bbox[3] >= r[1]))
                        });
                        let (target, pos) = match (*place, sel) {
                            (Place::ReadingOrder, _) => match (self.doc.as_ref(), first) {
                                // chosen in the Content list: in the order it shows
                                (Some(_), Some(f)) if its.is_some() => self.clist_place((pg, f)),
                                (Some(d), Some(f)) => crate::contentlist::reading_order_place(d, pg, f),
                                _ => (None, InsertPos::Inside),
                            },
                            (Place::InsideSelected, Some(t)) => (Some(t), InsertPos::Inside),
                            (Place::AfterSelected, Some(t)) => (Some(t), InsertPos::After),
                            _ => (None, InsertPos::Inside),
                        };
                        let shapes = self.clist.shapes;
                        if let Some(d) = self.doc.as_mut() {
                            let result = if st == "Table" && !art {
                                // a table: rows of cells from the chosen content (or the box)
                                let items: Vec<(usize, usize)> = match &its {
                                    Some(v) => v.iter().flat_map(|(p, is)| is.iter().map(move |i| (*p, *i))).collect(),
                                    None => d.content.get(pg).map(|pc| pc.items.iter().enumerate().filter(|(_, b)| b.bbox[0] <= r[2] && b.bbox[2] >= r[0] && b.bbox[1] <= r[3] && b.bbox[3] >= r[1]).map(|(i, _)| (pg, i)).collect()).unwrap_or_default(),
                                };
                                crate::contentlist::tag_items_as_table(d, &items, target, pos)
                            } else {
                                match &its {
                                    Some(v) => d.tag_parts(v, &st, art, target, pos),
                                    None => d.tag_region(pg, r, &st, art, target, pos),
                                }
                            };
                            match result {
                                Ok((id, _)) if its.is_some() => {
                                    let (lp, last) = its.as_ref().and_then(|v| v.last()).map(|(p, items)| (*p, items.iter().max().copied().unwrap_or(0))).unwrap_or((pg, 0));
                                    self.after_clist_tag(lp, last, id, shapes, if art { "Marked as an artifact.".to_string() } else { format!("Tagged as {st}.") });
                                    if let (Some(id), "Figure", false) = (id, st.as_str(), art) {
                                        next = Some(Dialog::AltText { id, text: String::new() });
                                    }
                                    if let (Some(table), "Table", false) = (id, st.as_str(), art) {
                                        next = Some(Dialog::Table { table });
                                    }
                                }
                                Ok((id, n)) => {
                                    if let Some(id) = id {
                                        self.selected = vec![id];
                                        if let Some(t) = target {
                                            self.expanded.insert(t);
                                        }
                                        self.scroll_tree_to = Some(id);
                                    }
                                    self.changed(if art { format!("{n} content objects marked as artifacts.") } else { format!("{n} content objects tagged as {st}.") });
                                    if let (Some(table), "Table", false) = (id, st.as_str(), art) {
                                        next = Some(Dialog::Table { table });
                                    }
                                }
                                Err(e) => next = Some(Dialog::Message { title: "Tag Selection".into(), text: if e == crate::model::NOTHING_TO_TAG { "Nothing here can be tagged.".into() } else { e } }),
                            }
                        }
                    }
                }
                Dialog::Field { key, name, required } => {
                    let entry = self.clist_entries(&[*key]).into_iter().next();
                    if let Some(f) = entry.as_ref().and_then(|e| e.field.as_ref()) {
                        ui.label(format!("{} on page {}{}.", f.kind.words(), f.page + 1, entry.as_ref().and_then(|e| e.label.clone()).map(|l| format!(", next to \u{201c}{l}\u{201d}")).unwrap_or_default()));
                    }
                    ui.label("The name is what screen readers say for the field: the question it asks, and any help, such as \u{201c}Date of birth (month, day, year)\u{201d}.");
                    let l = caption(ui, "Name");
                    ui.add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY)).labelled_by(l.id);
                    ui.checkbox(required, "Required: it must be filled in");
                    if ok_cancel(ui, &mut keep) {
                        let (k, n, r) = (*key, name.clone(), *required);
                        self.clist_set_field(k, &n, Some(r));
                    }
                }
                Dialog::Blanks { keys, name, check, fillable } => {
                    if keys.len() == 1 {
                        ui.label("This looks like a form field, but it isn't one: screen readers can't tell what goes here, and it can't be filled in on screen.");
                        let l = caption(ui, "Name");
                        ui.add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY)).labelled_by(l.id);
                        radio_group(ui, "Kind", check, &[(false, "A text field".into(), true), (true, "A check box".into(), true)]);
                    } else {
                        ui.label(format!("{} places look like form fields but aren't: lines to write on and boxes to tick. Each is named from the text beside it.", keys.len()));
                    }
                    radio_group(ui, "Make", fillable, &[
                        (true, "Fillable fields, to fill in on screen (best for most forms)".into(), true),
                        (false, "Fields of a printed form: tagged so screen readers can tell what they are, not fillable".into(), true),
                    ]);
                    if ok_cancel(ui, &mut keep) {
                        let (k, f) = (keys.clone(), *fillable);
                        let one = (k.len() == 1).then(|| (name.clone(), *check));
                        self.clist_make_fields(k, f, one);
                    }
                }
                Dialog::AltText { id, text } => {
                    ui.label("Describe the picture for someone who can't see it: what it shows and why it is there. Leave it empty to add it later in Properties.");
                    let l = caption(ui, "Alternative text");
                    ui.add(egui::TextEdit::multiline(text).desired_rows(3).desired_width(f32::INFINITY)).labelled_by(l.id);
                    if ok_cancel(ui, &mut keep) {
                        let (id, t) = (*id, text.trim().to_string());
                        if !t.is_empty() {
                            if let Some(d) = self.doc.as_mut() {
                                d.set_text(id, "Alt", Some(&t));
                                self.changed("Alternative text set.");
                            }
                        }
                    }
                }
                Dialog::WordPassword { path, password, wrong } => {
                    let name = file_name(path);
                    if *wrong {
                        ui.label("That password did not open the file. Check it and try again.");
                    }
                    ui.label(format!("{name} is protected with a password. TagCraft uses the password only to read the file: the PDF it makes has none."));
                    let l = caption(ui, "Password");
                    let field = ui.add(egui::TextEdit::singleline(password).password(true).desired_width(f32::INFINITY)).labelled_by(l.id);
                    // Enter in the field is OK, as it is wherever a password is asked for
                    let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ok_cancel(ui, &mut keep) || entered {
                        keep = false;
                        next = self.open_word(path.clone(), Some(password.clone()));
                    }
                }
                Dialog::About => {
                    ui.label(RichText::new("TagCraft").strong().size(18.0));
                    ui.label(format!("Version {}", env!("CARGO_PKG_VERSION")));
                    ui.label("A PDF accessibility editor: tag tree editing, PDF/UA and WCAG checks, and structure repair tools.");
                    ui.label("Open source under the Apache License 2.0 (File › License Information). No licence key or sign-in is needed.");
                    ui.hyperlink_to("Source code: github.com/BlindCraftTeam/tagcraft", "https://github.com/BlindCraftTeam/tagcraft");
                    if ui.button("Close").clicked() {
                        keep = false;
                    }
                }
            }
        });
        ctx.accesskit_node_builder(modal.response.id, |node| node.set_modal());
        if modal.is_top_modal && !modal.any_popup_open && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            keep = false;
            next = None;
        }
        if keep {
            if self.dialog.is_none() {
                self.dialog = Some(dlg);
            }
        } else if let Some(n) = next.take() {
            // another dialog follows: it is new, but focus goes back to the same control after it
            self.dialog = Some(n);
            self.dialog_open = false;
        }
        if self.dialog.is_none() {
            self.dialog_open = false;
            if let Some(back) = self.dialog_back.take() {
                // an entry of the Content list: the list scrolls to it too (it only builds the
                // rows in view, and the entry can be out of it after a big change, as a table)
                if self.clist.stop == Some(back) {
                    self.clist.focus = Some(back);
                }
                ctx.memory_mut(|m| m.request_focus(back));
                self.focus_back = Some((back, 2));
            }
        }
    }

    fn screenshot_tick(&mut self, ctx: &egui::Context) {
        let Some(path) = self.screenshot.clone() else { return };
        self.frames += 1;
        ctx.request_repaint();
        let wanted: u32 = std::env::var("TAGCRAFT_FRAMES").ok().and_then(|v| v.parse().ok()).unwrap_or(120);
        if self.frames >= wanted && !self.shot_requested {
            self.shot_requested = true;
            ctx.request_screenshot(move |img| {
                let [w, h] = img.size;
                let mut buf = Vec::with_capacity(w * h * 4);
                for p in &img.pixels {
                    buf.extend_from_slice(&p.to_srgba_unmultiplied());
                }
                if let Some(dir) = path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                let ok = image::save_buffer(&path, &buf, w as u32, h as u32, image::ColorType::Rgba8).is_ok();
                std::process::exit(if ok { 0 } else { 1 });
            });
        }
        if self.frames > wanted + 600 {
            std::process::exit(2);
        }
    }
}

enum TreeAction {
    Toggle(ObjectId),
    Select(ObjectId),
    ToggleSelect(ObjectId),
    Move(ObjectId, ObjectId, InsertPos),
    Delete(ObjectId, bool),
    Dialog(Dialog),
    ExpandAll(ObjectId),
    Collapse(ObjectId),
    /// open or close a "Marked Content" row
    ToggleMarked(ObjectId, usize),
}

enum SettingOp {
    Title(String),
    Lang(String),
    Pref(&'static str, bool),
    Catalog(&'static str, Option<Object>),
    PageMode(String, bool),
    FullScreen(bool),
    Defaults,
}

struct PageGeom {
    crop: [f64; 4],
    rot: i32,
}

impl PageGeom {
    fn dims(&self) -> (f64, f64) {
        (self.crop[2] - self.crop[0], self.crop[3] - self.crop[1])
    }
    fn to_screen(&self, rect: Rect, x: f64, y: f64) -> Pos2 {
        let (w, h) = self.dims();
        let (u, v) = (x - self.crop[0], self.crop[3] - y);
        let (rx, ry, rw, rh) = match self.rot {
            90 => (h - v, u, h, w),
            180 => (w - u, h - v, w, h),
            270 => (v, w - u, h, w),
            _ => (u, v, w, h),
        };
        Pos2::new(rect.min.x + (rx / rw) as f32 * rect.width(), rect.min.y + (ry / rh) as f32 * rect.height())
    }
    fn to_pdf(&self, rect: Rect, p: Pos2) -> (f64, f64) {
        let (w, h) = self.dims();
        let (rw, rh) = if self.rot == 90 || self.rot == 270 { (h, w) } else { (w, h) };
        let rx = ((p.x - rect.min.x) / rect.width()) as f64 * rw;
        let ry = ((p.y - rect.min.y) / rect.height()) as f64 * rh;
        let (u, v) = match self.rot {
            90 => (ry, h - rx),
            180 => (w - rx, h - ry),
            270 => (w - ry, rx),
            _ => (rx, ry),
        };
        (u + self.crop[0], self.crop[3] - v)
    }
    fn rect(&self, rect: Rect, b: [f64; 4]) -> Rect {
        Rect::from_two_pos(self.to_screen(rect, b[0], b[1]), self.to_screen(rect, b[2], b[3]))
    }
}

/// The icon for a tag type (TagCraft's own pairing of Phosphor symbols).
fn tag_glyph(role: &str) -> &'static str {
    use crate::icons as ic;
    match role {
        "Document" => ic::DOC,
        "Part" | "Art" | "Sect" | "Div" | "BlockQuote" | "NonStruct" | "Private" | "Index" => ic::FOLDER,
        "H1" => ic::H1,
        "H2" => ic::H2,
        "H3" => ic::H3,
        "H4" => ic::H4,
        "H5" => ic::H5,
        "H6" => ic::H6,
        "H" => ic::HEADING,
        "P" => ic::PARAGRAPH,
        "Figure" | "Formula" => ic::IMAGE,
        "L" => ic::LIST_BULLETS,
        "LI" => ic::LIST_DASHES,
        "Lbl" => ic::HASH,
        "LBody" => ic::INDENT,
        "Table" => ic::TABLE,
        "TR" | "THead" | "TBody" | "TFoot" => ic::ROWS,
        "TH" | "TD" => ic::CELL,
        "Link" | "Reference" => ic::LINK,
        "Annot" | "Note" => ic::NOTE,
        "TOC" | "TOCI" => ic::LIST_NUMBERS,
        "Caption" | "Form" => ic::TEXTBOX,
        "Quote" => ic::QUOTES,
        "Code" => ic::CODE,
        "Span" => ic::TEXT_T,
        _ => ic::TAG,
    }
}

/// Text ending in a full stop, unless it ends in one already (or in ? or !).
fn with_stop(t: &str) -> String {
    let t = t.trim_end();
    if t.ends_with(['.', '?', '!']) { t.to_string() } else { format!("{t}.") }
}

/// A label that is not a Tab stop of its own: a field's caption whose words are the field's name,
/// or the brand line the window title already says.
fn caption(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>) -> egui::Response {
    ui.add(egui::Label::new(text).sense(Sense::hover()))
}

/// A group of radio buttons, named for screen readers ("Read, radio group"): one Tab stop, on the
/// chosen one, where the arrow keys, Home and End choose another. Each choice is its value, its
/// words and whether it can be chosen.
fn radio_group<V: PartialEq + Clone>(ui: &mut egui::Ui, name: &str, cur: &mut V, choices: &[(V, String, bool)]) {
    let can: Vec<usize> = (0..choices.len()).filter(|i| choices[*i].2).collect();
    let on = can.iter().position(|i| choices[*i].0 == *cur).unwrap_or(0);
    let group = crate::keys::Roving::new(ui.unique_id().with(("radio-group", name)), can.len(), on);
    let mut to = None;
    let mut ids = vec![];
    ui.scope_builder(egui::UiBuilder::new().accessibility_role(egui::accesskit::Role::RadioGroup).accessibility_label(name), |ui| {
        for (i, (v, text, enabled)) in choices.iter().enumerate() {
            let at = can.iter().position(|c| *c == i);
            let sense = at.map_or(Sense::hover(), |k| group.sense(ui, k));
            let r = ui.add_enabled_ui(*enabled, |ui| radio(ui, *v == *cur, text, sense)).inner;
            ui.ctx().accesskit_node_builder(r.id, |node| {
                node.set_position_in_set(i);
                node.set_size_of_set(choices.len());
            });
            ids.push(r.id);
            if let Some(k) = at {
                if let Some(k) = group.item(ui, k, &r) {
                    to = Some(can[k]);
                }
                if r.clicked() {
                    to = Some(i);
                }
            }
        }
    });
    if let Some(i) = to {
        *cur = choices[i].0.clone();
        // the focus moves now: what a screen reader reads there must already be chosen
        for (k, id) in ids.into_iter().enumerate() {
            ui.ctx().accesskit_node_builder(id, |node| node.set_toggled((k == i).into()));
        }
    }
}

/// egui's radio button, with a choice of what it reacts to: egui's own is always a Tab stop.
fn radio(ui: &mut egui::Ui, checked: bool, text: &str, sense: Sense) -> egui::Response {
    let height = ui.spacing().interact_size.y.max(ui.spacing().icon_width);
    let icon = egui::IdSalt::new("radio-icon");
    let mut atoms = egui::Atoms::new(text);
    atoms.push_left(egui::Atom::custom(icon, Vec2::new(ui.spacing().icon_width, height)));
    let mut made = egui::WidgetAtom::new(atoms).sense(sense).min_size(Vec2::splat(height)).allocate(ui);
    let enabled = ui.is_enabled();
    made.response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, enabled, checked, text));
    let look = *ui.style().interact(&made.response);
    made.fallback_text_color = look.text_color();
    let shown = made.paint(ui);
    if let Some(rect) = shown.rect(icon) {
        let (small, big) = ui.spacing().icon_rectangles(rect);
        ui.painter().circle(big.center(), big.width() * 0.5 + look.expansion, look.bg_fill, look.bg_stroke);
        if checked {
            ui.painter().circle_filled(small.center(), small.width() / 3.0, look.fg_stroke.color);
        }
    }
    shown.response
}

/// A button that opens a menu: says so, and whether the menu is open.
fn menu_button_info(ui: &egui::Ui, r: &egui::Response, open: bool) {
    ui.ctx().accesskit_node_builder(r.id, |node| {
        node.set_has_popup(egui::accesskit::HasPopup::Menu);
        node.set_expanded(open);
    });
}

/// A Tab stop over text drawn at `rect`, read as `words` ("Role: Figure", "H1: Spring at the
/// Garden"): screen readers read a label's drawn text, so words that differ from it need a
/// node of their own. The text under it is drawn without one (`caption`, or `Sense::CLICK`).
fn readable_over(ui: &egui::Ui, rect: Rect, salt: impl std::hash::Hash + std::fmt::Debug, words: impl Into<String>) -> egui::Response {
    let r = ui.interact(rect, ui.scope_id().with(("readable", salt)), Sense::FOCUSABLE);
    let words = words.into();
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &words));
    if r.has_focus() {
        ui.painter().rect_stroke(rect.expand(2.0), CornerRadius::same(2), Stroke::new(1.5, pal().focus), StrokeKind::Outside);
    }
    r
}

/// Gives a control its name for screen readers, in place of the one egui gives it.
fn name_widget(ui: &egui::Ui, r: &egui::Response, name: impl Into<String>) {
    let name = name.into();
    ui.ctx().accesskit_node_builder(r.id, |node| {
        // AccessKit gives Orca no value for a drop-down, so on Linux its choice is also its
        // description ("Structure Type combo box, Figure"); Windows reads the value itself
        #[cfg(target_os = "linux")]
        if node.role() == egui::accesskit::Role::ComboBox {
            if let Some(v) = node.value().map(str::to_string) {
                node.set_description(v);
            }
        }
        node.set_label(name);
    });
}

/// The name of a space or a punctuation mark that stands alone, which a screen reader may leave out.
fn spoken_char(t: &str) -> Option<&'static str> {
    let mut chars = t.chars();
    let c = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    Some(match c {
        ' ' => "space",
        '\u{A0}' => "no-break space",
        '\u{AD}' => "soft hyphen",
        '\t' => "tab",
        '.' => "period",
        ',' => "comma",
        ':' => "colon",
        ';' => "semicolon",
        '!' => "exclamation mark",
        '?' => "question mark",
        '\'' => "apostrophe",
        '"' => "quotation mark",
        '\u{2018}' => "left single quotation mark",
        '\u{2019}' => "right single quotation mark",
        '\u{201C}' => "left quotation mark",
        '\u{201D}' => "right quotation mark",
        '-' => "hyphen",
        '\u{2013}' => "en dash",
        '\u{2014}' => "em dash",
        '\u{2026}' => "ellipsis",
        '\u{2022}' => "bullet",
        '(' => "left parenthesis",
        ')' => "right parenthesis",
        '[' => "left bracket",
        ']' => "right bracket",
        '/' => "slash",
        '\\' => "backslash",
        '_' => "underscore",
        '*' => "asterisk",
        _ => return None,
    })
}

pub(crate) fn dialog_heading(ui: &mut egui::Ui, title: &str) {
    let r = ui.label(RichText::new(title).strong().size(15.0));
    heading_info(ui, &r, title, 2);
    ui.add_space(4.0);
}

/// A tab's name and state for screen readers: a tab, selected or not (egui's `selected` alone
/// would make it "checked").
fn tab_info(ui: &egui::Ui, r: &egui::Response, name: &str, selected: bool) {
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, selected, name));
    ui.ctx().accesskit_node_builder(r.id, |node| {
        node.clear_toggled();
        node.set_selected(selected);
    });
}

/// Which strip each of a row of tabs goes in, when each strip holds `room`: a tab that doesn't fit
/// after the others starts the next strip.
fn strips(lengths: &[f32], gap: f32, room: f32) -> Vec<usize> {
    let (mut strip, mut used) = (0, 0.0);
    lengths.iter().map(|l| {
        if used > 0.0 && used + l > room {
            strip += 1;
            used = 0.0;
        }
        used += l + gap;
        strip
    }).collect()
}

/// A cell's Headers attribute as the Properties tab shows it: IDs, comma separated.
fn cell_headers(d: &PdfDoc, id: ObjectId) -> String {
    d.attr(id, "Table", b"Headers").map(|o| as_list(&d.doc, &o).iter().filter_map(text_of).collect::<Vec<_>>().join(", ")).unwrap_or_default()
}

/// A table's Summary attribute.
fn table_summary(d: &PdfDoc, id: ObjectId) -> String {
    d.attr(id, "Table", b"Summary").and_then(|o| text_of(&o)).unwrap_or_default()
}

fn tree_row_id(id: ObjectId) -> egui::Id {
    egui::Id::unique(("treerow", id.0, id.1))
}

fn row_depth(r: &Row) -> usize {
    match r {
        Row::Elem(_, d) | Row::Content(_, _, d) | Row::Marked(_, _, d) | Row::Item(_, _, _, d) => *d,
    }
}

/// Which row each row of a tree sits inside: the nearest row before it that is less deep.
fn tree_parents(depths: &[usize]) -> Vec<Option<usize>> {
    let mut stack: Vec<usize> = vec![];
    depths.iter().enumerate().map(|(i, d)| {
        while stack.last().is_some_and(|&p| depths[p] >= *d) {
            stack.pop();
        }
        let parent = stack.last().copied();
        stack.push(i);
        parent
    }).collect()
}

/// Each tree row's place among the rows that share its parent, and how many share it (counted
/// from 0), so screen readers can say "3 of 7" as they do in the system's own trees.
fn tree_positions(parents: &[Option<usize>]) -> Vec<(usize, usize)> {
    let mut count: HashMap<Option<usize>, usize> = HashMap::new();
    let pos: Vec<usize> = parents.iter().map(|p| {
        let c = count.entry(*p).or_default();
        *c += 1;
        *c - 1
    }).collect();
    parents.iter().zip(pos).map(|(p, i)| (i, count[p])).collect()
}

/// Gives a tree row its place among its siblings for screen readers (see `tree_positions`).
fn set_tree_position(ui: &egui::Ui, id: egui::Id, (pos, size): (usize, usize)) {
    ui.ctx().accesskit_node_builder(id, |node| {
        node.set_position_in_set(pos);
        node.set_size_of_set(size);
    });
}

/// Makes a tree row inside its parent row for screen readers. NVDA works out a tree item's
/// level from how many tree items it sits inside (it ignores the level property), while the
/// rows are drawn as a flat list; so each row is made in a Ui whose accessibility parent is the
/// row it belongs under.
pub(crate) fn tree_row_under<R>(ui: &mut egui::Ui, parent: Option<egui::Id>, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    match parent {
        Some(p) => ui.scope_builder(egui::UiBuilder::new().accessibility_parent(p), add).inner,
        None => add(ui),
    }
}

/// A scrolled tree draws only the rows in view, so the rows above that the first row in view
/// sits inside get a node with no size each (outermost first): the rows in view still have
/// their parents, and their levels. `count` is how many rows the tree has (none: nothing to
/// do), `parent_of` gives a row's parent row, `info` its id, depth and name.
pub(crate) fn tree_stand_ins(ui: &mut egui::Ui, first: usize, count: usize, parent_of: impl Fn(usize) -> Option<usize>, info: impl Fn(usize) -> (egui::Id, usize, String)) {
    if first >= count {
        return;
    }
    let mut chain = vec![];
    let mut cur = parent_of(first);
    while let Some(p) = cur {
        chain.push(p);
        cur = parent_of(p);
        if chain.len() > 400 {
            break;
        }
    }
    let at = Rect::from_min_size(ui.cursor().min, Vec2::ZERO);
    for p in chain.into_iter().rev() {
        let (id, depth, name) = info(p);
        let parent = parent_of(p).map(|q| info(q).0);
        tree_row_under(ui, parent, |ui| {
            let r = ui.interact(at, id, Sense::hover());
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TreeItem, true, &name));
            ui.ctx().accesskit_node_builder(id, |node| {
                node.set_level(depth);
                node.set_expanded(true);
            });
        });
    }
}

fn row_id(r: &Row) -> egui::Id {
    match r {
        Row::Elem(id, _) => tree_row_id(*id),
        Row::Content(p, i, _) => egui::Id::unique(("treecontent", p.0, p.1, *i)),
        Row::Marked(p, i, _) => egui::Id::unique(("treemarked", p.0, p.1, *i)),
        Row::Item(p, i, j, _) => egui::Id::unique(("treeitem", p.0, p.1, *i, *j)),
    }
}

fn drop_pos(rect: Rect, y: f32) -> InsertPos {
    let t = (y - rect.min.y) / rect.height();
    if t < 0.25 {
        InsertPos::Before
    } else if t > 0.75 {
        InsertPos::After
    } else {
        InsertPos::Inside
    }
}

pub(crate) fn step_zoom(cur: f32, dir: i32) -> f32 {
    if dir > 0 {
        ZOOM_STEPS.iter().copied().find(|z| *z > cur + 0.5).unwrap_or(*ZOOM_STEPS.last().unwrap())
    } else {
        ZOOM_STEPS.iter().rev().copied().find(|z| *z < cur - 0.5).unwrap_or(ZOOM_STEPS[0])
    }
}

fn group(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    // ribbon groups: the commands, the group's name centred under them, and a
    // thin divider before the next group
    // a named group for screen readers ("Tags & Roles, grouping"); the name under it isn't a
    // Tab stop of its own
    let narrow = ui.data(|d| d.get_temp::<bool>(narrow_key())).unwrap_or(false);
    ui.scope_builder(egui::UiBuilder::new().accessibility_role(egui::accesskit::Role::Group).accessibility_label(title), |ui| {
        ui.vertical(|ui| {
            let row = row(ui, narrow, add).response;
            ui.allocate_ui_with_layout(Vec2::new(row.rect.width(), 16.0), egui::Layout::top_down(egui::Align::Center), |ui| {
                caption(ui, RichText::new(title).size(11.0).color(pal().soft));
            });
        });
    });
    ui.add_space(4.0);
    ui.add(if narrow { egui::Separator::default().horizontal().spacing(4.0) } else { egui::Separator::default().vertical().spacing(4.0) });
    ui.add_space(4.0);
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(6.0);
    let r = ui.label(RichText::new(title).strong().color(pal().title));
    heading_info(ui, &r, title, 3);
    ui.separator();
}

/// Makes a label a heading of `level` (1 is the top) for screen readers, so they can move by
/// headings.
pub fn heading_info(ui: &egui::Ui, r: &egui::Response, text: &str, level: usize) {
    let text = text.to_string();
    ui.ctx().accesskit_node_builder(r.id, |node| {
        node.set_role(egui::accesskit::Role::Heading);
        // its words once: as its name, not also as its value (NVDA read both)
        node.clear_value();
        node.set_label(text);
        // AccessKit counts levels from 0
        node.set_level(level.saturating_sub(1));
    });
}

/// One choice in a drop-down list. Choosing it closes the list, with Enter or Space as with a
/// click (egui closes a list only on mouse clicks).
fn choose<V: PartialEq>(ui: &mut egui::Ui, cur: &mut V, v: V, text: impl Into<egui::WidgetText>) -> egui::Response {
    let r = option(ui, *cur == v, text, egui::accesskit::Role::ListBoxOption);
    if r.clicked() {
        *cur = v;
        chosen(ui);
    }
    r
}

/// One entry of a drop-down list (`ListBoxOption`) or of a menu of choices (`MenuItemRadio`). egui
/// makes these toggle buttons; screen readers get an option, and whether it is the chosen one.
/// Focus goes to the chosen one when the list opens.
fn option(ui: &mut egui::Ui, on: bool, text: impl Into<egui::WidgetText>, role: egui::accesskit::Role) -> egui::Response {
    // in a narrow window a long choice wraps inside the window (egui lets a list be as wide as
    // its longest choice)
    if ui.data(|d| d.get_temp::<bool>(narrow_key())).unwrap_or(false) {
        let room = ui.ctx().content_rect().width() - 40.0;
        ui.set_max_width(room.min(ui.max_rect().width().max(120.0)).max(120.0).min(room));
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
    }
    let r = ui.selectable_label(on, text);
    ui.ctx().accesskit_node_builder(r.id, |node| {
        node.set_role(role);
        if role == egui::accesskit::Role::ListBoxOption {
            node.clear_toggled();
            node.set_selected(on);
        }
    });
    if on {
        // drawn in the last frame too, or has the list just opened?
        let (seen, now) = (r.id.with("tagcraft-option"), ui.ctx().cumulative_frame_nr());
        let before = ui.ctx().data(|d| d.get_temp::<u64>(seen)).unwrap_or(0);
        if before + 1 < now {
            r.request_focus();
            r.scroll_to_me(Some(egui::Align::Center));
        }
        ui.ctx().data_mut(|d| d.insert_temp(seen, now));
    }
    r
}

/// Memory key: a choice closed a drop-down list this frame (focus goes back to its button).
const CHOSEN: &str = "tagcraft-chosen";

/// Closes the drop-down list a choice was made in, and sends focus back to its button.
fn chosen(ui: &mut egui::Ui) {
    ui.close();
    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique(CHOSEN), true));
    ui.ctx().request_repaint();
}

/// A file's name without its folder, as it is shown and said.
fn file_name(path: &std::path::Path) -> String {
    path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Said when making a PDF from a Word file ended without one and without a reason.
const WORD_FAILED: &str = "The Word file could not be made into a PDF.";

/// The file name endings the Open dialog shows: PDF's and Word's, in small and in capital letters.
fn open_endings() -> Vec<String> {
    std::iter::once("pdf").chain(crate::word::ENDINGS).flat_map(|e| [e.to_string(), e.to_uppercase()]).collect()
}

fn ok_cancel(ui: &mut egui::Ui, keep: &mut bool) -> bool {
    let mut ok = false;
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        if ui.button("OK").clicked() {
            ok = true;
            *keep = false;
        }
        if ui.button("Cancel").clicked() {
            *keep = false;
        }
    });
    ok
}

fn type_picker(ui: &mut egui::Ui, s: &mut String, d: Option<&PdfDoc>) {
    ui.horizontal(|ui| {
        caption(ui, "Structure type");
        let cb = egui::ComboBox::from_id_salt("typepick").selected_text(s.as_str()).width(150.0).show_ui(ui, |ui| {
            for t in STANDARD_TYPES {
                choose(ui, s, t.to_string(), *t);
            }
            if let Some(d) = d {
                for (a, _) in &d.tree.role_map {
                    choose(ui, s, a.clone(), a.as_str());
                }
            }
        });
        name_widget(ui, &cb.response, "Structure type");
        let t = ui.add(egui::TextEdit::singleline(s).desired_width(90.0));
        name_widget(ui, &t, "Or type a structure type");
    });
}

fn summary_color(s: Summary) -> (Color32, &'static str) {
    match s {
        Summary::Passed => (pal().pass, "✔"),
        Summary::Warnings => (pal().warn, "⚠"),
        _ => (pal().fail, "✖"),
    }
}

pub fn type_color(role: &str) -> Color32 {
    match role {
        "H" | "H1" | "H2" | "H3" | "H4" | "H5" | "H6" => Color32::from_rgb(0x6a, 0x3d, 0x9a),
        "P" | "Span" | "Quote" | "BlockQuote" | "Code" => Color32::from_rgb(0x2f, 0x5d, 0x8a),
        "L" | "LI" | "Lbl" | "LBody" => Color32::from_rgb(0x2e, 0x7d, 0x32),
        "Table" | "TR" | "TH" | "TD" | "THead" | "TBody" | "TFoot" => Color32::from_rgb(0xc5, 0x62, 0x00),
        "Figure" | "Formula" | "Caption" => Color32::from_rgb(0xad, 0x14, 0x57),
        "Link" | "Annot" | "Reference" | "Note" | "Form" => Color32::from_rgb(0x00, 0x79, 0x7a),
        "Document" | "Part" | "Art" | "Sect" | "Div" | "NonStruct" | "Private" => Color32::from_rgb(0x55, 0x5f, 0x6b),
        "TOC" | "TOCI" | "Index" | "BibEntry" => Color32::from_rgb(0x4e, 0x6e, 0x1e),
        _ => Color32::from_rgb(0x8d, 0x6e, 0x63),
    }
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        // a focused panel divider: the arrow keys make its panel larger or smaller (as a screen
        // reader's increase and decrease do)
        if let Some(&(id, grow, shrink)) = ctx.memory(|m| m.focused()).and_then(|f| self.dividers.iter().find(|d| d.0 == f)) {
            for e in raw_input.events.iter_mut() {
                if let egui::Event::Key { key, pressed: true, modifiers, .. } = e {
                    if modifiers.is_none() && (*key == grow || *key == shrink) {
                        let action = if *key == grow { egui::accesskit::Action::Increment } else { egui::accesskit::Action::Decrement };
                        *e = egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest { action, target_tree: egui::accesskit::TreeId::ROOT, target_node: id.accesskit_id(), data: None });
                    }
                }
            }
        }
        // a screen reader sets a divider in the percent it is given in; egui takes a fraction
        for e in raw_input.events.iter_mut() {
            if let egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest { action: egui::accesskit::Action::SetValue, target_node, data: Some(egui::accesskit::ActionData::NumericValue(v)), .. }) = e {
                if self.dividers.iter().any(|d| d.0.accesskit_id() == *target_node) {
                    *v /= 100.0;
                }
            }
        }
        crate::keys::filter_input(ctx, raw_input);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let menu_open = self.file_menu || self.help_menu || egui::Popup::is_any_open(&ctx);
        crate::keys::focus_clicked(&ctx, self.focus_outside_popup.filter(|_| menu_open));
        // Escape closes a menu or list and clears focus with it
        if menu_open && ctx.input(|i| i.key_pressed(egui::Key::Escape)) && ctx.memory(|m| m.focused()).is_none() {
            self.focus_back = self.focus_outside_popup.map(|f| (f, 2));
        }
        // a choice made in a drop-down list closed it: focus goes back to the list's button
        if ctx.data_mut(|d| d.remove_temp::<bool>(egui::Id::unique(CHOSEN))).unwrap_or(false) {
            if let Some(f) = self.focus_outside_popup {
                ctx.memory_mut(|m| m.request_focus(f));
            }
        } else if !menu_open {
            if let Some(f) = ctx.memory(|m| m.focused()) {
                self.focus_outside_popup = Some(f);
            }
        }
        if self.dialog.is_none() {
            if let Some(f) = ctx.memory(|m| m.focused()) {
                self.last_focus = Some(f);
            }
        }
        // focus back to the control that opened a closed dialog; asked again for two frames,
        // because egui still treats the closed dialog as modal in the next one
        if let Some((id, n)) = self.focus_back.take() {
            ctx.memory_mut(|m| m.request_focus(id));
            if n > 1 {
                self.focus_back = Some((id, n - 1));
            }
            ctx.request_repaint();
        }
        self.screenshot_tick(&ctx);
        // dropped files
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        if let Some(p) = dropped.into_iter().next().filter(|_| self.word_job.is_none()) {
            self.guarded(After::OpenPath(p));
        }
        // a file opened from the Finder; one that comes while a Word file is being read waits
        #[cfg(target_os = "macos")]
        if self.word_job.is_none() {
            if let Some(p) = crate::macopen::opened(&ctx) {
                self.guarded(After::OpenPath(p));
            }
        }
        // closing with unsaved changes
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close {
            if self.doc.as_ref().map(|d| d.dirty).unwrap_or(false) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.dialog = Some(Dialog::NotSaved { then: After::Quit });
            }
        }
        // macOS's own Quit (Cmd+Q, the menu, the Dock) with unsaved changes
        #[cfg(target_os = "macos")]
        if crate::macquit::asked(self.doc.as_ref().is_some_and(|d| d.dirty)) {
            self.guarded(After::Quit);
        }
        if self.allow_close {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        let title = match &self.doc {
            Some(d) => format!("{}{} – TagCraft", d.title_for_window(), if d.dirty { " *" } else { "" }),
            None => "TagCraft".into(),
        };
        let root_name = title.clone();
        // While a screen reader is listening (AccessKit is on), every piece of text is a Tab stop
        // (egui's screen reader option): a desktop program has no browse mode, so text that
        // can't take focus is never read while tabbing.
        let listening = ctx.accesskit_node_builder(egui::accesskit_root_id(), |node| node.set_label(root_name)).is_some();
        if ctx.options(|o| o.screen_reader) != listening {
            ctx.options_mut(|o| o.screen_reader = listening);
        }
        if title != self.last_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.last_title = title;
        }
        self.follow_look(&ctx);
        self.zoom_keys(&ctx);
        self.shortcuts(&ctx);
        // The Tab order follows the screen: the ribbon, the tag tree, the tabs on the right edge
        // and their panel, the page, then the Preview and the status bar. The status bar and the
        // Preview are placed first (panels go from the outside in) and filled last.
        self.fit_screen(&ctx);
        // the status line stays in sight under what scrolls
        let status_rect = reserve(ui, egui::Panel::bottom("status").exact_size(self.status_h + 6.0).frame(egui::Frame::NONE.fill(pal().ribbon).inner_margin(egui::Margin::symmetric(8, 3))));
        let view = ui.available_size();
        // narrower than the parts need side by side: they are stacked at the window's width, and
        // the window scrolls down only (no line of text has to be scrolled sideways to be read)
        let narrow = view.x < MIN_LAYOUT.x;
        let room = if narrow { view } else { view.max(MIN_LAYOUT) };
        self.unstacked = self.narrow && !narrow || !narrow && (room.x - self.layout.x).abs() > 0.5;
        self.narrow = narrow;
        ui.data_mut(|d| d.insert_temp(narrow_key(), narrow));
        self.layout = if narrow { Vec2::new(view.x, (self.stack_h + STACKED_PAGE).max(view.y)) } else { view.max(MIN_LAYOUT) };
        // always in a scrolling area, so the controls keep their identity (and focus) when the
        // text size changes
        let scroll = if narrow { egui::ScrollArea::vertical() } else { egui::ScrollArea::both() };
        scroll.id_salt("window").auto_shrink([false, false]).show(ui, |ui| {
            let all = Rect::from_min_size(ui.max_rect().min, self.layout);
            ui.scope_builder(egui::UiBuilder::new().max_rect(all), |ui| self.window(ui));
            if self.layout != view {
                crate::dialogs::follow_focus(ui, "tagcraft-window-focus", all);
            }
        });
        self.status_bar(ui, status_rect);
        self.ocr_poll(&ctx);
        self.word_poll(&ctx);
        self.dialogs(&ctx);
        self.manual.ui(&ctx);
        crate::keys::restore_after_escape(&ctx, false);
    }
}

impl App {
    /// Starts filling the screen when the window's first size doesn't fit on it: a small screen, or
    /// a large scale, where part of the window would be past the screen's edge.
    fn fit_screen(&mut self, ctx: &egui::Context) {
        if self.fitted || self.screenshot.is_some() {
            return;
        }
        // not before the window shows: Windows forgets it then
        if ctx.cumulative_pass_nr() < 3 {
            ctx.request_repaint();
            return;
        }
        if let Some(screen) = ctx.input(|i| i.viewport().monitor_size) {
            self.fitted = true;
            // in the points the first size was asked in, without the text size
            let screen = screen * ctx.zoom_factor();
            let [w, h] = crate::FIRST_SIZE;
            // the title bar and the taskbar take some of the height
            if screen.x < w || screen.y < h + 80.0 {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
            }
        }
    }

    /// Everything in the window except the status line, dialogs and the manual.
    fn window(&mut self, ui: &mut egui::Ui) {
        self.header(ui);
        self.ribbon(ui);
        let bottom_rect = if self.preview_open {
            // its divider is drawn with its content (egui's own would come first in the Tab order)
            reserve(ui, egui::Panel::bottom("bottom").resizable(false).exact_size(self.preview_h))
        } else {
            reserve(ui, egui::Panel::bottom("previewbar").resizable(false).exact_size(self.previewbar_h + 4.0).frame(egui::Frame::side_top_panel(ui.style()).inner_margin(egui::Margin::symmetric(8, 2))))
        };
        self.tree_panel(ui);
        self.right_tabs(ui);
        self.right_panel(ui);
        if self.narrow {
            let stack = self.layout.y - ui.available_rect_before_wrap().height();
            if (stack - self.stack_h).abs() > 0.5 {
                self.stack_h = stack;
                ui.ctx().request_repaint();
            }
        }
        self.page_view(ui);
        self.bottom_panel(ui, bottom_rect);
        self.name_dividers(ui);
    }
}

/// Things side by side: in one row, or, where the window's parts are stacked, in as many rows as
/// they need. (One kind of child either way, so what is in it keeps its identity.)
fn row<R>(ui: &mut egui::Ui, wrapped: bool, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<R> {
    if wrapped {
        ui.horizontal_wrapped(add)
    } else {
        ui.horizontal(add)
    }
}

/// Where a dialog's table scrolls: up and down; in a narrow window sideways too, inside the
/// dialog's `full` width (rows and columns keep their places, and the dialog stays in the window).
fn table_area(narrow: bool, full: f32) -> egui::ScrollArea {
    if narrow {
        egui::ScrollArea::both().max_width(full)
    } else {
        egui::ScrollArea::vertical()
    }
}

/// A drop-down list `want` wide; in a narrow window no wider than the `full` width its dialog
/// has, with the chosen words wrapped.
fn fitted(list: egui::ComboBox, want: f32, full: f32, narrow: bool) -> egui::ComboBox {
    if narrow {
        list.width(want.min(full - 8.0)).wrap()
    } else {
        list.width(want)
    }
}

/// Where a frame notes that the window's parts are stacked, for the ribbon's groups.
fn narrow_key() -> egui::Id {
    egui::Id::unique("tagcraft-narrow")
}

#[cfg(test)]
mod tests {
    use super::strips;

    #[test]
    fn tabs_that_do_not_fit_go_in_the_next_strip() {
        assert_eq!(strips(&[100.0, 100.0, 100.0], 4.0, 400.0), [0, 0, 0]);
        assert_eq!(strips(&[100.0, 100.0, 100.0], 4.0, 210.0), [0, 0, 1]);
        assert_eq!(strips(&[300.0, 100.0], 4.0, 210.0), [0, 1], "one too long has a strip to itself");
        assert_eq!(strips(&[], 4.0, 210.0), Vec::<usize>::new());
    }
}
