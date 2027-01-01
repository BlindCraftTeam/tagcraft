use super::glyphs::{Authors, upright_east_asian};
use super::lines::{LineRender, lines};
use super::objects::{ShapeLook, cut_outline, effects_in, graphic_draws, moved, object_draws, path_segs, shape_draws, spun};
use super::options::{DisplayOptions, Hidden, MarkupOptions};
use super::paint::{Paint, Stroke};
use kurbo::Shape as _;
use wordcraft_doc::para::ShapeKind;
use super::{
    BezPath, Border, BorderStyle, ChangeBar, Document, Draw, HashMap, InlineObject, LineEnd, Page, Placed, Rect, Rgb, Spin, StoryRef, TextDirection,
    Underline,
};

/// Colour of moved text (both ends of a tracked move).
pub const MOVE_COLOR: Rgb = Rgb(0x1A, 0x7F, 0x37);

/// Colour for revisions by author index.
pub fn revision_color(i: u32) -> Rgb {
    const C: [Rgb; 6] =
        [Rgb(0xB0, 0x1E, 0x8F), Rgb(0x1E, 0x6E, 0xB0), Rgb(0x2E, 0x8B, 0x3E), Rgb(0xC0, 0x5A, 0x10), Rgb(0x70, 0x3C, 0xB0), Rgb(0x0E, 0x7C, 0x86)];
    C.get(i as usize % C.len()).copied().unwrap_or(C[0])
}

pub(super) fn stroke_of(u: Underline) -> Stroke {
    match u {
        Underline::Dotted => Stroke::Dotted,
        Underline::Dash | Underline::DotDash | Underline::DotDotDash => Stroke::Dashed,
        Underline::Double => Stroke::Double,
        Underline::Wave | Underline::DoubleWave => Stroke::Wave,
        _ => Stroke::Solid,
    }
}

/// Draw items for a page.
pub fn page_display(doc: &Document, page: &Page, opts: &DisplayOptions) -> Vec<Draw> {
    let mut out = Vec::new();
    let (ha, ba) = dimming(opts);
    let authors = Authors::new(doc);
    stories_display(doc, &[&page.header[..], &page.footer[..]], None, opts, &authors, ha, &mut out);
    stories_display(doc, &[&page.items[..]], None, opts, &authors, ba, &mut out);
    body_change_bars(doc, page, &page.items, opts, ba, &mut out);
    out
}

/// A page's draw items one placed item at a time, for a caller that draws and tags each item on
/// its own (the PDF export). What every item shares, the revision authors' colours and the cells
/// cut off at their edge, is worked out once for the page, not once for every item as calling
/// [`page_display`] with each would (#3866).
pub struct ItemDisplay<'a> {
    doc: &'a Document,
    page: &'a Page,
    authors: Authors<'a>,
    clips: Clips,
    /// The page's warped text boxes ([`warped_boxes`]) by story, with their lines on the page in
    /// order: their text is drawn bent, with their first line, as the page draws it, though their
    /// frame is another item. Found once for the page, so each item looks its box up.
    warps: HashMap<u32, WarpedBox<'a>>,
    /// The page's text boxes (see [`text_frames`]): a turned one's lines are drawn turned.
    turned: Vec<(u32, Rect, Spin)>,
}

impl<'a> ItemDisplay<'a> {
    pub fn new(doc: &'a Document, page: &'a Page) -> Self {
        let cells: Vec<Placed> =
            page.header.iter().chain(&page.footer).chain(&page.items).filter(|c| matches!(c, Placed::Cell { clip: true, .. })).cloned().collect();
        let mut warps: HashMap<u32, WarpedBox<'a>> = HashMap::new();
        for (id, rect, warp) in [&page.header, &page.footer, &page.items].into_iter().flat_map(|items| warped_boxes(doc, items)) {
            warps.entry(id).or_insert(WarpedBox { rect, warp, lines: Vec::new() });
        }
        if !warps.is_empty() {
            for it in page.header.iter().chain(&page.footer).chain(&page.items) {
                crate::work::steps(1);
                if let Placed::Lines { story: StoryRef::Part(id), .. } = it
                    && let Some(w) = warps.get_mut(id)
                {
                    w.lines.push(it);
                }
            }
        }
        let turned = [&page.items, &page.header, &page.footer].into_iter().flat_map(|items| text_frames(items)).collect();
        ItemDisplay { doc, page, authors: Authors::new(doc), clips: clipped_cells(&cells), warps, turned }
    }

    /// The draw items of `it` alone, as [`page_display`] gives them for a page holding just it
    /// (and, for a line in a clipped cell, the cell's clip).
    pub fn draws(&self, it: &Placed, opts: &DisplayOptions) -> Vec<Draw> {
        let mut out = Vec::new();
        let items = std::slice::from_ref(it);
        let (_, ba) = dimming(opts);
        if let Placed::Lines { story: StoryRef::Part(id), .. } = it
            && let Some(w) = self.warps.get(id)
        {
            // A warped text box's lines are drawn together, bent, with its first one.
            let page = self.page;
            let on_page = [&page.header, &page.footer, &page.items].into_iter().any(|v| v.as_ptr_range().contains(&std::ptr::from_ref(it)));
            if w.lines.first().is_some_and(|l| std::ptr::eq(*l, it)) {
                let text = WarpedText { doc: self.doc, lines: &w.lines, rect: w.rect, warp: &w.warp, opts, authors: &self.authors, alpha: ba };
                warped_text(text, &mut out);
            } else if !on_page {
                // Not one of the page's own items: drawn on its own, as before.
                stories_display(self.doc, &[items], Some(&self.clips), opts, &self.authors, ba, &mut out);
            }
            body_change_bars(self.doc, self.page, items, opts, ba, &mut out);
            return out;
        }
        stories_display(self.doc, &[items], Some(&self.clips), opts, &self.authors, ba, &mut out);
        // A line of a turned text box turns with it (as `stories_display` turns them on a page).
        if let Some((_, rect, spin)) = turned_frame(&self.turned, it).and_then(|k| self.turned.get(k)) {
            let mut turned = Vec::new();
            spun(*spin, *rect, std::mem::take(&mut out), &mut turned);
            out = turned;
        }
        body_change_bars(self.doc, self.page, items, opts, ba, &mut out);
        out
    }
}

/// A page's draw items as two layers, its headers and footers then its body, each at full
/// strength with the opacity to draw it at. A dimmed layer is faded as one picture, as Word dims
/// it: where its lines or fills overlap (a table's borders meeting) they don't darken each other.
pub fn page_layers(doc: &Document, page: &Page, opts: &DisplayOptions) -> [(f32, Vec<Draw>); 2] {
    let (ha, ba) = dimming(opts);
    let (mut hf, mut body) = (Vec::new(), Vec::new());
    let authors = Authors::new(doc);
    stories_display(doc, &[&page.header[..], &page.footer[..]], None, opts, &authors, 1.0, &mut hf);
    stories_display(doc, &[&page.items[..]], None, opts, &authors, 1.0, &mut body);
    body_change_bars(doc, page, &page.items, opts, 1.0, &mut body);
    [(ha, hf), (ba, body)]
}

/// The opacity of the headers/footers and of the body.
fn dimming(opts: &DisplayOptions) -> (f32, f32) {
    let a = |dim: bool| if dim { 0.45 } else { 1.0 };
    (a(opts.dim_header), a(opts.dim_body))
}

fn body_change_bars(doc: &Document, page: &Page, items: &[Placed], opts: &DisplayOptions, alpha: f32, out: &mut Vec<Draw>) {
    if opts.markup && (opts.revisions.insertions_deletions || opts.revisions.formatting) && opts.revisions.changed_lines != ChangeBar::None {
        change_bars(doc, page, items, &opts.revisions, alpha, out);
    }
}

