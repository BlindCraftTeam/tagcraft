//! Floating shapes and pictures: the `PlcfSpa` anchors of the main document and the headers
//! ([MS-DOC] §2.8.27 PlcfSpa, §2.9.253 Spa) joined with the OfficeArt shapes they name, and the
//! text box stories (`PlcftxbxTxt`, §2.8.30) that fill text boxes.

use word_shapes::edge::Corner;
use std::collections::HashMap;

use craft_wordmodel::connector::{ArrowKind, ArrowSize, ArrowStyle, LineCap, ShapeExtra};
use craft_wordmodel::effects::Shadow;
use craft_wordmodel::fill::{Fill, Gradient, GradientFlip, GradientKind, PathShape};
use craft_wordmodel::line_dash::LineDash;
use craft_wordmodel::para::{Anchor, Float, FloatAlign, GroupChild, InlineObject, ShapeKind, Wrap};
use craft_wordmodel::props::{CharProps, Rgb, TextColor, TextVert, VAlign};
use craft_wordmodel::wordart::GradStop;
use craft_wordmodel::{Block, Document, Paragraph, PartKind, TextBody};

use crate::media::Pictures;
use crate::officeart::{Node, Sp};

/// Most anchors (and text box stories) read per PLC.
const MAX_ANCHORS: usize = 10_000;
/// `Spa` and `FTXBXS` record sizes.
const CB_SPA: usize = 26;
const CB_FTXBXS: usize = 22;
/// Largest frame or offset kept (points; 22 inches, Word's own limit for sizes).
const MAX_PT: f32 = 1584.0;
/// Deepest group nesting flattened.
const MAX_GROUP_DEPTH: usize = 8;

/// The (CP, data) entries of a PLC with `cb`-byte data elements, the trailing CP dropped.
fn plc(table: &[u8], (fc, lcb): (u32, u32), cb: usize) -> Vec<(u32, &[u8])> {
    let Some(blob) = table.get(fc as usize..(fc as usize).saturating_add(lcb as usize)) else { return Vec::new() };
    let n = blob.len().saturating_sub(4) / (4 + cb);
    let n = n.min(MAX_ANCHORS);
    let data_at = (n + 1) * 4;
    (0..n)
        .filter_map(|i| {
            let cp = u32::from_le_bytes(blob.get(i * 4..i * 4 + 4)?.try_into().ok()?);
            let at = data_at + i * cb;
            Some((cp, blob.get(at..at + cb)?))
        })
        .collect()
}

/// The text box stories of a `PlcftxbxTxt` (or `PlcfHdrtxbxTxt`): (shape spid, story CP range
/// relative to the text box subdocument).
///
/// The CPs of a well-formed PLC ascend, so the stories are disjoint. A story starting before
/// the end of the last one kept (a hostile table pointing many text boxes at the same text,
/// each read into its own part) is dropped: every subdocument CP becomes at most one story.
pub(crate) fn textbox_stories(table: &[u8], pair: Option<(u32, u32)>) -> Vec<(u32, (u32, u32))> {
    let Some(pair) = pair else { return Vec::new() };
    let Some(blob) = table.get(pair.0 as usize..(pair.0 as usize).saturating_add(pair.1 as usize)) else { return Vec::new() };
    let mut out = Vec::new();
    let mut kept_to = 0u32;
    for (i, (cp, ftxbxs)) in plc(table, pair, CB_FTXBXS).iter().enumerate() {
        // The story runs to the next entry's CP (the PLC's last CP for the last entry).
        let Some(end) = blob.get((i + 1) * 4..(i + 1) * 4 + 4).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes) else { continue };
        let Some(lid) = ftxbxs.get(14..18).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes) else { continue };
        if end > *cp && *cp >= kept_to && lid != 0 {
            out.push((lid, (*cp, end)));
            kept_to = end;
        }
    }
    out
}

/// What building the floating objects needs.
pub(crate) struct Build<'a> {
    /// The BLIP store and the stream holding BLIPs not embedded in it (WordDocument).
    pub(crate) bstore: &'a [&'a [u8]],
    pub(crate) delay: &'a [u8],
    /// Text box part ids by shape spid.
    pub(crate) stories: &'a HashMap<u32, u32>,
    /// TagCraft: the document, whose text boxes get their settings from their shapes, and WordArt's
    /// text as boxes of its own.
    pub(crate) doc: std::cell::RefCell<&'a mut Document>,
    /// TagCraft: the text boxes made: the shape, its part and the shape its text goes on in.
    pub(crate) boxes: std::cell::RefCell<Vec<(u32, u32, Option<u32>)>>,
}

