//! The Getting Started manual as a web page: docs/MANUAL.md turned into one HTML file with
//! every screenshot inside it, so it shows its pictures in any browser and can be copied or
//! moved on its own. Help > User Manual opens it in the default web browser.

use crate::tip::Tip;
use std::path::{Path, PathBuf};

const STYLE: &str = "body{font-family:system-ui,'Noto Sans','DejaVu Sans',sans-serif;line-height:1.55;color:#1d2330;background:#f4f6fa;margin:0}
main{max-width:1000px;margin:0 auto;padding:24px 32px 64px;background:#fff;box-shadow:0 0 12px rgba(0,0,0,.08)}
h1{color:#1f5fa8;border-bottom:3px solid #1f5fa8;padding-bottom:6px}
h2{color:#1f5fa8;margin-top:2.2em;border-bottom:1px solid #d5dce8;padding-bottom:4px}
h3{color:#33415c;margin-top:1.6em}
img{display:block;max-width:100%;height:auto;margin:14px 0 22px;border:1px solid #c7cfdc;border-radius:6px;box-shadow:0 2px 8px rgba(0,0,0,.12)}
table{border-collapse:collapse;margin:12px 0 18px;width:100%}
th,td{border:1px solid #d5dce8;padding:6px 10px;text-align:left;vertical-align:top}
th{background:#eaf0f8}
tr:nth-child(even) td{background:#f8fafd}
code{background:#eef1f6;padding:1px 5px;border-radius:4px;font-size:.92em;overflow-wrap:anywhere}
pre{background:#1d2330;color:#f0f3f8;padding:12px 16px;border-radius:6px;white-space:pre-wrap}
pre code{background:none;color:inherit;padding:0}
a{color:#1f5fa8}
hr{border:0;border-top:1px solid #d5dce8;margin:28px 0}
@media (max-width:600px){main{padding:12px 12px 40px}table{table-layout:fixed}th,td{padding:4px 6px;overflow-wrap:break-word;hyphens:auto}a{overflow-wrap:anywhere}}
:focus{outline:3px solid #1f5fa8;outline-offset:2px}
@media print{body{background:#fff}main{box-shadow:none}img{break-inside:avoid}}";

/// The manual's Markdown file: installed copy, the project's docs folder, or beside the program.
pub fn markdown_path() -> Option<PathBuf> {
    let mut c = vec![];
    // a build run from the project (target/debug or target/release) shows the project's own
    // manual, so an older installed copy can't hide changes
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if dir.join("../../Cargo.toml").is_file() {
                c.push(dir.join("../../docs/MANUAL.md"));
            }
        }
    }
    if let Some(h) = std::env::var_os("HOME") {
        c.push(PathBuf::from(h).join(".local/share/doc/tagcraft/MANUAL.md"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            // Windows install and portable zip: docs\ beside TagCraft.exe
            c.push(dir.join("docs/MANUAL.md"));
            // Flatpak (/app/bin → /app/share/tagcraft/docs) and system installs (/usr/bin)
            c.push(dir.join("../share/tagcraft/docs/MANUAL.md"));
            // where the first Flatpak (0.1.0) put it
            c.push(dir.join("../share/doc/tagcraft/MANUAL.md"));
            // macOS: TagCraft.app/Contents/MacOS → Contents/Resources/docs
            c.push(dir.join("../Resources/docs/MANUAL.md"));
        }
    }
    c.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("docs/MANUAL.md"));
    c.into_iter().find(|p| p.is_file()).map(|p| p.canonicalize().unwrap_or(p))
}

/// Turns Markdown into a complete HTML page; local pictures (paths relative to `base`) are
/// put inside the page. Returns the page and how many pictures were put in.
pub fn to_html(markdown: &str, base: &Path) -> (String, usize) {
    use pulldown_cmark::{Event, Options, Parser, Tag};
    let mut pictures = 0;
    let events: Vec<Event> = Parser::new_ext(markdown, Options::ENABLE_TABLES)
        .map(|ev| match ev {
            Event::Start(Tag::Image { link_type, dest_url, title, id }) => {
                let url = dest_url.to_string();
                let local = !url.contains("://") && !url.starts_with("data:");
                let dest_url = match local.then(|| std::fs::read(base.join(&url)).ok()).flatten() {
                    Some(bytes) => {
                        pictures += 1;
                        format!("data:image/png;base64,{}", base64(&bytes)).into()
                    }
                    None => dest_url,
                };
                Event::Start(Tag::Image { link_type, dest_url, title, id })
            }
            other => other,
        })
        .collect();
    // give headings the ids the contents links point to (GitHub style: "3. Workflow A – Check"
    // becomes "3-workflow-a--check")
    let mut events = events;
    let mut i = 0;
    while i < events.len() {
        if let Event::Start(Tag::Heading { .. }) = &events[i] {
            let mut text = String::new();
            for ev in &events[i + 1..] {
                match ev {
                    Event::Text(t) | Event::Code(t) => text.push_str(t),
                    Event::End(pulldown_cmark::TagEnd::Heading(_)) => break,
                    _ => {}
                }
            }
            if let Event::Start(Tag::Heading { id, .. }) = &mut events[i] {
                if id.is_none() {
                    *id = Some(slug(&text).into());
                }
            }
        }
        i += 1;
    }
    let mut body = String::new();
    pulldown_cmark::html::push_html(&mut body, events.into_iter());
    let title = markdown.lines().find_map(|l| l.strip_prefix("# ")).unwrap_or("TagCraft manual");
    let page = format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>{}</title>\n<style>\n{STYLE}\n</style>\n</head>\n<body>\n<main>\n{body}</main>\n</body>\n</html>\n",
        escape(title)
    );
    (page, pictures)
}

/// Writes the manual as one HTML file. Returns how many pictures it holds.
pub fn write_html(markdown: &Path, out: &Path) -> Result<usize, String> {
    let md = std::fs::read_to_string(markdown).map_err(|e| format!("Couldn't read {}: {e}", markdown.display()))?;
    let base = markdown.parent().unwrap_or(Path::new("."));
    let (html, n) = to_html(&md, base);
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("Couldn't make {}: {e}", dir.display()))?;
    }
    std::fs::write(out, html).map_err(|e| format!("Couldn't write {}: {e}", out.display()))?;
    Ok(n)
}

const MISSING: &str = "The manual wasn't found: the docs folder that comes with TagCraft is missing. Install TagCraft again to get it back.";

/// The manual as a web page, ready to open: the MANUAL.html beside MANUAL.md when it is at
/// least as new, otherwise freshly written to ~/.cache/tagcraft/MANUAL.html.
pub fn html_path() -> Result<PathBuf, String> {
    let md = markdown_path().ok_or(MISSING)?;
    let beside = md.with_file_name("MANUAL.html");
    let modified = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    if let (Some(h), Some(m)) = (modified(&beside), modified(&md)) {
        if h >= m {
            return Ok(beside);
        }
    }
    let cache = crate::platform::cache_home().join(crate::platform::DIR_NAME).join("MANUAL.html");
    write_html(&md, &cache)?;
    Ok(cache)
}

/// Opens the manual's web page with the desktop's own opener (xdg-open, which hands it to the
/// program chosen for web pages, Flatpak apps included). The opener's result arrives later on
/// the returned channel, so a failure can be shown instead of silently doing nothing.
pub fn open_external() -> (String, std::sync::mpsc::Receiver<String>) {
    let (tx, rx) = std::sync::mpsc::channel();
    let p = match html_path() {
        Ok(p) => p,
        Err(e) => {
            let _ = tx.send(e.clone());
            return (e, rx);
        }
    };
    let shown = p.display().to_string();
    std::thread::spawn(move || {
        let _ = tx.send(match crate::platform::open_with_desktop(&p) {
            Ok(()) => format!("The manual was handed to your program for web pages: {}", p.display()),
            Err(last) => format!("Couldn't open it in another program ({last}). The file is here: {}", p.display()),
        });
    });
    (format!("Opening {shown} …"), rx)
}

/// For the command line: open the web page and wait for the answer.
pub fn open() -> String {
    let (_, rx) = open_external();
    rx.recv().unwrap_or_else(|_| "Couldn't open the manual.".into())
}

// ---------------------------------------------------------------------------------------------
// The manual inside TagCraft: its own window with the text, tables and screenshots, so it
// shows whatever other programs are installed.

#[derive(Clone, Default)]
struct Span {
    text: String,
    bold: bool,
    code: bool,
    link: Option<String>,
}

enum Block {
    Heading { level: u8, text: String, anchor: String },
    Para { indent: usize, marker: Option<String>, spans: Vec<Span> },
    Image { indent: usize, src: String, alt: String },
    Table { head: Vec<Vec<Span>>, rows: Vec<Vec<Vec<Span>>> },
    Code(String),
    Rule,
}

pub struct Viewer {
    pub open: bool,
    blocks: Vec<Block>,
    base: PathBuf,
    source: Option<PathBuf>,
    error: Option<String>,
    textures: std::collections::HashMap<String, Option<egui::TextureHandle>>,
    sizes: std::collections::HashMap<String, Option<egui::Vec2>>,
    scroll_to: Option<String>,
    status: String,
    external: Option<std::sync::mpsc::Receiver<String>>,
    /// Just opened: focus goes into the window.
    arriving: bool,
    /// Whether focus is in the window, so its keys scroll it.
    pub inside: bool,
    /// The control focus goes back to when the window closes.
    pub back: Option<egui::Id>,
}

impl Default for Viewer {
    fn default() -> Self {
        Viewer { open: false, blocks: vec![], base: PathBuf::new(), source: None, error: None, textures: Default::default(), sizes: Default::default(), scroll_to: None, status: String::new(), external: None, arriving: false, inside: false, back: None }
    }
}

fn parse(md: &str) -> Vec<Block> {
    use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
    let mut out = vec![];
    let mut cur: Option<(usize, Option<String>, Vec<Span>)> = None;
    let mut lists: Vec<Option<u64>> = vec![];
    let (mut bold, mut link): (bool, Option<String>) = (false, None);
    let mut heading: Option<(u8, String)> = None;
    let mut image: Option<(String, String)> = None;
    let mut code: Option<String> = None;
    let mut table: Option<(Vec<Vec<Span>>, Vec<Vec<Vec<Span>>>, bool)> = None;
    let mut cell: Option<Vec<Span>> = None;
    fn flush(out: &mut Vec<Block>, cur: &mut Option<(usize, Option<String>, Vec<Span>)>) {
        if let Some((indent, marker, spans)) = cur.take() {
            if !spans.iter().all(|s| s.text.trim().is_empty()) || marker.is_some() {
                out.push(Block::Para { indent, marker, spans });
            }
        }
    }
    for ev in Parser::new_ext(md, Options::ENABLE_TABLES) {
        let text = |t: &str, bold: bool, codey: bool, link: &Option<String>| Span { text: t.to_string(), bold, code: codey, link: link.clone() };
        match ev {
            Event::Start(Tag::Heading { level, .. }) => {
                flush(&mut out, &mut cur);
                heading = Some((level as u8, String::new()));
            }
            Event::End(TagEnd::Heading(_)) => {
                if let Some((level, t)) = heading.take() {
                    out.push(Block::Heading { level, anchor: slug(&t), text: t });
                }
            }
            Event::Start(Tag::List(start)) => {
                flush(&mut out, &mut cur);
                lists.push(start);
            }
            Event::End(TagEnd::List(_)) => {
                flush(&mut out, &mut cur);
                lists.pop();
            }
            Event::Start(Tag::Item) => {
                flush(&mut out, &mut cur);
                let marker = match lists.last_mut() {
                    Some(Some(n)) => {
                        *n += 1;
                        format!("{}.", *n - 1)
                    }
                    _ => "•".to_string(),
                };
                cur = Some((lists.len(), Some(marker), vec![]));
            }
            Event::End(TagEnd::Item) => flush(&mut out, &mut cur),
            Event::Start(Tag::Paragraph) => {
                // the first paragraph of a list item keeps the item's number or bullet
                if !cur.as_ref().map(|c| c.2.is_empty()).unwrap_or(false) {
                    flush(&mut out, &mut cur);
                    cur = Some((lists.len(), None, vec![]));
                }
            }
            Event::End(TagEnd::Paragraph) => flush(&mut out, &mut cur),
            Event::Start(Tag::Strong) => bold = true,
            Event::End(TagEnd::Strong) => bold = false,
            Event::Start(Tag::Link { dest_url, .. }) => link = Some(dest_url.to_string()),
            Event::End(TagEnd::Link) => link = None,
            Event::Start(Tag::Image { dest_url, .. }) => {
                flush(&mut out, &mut cur);
                image = Some((dest_url.to_string(), String::new()));
            }
            Event::End(TagEnd::Image) => {
                if let Some((src, alt)) = image.take() {
                    out.push(Block::Image { indent: lists.len(), src, alt });
                }
            }
            Event::Start(Tag::CodeBlock(_)) => {
                flush(&mut out, &mut cur);
                code = Some(String::new());
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some(c) = code.take() {
                    out.push(Block::Code(c.trim_end().to_string()));
                }
            }
            Event::Start(Tag::Table(_)) => {
                flush(&mut out, &mut cur);
                table = Some((vec![], vec![], false));
            }
            Event::End(TagEnd::Table) => {
                if let Some((head, rows, _)) = table.take() {
                    out.push(Block::Table { head, rows });
                }
            }
            Event::Start(Tag::TableHead) => {
                if let Some(t) = table.as_mut() {
                    t.2 = true;
                }
            }
            Event::End(TagEnd::TableHead) => {
                if let Some(t) = table.as_mut() {
                    t.2 = false;
                }
            }
            Event::Start(Tag::TableRow) => {
                if let Some(t) = table.as_mut() {
                    t.1.push(vec![]);
                }
            }
            Event::Start(Tag::TableCell) => cell = Some(vec![]),
            Event::End(TagEnd::TableCell) => {
                if let (Some(c), Some(t)) = (cell.take(), table.as_mut()) {
                    if t.2 {
                        t.0.push(c);
                    } else if let Some(r) = t.1.last_mut() {
                        r.push(c);
                    }
                }
            }
            Event::Rule => {
                flush(&mut out, &mut cur);
                out.push(Block::Rule);
            }
            Event::Text(ref t) | Event::Code(ref t) => {
                let is_code = matches!(ev, Event::Code(_));
                if let Some(h) = heading.as_mut() {
                    h.1.push_str(t);
                } else if let Some(im) = image.as_mut() {
                    im.1.push_str(t);
                } else if let Some(c) = code.as_mut() {
                    c.push_str(t);
                } else if let Some(c) = cell.as_mut() {
                    c.push(text(t, bold, is_code, &link));
                } else {
                    cur.get_or_insert_with(|| (lists.len(), None, vec![])).2.push(text(t, bold, is_code, &link));
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some(c) = cell.as_mut() {
                    c.push(text(" ", bold, false, &link));
                } else if let Some(c) = cur.as_mut() {
                    c.2.push(text(" ", bold, false, &link));
                }
            }
            _ => {}
        }
    }
    flush(&mut out, &mut cur);
    out
}

impl Viewer {
    /// Opens the window, reading the manual again from disk.
    pub fn show_window(&mut self) {
        self.open = true;
        self.arriving = true;
        self.error = None;
        self.sizes.clear();
        match markdown_path() {
            Some(p) => match std::fs::read_to_string(&p) {
                Ok(md) => {
                    self.blocks = parse(&md);
                    self.base = p.parent().map(Path::to_path_buf).unwrap_or_default();
                    self.source = Some(p);
                }
                Err(e) => self.error = Some(format!("Couldn't read {}: {e}", p.display())),
            },
            None => self.error = Some(MISSING.into()),
        }
    }

    /// How large a picture is, read from the start of its file.
    fn picture_size(&mut self, src: &str) -> Option<egui::Vec2> {
        let path = self.base.join(src);
        *self.sizes.entry(src.to_string()).or_insert_with(|| image::image_dimensions(path).ok().map(|(w, h)| egui::vec2(w as f32, h as f32)))
    }

    /// A picture that is in view. Only those are read and kept: all of them together take long to
    /// read and 150 MB to hold.
    fn texture(&mut self, ctx: &egui::Context, src: &str) -> Option<egui::TextureHandle> {
        if !self.textures.contains_key(src) {
            let tex = std::fs::read(self.base.join(src)).ok().and_then(|b| image::load_from_memory(&b).ok()).map(|img| {
                let rgba = img.to_rgba8();
                let ci = egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw());
                ctx.load_texture(format!("manual:{src}"), ci, egui::TextureOptions::LINEAR)
            });
            self.textures.insert(src.to_string(), tex);
        }
        self.textures.get(src).cloned().flatten()
    }

    pub fn ui(&mut self, ctx: &egui::Context) {
        if !self.open {
            return;
        }
        if let Some(rx) = &self.external {
            if let Ok(msg) = rx.try_recv() {
                self.status = msg;
                self.external = None;
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(200));
            }
        }
        let mut open = self.open;
        let screen = ctx.content_rect();
        // with focus in the window, Escape closes it and the keys scroll it
        let pressed = |k: egui::Key| self.inside && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, k));
        let escape = pressed(egui::Key::Escape);
        let page = screen.height() - 200.0;
        let scroll: f32 = [(egui::Key::ArrowDown, 40.0), (egui::Key::ArrowUp, -40.0), (egui::Key::PageDown, page), (egui::Key::PageUp, -page), (egui::Key::Home, f32::MIN / 4.0), (egui::Key::End, f32::MAX / 4.0)].into_iter().filter(|(k, _)| pressed(*k)).map(|(_, y)| y).sum();
        let shown = egui::Window::new("User Manual")
            .open(&mut open)
            .default_size([screen.width().min(980.0) - 40.0, screen.height() - 80.0])
            .default_pos(screen.min + egui::vec2(20.0, 40.0))
            // never wider than TagCraft's window, so no line of it is past the window's edge
            .min_width(220.0f32.min(screen.width() - 24.0))
            .max_width(screen.width() - 24.0)
            .constrain_to(screen)
            .resizable(true)
            .collapsible(false)
            .vscroll(false)
            .show(ctx, |ui| {
                if let Some(focus) = ui.memory(|m| m.focused()).filter(|_| self.inside) {
                    crate::keys::claim_arrows(ui, focus);
                }
                ui.horizontal_wrapped(|ui| {
                    let contents = ui.button("Contents").tip("Back to the list of chapters");
                    if std::mem::take(&mut self.arriving) {
                        contents.request_focus();
                    }
                    if contents.clicked() {
                        self.scroll_to = Some("contents".into());
                    }
                    if ui.button("Open as web page").tip("Open the manual, with its screenshots, in your program for web pages").clicked() {
                        let (msg, rx) = open_external();
                        self.status = msg;
                        self.external = Some(rx);
                    }
                    if ui.button("Copy file location").clicked() {
                        if let Ok(p) = html_path() {
                            ui.ctx().copy_text(p.display().to_string());
                            self.status = format!("Copied: {}", p.display());
                        }
                    }
                    if !self.status.is_empty() {
                        ui.label(egui::RichText::new(&self.status).small());
                    }
                });
                ui.separator();
                if let Some(e) = &self.error {
                    ui.colored_label(crate::look::pal().fail, e);
                    return;
                }
                egui::ScrollArea::vertical().id_salt("manual-scroll").auto_shrink([false, false]).show(ui, |ui| {
                    ui.set_max_width(ui.available_width().min(940.0));
                    if scroll != 0.0 {
                        ui.scroll_with_delta_animation(egui::vec2(0.0, -scroll), egui::style::ScrollAnimation::none());
                    }
                    let blocks = std::mem::take(&mut self.blocks);
                    for b in &blocks {
                        self.block(ui, b);
                    }
                    self.blocks = blocks;
                    ui.add_space(30.0);
                    crate::dialogs::follow_focus(ui, "tagcraft-manual-focus", egui::Rect::EVERYTHING);
                });
            });
        self.inside = shown.is_some_and(|w| {
            // egui names it as a window. It is no dialog: the document can be used while it is open,
            // and NVDA would read a dialog's whole text, here the whole manual, when it opens
            ctx.memory(|m| m.focused()).and_then(|f| ctx.read_response(f)).is_some_and(|r| r.layer_id == w.response.layer_id)
        });
        // the window is still there in the frame in which focus leaves it: VoiceOver loses its place
        // when what it is on goes away first
        self.open = open && !escape;
        if !self.open {
            self.inside = false;
            if let Some(back) = self.back.take() {
                ctx.memory_mut(|m| m.request_focus(back));
            }
        }
    }

    /// Goes where a link points: to a heading of the manual, or to the web.
    fn follow(&mut self, ui: &egui::Ui, target: &str) {
        match target.strip_prefix('#') {
            Some(a) => self.scroll_to = Some(a.to_string()),
            None => ui.ctx().open_url(egui::OpenUrl::new_tab(target)),
        }
    }

    /// Words with links in them, each link a control of its own. `number` is the item's in a
    /// list: screen readers read it with the first words.
    fn flow(&mut self, ui: &mut egui::Ui, spans: &[Span], width: f32, number: &str) {
        let mut number = Some(number).filter(|n| !n.is_empty());
        let mut numbered = |r: egui::Response, words: String, link: bool| {
            if let Some(n) = number.take() {
                r.ctx.accesskit_node_builder(r.id, |node| {
                    let words = format!("{n} {words}");
                    if link { node.set_label(words) } else { node.set_value(words) }
                });
            }
            r
        };
        let text = |spans: &[Span]| spans.iter().map(|s| s.text.as_str()).collect::<String>();
        if spans.iter().all(|s| s.link.is_none()) {
            let r = ui.add(egui::Label::new(job(ui, spans, width)).wrap());
            numbered(r, text(spans), false);
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(width);
            ui.spacing_mut().item_spacing.x = 0.0;
            for run in spans.chunk_by(|a, b| a.link == b.link) {
                match &run[0].link {
                    Some(target) => {
                        let r = ui.link(text(run));
                        if numbered(r, text(run), true).clicked() {
                            self.follow(ui, target);
                        }
                    }
                    None => {
                        let r = ui.add(egui::Label::new(job(ui, run, f32::INFINITY)).wrap());
                        numbered(r, text(run), false);
                    }
                }
            }
        });
    }

    fn block(&mut self, ui: &mut egui::Ui, b: &Block) {
        let accent = crate::look::pal().title;
        match b {
            Block::Heading { level, text, anchor } => {
                ui.add_space(if *level <= 2 { 14.0 } else { 8.0 });
                let size = match level {
                    1 => 26.0,
                    2 => 20.0,
                    _ => 16.0,
                };
                // a Tab stop, so a link to it takes focus along
                let r = ui.add(egui::Label::new(egui::RichText::new(text).size(size).strong().color(accent)).sense(egui::Sense::focusable_noninteractive()));
                crate::app::heading_info(ui, &r, text, *level as usize);
                crate::app::focus_ring(ui, &r);
                if self.scroll_to.as_deref() == Some(anchor.as_str()) {
                    r.request_focus();
                    r.scroll_to_me(Some(egui::Align::TOP));
                    self.scroll_to = None;
                }
                if *level <= 2 {
                    ui.separator();
                }
                ui.add_space(2.0);
            }
            Block::Para { indent, marker, spans } => {
                ui.horizontal(|ui| {
                    ui.add_space(*indent as f32 * 18.0);
                    if let Some(m) = marker {
                        let r = ui.add_sized([20.0, 18.0], egui::Label::new(m).sense(egui::Sense::hover()));
                        // read with the text after it, not as a stop of its own
                        ui.ctx().accesskit_node_builder(r.id, |n| n.set_hidden());
                    }
                    let w = ui.available_width();
                    let number = marker.as_deref().filter(|m| *m != "•").unwrap_or("");
                    ui.vertical(|ui| self.flow(ui, spans, w, number));
                });
                ui.add_space(4.0);
            }
            Block::Image { indent, src, alt } => {
                let picture = self.picture_size(src);
                ui.horizontal(|ui| {
                    ui.add_space(*indent as f32 * 18.0);
                    match picture {
                        Some(s) => {
                            let w = (ui.available_width() - 8.0).min(s.x).max(50.0);
                            let size = egui::vec2(w, s.y * w / s.x);
                            // its description is text: a Tab stop when a screen reader is listening
                            let sense = if ui.options(|o| o.screen_reader) { egui::Sense::focusable_noninteractive() } else { egui::Sense::hover() };
                            let (rect, r) = ui.allocate_exact_size(size, sense);
                            r.widget_info(|| {
                                let mut info = egui::WidgetInfo::new(egui::Role::Image);
                                info.label = Some(alt.clone());
                                info
                            });
                            if !ui.is_rect_visible(rect) {
                                self.textures.remove(src);
                            } else if let Some(t) = self.texture(ui.ctx(), src) {
                                egui::Image::new(egui::load::SizedTexture::new(t.id(), size)).corner_radius(4.0).paint_at(ui, rect);
                            }
                            crate::app::focus_ring(ui, &r);
                            ui.painter().rect_stroke(r.rect, 4.0, egui::Stroke::new(1.0, crate::look::pal().hairline), egui::StrokeKind::Outside);
                        }
                        None => {
                            ui.label(egui::RichText::new(format!("[picture not found: {src} – {alt}]")).italics());
                        }
                    }
                });
                ui.add_space(10.0);
            }
            Block::Table { head, rows } => {
                let cols = head.len().max(1);
                let colw = ((ui.available_width() - 20.0) / cols as f32).max(80.0);
                egui::Frame::new().stroke(egui::Stroke::new(1.0, crate::look::pal().hairline)).inner_margin(6.0).show(ui, |ui| {
                    let words = |c: &[Span]| c.iter().map(|s| s.text.as_str()).collect::<String>();
                    let name = format!("Table: {}", head.iter().map(|c| words(c)).collect::<Vec<_>>().join(", "));
                    let node = crate::table::Table::area(ui, &name, |ui| {
                        egui::Grid::new(ui.next_auto_id()).striped(true).spacing([12.0, 6.0]).show(ui, |ui| {
                            let mut t = crate::table::Table::start(ui, cols);
                            let heads: Vec<String> = head.iter().map(|c| words(c)).collect();
                            t.header(ui, &heads.iter().map(String::as_str).collect::<Vec<_>>(), |ui, i| {
                                ui.set_max_width(colw);
                                let mut c = head[i].clone();
                                c.iter_mut().for_each(|s| s.bold = true);
                                ui.add(egui::Label::new(job(ui, &c, colw)).wrap());
                            });
                            for r in rows {
                                t.row(ui);
                                for c in r {
                                    t.words(ui, &words(c), |ui| {
                                        ui.set_max_width(colw);
                                        self.flow(ui, c, colw, "");
                                    });
                                }
                            }
                            t.end(ui);
                        });
                    });
                    crate::table::size(ui, node, rows.len() + 1, cols);
                });
                ui.add_space(8.0);
            }
            Block::Code(c) => {
                egui::Frame::new().fill(crate::look::pal().code_bg).stroke(egui::Stroke::new(1.0, crate::look::pal().hairline)).corner_radius(4.0).inner_margin(8.0).show(ui, |ui| {
                    ui.label(egui::RichText::new(c).monospace().color(crate::look::pal().code_ink));
                });
                ui.add_space(6.0);
            }
            Block::Rule => {
                ui.add_space(6.0);
                ui.separator();
                ui.add_space(6.0);
            }
        }
    }
}

fn job(ui: &egui::Ui, spans: &[Span], width: f32) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = width;
    let body = egui::TextStyle::Body.resolve(ui.style());
    let mono = egui::TextStyle::Monospace.resolve(ui.style());
    let normal = ui.visuals().text_color();
    let strong = ui.visuals().strong_text_color();
    for s in spans {
        let mut f = egui::TextFormat { font_id: if s.code { mono.clone() } else { body.clone() }, color: if s.bold { strong } else { normal }, ..Default::default() };
        if s.code {
            f.background = crate::look::pal().inline_code_bg;
        }
        if s.link.is_some() {
            f.color = crate::look::pal().link;
            f.underline = egui::Stroke::new(1.0, f.color);
        }
        job.append(&s.text, 0.0, f);
    }
    job
}

fn slug(s: &str) -> String {
    s.trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
            _ => None,
        })
        .collect()
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_matches_reference() {
        assert_eq!(super::base64(b""), "");
        assert_eq!(super::base64(b"f"), "Zg==");
        assert_eq!(super::base64(b"fo"), "Zm8=");
        assert_eq!(super::base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn viewer_reads_the_whole_manual() {
        let md = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("docs/MANUAL.md");
        let text = std::fs::read_to_string(&md).unwrap();
        let blocks = super::parse(&text);
        let images: Vec<&String> = blocks.iter().filter_map(|b| if let super::Block::Image { src, .. } = b { Some(src) } else { None }).collect();
        assert_eq!(images.len(), text.matches("](images/").count());
        for src in images {
            assert!(md.parent().unwrap().join(src).is_file(), "missing picture {src}");
        }
        let anchors: Vec<&String> = blocks.iter().filter_map(|b| if let super::Block::Heading { anchor, .. } = b { Some(anchor) } else { None }).collect();
        for link in text.split("](#").skip(1).map(|p| &p[..p.find(')').unwrap()]) {
            assert!(anchors.iter().any(|a| a.as_str() == link), "contents link #{link} has no heading");
        }
        assert!(blocks.iter().any(|b| matches!(b, super::Block::Table { .. })));
    }

    #[test]
    fn manual_has_all_pictures_inside() {
        let md = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("docs/MANUAL.md");
        let text = std::fs::read_to_string(&md).unwrap();
        let wanted = text.matches("](images/").count();
        let (html, n) = super::to_html(&text, md.parent().unwrap());
        assert!(wanted > 20, "the manual should have its screenshots");
        assert_eq!(n, wanted, "every screenshot must be found and put inside the page");
        assert_eq!(html.matches("<img src=\"data:image/png;base64,").count(), wanted);
        assert!(html.contains("<table>"));
        assert!(!html.contains("](images/"));
        // every contents link has a heading to jump to
        for part in html.split("href=\"#").skip(1) {
            let anchor = &part[..part.find('"').unwrap()];
            assert!(html.contains(&format!("id=\"{anchor}\"")), "no heading for #{anchor}");
        }
    }

    #[test]
    fn window_reads_only_the_pictures_in_view() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut v = super::Viewer::default();
        v.show_window();
        for _ in 0..3 {
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1360.0, 850.0))), ..Default::default() };
            ctx.run_ui(input, |ui| v.ui(ui.ctx())).textures_delta.clear();
        }
        assert!(v.sizes.len() > 20 && v.textures.len() < 4, "{} pictures, {} read", v.sizes.len(), v.textures.len());
        assert!(v.inside, "focus goes into the window when it opens");
    }
}