/// Draw items for the placed items of `stories`, faded by `a`.
/// `shared` gives the page's clipped cells when the caller worked them out already.
fn stories_display(
    doc: &Document,
    stories: &[&[Placed]],
    shared: Option<&Clips>,
    opts: &DisplayOptions,
    authors: &Authors,
    a: f32,
    out: &mut Vec<Draw>,
) {
    let hidden = opts.hide_object.as_ref().map(|p| Hidden::new(doc, p));
    for items in stories {
        let warps = warped_boxes(doc, items);
        let frames = text_frames(items);
        let mut spun_frames: Vec<usize> = Vec::new();
        let own;
        let clips = match shared {
            Some(c) => c,
            None => {
                own = clipped_cells(items);
                &own
            }
        };
        let mut done: Vec<u32> = Vec::new();
        for it in items.iter() {
            // The object being dragged is drawn by its preview instead: leave it out here.
            if hidden.as_ref().is_some_and(|h| h.hides(it)) {
                continue;
            }
            // A line in a clipped cell is drawn in its clip; in a turned text box, with the box's
            // other lines (clipped there), so it is drawn once.
            if let Placed::Lines { story, path, .. } = it
                && let Some(rect) = cell_clip(clips, *story, &path.0)
                && turned_frame(&frames, it).is_none()
            {
                let mut inner = Vec::new();
                item(doc, it, opts, authors, a, &mut inner);
                out.push(Draw::Clip { rect, items: inner });
                continue;
            }
            match it {
                Placed::Lines { story: StoryRef::Part(id), .. } if warps.iter().any(|(w, ..)| w == id) => {
                    // A warped text box's lines are drawn together, bent, where its first one is.
                    if done.contains(id) {
                        continue;
                    }
                    done.push(*id);
                    if let Some((_, rect, warp)) = warps.iter().find(|(w, ..)| w == id) {
                        let lines: Vec<&Placed> =
                            items.iter().filter(|i| matches!(i, Placed::Lines { story: StoryRef::Part(s), .. } if s == id)).collect();
                        warped_text(WarpedText { doc, lines: &lines, rect: *rect, warp, opts, authors, alpha: a }, out);
                    }
                }
                _ => match turned_frame(&frames, it) {
                    // A turned text box's lines are drawn together, turned with it about its
                    // centre, where its first one is. Linked boxes show one story: each line goes
                    // with the box it was laid out in.
                    Some(k) => {
                        if spun_frames.contains(&k) {
                            continue;
                        }
                        spun_frames.push(k);
                        if let Some((_, rect, spin)) = frames.get(k) {
                            let mut inner = Vec::new();
                            for line in items.iter().filter(|i| turned_frame(&frames, i) == Some(k)) {
                                if let Placed::Lines { story, path, .. } = line
                                    && let Some(rect) = cell_clip(clips, *story, &path.0)
                                {
                                    let mut clipped = Vec::new();
                                    item(doc, line, opts, authors, a, &mut clipped);
                                    inner.push(Draw::Clip { rect, items: clipped });
                                } else {
                                    item(doc, line, opts, authors, a, &mut inner);
                                }
                            }
                            super::objects::spun(*spin, *rect, inner, out);
                        }
                    }
                    None => item(doc, it, opts, authors, a, out),
                },
            }
        }
    }
}

/// The text boxes among `items`: the story each shows, its frame (unturned) and how its text
/// turns with it (not at all for most). As in Word, the text turns with the box but isn't
/// mirrored: a box flipped across turns its text upside down, one flipped side to side leaves it
/// readable. Linked boxes all show the first box's story, so a story can have several frames.
fn text_frames(items: &[Placed]) -> Vec<(u32, Rect, Spin)> {
    items
        .iter()
        .filter_map(|it| {
            let Placed::Object { rect, spin, text_box: Some(id), .. } = it else { return None };
            Some((*id, *rect, Spin::new(upright(spin), false, false)))
        })
        .collect()
}

/// How many degrees text turns with a box turned by `spin`: it isn't mirrored.
fn upright(spin: &Spin) -> f32 {
    spin.deg + if spin.flip_v { 180.0 } else { 0.0 }
}

/// Which of `frames` the text box line `it` was laid out in, if that frame is turned: of the
/// frames showing its story, the one it is in (or nearest, for a line on an edge).
fn turned_frame(frames: &[(u32, Rect, Spin)], it: &Placed) -> Option<usize> {
    let Placed::Lines { story: StoryRef::Part(id), x, y, .. } = it else { return None };
    let away = |r: &Rect| {
        let dx = (r.x - x).max(x - r.right()).max(0.0);
        let dy = (r.y - y).max(y - r.bottom()).max(0.0);
        dx * dx + dy * dy
    };
    let (k, _) = frames.iter().enumerate().filter(|(_, (s, ..))| s == id).min_by(|(_, (_, a, _)), (_, (_, b, _))| away(a).total_cmp(&away(b)))?;
    frames.get(k).is_some_and(|(.., spin)| !spin.is_identity()).then_some(k)
}

/// One object drawn alone, as its page draws it: the picture, shape or group `o` in `rect` (its
/// unturned frame) and the text of the text box story `text_box` on `page`. A dragged object's
/// preview, which mustn't show what was behind it (#1010).
pub fn object_display(doc: &Document, page: &Page, o: &InlineObject, rect: Rect, text_box: Option<u32>, opts: &DisplayOptions) -> Vec<Draw> {
    let mut out = Vec::new();
    object_draws(doc, o, rect, Spin::default(), 1.0, opts, None, &mut out);
    let Some(id) = text_box else { return out };
    let authors = Authors::new(doc);
    for items in [&page.items, &page.header, &page.footer] {
        let lines: Vec<&Placed> = items.iter().filter(|i| matches!(i, Placed::Lines { story: StoryRef::Part(s), .. } if *s == id)).collect();
        match warped_boxes(doc, items).into_iter().find(|(w, ..)| *w == id) {
            Some((_, rect, warp)) if !lines.is_empty() => {
                warped_text(WarpedText { doc, lines: &lines, rect, warp: &warp, opts, authors: &authors, alpha: 1.0 }, &mut out)
            }
            _ => lines.into_iter().for_each(|it| item(doc, it, opts, &authors, 1.0, &mut out)),
        }
    }
    out
}

/// The cells among `items` whose content is cut off at their edge (see [`Placed::Cell`]'s
/// `clip`), by story and the path of their content (table, row, cell): their area, and the
/// order they come in (the first of two that hold a line clips it).
type Clips = HashMap<StoryRef, HashMap<Vec<u32>, (usize, Rect)>>;

fn clipped_cells(items: &[Placed]) -> Clips {
    let mut clips = Clips::new();
    let cells = items.iter().filter_map(|it| match it {
        Placed::Cell { rect, table, row, cell, story, clip: true, .. } => {
            let mut prefix = table.0.clone();
            prefix.extend([u32::try_from(*row).ok()?, u32::try_from(*cell).ok()?]);
            Some((*story, prefix, *rect))
        }
        _ => None,
    });
    for (i, (story, prefix, rect)) in cells.enumerate() {
        crate::work::steps(1);
        clips.entry(story).or_default().entry(prefix).or_insert((i, rect));
    }
    clips
}

/// The area to clip a line at `path` of `story` to: its cell's, when that cell is clipped. Only
/// the cells holding the line are looked up, not every clipped cell on the page.
fn cell_clip(clips: &Clips, story: StoryRef, path: &[u32]) -> Option<Rect> {
    let cells = clips.get(&story)?;
    (0..=path.len())
        .filter_map(|n| {
            crate::work::steps(1);
            cells.get(path.get(..n)?)
        })
        .min_by_key(|(i, _)| *i)
        .map(|(_, r)| *r)
}

/// A warped text box of a page ([`ItemDisplay`]): its frame, its warp and its lines on the page.
struct WarpedBox<'a> {
    rect: Rect,
    warp: wordcraft_doc::wordart::TextWarp,
    lines: Vec<&'a Placed>,
}