impl Build<'_> {
    /// TagCraft: links the boxes a text goes on through.
    pub(crate) fn link_boxes(self) {
        let boxes = self.boxes.into_inner();
        let parts: HashMap<u32, u32> = boxes.iter().map(|(spid, part, _)| (*spid, *part)).collect();
        for (_, part, next) in boxes {
            if let Some(next) = next.and_then(|n| parts.get(&n)).filter(|n| **n != part)
                && let Some(p) = self.doc.borrow_mut().parts.get_mut(&part)
            {
                p.body.next = Some(*next);
            }
        }
    }
}

/// The floating objects anchored by `PlcfSpa` (at `pair`), as (absolute anchor CP, object),
/// sorted by CP. `cp_base` turns the PLC's CPs into absolute ones (the header subdocument's
/// start for `PlcSpaHdr`).
pub(crate) fn anchors(
    table: &[u8],
    pair: Option<(u32, u32)>,
    cp_base: u32,
    shapes: &HashMap<u32, Node>,
    b: &Build,
    pics: &mut Pictures,
) -> Vec<(u32, InlineObject)> {
    let Some(pair) = pair else { return Vec::new() };
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (cp, spa) in plc(table, pair, CB_SPA) {
        let i32_at = |o: usize| spa.get(o..o + 4).and_then(|b| b.try_into().ok()).map(i32::from_le_bytes).unwrap_or(0);
        let spid = i32_at(0) as u32;
        let [xl, yt, xr, yb] = [4, 8, 12, 16].map(i32_at);
        let flags = spa.get(20..22).map(|b| u16::from_le_bytes([b[0], b[1]])).unwrap_or(0);
        let Some(node) = shapes.get(&spid) else { continue };
        // Word anchors each shape once. A repeated spid would build another copy of the shape,
        // and of every member of a group, per anchor (#3710).
        if !seen.insert(spid) {
            continue;
        }
        let tw = |v: i64| (v as f32 / 20.0).clamp(-2.0 * MAX_PT, 2.0 * MAX_PT);
        let (mut x, mut y) = (tw(xl as i64), tw(yt as i64));
        let (mut w, mut h) = (tw(xr as i64 - xl as i64).clamp(0.0, MAX_PT), tw(yb as i64 - yt as i64).clamp(0.0, MAX_PT));
        let sp = node.sp();
        let rot = craft_wordmodel::geom::normalize_degrees(if sp.props.rot.is_finite() { sp.props.rot } else { 0.0 });
        // A shape turned by 45°–135° (or 225°–315°) is anchored by its turned bounds: the
        // unrotated frame has the other aspect, about the same centre.
        if (45.0..135.0).contains(&rot) || (225.0..315.0).contains(&rot) {
            x += (w - h) / 2.0;
            y += (h - w) / 2.0;
            std::mem::swap(&mut w, &mut h);
        }
        let mut float = spa_float(flags, &sp.props);
        float.x = x;
        float.y = y;
        float.z = sp.props.order;
        float.rot = rot;
        float.flip_h = sp.flip_h();
        float.flip_v = sp.flip_v();
        let obj = match node {
            Node::Shape(sp) => {
                let mut made = leaf(sp, w, h, float.clone(), b, pics);
                match made.len() {
                    0 | 1 => made.pop(),
                    // TagCraft: a freeform of more paths than one shape keeps is a group of shapes,
                    // one over the other
                    _ => {
                        let children = made
                            .into_iter()
                            .map(|mut obj| {
                                if let InlineObject::Shape { float, .. } = &mut obj {
                                    *float = Float::default();
                                }
                                GroupChild { link: None, x: 0.0, y: 0.0, obj }
                            })
                            .collect();
                        Some(InlineObject::Group { w, h, float, ch_w: w.max(1.0), ch_h: h.max(1.0), children, canvas: None })
                    }
                }
            }
            Node::Group(sp, members) => group(sp, members, w, h, float, b, pics),
        };
        match obj {
            Some(obj) => out.push((cp_base.saturating_add(cp), obj)),
            None => pics.dropped(cp_base.saturating_add(cp)),
        }
    }
    out.sort_by_key(|(cp, _)| *cp);
    out
}