/// The text boxes among `items` whose text is warped (Text Effects › Transform, drawn bent): their
/// story, frame and warp. The paragraphs holding the items' objects are walked once each, up to
/// the last object asked for.
fn warped_boxes(doc: &Document, items: &[Placed]) -> Vec<(u32, Rect, wordcraft_doc::wordart::TextWarp)> {
    let warp = |extra: &wordcraft_doc::connector::ShapeExtra| extra.warp.clone().filter(|w| w.preset != "textNoShape");
    // The objects the items draw, each paragraph's text walked once up to the last offset asked
    // for: a page may show a few boxes from a much longer paragraph, and several placements may
    // share an offset or a text-box story. Text boxes are asked for, and groups: a group's text
    // boxes (WordArt in a Word 2007 locked canvas, #5060) are warped too.
    let mut needed: HashMap<_, HashMap<_, Option<&InlineObject>>> = HashMap::new();
    for it in items {
        if let Placed::Object { story, path, off, .. } = it {
            needed.entry((*story, path)).or_default().insert(*off, None);
        }
    }
    for ((story, path), offsets) in &mut needed {
        let Some(p) = doc.para(*story, path) else { continue };
        offsets.retain(|off, _| p.text.get(*off..).is_some_and(|tail| tail.starts_with(wordcraft_doc::para::OBJ)));
        let Some(last) = offsets.keys().max().copied() else { continue };
        // Stop at the last requested byte offset, including when it precedes a long run of
        // ordinary text. Pair markers and objects exactly as Paragraph::objects_with_offsets.
        let markers = p.text.char_indices().take_while(|(off, _)| *off <= last).filter(|(_, c)| *c == wordcraft_doc::para::OBJ);
        for ((off, _), object) in markers.zip(&p.objects) {
            if let Some(slot) = offsets.get_mut(&off)
                && matches!(object, InlineObject::Shape { .. } | InlineObject::Group { .. })
            {
                *slot = Some(object);
            }
        }
    }
    let mut out = Vec::new();
    for it in items {
        let Placed::Object { rect, spin, story, path, off, text_box, .. } = it else { continue };
        let Some(o) = needed.get(&(*story, path)).and_then(|m| m.get(off)).copied().flatten() else { continue };
        match o {
            // TagCraft: the letters turn with their box.
            InlineObject::Shape { extra, .. } => out.extend(text_box.zip(warp(extra)).map(|(id, w)| (id, *rect, crate::wordart::turned(w, upright(spin))))),
            // A group's text boxes, each where the group's turn carries it, as their text is laid out.
            InlineObject::Group { .. } => {
                let centre = wordcraft_geom::Point::new(rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
                for ([x, y, w, h], c) in o.group_rects(rect.x, rect.y, rect.w, rect.h) {
                    if let InlineObject::Shape { story: Some(id), extra, float, .. } = c
                        && !float.hidden
                        && let Some(wp) = warp(extra)
                    {
                        let turn = upright(spin) + upright(&float.spin());
                        out.push((*id, crate::floats::carried(Rect::new(x, y, w, h), *spin, centre), crate::wordart::turned(wp, turn)));
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// The text of a warped text box at `rect`: its letters as outlines bent by `warp`, and TagCraft: with
/// them their underlines, strikes, marks and backgrounds (upstream left those out). A box whose
/// lines have nothing to bend is drawn as it is.
struct WarpedText<'doc, 'opts, 'lines, 'placed, 'authors, 'author_doc> {
    doc: &'doc Document,
    lines: &'lines [&'placed Placed],
    rect: Rect,
    warp: &'lines wordcraft_doc::wordart::TextWarp,
    opts: &'opts DisplayOptions,
    authors: &'authors Authors<'author_doc>,
    alpha: f32,
}

/// TagCraft: one thing drawn on a line of bent text, and how it bends.
enum Bent {
    /// Letters, each with its middle.
    Letters { each: Vec<(f64, BezPath)>, fx: Box<wordcraft_doc::wordart::TextEffects>, color: Rgb, alpha: f32, bold: f32 },
    /// A background, a line or a mark: `ink` when it is part of what fills the frame, `pivot` when it belongs to one letter.
    Area { path: BezPath, color: Rgb, alpha: f32, ink: bool, pivot: Option<f64> },
    /// One letter in colours of its own, which has no outline: moved and turned whole.
    Whole { pivot: f64, base: f64, size: f32, glyph: Draw },
    /// Anything else stays where it is.
    Still(Draw),
}

/// What the draws `raw` of one line are, and where its letters start and end.
fn bent_parts(raw: Vec<Draw>) -> (Vec<Bent>, Option<(f64, f64)>) {
    use crate::wordart::{embolden, glyph_path, line_path};
    let mut parts = Vec::new();
    let mut extent: Option<(f64, f64)> = None;
    let mut art = None;
    for d in raw {
        match d {
            // The letters it draws come with the glyphs after it.
            Draw::Art { fx, color, alpha, bold, .. } => art = Some((fx, color, alpha, bold)),
            Draw::Glyphs { ref face, size, ref glyphs, color, alpha, synth_bold, synth_italic, ref text, ref ranges, x_scale, .. } => {
                let (fx, color, alpha, bold) = art.take().unwrap_or_else(|| {
                    let mut fx = Box::default();
                    let bold = if synth_bold { embolden(&mut fx, color, size) } else { 0.0 };
                    (fx, color, alpha, bold)
                });
                let scale = f64::from(size) / face.upem.max(1.0) * f64::from(x_scale);
                let mut each = Vec::new();
                let mut whole = Vec::new();
                let mut k = 0;
                while let Some(range) = glyphs.get(k).map(|_| ranges.get(k).cloned().unwrap_or_default()) {
                    // The glyphs of one letter and its accents bend as one.
                    let mut end = k + 1;
                    while end < glyphs.len() && !range.is_empty() && ranges.get(end) == Some(&range) {
                        end += 1;
                    }
                    let own = glyphs.get(k..end).unwrap_or_default();
                    k = end;
                    let from = own.iter().map(|g| f64::from(g.1)).fold(f64::INFINITY, f64::min);
                    let to = own.iter().map(|g| f64::from(g.1) + face.advance(g.0) * scale).fold(from, f64::max);
                    let letter = text.get(range.clone()).unwrap_or("");
                    if !letter.is_empty() && letter.trim().is_empty() {
                        continue;
                    }
                    extent = Some(extent.map_or((from, to), |(a, b)| (a.min(from), b.max(to))));
                    let pivot = (from + to) / 2.0;
                    let path = glyph_path(face, size, own, synth_italic, x_scale);
                    if path.elements().is_empty() && face.has_color_glyphs() {
                        let mut glyph = d.clone();
                        if let Draw::Glyphs { glyphs, text, ranges, .. } = &mut glyph {
                            *glyphs = own.to_vec();
                            *text = letter.to_owned();
                            *ranges = vec![0..text.len(); own.len()];
                        }
                        whole.push(Bent::Whole { pivot, base: own.first().map_or(0.0, |g| f64::from(g.2)), size, glyph });
                    } else {
                        each.push((pivot, path));
                    }
                }
                if alpha > 0.0 {
                    parts.push(Bent::Letters { each, fx, color, alpha, bold });
                }
                // The text itself, for whoever reads or copies it, unless a letter that is seen has it.
                let hidden = |mut g: Draw| {
                    if let Draw::Glyphs { alpha, .. } = &mut g {
                        *alpha = 0.0;
                    }
                    Bent::Still(g)
                };
                if whole.is_empty() {
                    parts.push(hidden(d));
                } else {
                    // Letters with colours among others: each piece of the text with its own.
                    parts.extend(whole);
                    if let Draw::Glyphs { glyphs, ranges, text, .. } = &d {
                        for ((g, r), i) in glyphs.iter().zip(ranges).zip(0..) {
                            let (path, first) = (glyph_path(face, size, &[*g], synth_italic, x_scale), i == 0 || ranges.get(i - 1) != Some(r));
                            if path.elements().is_empty() && !text.get(r.clone()).unwrap_or("").trim().is_empty() || !first {
                                continue;
                            }
                            let mut piece = d.clone();
                            if let Draw::Glyphs { glyphs, ranges, text: own, .. } = &mut piece {
                                *glyphs = vec![*g];
                                *own = text.get(r.clone()).unwrap_or("").to_owned();
                                *ranges = vec![0..own.len()];
                            }
                            parts.push(hidden(piece));
                        }
                    }
                }
            }
            Draw::Line { x0, y0, x1, y1, width, color, stroke, alpha, .. } => {
                parts.push(Bent::Area { path: line_path((x0, y0, x1, y1), width, stroke), color, alpha, ink: true, pivot: None });
            }
            Draw::Fill { rect, color, alpha, .. } => {
                let r = kurbo::Rect::new(f64::from(rect.x), f64::from(rect.y), f64::from(rect.right()), f64::from(rect.bottom()));
                parts.push(Bent::Area { path: r.to_path(0.1), color, alpha, ink: false, pivot: None });
            }
            // An emphasis mark.
            Draw::Shape { rect, kind: ShapeKind::Ellipse, fill, stroke, stroke_width, .. } => {
                let (rx, ry) = (f64::from(rect.w) / 2.0, f64::from(rect.h) / 2.0);
                let middle = kurbo::Point::new(f64::from(rect.x) + rx, f64::from(rect.y) + ry);
                let ring = kurbo::Ellipse::new(middle, (rx, ry), 0.0).to_path(0.01);
                let mut area = |path, color, alpha| parts.push(Bent::Area { path, color, alpha, ink: true, pivot: Some(middle.x) });
                if let Some(Paint::Solid(color, alpha)) = fill {
                    area(ring.clone(), color, alpha);
                }
                if let Some(color) = stroke {
                    let line = kurbo::Stroke::new(f64::from(stroke_width));
                    area(kurbo::stroke(ring, &line, &kurbo::StrokeOpts::default(), 0.01), color, 1.0);
                }
            }
            d => parts.push(Bent::Still(d)),
        }
    }
    (parts, extent)
}

fn warped_text(input: WarpedText<'_, '_, '_, '_, '_, '_>, out: &mut Vec<Draw>) {
    let WarpedText { doc, lines: placed, rect, warp, opts, authors, alpha } = input;
    let first = placed.iter().find_map(|it| if let Placed::Lines { turn, .. } = it { Some(*turn) } else { None });
    let Some(turn) = first else { return };
    // Text that runs up or down is bent as it reads, then turned: its frame and that frame's corner
    // on the page.
    let (frame, corner) = match turn {
        TextDirection::Horizontal => (rect, (0.0, 0.0)),
        TextDirection::Down => (Rect::new(0.0, 0.0, rect.h, rect.w), (rect.right(), rect.y)),
        TextDirection::Up => (Rect::new(0.0, 0.0, rect.h, rect.w), (rect.x, rect.bottom())),
    };
    // Between where and where the lines lie: a line's place there is its place along a curve.
    let mut room: Option<(f32, f32)> = None;
    let mut parts = Vec::new();
    let mut bend_lines = Vec::new();
    for it in placed {
        let Placed::Lines { story, path, para: pl, l0, l1, x, y, .. } = it else { continue };
        let (x, y) = match turn {
            TextDirection::Horizontal => (*x, *y),
            TextDirection::Down => (y - corner.1, corner.0 - x),
            TextDirection::Up => (corner.1 - y, x - corner.0),
        };
        let Some(top) = pl.lines.get(*l0).map(|l| l.top) else { continue };
        for li in *l0..*l1 {
            let Some(line) = pl.lines.get(li) else { break };
            let mut raw = Vec::new();
            let origin = (x, y + line.top - top);
            room = Some(room.map_or((x + line.left, x + line.right), |(a, b)| (a.min(x + line.left), b.max(x + line.right))));
            lines(LineRender { doc, story: *story, path, pl, range: li..li + 1, origin, opts, authors, alpha, down: false }, &mut raw);
            let (own, extent) = bent_parts(raw);
            let ink = own
                .iter()
                .flat_map(|p| match p {
                    Bent::Letters { each, .. } => each.iter().filter_map(|(_, p)| crate::wordart::path_box(p)).collect(),
                    Bent::Area { path, ink: true, .. } => crate::wordart::path_box(path).into_iter().collect::<Vec<_>>(),
                    Bent::Whole { pivot, base, size, .. } => {
                        let half = f64::from(*size) / 2.0;
                        vec![kurbo::Rect::new(pivot - half, base - f64::from(*size), pivot + half, *base)]
                    }
                    _ => Vec::new(),
                })
                .reduce(|a, b| a.union(b));
            let start = f64::from(origin.0);
            let baseline = f64::from(origin.1 + line.baseline - line.top);
            bend_lines.push(crate::wordart::BendLine { ink, extent: extent.unwrap_or((start, start)), baseline });
            parts.push(own);
        }
    }
    let (from, to) = room.unwrap_or((frame.x, frame.right()));
    let inner = Rect::new(from, frame.y, (to - from).max(1.0), frame.h);
    let Some(bend) = crate::wordart::Bend::new(warp, frame, inner, &bend_lines) else {
        placed.iter().for_each(|it| item(doc, it, opts, authors, alpha, out));
        return;
    };
    let bender = bend.bender();
    let mut bent = Vec::new();
    for (i, own) in parts.into_iter().enumerate() {
        for part in own {
            let mut path = BezPath::new();
            match part {
                Bent::Letters { each, fx, color, alpha, bold } => {
                    each.iter().for_each(|(pivot, p)| bender.path(i, Some(*pivot), p, &mut path));
                    bent.push(Draw::Art { path, fx, color, alpha, text_bg: None, bold });
                }
                Bent::Area { path: flat, color, alpha, pivot, .. } => {
                    bender.path(i, pivot, &flat, &mut path);
                    bent.push(Draw::Art { path, fx: Box::default(), color, alpha, text_bg: None, bold: 0.0 });
                }
                Bent::Whole { pivot, base, size: high, mut glyph } => {
                    let at = |dx: f64, dy: f64| bender.map(i, Some(pivot), kurbo::Point::new(pivot + dx, base + dy));
                    let (foot, side, head) = (at(0.0, 0.0), at(1.0, 0.0), at(0.0, -f64::from(high)));
                    let grow = (foot.distance(head) / f64::from(high.max(0.1))) as f32;
                    if let Draw::Glyphs { glyphs, size, .. } = &mut glyph {
                        *size *= grow;
                        for g in glyphs {
                            g.1 = foot.x as f32 + (g.1 - pivot as f32) * grow;
                            g.2 = foot.y as f32 + (g.2 - base as f32) * grow;
                        }
                    }
                    let deg = (side.y - foot.y).atan2(side.x - foot.x).to_degrees() as f32;
                    bent.push(Draw::Rotated { cx: foot.x as f32, cy: foot.y as f32, spin: Spin::new(deg, false, false), items: vec![glyph] });
                }
                Bent::Still(d) => bent.push(d),
            }
        }
    }
    if turn != TextDirection::Horizontal {
        bent = vec![Draw::Turned { x: corner.0, y: corner.1, turn, items: bent }];
    }
    super::objects::spun(Spin::new(crate::wordart::turn_of(warp), false, false), rect, bent, out);
}

/// The automatic colour of the bars beside changed lines.
pub const CHANGE_BAR: Rgb = Rgb(0x50, 0x50, 0x50);

/// Bars in the margin beside body lines with tracked insertions or deletions, or (when shown)
/// tracked formatting changes of their text, paragraph or paragraph mark.
fn change_bars(doc: &Document, page: &Page, items: &[Placed], m: &MarkupOptions, alpha: f32, out: &mut Vec<Draw>) {
    // Outside: the left margin, or the outer one of a right-hand page with mirrored margins.
    let right = match m.changed_lines {
        ChangeBar::Right => true,
        ChangeBar::Outside => doc.settings.mirror_margins && page.number % 2 == 1,
        _ => false,
    };
    let bx = if right { page.body.right() + 9.0 } else { page.body.x - 9.0 };
    let color = m.changed_lines_color.unwrap_or(CHANGE_BAR);
    for it in items {
        let Placed::Lines { story, path, para: pl, l0, l1, y, turn, .. } = it else { continue };
        if turn.is_turned() {
            continue;
        }
        let Some(first) = pl.lines.get(*l0) else { continue };
        let (text, fmt) = (m.insertions_deletions, m.formatting);
        let para = doc.para(*story, path);
        let mark_rev = para.is_some_and(|p| (text && (p.mark.ins.is_some() || p.mark.del.is_some())) || (fmt && p.mark.fmt_change.is_some()));
        // A paragraph whose own formatting changed is marked on every line.
        let para_fmt = fmt && para.is_some_and(|p| p.props.fmt_change.is_some());
        for li in *l0..*l1 {
            let Some(line) = pl.lines.get(li) else { continue };
            let changed = para_fmt
                || (line.c0..line.c1)
                    .filter_map(|k| pl.clusters.get(k).and_then(|c| pl.styles.get(c.style as usize)))
                    .any(|st| (text && (st.rc.ins.is_some() || st.rc.del.is_some())) || (fmt && st.rc.fmt.is_some()))
                || (mark_rev && line.end == LineEnd::Para);
            if changed {
                let top = y + (line.top - first.top);
                out.push(Draw::Line {
                    x0: bx,
                    y0: top,
                    x1: bx,
                    y1: top + line.height,
                    width: 0.75,
                    color,
                    stroke: Stroke::Solid,
                    alpha,
                    text_bg: None,
                });
            }
        }
    }
}

fn border_stroke(b: &Border) -> Stroke {
    match b.style {
        BorderStyle::DotDash if word_shapes::lines::kind(b.space) == Some(word_shapes::lines::LineKind::DotDotDash) => Stroke::BorderDotDotDash,
        BorderStyle::Dotted => Stroke::BorderDotted,
        BorderStyle::Dashed => Stroke::BorderDashed,
        BorderStyle::DotDash => Stroke::BorderDotDash,
        BorderStyle::Wave => Stroke::Wave,
        _ => Stroke::Solid,
    }
}

/// TagCraft: one of the lines a border is made of: how far its middle is from the border's own, down
/// or to the right, its width and its colour.
#[derive(Clone, Copy)]
pub(crate) struct Strand {
    pub(crate) at: f32,
    pub(crate) width: f32,
    pub(crate) color: Rgb,
}

/// TagCraft: the lines a border of more than one is made of, from its top or left; empty for a border
/// of one line. The width a file gives is that of each line of a double or triple border and of the
/// thick line of one with thin lines; with a large gap it is the gap's.
pub(crate) fn strands(b: &Border) -> Vec<Strand> {
    use BorderStyle as B;
    use word_shapes::lines::LineKind as K;
    let w = b.width.max(0.25);
    const THIN: f32 = 0.75;
    const THICK: f32 = 1.5;
    let main = b.color.unwrap_or(Rgb::BLACK);
    let of = |parts: &[(f32, Option<Rgb>)]| {
        let mut at = -parts.iter().map(|(w, _)| w).sum::<f32>() / 2.0;
        let mut lines = Vec::with_capacity(3);
        for (width, color) in parts {
            lines.extend(color.map(|color| Strand { at: at + width / 2.0, width: *width, color }));
            at += width;
        }
        lines
    };
    // a line, the gap after it, the next line...
    let plain = |widths: &[f32]| of(&widths.iter().enumerate().map(|(i, w)| (*w, (i % 2 == 0).then_some(main))).collect::<Vec<_>>());
    // Light comes from the top left. The tones are LibreOffice's, chosen there by Word's own.
    let (light, middle, dark) = (tone(main, 3, 40, 83), tone(main, 3, 0, 40), tone(main, 9, -85, -43));
    match word_shapes::lines::kind(b.space) {
        Some(K::Emboss) => return of(&[(w / 2.0, Some(light)), (w, Some(middle)), (w / 2.0, Some(dark))]),
        Some(K::Engrave) => return of(&[(w / 2.0, Some(dark)), (w, Some(middle)), (w / 2.0, Some(light))]),
        // Word paints these the same on every side of a box, each line as wide as the border (measured on
        // its own printout of the VPAT 2.5 template); in a colour, the light one is a lighter tone of it.
        Some(k @ (K::Outset | K::Inset)) => {
            let (light, dark) = b.color.map_or((Rgb(0xF0, 0xF0, 0xF0), Rgb(0xA0, 0xA0, 0xA0)), |_| (light, main));
            let (first, second) = if k == K::Outset { (light, dark) } else { (dark, light) };
            return of(&[(w, Some(first)), (w, Some(second))]);
        }
        Some(K::DoubleWave) => return [-1.5, 1.5].map(|k| Strand { at: k * w.max(0.75), width: w, color: main }).to_vec(),
        Some(K::Art) => return of(&[(THIN, Some(main)), ((w - 2.0 * THIN).max(THIN), None), (THIN, Some(main))]),
        Some(K::DotDotDash) | None => {}
    }
    match b.style {
        B::Double => plain(&[w, w, w]),
        B::Triple => plain(&[w; 5]),
        B::ThinThickSmallGap => plain(&[THIN, THIN, w]),
        B::ThickThinSmallGap => plain(&[w, THIN, THIN]),
        B::ThinThickThinSmallGap => plain(&[THIN, THIN, w, THIN, THIN]),
        B::ThinThickMediumGap => plain(&[w / 2.0, w / 2.0, w]),
        B::ThickThinMediumGap => plain(&[w, w / 2.0, w / 2.0]),
        B::ThinThickThinMediumGap => plain(&[w / 2.0, w / 2.0, w, w / 2.0, w / 2.0]),
        B::ThinThickLargeGap => plain(&[THIN, w, THICK]),
        B::ThickThinLargeGap => plain(&[THICK, w, THIN]),
        B::ThinThickThinLargeGap => plain(&[THIN, w, THICK, w, THIN]),
        _ => Vec::new(),
    }
}

/// A colour's lightness, 0 to 1.
fn lightness(Rgb(r, g, b): Rgb) -> f32 {
    (f32::from(r.max(g).max(b)) + f32::from(r.min(g).min(b))) / 510.0
}

/// `color` made lighter or darker by one of the three steps (of 255), as it is itself light, in between or dark.
fn tone(color: Rgb, light: i16, middle: i16, dark: i16) -> Rgb {
    let l = lightness(color);
    let step = if l >= 0.5 { light } else if l >= 0.25 { middle } else { dark };
    let k = f32::from(step) / 255.0;
    let part = |v: u8| {
        let v = f32::from(v) / 255.0;
        let v = if k >= 0.0 { v + (1.0 - v) * k } else { v * (1.0 + k) };
        (v * 255.0).round().clamp(0.0, 255.0) as u8
    };
    Rgb(part(color.0), part(color.1), part(color.2))
}

/// The width a border is drawn at: of all its lines and the gaps between them.
pub(crate) fn rule_width(b: &Border) -> f32 {
    if let Some((w, _)) = art(b) {
        return w.max(1.0);
    }
    match strands(b).last() {
        Some(last) => (last.at + last.width / 2.0) * 2.0,
        None if b.style == BorderStyle::Thick => b.width.max(1.5),
        None => b.width.max(0.25),
    }
}

/// TagCraft: line `s` of border `b` as a border of its own.
pub(crate) fn strand_border(b: &Border, s: &Strand) -> Border {
    let style = if b.style == BorderStyle::Wave { BorderStyle::Wave } else { BorderStyle::Single };
    Border { style, width: s.width, color: Some(s.color), space: b.space.floor() }
}

/// TagCraft: a border from `(x0, y0)` to `(x1, y1)`, each of its lines.
fn rules((x0, y0, x1, y1): (f32, f32, f32, f32), b: &Border, alpha: f32, out: &mut Vec<Draw>) {
    // One that has given way to the page's.
    if !b.is_visible() {
        return;
    }
    if let Some((_, Some(number))) = art(b) {
        return pictures((x0, y0, x1, y1), b, number, out);
    }
    let lines = strands(b);
    // One across a table is on one side of its edge.
    let off = if (y1 - y0).abs() < 0.01 { word_shapes::lines::off_edge(b.space, rule_width(b)) } else { 0.0 };
    let (y0, y1) = (y0 + off, y1 + off);
    if lines.is_empty() {
        out.push(rule(x0, y0, x1, y1, b, alpha));
    }
    // To the right of a line down the page, below one across it.
    let upright = (x1 - x0).abs() < (y1 - y0).abs();
    for s in &lines {
        let (dx, dy) = if upright { (s.at, 0.0) } else { (0.0, s.at) };
        out.push(rule(x0 + dx, y0 + dy, x1 + dx, y1 + dy, &strand_border(b, s), alpha));
    }
}

/// TagCraft: how wide a border of Word's little pictures is, and which picture; `None` for a line, or a
/// picture there is no drawing of (two lines stand for it).
pub(crate) fn art(b: &Border) -> Option<(f32, Option<u8>)> {
    if word_shapes::lines::kind(b.space) != Some(word_shapes::lines::LineKind::Art) {
        return None;
    }
    Some(word_shapes::lines::art(b.width)).filter(|(_, n)| n.is_some())
}

/// TagCraft: a border's picture along the line from `(x0, y0)` to `(x1, y1)`, which goes round the page
/// clockwise: as many as there is room for, spread evenly or, for a pattern, stretched to meet. A line
/// kept as a corner ([`crate::boxes::box_rules`]) is one picture.
fn pictures((x0, y0, x1, y1): (f32, f32, f32, f32), b: &Border, number: u8, out: &mut Vec<Draw>) {
    use word_shapes::borderart::{self, Way};
    let (dx, dy) = (x1 - x0, y1 - y0);
    let (w, long) = (rule_width(b), dx.hypot(dy));
    let Some(way) = borderart::way(number).filter(|_| long.is_finite() && long > 0.01) else { return };
    let corner = word_shapes::lines::is_corner(b.space);
    let room = (long / w).min(2000.0);
    let n = if corner { 1.0 } else if way == Way::Turned { room.round().max(1.0) } else { (room + 0.01).floor() };
    let (step, stretch) = (long / n, if way == Way::Turned { long / n / w } else { 1.0 });
    let (along, turn) = ((dx / long, dy / long), if way == Way::Turned { (dx / long, dy / long) } else { (1.0, 0.0) });
    let Rgb(red, green, blue) = b.color.unwrap_or(Rgb::BLACK);
    let part = |p: &borderart::Part| {
        let [r, g, b] = p.ink.color([red, green, blue]);
        (path_segs(&p.path, Rect::new(0.0, 0.0, 0.0, 0.0)), Rgb(r, g, b), p.line)
    };
    let parts: Vec<_> = borderart::parts(number, corner).iter().map(part).collect();
    for k in 0..n as usize {
        let at = step * (k as f32 + 0.5);
        let (cx, cy) = (x0 + along.0 * at, y0 + along.1 * at);
        for (segs, color, line) in &parts {
            let to = |x: f32, y: f32| {
                // Fills that meet the next picture's run a hair into it: no paper shows between them.
                let over = |v: f32, on: bool| match v {
                    _ if !on || way != Way::Turned || line.is_some() => 0.0,
                    v if v <= 0.5 => -0.12,
                    v if v >= 99.5 => 0.12,
                    _ => 0.0,
                };
                let (x, y) = ((x / 100.0 - 0.5) * w * stretch + over(x, true), (y / 100.0 - 0.5) * w + over(y, corner));
                (cx + x * turn.0 - y * turn.1, cy + x * turn.1 + y * turn.0)
            };
            out.push(Draw::Path {
                segs: moved(segs, to),
                fill: line.is_none().then(|| Paint::solid(*color)),
                stroke: line.map(|_| *color),
                stroke_width: line.map_or(0.0, |l| l / 100.0 * w),
                dash: Vec::new(),
                cap: Default::default(),
                join: None,
            });
        }
    }
}

/// TagCraft: the shadow of a box whose lines' outer edges are `(l, t, r, b)`, if its border has one:
/// a band as wide as the line, down its right side and below it. `open`: the box goes on above, below.
pub(crate) fn box_shadow(border: &Border, (l, t, r, b): (f32, f32, f32, f32), open: [bool; 2]) -> Option<([Rect; 2], Rgb)> {
    if !border.is_visible() || !word_shapes::lines::shadow(border.space) {
        return None;
    }
    let w = rule_width(border).max(1.0);
    let from = if open[0] { t } else { t + w };
    let below = if open[1] { 0.0 } else { w };
    Some(([Rect::new(r, from, w, b - from), Rect::new(l + w, b, r - l, below)], border.color.unwrap_or(Rgb::BLACK)))
}

/// A border line from `(x0, y0)` to `(x1, y1)` (paragraph rules and character borders).
fn rule(x0: f32, y0: f32, x1: f32, y1: f32, b: &Border, alpha: f32) -> Draw {
    Draw::Line { x0, y0, x1, y1, width: rule_width(b), color: b.color.unwrap_or(Rgb::BLACK), stroke: border_stroke(b), alpha, text_bg: None }
}

/// Closed box around one line segment of a character-border group, widened by `space`.
// Note: border drawn outside text advance, reserve width in line breaking if overlap shows.
pub(super) fn char_box(b: &Border, x0: f32, x1: f32, top: f32, bottom: f32, alpha: f32, out: &mut Vec<Draw>) {
    let (l, r) = (x0 - b.space, x1 + b.space);
    // The top and bottom lines run on over half the side lines, closing the corners.
    let half = rule_width(b) / 2.0;
    rules((l - half, top, r + half, top), b, alpha, out);
    rules((l - half, bottom, r + half, bottom), b, alpha, out);
    rules((l, top, l, bottom), b, alpha, out);
    rules((r, top, r, bottom), b, alpha, out);
    if let Some((rects, color)) = box_shadow(b, (l - half, top - half, r + half, bottom + half), [false; 2]) {
        out.extend(rects.map(|rect| Draw::Fill { rect, color, alpha, text_bg: false }));
    }
}

fn item(doc: &Document, it: &Placed, opts: &DisplayOptions, authors: &Authors, alpha: f32, out: &mut Vec<Draw>) {
    item_in(doc, it, opts, authors, alpha, Spin::default(), out)
}

/// [`item`] drawn inside the turn `outer` (a turned Drawing Canvas's members): a shape's
/// effects follow all the turns it is drawn inside.
fn item_in(doc: &Document, it: &Placed, opts: &DisplayOptions, authors: &Authors, alpha: f32, outer: Spin, out: &mut Vec<Draw>) {
    match it {
        Placed::Fill { rect, color } => out.push(Draw::Fill { rect: *rect, color: *color, alpha, text_bg: false }),
        Placed::Rule { x0, y0, x1, y1, border } => rules((*x0, *y0, *x1, *y1), border, alpha, out),
        Placed::Image { rect, media, crop, spin, fx, story, path, off, member } => {
            let alpha = alpha * fx.opacity();
            // A floating picture keeps its anchor character's link, as an inline picture keeps its
            // run's; a group's members (anchored at the group) and cell pictures carry none. The
            // anchor is checked only when it has a link, as `object_at` counts the objects before it.
            let link = doc.para(*story, path).and_then(|p| {
                let link = p.props_of_char(*off).link.as_ref().filter(|l| !l.is_empty())?;
                // TagCraft: a picture with a frame is a group of its own.
                let framed = |o: &InlineObject| matches!(o, InlineObject::Group { children, .. } if children.iter().filter(|c| matches!(c.obj, InlineObject::Image { .. })).count() == 1);
                p.object_at(*off).filter(|o| matches!(o, InlineObject::Image { .. }) || framed(o)).map(|_| link.clone())
            });
            let (cut, tiled) = member.as_ref().map_or((Vec::new(), false), |m| (cut_outline(m.cut.as_ref(), *rect), m.tiled));
            spun(
                *spin,
                *rect,
                vec![Draw::Image { rect: *rect, media: media.clone(), crop: *crop, link, alpha, alt: String::new(), fx: *fx, decorative: false, cut, tiled }],
                out,
            )
        }
        Placed::Shape { rect, kind, fill, stroke, stroke_width, effects, freeform, spin, extra, .. } => {
            let mut items = Vec::new();
            let fx = effects_in(*effects, spin.within(outer));
            shape_draws(
                *rect,
                &ShapeLook {
                    kind: *kind,
                    fill: fill.as_ref(),
                    stroke: *stroke,
                    stroke_width: *stroke_width,
                    effects: fx,
                    freeform: freeform.as_deref(),
                    extra,
                    spin: spin.within(outer),
                },
                opts,
                &mut items,
            );
            spun(*spin, *rect, items, out)
        }
        Placed::Graphic { rect, graphic, spin, .. } => spun(*spin, *rect, graphic_draws(doc, graphic, *rect, alpha), out),
        // TagCraft: words reflected with the shape they are in: drawn as on the page, turned back into
        // the shape's frame, and reflected there.
        Placed::Clip { rect, spin, items, mirror: Some(mirror) } => {
            let mut words = Vec::new();
            stories_display(doc, &[items], None, opts, authors, alpha, &mut words);
            let back = if spin.flip_h != spin.flip_v { *spin } else { Spin::new(-spin.deg, spin.flip_h, spin.flip_v) };
            let (mut level, mut strips) = (Vec::new(), Vec::new());
            spun(back, *rect, words, &mut level);
            super::objects::reflection_draws(*rect, *mirror, &level, &mut strips);
            spun(*spin, *rect, strips, out)
        }
        Placed::Clip { rect, spin, items, .. } => {
            let mut inner = Vec::new();
            for it in items {
                item_in(doc, it, opts, authors, alpha, spin.within(outer), &mut inner);
            }
            spun(*spin, *rect, vec![Draw::Clip { rect: *rect, items: inner }], out)
        }
        Placed::Cell { .. } | Placed::Object { .. } => {}
        Placed::Lines { story, path, para, l0, l1, x, y, turn } if turn.is_turned() => {
            let mut items = Vec::new();
            lines(
                LineRender {
                    doc,
                    story: *story,
                    path,
                    pl: para,
                    range: *l0..*l1,
                    origin: (0.0, 0.0),
                    opts,
                    authors,
                    alpha,
                    down: *turn == TextDirection::Down,
                },
                &mut items,
            );
            // PDF projects text links from turned table cells into page coordinates.
            let turned_cell = path
                .cell()
                .and_then(|(table, row, cell)| doc.table(*story, &table)?.rows.get(row)?.cells.get(cell))
                .is_some_and(|cell| cell.props.text_direction.is_turned());
            if !turned_cell {
                for d in &mut items {
                    if let Draw::Glyphs { link, .. } = d {
                        *link = None;
                    }
                }
            }
            if *turn == TextDirection::Down {
                items = upright_east_asian(items);
            }
            out.push(Draw::Turned { x: *x, y: *y, turn: *turn, items });
        }
        Placed::Lines { story, path, para, l0, l1, x, y, .. } => {
            lines(LineRender { doc, story: *story, path, pl: para, range: *l0..*l1, origin: (*x, *y), opts, authors, alpha, down: false }, out)
        }
    }
}

#[cfg(test)]
mod tests_clips {
    use super::*;
    use wordcraft_doc::Path as DocPath;

    /// A cell whose area is told apart by `x`.
    fn cell(story: StoryRef, table: Vec<u32>, row: usize, cell: usize, clip: bool, x: f32) -> Placed {
        Placed::Cell { rect: Rect::new(x, 0.0, 1.0, 1.0), covered: false, table: DocPath(table), row, cell, story, clip }
    }

    /// Which cell (by its `x`) clips a line at `path` of `story`.
    fn found(clips: &Clips, story: StoryRef, path: &[u32]) -> Option<f32> {
        cell_clip(clips, story, path).map(|r| r.x)
    }

    /// A line in a cell cut off at its edge is drawn with that cell's clip, found by path in an
    /// index built once per page: every line used to look through every clipped cell on the page,
    /// so a page of exact-height rows cost lines x cells.
    #[test]
    fn a_line_finds_its_clipped_cell_by_path() {
        let mut page = Page {
            items: vec![cell(StoryRef::Body, vec![0], 0, 1, false, 1.0), cell(StoryRef::Body, vec![2], 1, 0, true, 2.0)],
            ..Default::default()
        };
        // A nested clipped cell inside the second one; the outer one comes first in the page.
        page.items.push(cell(StoryRef::Body, vec![2, 1, 0, 3], 0, 0, true, 3.0));
        page.footer.push(cell(StoryRef::Part(7), vec![0], 0, 0, true, 4.0));
        // The page's cells in header, footer, items order, as the PDF export and layout see them.
        let all: Vec<Placed> = page.header.iter().chain(&page.footer).chain(&page.items).cloned().collect();
        let clips = clipped_cells(&all);
        assert_eq!(found(&clips, StoryRef::Body, &[2, 1, 0, 0]), Some(2.0));
        assert_eq!(found(&clips, StoryRef::Body, &[2, 1, 0, 3, 0, 0, 1]), Some(2.0), "the first cell in page order wins, as in layout");
        assert_eq!(found(&clips, StoryRef::Body, &[0, 0, 1, 0]), None, "that cell isn't clipped");
        assert_eq!(found(&clips, StoryRef::Body, &[2, 0, 0, 0]), None, "another row");
        assert_eq!(found(&clips, StoryRef::Part(7), &[0, 0, 0, 2]), Some(4.0));
        assert_eq!(found(&clips, StoryRef::Body, &[0, 0, 0, 2]), None, "another story");
    }

    /// Thousands of clipped cells and as many lines: a lookup each, not a pass over the cells each.
    #[test]
    fn looking_up_many_clipped_cells_takes_linear_time() {
        let make = |n: usize| (0..n).map(|r| cell(StoryRef::Body, vec![0], r, 0, true, r as f32)).collect::<Vec<_>>();
        crate::tests::linear::assert_linear_steps("clip lookups", 1000, make, |cells| {
            let clips = clipped_cells(cells);
            let hits = (0..cells.len() as u32).filter(|r| cell_clip(&clips, StoryRef::Body, &[0, *r, 0, 0]).is_some()).count();
            assert_eq!(hits, cells.len());
        });
    }
}

#[cfg(test)]
mod tests_warp_lookups {
    use super::*;
    use wordcraft_doc::para::{OBJ, ShapeKind};
    use wordcraft_doc::wordart::TextWarp;
    use wordcraft_doc::{Block, CharProps, Paragraph, Path};

    fn shape(warp: Option<TextWarp>) -> InlineObject {
        InlineObject::Shape {
            kind: ShapeKind::Rectangle,
            w: 100.0,
            h: 30.0,
            fill: None,
            stroke: None,
            stroke_width: 0.0,
            float: Default::default(),
            story: Some(7),
            freeform: None,
            effects: Default::default(),
            extra: wordcraft_doc::connector::ShapeExtra { warp, ..Default::default() },
        }
    }

    fn placed(story: StoryRef, path: Path, off: usize, id: Option<u32>) -> Placed {
        Placed::Object {
            rect: Rect::new(off as f32, 2.0, 100.0, 30.0),
            spin: Default::default(),
            story,
            path,
            off,
            text_box: id,
            wrap: Default::default(),
            origin: Default::default(),
            group_boxes: Vec::new(),
        }
    }

    #[test]
    fn text_box_warp_lookups_preserve_item_order_and_missing_objects() {
        let arch = TextWarp::new("textArchUp").unwrap();
        let wave = TextWarp::new("textWave1").unwrap();
        let objects = vec![
            InlineObject::BookmarkStart { name: "original".into() },
            shape(None),
            shape(TextWarp::new("textPlain")),
            shape(Some(arch.clone())),
            InlineObject::FieldEnd,
            shape(Some(wave.clone())),
        ];
        let mut p = Paragraph::new();
        p.text = format!("é{}λ", OBJ.to_string().repeat(objects.len() + 1));
        p.runs = vec![wordcraft_doc::para::Run { len: p.text.len(), props: CharProps::default() }];
        p.objects = objects;
        let mut d = Document::from_text("");
        d.body = vec![Block::Para(p).into()];
        let item = |index, id| placed(StoryRef::Body, Path::top(0), 2 + index * OBJ.len_utf8(), id);
        let items = vec![
            item(5, Some(11)),
            item(0, Some(8)),
            item(1, Some(9)),
            item(2, Some(10)),
            item(3, Some(11)),
            item(3, Some(12)),
            item(5, None),
            item(6, Some(13)),
            placed(StoryRef::Body, Path::top(0), 3, Some(14)),
            placed(StoryRef::Body, Path::top(0), 0, Some(14)),
            placed(StoryRef::Body, Path::top(1), 2, Some(14)),
            placed(StoryRef::Part(7), Path::top(0), 2, Some(14)),
        ];
        let got = warped_boxes(&d, &items);
        assert_eq!(
            got,
            vec![
                (11, Rect::new(17.0, 2.0, 100.0, 30.0), wave),
                (10, Rect::new(8.0, 2.0, 100.0, 30.0), TextWarp::new("textPlain").unwrap()),
                (11, Rect::new(11.0, 2.0, 100.0, 30.0), arch.clone()),
                (12, Rect::new(11.0, 2.0, 100.0, 30.0), arch)
            ]
        );
        // Extra stored objects without a matching marker are not addressable.
        let p = d.para_mut(StoryRef::Body, &Path::top(0)).unwrap();
        p.text.truncate(2 + 4 * OBJ.len_utf8());
        assert_eq!(warped_boxes(&d, &items), got[1..]);
        assert!(warped_boxes(&d, &[]).is_empty());
    }

    #[test]
    fn text_box_warp_lookups_keep_paragraph_and_story_keys_separate() {
        let presets = ["textArchUp", "textWave1", "textArchDown", "textSlantUp"];
        let para = |preset| {
            let mut p = Paragraph::new();
            p.text = OBJ.to_string();
            p.runs = vec![wordcraft_doc::para::Run { len: p.text.len(), props: CharProps::default() }];
            p.objects = vec![shape(TextWarp::new(preset))];
            p
        };
        let mut d = Document::from_text("");
        d.body = vec![Block::Para(para(presets[0])).into(), Block::Para(para(presets[1])).into()];
        let mut table = wordcraft_doc::Table::new(1, 1, 100.0);
        table.rows[0].cells[0].blocks = vec![Block::Para(para(presets[2])).into()];
        d.body.push(Block::Table(table).into());
        let id = d.add_part(wordcraft_doc::PartKind::Header, vec![Block::Para(para(presets[3])).into()]);
        let items = vec![
            placed(StoryRef::Body, Path::top(0), 0, Some(1)),
            placed(StoryRef::Body, Path::top(1), 0, Some(1)),
            placed(StoryRef::Body, Path(vec![2, 0, 0, 0]), 0, Some(1)),
            placed(StoryRef::Part(id), Path::top(0), 0, Some(1)),
        ];
        assert_eq!(warped_boxes(&d, &items), presets.map(|p| (1, Rect::new(0.0, 2.0, 100.0, 30.0), TextWarp::new(p).unwrap())));
    }

    /// #3614: deciding whether text boxes have a warp is part of every page repaint,
    /// including pages whose boxes are all plain. Measure discovery without shaping text.
    #[test]
    #[ignore = "performance regression; run explicitly"]
    fn text_box_warp_lookups_do_not_rescan_the_paragraph_prefix() {
        let make = |n: usize| {
            let mut objects = Vec::new();
            let mut items = Vec::new();
            for i in 0..n {
                objects.extend((0..16).map(|_| InlineObject::BookmarkEnd { name: "padding".into() }));
                items.push(placed(StoryRef::Body, Path::top(0), objects.len() * OBJ.len_utf8(), Some(i as u32)));
                objects.push(shape(None));
            }
            let mut p = Paragraph::new();
            p.text = OBJ.to_string().repeat(objects.len());
            p.runs = vec![wordcraft_doc::para::Run { len: p.text.len(), props: CharProps::default() }];
            p.objects = objects;
            let mut d = Document::from_text("");
            d.body = vec![Block::Para(p).into()];
            (d, items)
        };
        let (small, big) = (make(500), make(4000));
        let scan = |(doc, items): &(Document, Vec<Placed>)| assert!(std::hint::black_box(warped_boxes(doc, items)).is_empty());
        let (a, b, ratio) = crate::tests::cost_ratio(8, || scan(&small), || scan(&big));
        eprintln!("text-box warp discovery: {a:.6}s -> {b:.6}s, {ratio:.2}x for 8x boxes");
        assert!(ratio < 24.0, "text-box warp discovery rescanned paragraph prefixes: {ratio:.2}x");
    }

    /// #3614: an invalid request must not extend the prefix walk into unrelated trailing text.
    #[test]
    #[ignore = "performance regression; run explicitly"]
    fn text_box_warp_lookups_stop_at_the_last_valid_requested_offset() {
        let make = |suffix: usize| {
            let mut p = Paragraph::new();
            p.text = format!("{OBJ}{}", "x".repeat(suffix));
            p.runs = vec![wordcraft_doc::para::Run { len: p.text.len(), props: CharProps::default() }];
            p.objects = vec![shape(TextWarp::new("textArchUp"))];
            let mut d = Document::from_text("");
            d.body = vec![Block::Para(p).into()];
            d
        };
        let (short, long) = (make(0), make(1_000_000));
        let items = vec![
            placed(StoryRef::Body, Path::top(0), 0, Some(7)),
            placed(StoryRef::Body, Path::top(0), usize::MAX, Some(8)),
            placed(StoryRef::Body, Path::top(0), 1, Some(9)),
            placed(StoryRef::Body, Path::top(0), OBJ.len_utf8(), Some(10)),
        ];
        let expected = vec![(7, Rect::new(0.0, 2.0, 100.0, 30.0), TextWarp::new("textArchUp").unwrap())];
        assert_eq!(warped_boxes(&short, &items), expected);
        assert_eq!(warped_boxes(&long, &items), expected);
        let scan = |doc: &Document| {
            for _ in 0..1000 {
                std::hint::black_box(warped_boxes(doc, &items));
            }
        };
        let (a, b, _) = crate::tests::cost_ratio(1, || scan(&short), || scan(&long));
        eprintln!("text-box warp suffix: {a:.6}s -> {b:.6}s for 1000 calls with one million trailing bytes");
        assert!(b <= a * 8.0 + 0.005, "text-box warp lookup scanned the suffix: {a:.6}s -> {b:.6}s");
    }
}