/// Placement from a `Spa`'s flags (fHdr, bx, by, wr, wrk, fRcaSimple, fBelowText, fAnchorLock)
/// and the shape's position properties, which take precedence when present.
fn spa_float(flags: u16, p: &crate::officeart::Props) -> Float {
    let bx = (flags >> 1) & 3;
    let by = (flags >> 3) & 3;
    let wr = (flags >> 5) & 0xF;
    let below = flags & (1 << 14) != 0;
    let wrap = match wr {
        1 => Wrap::TopAndBottom,
        3 => {
            if below {
                Wrap::BehindText
            } else {
                Wrap::InFrontOfText
            }
        }
        4 => Wrap::Tight,
        5 => Wrap::Through,
        _ => Wrap::Square,
    };
    let h_rel = match p.posrelh.unwrap_or(bx as u32) {
        0 => Anchor::Margin,
        1 => Anchor::Page,
        3 => Anchor::Character,
        _ => Anchor::Column,
    };
    let v_rel = match p.posrelv.unwrap_or(by as u32) {
        0 => Anchor::Margin,
        1 => Anchor::Page,
        3 => Anchor::Line,
        _ => Anchor::Paragraph,
    };
    let align = |v: Option<u32>| match v {
        Some(1) => Some(FloatAlign::Start),
        Some(2) => Some(FloatAlign::Center),
        Some(3) => Some(FloatAlign::End),
        Some(4) => Some(FloatAlign::Inside),
        Some(5) => Some(FloatAlign::Outside),
        _ => None,
    };
    // Distances from text, EMUs; Word's defaults are 0.125" at the sides, none above and below.
    let emu = |v: Option<u32>, def: f32| v.map_or(def, |e| (e as f32 / 12_700.0).clamp(0.0, MAX_PT));
    let [dl, dt, dr, db] = p.wrap_dist;
    Float {
        wrap,
        h_rel,
        v_rel,
        h_align: align(p.posh),
        v_align: align(p.posv),
        dist: emu(dl, 9.0).max(emu(dr, 9.0)),
        dist_top: emu(dt, 0.0),
        dist_bottom: emu(db, 0.0),
        // Layout in table cell off: placed outside the cell the shape is anchored in.
        outside_cell: p.layout_in_cell == Some(false),
        page: word_shapes::apart::page(!p.apart),
        ..Float::default()
    }
}

#[cfg(test)]
thread_local! {
    /// How many shapes [`leaf`] has built on this thread, for tests that bound the reader's work.
    pub(crate) static LEAVES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// One shape as a picture or a drawn shape, `w` × `h` points: nothing when it is not read, and
/// more than one for a freeform of more paths than one shape keeps (TagCraft).
fn leaf(sp: &Sp, w: f32, h: f32, float: Float, b: &Build, pics: &mut Pictures) -> Vec<InlineObject> {
    #[cfg(test)]
    LEAVES.with(|n| n.set(n.get() + 1));
    let p = &sp.props;
    if let Some(pib) = p.pib {
        let Some(media) = pics.bse(pib, b.bstore, b.delay) else { return Vec::new() };
        let picture = InlineObject::Image { media, w, h, alt: p.alt.clone(), float, crop: p.crop, fx: Default::default(), ole: None };
        return vec![word_shapes::framed::framed(picture, picture_frame(p, sp.spt.into(), w, h), false)];
    }
    let story = b.stories.get(&sp.spid).copied().filter(|_| sp.textbox || sp.spt == 202);
    // TagCraft: a box that shows more of another's text has none of its own.
    let story = story.or_else(|| {
        let more = sp.textbox && p.text.is_some_and(|t| t & 0xFFFF != 0) && b.boxes.borrow().len() < MAX_ANCHORS;
        more.then(|| b.doc.borrow_mut().add_part(PartKind::TextBox, Vec::new().into()))
    });
    if let Some(part) = story {
        b.boxes.borrow_mut().push((sp.spid, part, p.next));
    }
    if let Some(warp) = word_shapes::warp(sp.spt.into())
        && let Some(text) = p.art.as_deref().filter(|t| !t.trim().is_empty())
    {
        return word_art(p, warp, text, w, h, float, b).into_iter().collect();
    }
    // TagCraft: a freeform is drawn from its points: Word numbers its kind 0, LibreOffice 0x0FFF ("no
    // ready-made kind"). One with no outline can have its holes cut.
    let freeforms = if matches!(sp.spt, 0 | 0x0FFF) { crate::freeform::read(p, p.line == Some(false)) } else { Vec::new() };
    // TagCraft: every ready-made shape is what Word draws: those the model has no kind for are
    // drawn by the layout from their name.
    let mut extra = line_look(p);
    let preset = word_shapes::old(sp.spt.into(), w, h, &p.adjust);
    let mut kind = match (sp.spt, preset.as_ref().map(|p| p.name.as_str())) {
        (202, _) => ShapeKind::TextBox,
        (_, Some("rect" | "flowChartProcess")) => ShapeKind::Rectangle,
        (_, Some("roundRect")) => ShapeKind::RoundedRectangle,
        (_, Some("ellipse" | "flowChartConnector")) => ShapeKind::Ellipse,
        (_, Some("line")) => ShapeKind::Line,
        (_, Some(_)) => ShapeKind::Freeform,
        (0 | 0x0FFF, None) if !freeforms.is_empty() => ShapeKind::Freeform,
        // A freeform whose path is not read is better left out than drawn as a box; its text stays.
        (0, None) if story.is_none() => return Vec::new(),
        _ => ShapeKind::Rectangle,
    };
    let mut text_room = [0.0; 4];
    if let Some(preset) = &preset {
        text_room = preset.text(w, h);
        match kind {
            ShapeKind::Freeform => {
                preset.keep(&mut extra);
            }
            ShapeKind::RoundedRectangle => extra.corner = preset.adj.first().map(|v| v.clamp(0.0, 50_000.0) as u32),
            _ => {}
        }
    }
    if story.is_some() && kind == ShapeKind::Rectangle {
        kind = ShapeKind::TextBox;
    }
    let mut doc = b.doc.borrow_mut();
    if let Some(part) = story.and_then(|id| doc.parts.get_mut(&id)) {
        part.body = text_body(p, text_room, part.body);
    }
    // Brackets and braces (85 to 88, bracket and brace pairs 185, 186), an arc and callouts without a
    // box are unfilled unless `fFilled` says otherwise, as Word's VML shapetypes for them say
    // (`filled="f"`).
    let unfilled = p.filled == Some(false) || (matches!(sp.spt, 19 | 85..=88 | 185 | 186) && p.filled != Some(true));
    let fill = if kind.is_open() || unfilled { None } else { Some(paint(p)) };
    let stroke = if p.line == Some(false) { None } else { Some(p.line_color.unwrap_or(Rgb::BLACK)) };
    let stroke_width = line_width(p);
    let effects = craft_wordmodel::effects::ShapeEffects { shadow: shadow(p), ..Default::default() }.sanitized();
    let shape = |freeform: Option<craft_wordmodel::freeform::Freeform>, story| InlineObject::Shape {
        kind,
        w,
        h,
        fill: fill.clone(),
        stroke,
        stroke_width,
        float: float.clone(),
        story,
        freeform: freeform.map(std::sync::Arc::new),
        effects,
        extra: extra.clone(),
    };
    // TagCraft: a picture or a pattern fills it.
    let filling = if fill.is_some() { filling(p, w, h, b, pics) } else { None };
    if let Some(filling) = filling.filter(|_| freeforms.len() < 2) {
        let mut whole = shape(freeforms.first().cloned(), story);
        if let InlineObject::Shape { fill, .. } = &mut whole {
            *fill = None;
        }
        return vec![solid(word_shapes::framed::filled(whole, filling), p, w, h, pics)];
    }
    match freeforms.is_empty() {
        true => vec![solid(shape(None, story), p, w, h, pics)],
        false if freeforms.len() == 1 => vec![solid(shape(freeforms.first().cloned(), story), p, w, h, pics)],
        // its text is in the last one, over the others
        false => freeforms.iter().enumerate().map(|(i, f)| shape(Some(f.clone()), story.filter(|_| i + 1 == freeforms.len()))).collect(),
    }
}

/// TagCraft: `shape` with the depth its properties give it.
fn solid(shape: InlineObject, p: &crate::officeart::Props, w: f32, h: f32, pics: &mut Pictures) -> InlineObject {
    match p.block {
        Some(block) => word_shapes::relief::relieved(shape, block.looks(w, h), &mut |png| pics.made(png)),
        None => shape,
    }
}

/// TagCraft: what is drawn in a line of text without a picture: a horizontal rule, or a ready-made shape or
/// WordArt that stands in the line. The text of WordArt is put into `doc`'s parts.
pub(crate) fn in_line(sp: &Sp, w: f32, h: f32, doc: &mut Document, pics: &mut Pictures) -> Vec<InlineObject> {
    let p = &sp.props;
    let Some(standard) = p.rule else {
        // a picture whose data is not there
        if sp.spt == 75 {
            return Vec::new();
        }
        let build = Build { bstore: &[], delay: &[], stories: &HashMap::new(), doc: std::cell::RefCell::new(doc), boxes: Default::default() };
        return leaf(sp, w, h, Float::default(), &build, pics);
    };
    let [height, width] = p.rule_size.map(|v| v.filter(|v| *v > 0).map(|v| (v as f32 / 20.0).clamp(0.0, MAX_PT)));
    let align = match p.rule_align {
        1 => craft_wordmodel::props::Align::Center,
        2 => craft_wordmodel::props::Align::Right,
        _ => craft_wordmodel::props::Align::Left,
    };
    // without a share it is as wide as the line, with one of 0 as wide as it says itself
    let pct = match (p.rule_pct, width) {
        (None, _) | (Some(0), None) => 100.0,
        (Some(tenths), _) => (tenths as f32 / 10.0).min(100.0),
    };
    let rule = craft_wordmodel::connector::HorizontalRule { pct, align, standard };
    vec![InlineObject::Shape {
        kind: ShapeKind::Rectangle,
        w: width.unwrap_or(w),
        h: height.unwrap_or(h),
        fill: (p.filled != Some(false)).then(|| paint(p)),
        stroke: (p.line == Some(true)).then(|| p.line_color.unwrap_or(Rgb::BLACK)),
        stroke_width: line_width(p),
        float: Float::default(),
        story: None,
        freeform: None,
        effects: Default::default(),
        extra: ShapeExtra { hr: Some(rule), ..ShapeExtra::default() },
    }]
}

/// TagCraft: the line round a picture, `w` × `h` points, and the shape it is cut to (`spt`). A picture
/// has a line, or a ground behind it, only where the file says so.
pub(crate) fn picture_frame(p: &crate::officeart::Props, spt: u32, w: f32, h: f32) -> word_shapes::framed::Frame {
    let mut extra = line_look(p);
    let preset = word_shapes::old(spt, w, h, &p.adjust).filter(|s| !matches!(s.name.as_str(), "rect" | "flowChartProcess" | "line") && !s.faces(w, h).is_empty());
    if let Some(preset) = &preset {
        preset.keep(&mut extra);
    }
    word_shapes::framed::Frame {
        shape: preset.map(|_| ShapeKind::Freeform),
        line: (p.line == Some(true)).then(|| p.line_color.unwrap_or(Rgb::BLACK)),
        line_width: line_width(p),
        extra,
        fill: (p.filled == Some(true)).then(|| paint(p)),
        effects: craft_wordmodel::effects::ShapeEffects { shadow: shadow(p), ..Default::default() }.sanitized(),
        ..Default::default()
    }
}

/// Line widths are EMUs; Word's default is 0.75 pt.
fn line_width(p: &crate::officeart::Props) -> f32 {
    p.line_width.map_or(0.75, |e| (e as f32 / 12_700.0).clamp(0.0, 100.0))
}

/// TagCraft: the picture (`fillType` 3), texture (2) or pattern (1) that fills a shape `w` × `h` points.
fn filling(p: &crate::officeart::Props, w: f32, h: f32, b: &Build, pics: &mut Pictures) -> Option<word_shapes::framed::Filling> {
    if !(1..=3).contains(&p.fill_type) {
        return None;
    }
    let media = pics.bse(p.fill_blip?, b.bstore, b.delay)?;
    let whole = word_shapes::framed::Filling::stretched(media, w, h, [0.0; 4], [0.0; 4]);
    if p.fill_type == 1 {
        let (png, crop) = word_shapes::patterns::pictured(pics.media.get(&whole.media)?, inks(p), w, h)?;
        return Some(word_shapes::framed::Filling { media: pics.made(png)?, crop, pattern: true, ..whole });
    }
    Some(word_shapes::framed::Filling { tiled: p.fill_type == 2, ..whole })
}

/// TagCraft: WordArt, as the .docx reader gives it: a text box of its letters, bent by `warp`. The
/// letters fill the box, and the box itself is not drawn.
fn word_art(p: &crate::officeart::Props, warp: &str, text: &str, w: f32, h: f32, float: Float, b: &Build) -> Option<InlineObject> {
    let mut doc = b.doc.borrow_mut();
    if doc.parts.len() >= crate::MAX_PARTS {
        return None;
    }
    let lines = text.lines().filter(|l| !l.trim().is_empty()).count().max(1);
    let line = (p.line != Some(false)).then(|| (p.line_color.unwrap_or(Rgb::BLACK), line_width(p)));
    let props = CharProps {
        font: Some(p.art_font.chars().take(100).collect::<String>()).filter(|f| !f.is_empty()),
        size: Some((h / lines as f32 * 0.75).clamp(8.0, 200.0)),
        bold: p.art_bold.then_some(true),
        italic: p.art_italic.then_some(true),
        color: Some(TextColor::Rgb(p.fill_color.unwrap_or(Rgb::WHITE))),
        text_effects: Some(Box::new(word_shapes::art::look((p.filled != Some(false)).then(|| paint(p)), line, &line_look(p), shadow(p), p.block.map(|b| (b, [w, h]))))),
        ..CharProps::default()
    };
    let blocks = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|line| std::sync::Arc::new(Block::Para(Paragraph::with_text(&line.chars().take(200).collect::<String>(), props.clone()))))
        .collect();
    let id = doc.add_part(PartKind::TextBox, blocks);
    if let Some(part) = doc.parts.get_mut(&id) {
        // Its lines are the file's own.
        part.body = TextBody { anchor: VAlign::Center, inset: Some(word_shapes::unwrapped::mark([0; 4])), ..TextBody::default() };
    }
    Some(InlineObject::Shape {
        kind: ShapeKind::TextBox,
        w,
        h,
        fill: None,
        stroke: None,
        stroke_width: 0.75,
        float,
        story: Some(id),
        freeform: None,
        effects: Default::default(),
        extra: ShapeExtra { warp: word_shapes::art::filling(warp), ..ShapeExtra::default() },
    })
}

/// TagCraft: a shape's line beyond its colour and width: dashes, ends and arrowheads.
fn line_look(p: &crate::officeart::Props) -> ShapeExtra {
    let dash = match p.dash {
        1 => LineDash::SystemDash,
        2 => LineDash::SystemDot,
        3 => LineDash::SystemDashDot,
        4 => LineDash::SystemDashDotDot,
        5 => LineDash::Dot,
        6 => LineDash::Dash,
        7 => LineDash::LongDash,
        8 => LineDash::DashDot,
        9 => LineDash::LongDashDot,
        10 => LineDash::LongDashDotDot,
        _ => LineDash::Solid,
    };
    let size = |v: Option<u32>| match v {
        Some(0) => ArrowSize::Small,
        Some(2) => ArrowSize::Large,
        _ => ArrowSize::Medium,
    };
    let style = |i: usize| {
        let [kind, width, length] = p.heads[i];
        let kind = match kind {
            Some(2) => ArrowKind::Stealth,
            Some(3) => ArrowKind::Diamond,
            Some(4) => ArrowKind::Oval,
            Some(5) => ArrowKind::Arrow,
            _ => ArrowKind::Triangle,
        };
        ArrowStyle { kind, width: size(width), length: size(length) }
    };
    let mut extra = ShapeExtra {
        arrow_start: p.heads[0][0].is_some_and(|k| k != 0),
        arrow_end: p.heads[1][0].is_some_and(|k| k != 0),
        start_style: style(0),
        end_style: style(1),
        dash,
        cap: match p.cap {
            Some(0) => LineCap::Round,
            Some(1) => LineCap::Square,
            _ => LineCap::Flat,
        },
        ..ShapeExtra::default()
    };
    if let Some(c) = word_shapes::framed::Compound::numbered(p.line_style) {
        c.keep(&mut extra);
    }
    // Shapes with no name of their own have round corners where the file does not say.
    match p.join {
        Some(0) => Corner::Bevel.keep(&mut extra),
        Some(1) => Corner::Miter(p.miter.map_or(8.0, |m| m as f32 / 65_536.0)).keep(&mut extra),
        Some(_) => Corner::Round.keep(&mut extra),
        None if p.shape_path.is_some() => Corner::Round.keep(&mut extra),
        None => {}
    }
    extra
}

/// TagCraft: gives the pages of `doc` the fill of the drawing's background shape `sp`.
pub(crate) fn page_background(sp: &crate::officeart::Sp, bstore: &[&[u8]], delay: &[u8], pics: &mut Pictures, doc: &mut Document) {
    let p = &sp.props;
    if p.filled == Some(false) {
        return;
    }
    match paint(p) {
        Fill::Solid { color, .. } => doc.settings.page_color = Some(color),
        fade => word_shapes::fades::keep_page_fade(doc, &fade),
    }
    let Some(media) = p.fill_blip.filter(|_| (1..=3).contains(&p.fill_type)).and_then(|pib| pics.bse(pib, bstore, delay)) else { return };
    let piece = if p.fill_type == 1 { pics.media.get(&media).and_then(|m| word_shapes::patterns::piece(m, inks(p))) } else { None };
    let (media, kind) = match piece {
        Some(png) => (pics.made(png), "tile"),
        None => (Some(media), if p.fill_type == 3 { "frame" } else { "tile" }),
    };
    doc.settings.page_picture = media.map(|media| craft_wordmodel::PagePicture { media, fill_type: kind.into(), title: String::new() });
}

/// TagCraft: the two colours of a pattern, and how see-through each is.
fn inks(p: &crate::officeart::Props) -> [(Rgb, f32); 2] {
    let clear = |opacity: Option<u32>| opacity.map_or(0.0, |o| (100.0 - o as f32 / 655.36).clamp(0.0, 100.0));
    [(p.fill_color.unwrap_or(Rgb::WHITE), clear(p.opacity)), (p.back_color.unwrap_or(Rgb::WHITE), clear(p.back_opacity))]
}

/// TagCraft: a shape's fill: one colour, or a gradient from it to its second colour (`msofillShade`
/// 4 to 7: along a line; 5 and 6 out from the middle). Patterns and pictures are the main colour.
fn paint(p: &crate::officeart::Props) -> Fill {
    let color = p.fill_color.unwrap_or(Rgb::WHITE);
    let clear = |opacity: Option<u32>| opacity.map_or(0.0, |o| (100.0 - o as f32 / 655.36).clamp(0.0, 100.0));
    if !(4..=7).contains(&p.fill_type) {
        return Fill::Solid { color, transparency: clear(p.opacity) };
    }
    let first = GradStop { pos: 0.0, color, transparency: clear(p.opacity) };
    let second = GradStop { pos: 100.0, color: p.back_color.unwrap_or(Rgb::WHITE), transparency: clear(p.back_opacity) };
    let colors = word_shapes::fades::ramp(first, p.shades.iter().map(|(color, at)| (at * 100.0, *color)), second);
    let focus = p.focus.clamp(-100, 100) as f32;
    let (kind, stops) = match p.fill_type {
        5 | 6 => {
            let [l, t, r, b] = p.fill_to.map(|v| v.clamp(0.0, 1.0) * 100.0);
            // From the shape's own outline, or from a rectangle.
            let (shape, to) = if p.fill_type == 6 { (PathShape::Shape, [50.0; 4]) } else { (PathShape::Rect, [l, t, 100.0 - r, 100.0 - b]) };
            (GradientKind::Path { shape, focus: to }, word_shapes::fades::outward(&colors, focus))
        }
        _ => (GradientKind::Linear { angle: word_shapes::fades::angle(p.angle), scaled: p.fill_type == 7 }, word_shapes::fades::along(&colors, focus, p.angle < 0.0)),
    };
    Fill::Gradient(Gradient { stops, kind, tile: None, rot_with_shape: p.fill_turns, flip: GradientFlip::None }.into())
}

/// TagCraft: a shape's shadow, a hard copy of it: 2 pt right and down where the file does not say.
fn shadow(p: &crate::officeart::Props) -> Option<Shadow> {
    if !p.shadow {
        return None;
    }
    let [x, y] = p.shadow_at.map(|v| v.unwrap_or(25_400) as f32 / 12_700.0);
    Some(Shadow {
        color: p.shadow_color.unwrap_or(Rgb(0x80, 0x80, 0x80)),
        transparency: p.shadow_opacity.map_or(0.0, |o| (100.0 - o as f32 / 655.36).clamp(0.0, 100.0)),
        blur: 0.0,
        distance: x.hypot(y),
        angle: y.atan2(x).to_degrees().rem_euclid(360.0),
        rot_with_shape: false,
    })
}

/// TagCraft: how a text box shows its text; `room` is how far in from its frame a ready-made shape
/// keeps it, points.
fn text_body(p: &crate::officeart::Props, room: [f32; 4], body: TextBody) -> TextBody {
    let mut inset = craft_wordmodel::TEXT_BOX_INSET;
    for ((slot, own), room) in inset.iter_mut().zip(p.inset).zip(room) {
        let own = own.filter(|v| *v <= craft_wordmodel::MAX_TEXT_BOX_INSET).unwrap_or(*slot);
        *slot = own.saturating_add((room * 12_700.0) as u32).min(craft_wordmodel::MAX_TEXT_BOX_INSET);
    }
    if p.unwrapped {
        inset = word_shapes::unwrapped::mark(inset);
    }
    TextBody {
        vert: match p.flow {
            Some(1 | 3 | 5) => TextVert::Vert,
            Some(2) => TextVert::Vert270,
            _ => body.vert,
        },
        anchor: match p.anchor {
            Some(1 | 4) => VAlign::Center,
            Some(2 | 5 | 7 | 9) => VAlign::Bottom,
            _ => VAlign::Top,
        },
        inset: (inset != craft_wordmodel::TEXT_BOX_INSET).then_some(inset),
        auto_fit: p.fit,
        ..body
    }
}

/// A group: its members flattened into the group's own coordinate space (nested groups mapped
/// through their child anchors).
fn group(sp: &Sp, members: &[Node], w: f32, h: f32, float: Float, b: &Build, pics: &mut Pictures) -> Option<InlineObject> {
    let [l, t, r, btm] = sp.group_space.unwrap_or([0, 0, 0, 0]);
    let (cw, ch) = ((r as f64 - l as f64) as f32, (btm as f64 - t as f64) as f32);
    let (ch_w, ch_h) = if cw > 0.0 && ch > 0.0 { (cw, ch) } else { (w.max(1.0), h.max(1.0)) };
    let mut children = Vec::new();
    // Map: outer = x0 + inner × s; the top group's space starts at its FSPGR origin.
    members_into(members, (-(l as f32), -(t as f32), 1.0, 1.0), 0, b, pics, &mut children);
    if children.is_empty() {
        return None;
    }
    Some(InlineObject::Group { w, h, float, ch_w, ch_h, children, canvas: None })
}

fn members_into(nodes: &[Node], t: (f32, f32, f32, f32), depth: usize, b: &Build, pics: &mut Pictures, out: &mut Vec<GroupChild>) {
    let (x0, y0, sx, sy) = t;
    let fit = |v: f32| if v.is_finite() { v.clamp(-1e7, 1e7) } else { 0.0 };
    for n in nodes {
        if out.len() >= craft_wordmodel::para::MAX_GROUP_CHILDREN {
            return;
        }
        let sp = n.sp();
        let Some([l, t, r, btm]) = sp.child else { continue };
        let (ox, oy) = (l as f32, t as f32);
        let (ew, eh) = ((r as f64 - l as f64) as f32, (btm as f64 - t as f64) as f32);
        match n {
            Node::Group(_, members) => {
                if depth >= MAX_GROUP_DEPTH {
                    continue;
                }
                let [gl, gt, gr, gb] = sp.group_space.unwrap_or([l, t, r, btm]);
                let (gw, gh) = ((gr as f64 - gl as f64) as f32, (gb as f64 - gt as f64) as f32);
                let (kx, ky) = if gw > 0.0 && gh > 0.0 { (ew / gw, eh / gh) } else { (1.0, 1.0) };
                let nt = (fit(x0 + (ox - gl as f32 * kx) * sx), fit(y0 + (oy - gt as f32 * ky) * sy), fit(sx * kx), fit(sy * ky));
                members_into(members, nt, depth + 1, b, pics, out);
            }
            Node::Shape(sp) => {
                let float = Float { rot: sp.props.rot, flip_h: sp.flip_h(), flip_v: sp.flip_v(), ..Float::default() };
                let (w, h) = (fit(ew * sx).max(0.0), fit(eh * sy).max(0.0));
                for obj in leaf(sp, w, h, float, b, pics) {
                    for part in word_shapes::framed::members(obj, fit(x0 + ox * sx), fit(y0 + oy * sy)) {
                        if out.len() < craft_wordmodel::para::MAX_GROUP_CHILDREN {
                            out.push(part);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod in_line_tests {
    use super::*;

    #[test]
    fn a_horizontal_rule_says_how_much_of_the_line_it_takes() {
        let rule = |set: &dyn Fn(&mut crate::officeart::Props)| {
            let mut props = crate::officeart::Props { rule: Some(true), ..Default::default() };
            set(&mut props);
            let sp = Sp { spid: 1, spt: 1, flags: 0, props, child: None, group_space: None, textbox: false };
            match in_line(&sp, 400.0, 1.5, &mut Document::default(), &mut Pictures::default()).pop() {
                Some(InlineObject::Shape { w, h, extra, .. }) => (w, h, extra.hr.expect("a rule")),
                other => panic!("{other:?}"),
            }
        };
        use craft_wordmodel::props::Align;
        let (w, h, hr) = rule(&|_| {});
        assert_eq!((w, h, hr.pct, hr.align), (400.0, 1.5, 100.0, Align::Left));
        let (_, h, hr) = rule(&|p| (p.rule_pct, p.rule_align, p.rule_size) = (Some(450), 1, [Some(60), None]));
        assert_eq!((h, hr.pct, hr.align), (3.0, 45.0, Align::Center));
        // as wide as it says itself
        let (w, _, _) = rule(&|p| (p.rule_pct, p.rule_size) = (Some(0), [None, Some(2000)]));
        assert_eq!(w, 100.0);
    }
}
