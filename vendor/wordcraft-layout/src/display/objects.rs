use super::options::DisplayOptions;
use word_shapes::edge::Corner;
use super::paint::{Paint, paint_for};
use super::{BezPath, Document, Draw, FaceRef, Graphic, GraphicItem, GraphicKind, InlineObject, PathSeg, Rect, Rgb, ShapeKind, Spin, TextAlign};
use unicode_segmentation::UnicodeSegmentation;
use wordcraft_doc::connector::{ArrowKind, ArrowStyle, LineCap};

/// The draws of a chart or diagram's items inside `rect` (page coordinates). The items were built
/// for the size `g.w` × `g.h` (0: `rect`'s own size), so they are scaled to `rect`; strokes and text
/// by the mean of the two scales.
pub fn graphic_draws(doc: &Document, g: &Graphic, rect: Rect, alpha: f32) -> Vec<Draw> {
    let (sx, sy) = (scale_of(rect.w, g.w), scale_of(rect.h, g.h));
    let k = (sx + sy) / 2.0;
    let inside = |r: &[f32; 4]| Rect::new(rect.x + r[0] * sx, rect.y + r[1] * sy, r[2] * sx, r[3] * sy);
    let joins = |c: char| c.is_whitespace() || wordcraft_doc::math_linear::is_combining(c);
    let db = wordcraft_fonts::FontDb::global();

    // A graphic (SmartArt diagram or chart) should maintain a consistent fallback font family
    // across all its text nodes (#5672). Collect all characters across the graphic that each
    // item's primary font lacks, and find one fallback face that covers them all (or, when
    // unrelated symbols need another face, one fallback face that covers all missing East Asian
    // characters). The serif/sans preference comes from the first text item with a missing
    // character (or the first with a missing East Asian character on the East Asian-only retry),
    // so mixed-style graphics follow that leading label's style across nodes.
    let mut text_resolved: Vec<Option<wordcraft_fonts::word::Resolved>> = Vec::with_capacity(g.items.len());
    let mut diagram_chars: Vec<char> = Vec::new();
    let mut cjk_chars: Vec<char> = Vec::new();
    let mut primary_face: Option<FaceRef> = None;
    let mut cjk_primary_face: Option<FaceRef> = None;
    for it in &g.items {
        if let GraphicItem::Text { text, font, bold, .. } = it {
            let family = font.as_deref().filter(|f| !f.is_empty()).unwrap_or(&doc.settings.minor_font);
            let resolved = wordcraft_fonts::word::resolve(family, *bold, false);
            if resolved.substituted {
                crate::substituted::drawn_instead(family, resolved.face);
            }
            let primary = resolved.face;
            for c in text.chars() {
                if !joins(c) && !primary.covers(c) {
                    if primary_face.is_none() {
                        primary_face = Some(primary);
                    }
                    diagram_chars.push(c);
                    if crate::para::is_east_asian(c) {
                        if cjk_primary_face.is_none() {
                            cjk_primary_face = Some(primary);
                        }
                        cjk_chars.push(c);
                    }
                }
            }
            text_resolved.push(Some(resolved));
        } else {
            text_resolved.push(None);
        }
    }
    let diagram_fallback = if !diagram_chars.is_empty() {
        let prefer_serif = primary_face.is_some_and(|p| p.get().is_serif());
        let exclude = primary_face.map_or(0, |p| p.id());
        db.fallback_for_diagram(&diagram_chars, exclude, prefer_serif).or_else(|| {
            if !cjk_chars.is_empty() {
                let cjk_prefer_serif = cjk_primary_face.is_some_and(|p| p.get().is_serif());
                let cjk_exclude = cjk_primary_face.map_or(0, |p| p.id());
                db.fallback_for_diagram(&cjk_chars, cjk_exclude, cjk_prefer_serif)
            } else {
                None
            }
        })
    } else {
        None
    };

    let mut out = Vec::with_capacity(g.items.len());
    for (i, it) in g.items.iter().enumerate() {
        match it {
            GraphicItem::Shape { rect: r, kind, fill, stroke, stroke_width } => out.push(Draw::Shape {
                rect: inside(r),
                kind: *kind,
                fill: fill.map(Paint::solid),
                stroke: *stroke,
                stroke_width: stroke_width * k,
                effects: Default::default(),
                corner: None,
                dash: Vec::new(),
                cap: Default::default(),
                join: None,
            }),
            GraphicItem::Path { segs, fill, stroke, stroke_width } => {
                let segs = page_segs(segs, |x, y| (rect.x + x * sx, rect.y + y * sy));
                out.push(Draw::Path {
                    segs,
                    fill: fill.map(Paint::solid),
                    stroke: *stroke,
                    stroke_width: stroke_width * k,
                    dash: Vec::new(),
                    cap: Default::default(),
                    join: None,
                })
            }
            GraphicItem::Text { rect: r, angle, .. } if angle.is_finite() && angle.rem_euclid(360.0) != 0.0 => {
                // Turned text is laid out level in its box turned the same way, then turned about
                // the box's center.
                let at = inside(r);
                let (cx, cy) = (at.x + at.w / 2.0, at.y + at.h / 2.0);
                let quarter = ((angle / 90.0).round() as i64).rem_euclid(2) == 1;
                let level = if quarter { Rect::new(cx - at.h / 2.0, cy - at.w / 2.0, at.h, at.w) } else { at };
                let resolved = text_resolved.get(i).copied().flatten();
                let items = text_glyphs(doc, level, it, alpha, k, resolved, diagram_fallback.as_ref());
                if !items.is_empty() {
                    out.push(Draw::Rotated { cx, cy, spin: Spin::new(*angle, false, false), items });
                }
            }
            GraphicItem::Text { rect: r, .. } => {
                let resolved = text_resolved.get(i).copied().flatten();
                out.extend(text_glyphs(doc, inside(r), it, alpha, k, resolved, diagram_fallback.as_ref()));
            }
            GraphicItem::Image { rect: r, media } => out.push(Draw::Image {
                rect: inside(r),
                media: media.clone(),
                crop: [0.0; 4],
                link: None,
                alpha,
                alt: String::new(),
                fx: Default::default(),
                decorative: false,
                cut: Vec::new(),
                tiled: false,
            }),
        }
    }
    out
}

/// Scale from the size `built` points a graphic's items were made for to `len` points; 1 when
/// the built size is unknown (0).
fn scale_of(len: f32, built: f32) -> f32 {
    if built.is_finite() && built > 0.0 && len.is_finite() { (len / built).max(0.0) } else { 1.0 }
}

/// Path segments mapped to page coordinates by `map`, cleaned for the rasterizer and PDF: a segment
/// with a non-finite number is dropped, and so is anything before a move (or after a broken one).
fn page_segs(segs: &[PathSeg], map: impl Fn(f32, f32) -> (f32, f32)) -> Vec<PathSeg> {
    let fin = |p: (f32, f32)| p.0.is_finite() && p.1.is_finite();
    let mut out = Vec::with_capacity(segs.len());
    let mut open = false;
    for s in segs {
        match *s {
            PathSeg::Move(x, y) => {
                let p = map(x, y);
                open = fin(p);
                if open {
                    out.push(PathSeg::Move(p.0, p.1));
                }
            }
            PathSeg::Line(x, y) => {
                let p = map(x, y);
                if open && fin(p) {
                    out.push(PathSeg::Line(p.0, p.1));
                }
            }
            PathSeg::Cubic(a, b, c, d, e, f) => {
                let (p1, p2, p3) = (map(a, b), map(c, d), map(e, f));
                if open && fin(p1) && fin(p2) && fin(p3) {
                    out.push(PathSeg::Cubic(p1.0, p1.1, p2.0, p2.1, p3.0, p3.1));
                }
            }
            PathSeg::Close => {
                if open {
                    out.push(PathSeg::Close);
                }
                open = false;
            }
        }
    }
    out
}

/// A path of clean segments (see [`page_segs`]) as a kurbo path, for the rasteriser and PDF.
/// How a shape looks: its preset `kind`, fill, outline, effects, freeform paths and connector extras.
#[derive(Clone, Copy)]
pub(super) struct ShapeLook<'a> {
    pub kind: ShapeKind,
    pub fill: Option<&'a wordcraft_doc::fill::Fill>,
    pub stroke: Option<Rgb>,
    pub stroke_width: f32,
    pub effects: wordcraft_doc::effects::ShapeEffects,
    pub freeform: Option<&'a wordcraft_doc::freeform::Freeform>,
    pub extra: &'a wordcraft_doc::connector::ShapeExtra,
    /// TagCraft: all the turns it is drawn inside.
    pub spin: Spin,
}

/// The draws of a shape at `rect`: a preset outline, or a freeform's paths (an ink stroke left out
/// under Review › Hide Ink).
pub(super) fn shape_draws(rect: Rect, look: &ShapeLook, opts: &DisplayOptions, out: &mut Vec<Draw>) {
    let ShapeLook { kind, fill, stroke, stroke_width, effects, freeform, extra, spin } = *look;
    if let Some((reflection, note)) = extra.odf_geometry.as_deref().and_then(|n| word_shapes::framed::Reflection::of(n)) {
        let mut extra = extra.clone();
        extra.odf_geometry = (!note.trim().is_empty()).then(|| std::sync::Arc::new(note));
        // Its shadow and glow are not reflected.
        let mut turned = Vec::new();
        shape_draws(rect, &ShapeLook { extra: &extra, effects: Default::default(), ..*look }, opts, &mut turned);
        reflection_draws(rect, reflection, &turned, out);
        return shape_draws(rect, &ShapeLook { extra: &extra, ..*look }, opts, out);
    }
    if stroke.is_some()
        && let Some(compound) = extra.odf_geometry.as_deref().and_then(|n| word_shapes::framed::Compound::of(n))
    {
        return compound_draws(rect, look, compound, opts, out);
    }
    let outline = || bez(&outline_segs(kind, freeform, extra, rect));
    // TagCraft: a line in a gradient of its own: the area it covers, filled.
    if let Some(shade) = extra.outline_fill.as_ref().filter(|f| stroke.is_some() && matches!(f, wordcraft_doc::fill::Fill::Gradient(_)))
        && let Some(paint) = paint_for(shade, rect, &outline, spin)
    {
        let mut plain = extra.clone();
        plain.outline_fill = None;
        let mut draws = Vec::new();
        shape_draws(rect, &ShapeLook { extra: &plain, ..*look }, opts, &mut draws);
        out.extend(draws.into_iter().flat_map(|d| shaded_line(d, &paint, fill.is_none())));
        return;
    }
    // Freeforms are painted across the shape's frame, not each path's bounds.
    let fill = fill.and_then(|f| paint_for(f, rect, &outline, spin));
    if kind.is_open() {
        line_draws(rect, kind, stroke, stroke_width, effects, extra, out);
        return;
    }
    // TagCraft: a ready-made shape the model has no kind for, from its name.
    if kind == ShapeKind::Freeform
        && let Some(preset) = extra.odf_geometry.as_deref().and_then(|note| word_shapes::Preset::from_note(note))
    {
        let faces = preset.faces(rect.w, rect.h);
        let parts = faces.iter().map(|f| Outline { segs: path_segs(&f.path, rect), fill: f.fill, stroke: f.stroke }).collect::<Vec<_>>();
        outline_draws(&parts, rect, look, fill.as_ref(), out);
        return;
    }
    let Some(f) = freeform.filter(|_| kind == ShapeKind::Freeform) else {
        out.push(Draw::Shape {
            rect,
            kind,
            fill,
            stroke,
            stroke_width,
            effects,
            corner: extra.corner,
            dash: extra.dash.pattern_with_cap(stroke_width, extra.cap),
            cap: extra.cap,
            join: corner_of(extra),
        });
        return;
    };
    if f.is_ink() && opts.hide_ink {
        return;
    }
    let width = if stroke_width.is_finite() { stroke_width.clamp(0.0, 200.0) } else { 0.75 };
    let mut outlines: Vec<Outline> = Vec::new();
    for (pts, closed) in f.placed(rect.x, rect.y, rect.w, rect.h) {
        if f.is_ink() || (!closed && fill.is_none() && f.alpha < 1.0) {
            if let Some(color) = stroke {
                let mut pts: Vec<(f32, f32)> = pts.iter().map(|[x, y]| (*x, *y)).collect();
                if closed && let Some(first) = pts.first().copied() {
                    pts.push(first);
                }
                if !closed && !f.is_ink() {
                    let line: Vec<PathSeg> = pts.iter().enumerate().map(|(i, (x, y))| if i == 0 { PathSeg::Move(*x, *y) } else { PathSeg::Line(*x, *y) }).collect();
                    let (start, end) = end_directions(&line);
                    for (on, at, style) in [(extra.arrow_start, start, extra.start_style), (extra.arrow_end, end, extra.end_style)] {
                        out.extend(at.filter(|_| on).and_then(|(tip, dir)| arrowhead(tip, dir, width, style, color)));
                    }
                }
                out.push(Draw::Ink { pts, color, width: width.max(0.25), alpha: f.alpha });
            }
            continue;
        }
        // TagCraft: a path and the holes in it are one to the model, and drawn part by part.
        let mut segs: Vec<PathSeg> = Vec::with_capacity(pts.len() + 1);
        let parts = if closed { word_shapes::apart(&pts) } else { vec![pts.as_slice()] };
        for part in parts {
            segs.extend(part.iter().enumerate().map(|(i, [x, y])| if i == 0 { PathSeg::Move(*x, *y) } else { PathSeg::Line(*x, *y) }));
            if closed {
                segs.push(PathSeg::Close);
            }
        }
        outlines.push(Outline { segs, fill: closed.then_some(0.0), stroke: true });
    }
    outline_draws(&outlines, rect, look, fill.as_ref(), out);
}

/// TagCraft: how the corners of a shape's line look.
fn corner_of(extra: &wordcraft_doc::connector::ShapeExtra) -> Option<Corner> {
    extra.odf_geometry.as_deref().and_then(|n| Corner::of_note(n))
}

/// TagCraft: `d` with its lines painted in `paint`, and the arrowheads of a shape that is `only_lines`.
fn shaded_line(d: Draw, paint: &Paint, only_lines: bool) -> Vec<Draw> {
    let area = |segs: &[PathSeg], width: f32, dash: &[f32], cap: LineCap, join: Option<Corner>| {
        let cap = match cap {
            LineCap::Flat => kurbo::Cap::Butt,
            LineCap::Square => kurbo::Cap::Square,
            LineCap::Round => kurbo::Cap::Round,
        };
        let line = kurbo::Stroke::new(f64::from(path_stroke_width(width))).with_caps(cap);
        let line = join.unwrap_or(Corner::Miter(4.0)).on(line);
        let line = if dash.is_empty() { line } else { line.with_dashes(0.0, dash.iter().map(|v| f64::from(*v))) };
        let path = kurbo::stroke(bez(segs), &line, &kurbo::StrokeOpts::default(), 0.02);
        filled_path(path_segs(&path, Rect::default()), Some(paint.clone()))
    };
    match d {
        Draw::Shape { rect, kind, fill, stroke: Some(_), stroke_width, effects, corner, dash, cap, join } => {
            let extra = wordcraft_doc::connector::ShapeExtra { corner, ..Default::default() };
            let line = area(&outline_segs(kind, None, &extra, rect), stroke_width, &dash, cap, join);
            vec![Draw::Shape { rect, kind, fill, stroke: None, stroke_width, effects, corner, dash, cap, join }, line]
        }
        Draw::Path { segs, fill, stroke: Some(_), stroke_width, dash, cap, join } => {
            let line = area(&segs, stroke_width, &dash, cap, join);
            fill.map(|f| filled_path(segs, Some(f))).into_iter().chain([line]).collect()
        }
        // An arrowhead, beside a line that has no other.
        Draw::Path { segs, fill: Some(Paint::Solid(..)), stroke: None, .. } if only_lines => vec![filled_path(segs, Some(paint.clone()))],
        d => vec![d],
    }
}

fn filled_path(segs: Vec<PathSeg>, fill: Option<Paint>) -> Draw {
    Draw::Path { segs, fill, stroke: None, stroke_width: 0.0, dash: Vec::new(), cap: Default::default(), join: None }
}

/// TagCraft: the outline of a shape at `rect`, a rectangle's too.
fn outline_segs(kind: ShapeKind, freeform: Option<&wordcraft_doc::freeform::Freeform>, extra: &wordcraft_doc::connector::ShapeExtra, rect: Rect) -> Vec<PathSeg> {
    if let Some(f) = freeform.filter(|_| kind == ShapeKind::Freeform) {
        return freeform_segs(f, rect);
    }
    let segs = kind_outline(kind, extra, rect);
    if !segs.is_empty() {
        return segs;
    }
    let (r, b) = (rect.right(), rect.bottom());
    if kind == ShapeKind::Line {
        return vec![PathSeg::Move(rect.x, rect.y), PathSeg::Line(r, b)];
    }
    vec![PathSeg::Move(rect.x, rect.y), PathSeg::Line(r, rect.y), PathSeg::Line(r, b), PathSeg::Line(rect.x, b), PathSeg::Close]
}

fn freeform_segs(f: &wordcraft_doc::freeform::Freeform, rect: Rect) -> Vec<PathSeg> {
    let mut segs = Vec::new();
    for (pts, _) in f.placed(rect.x, rect.y, rect.w, rect.h) {
        for part in word_shapes::apart(&pts) {
            segs.extend(part.iter().enumerate().map(|(i, [x, y])| if i == 0 { PathSeg::Move(*x, *y) } else { PathSeg::Line(*x, *y) }));
            segs.push(PathSeg::Close);
        }
    }
    segs
}

/// TagCraft: one path of a shape, on the page.
struct Outline {
    segs: Vec<PathSeg>,
    /// Filled in the shape's fill, made this much lighter (above 0) or darker (below).
    fill: Option<f32>,
    stroke: bool,
}

/// A path at a shape's frame, on the page.
pub(super) fn path_segs(path: &kurbo::BezPath, rect: Rect) -> Vec<PathSeg> {
    use kurbo::PathEl;
    let at = |p: kurbo::Point| (rect.x + p.x as f32, rect.y + p.y as f32);
    let mut last = kurbo::Point::ZERO;
    path.elements()
        .iter()
        .map(|el| {
            let from = last;
            last = el.end_point().unwrap_or(from);
            match *el {
                PathEl::MoveTo(p) => PathSeg::Move(at(p).0, at(p).1),
                PathEl::LineTo(p) => PathSeg::Line(at(p).0, at(p).1),
                PathEl::QuadTo(c, p) => {
                    let q = kurbo::QuadBez::new(from, c, p).raise();
                    let ((a, b), (c, d), (e, f)) = (at(q.p1), at(q.p2), at(p));
                    PathSeg::Cubic(a, b, c, d, e, f)
                }
                PathEl::CurveTo(p1, p2, p) => {
                    let ((a, b), (c, d), (e, f)) = (at(p1), at(p2), at(p));
                    PathSeg::Cubic(a, b, c, d, e, f)
                }
                PathEl::ClosePath => PathSeg::Close,
            }
        })
        .collect()
}

/// Each point of a path moved by `to`.
pub(super) fn moved(segs: &[PathSeg], to: impl Fn(f32, f32) -> (f32, f32)) -> Vec<PathSeg> {
    segs.iter()
        .map(|s| match *s {
            PathSeg::Move(x, y) => PathSeg::Move(to(x, y).0, to(x, y).1),
            PathSeg::Line(x, y) => PathSeg::Line(to(x, y).0, to(x, y).1),
            PathSeg::Cubic(a, b, c, d, e, f) => {
                let ((a, b), (c, d), (e, f)) = (to(a, b), to(c, d), to(e, f));
                PathSeg::Cubic(a, b, c, d, e, f)
            }
            PathSeg::Close => PathSeg::Close,
        })
        .collect()
}

/// The draws of a shape given as outlines: its shadow and glow behind it, then each path filled and
/// drawn, with arrowheads at the ends of its open ones.
fn outline_draws(parts: &[Outline], rect: Rect, look: &ShapeLook, fill: Option<&Paint>, out: &mut Vec<Draw>) {
    let ShapeLook { stroke, extra, .. } = *look;
    let width = path_stroke_width(look.stroke_width);
    let fx = look.effects.sanitized();
    let fill = fill.filter(|_| parts.iter().any(|p| p.fill.is_some()));
    // The silhouette: what is filled, else the lines. Grown by stretching it about its middle.
    let mut behind = |color: Rgb, alpha: f32, grow: f32, (dx, dy): (f32, f32)| {
        let line = if stroke.is_some() { width / 2.0 } else { 0.0 };
        let (cx, cy) = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
        let stretch = |size: f32| if fill.is_some() && size > 0.0 { ((size + 2.0 * (grow + line)) / size).max(0.0) } else { 1.0 };
        let (sx, sy) = (stretch(rect.w), stretch(rect.h));
        for part in parts.iter().filter(|p| if fill.is_some() { p.fill == Some(0.0) } else { p.stroke && stroke.is_some() }) {
            let segs = moved(&part.segs, |x, y| (cx + (x - cx) * sx + dx, cy + (y - cy) * sy + dy));
            let filled = fill.is_some();
            out.push(Draw::Path {
                segs,
                fill: filled.then_some(Paint::Solid(color, alpha)),
                stroke: (!filled).then_some(color),
                stroke_width: (width + 2.0 * grow).max(0.25),
                dash: Vec::new(),
                cap: extra.cap,
                join: corner_of(extra),
            });
        }
    };
    if let Some(shadow) = fx.shadow {
        // A line has no opacity of its own here: the shadow of one is drawn once.
        let bands = if fill.is_some() { wordcraft_doc::effects::bands(-shadow.blur / 2.0, shadow.blur / 2.0, shadow.opacity()) } else { vec![(0.0, 1.0)] };
        for (grow, alpha) in bands {
            behind(shadow.color, alpha, grow, shadow.offset());
        }
    }
    if let Some(glow) = fx.glow.filter(|_| fill.is_some()) {
        for (grow, alpha) in wordcraft_doc::effects::bands(0.0, glow.size, glow.opacity()) {
            behind(glow.color, alpha, grow, (0.0, 0.0));
        }
    }
    for part in parts {
        let paint = part.fill.and_then(|by| fill.map(|f| f.shaded(by)));
        let line = stroke.filter(|_| part.stroke);
        if paint.is_none() && line.is_none() {
            continue;
        }
        let mut segs = part.segs.clone();
        let mut heads = Vec::new();
        if let Some(color) = line.filter(|_| part.fill.is_none() && (extra.arrow_start || extra.arrow_end)) {
            let (start, end) = end_directions(&segs);
            let mut pull = [(0.0, start.unwrap_or_default().1), (0.0, end.unwrap_or_default().1)];
            for (i, (on, at, style)) in [(extra.arrow_start, start, extra.start_style), (extra.arrow_end, end, extra.end_style)].into_iter().enumerate() {
                if let Some((tip, dir)) = at.filter(|_| on) {
                    pull[i].0 = arrow_inset(width, style, extra.cap);
                    heads.extend(arrowhead(tip, dir, width, style, color));
                }
            }
            shorten_ends(&mut segs, pull);
        }
        out.push(Draw::Path { segs, fill: paint, stroke: line, stroke_width: width, dash: extra.dash.pattern_with_cap(width, extra.cap), cap: extra.cap, join: corner_of(extra) });
        out.extend(heads);
    }
}

/// A place and a unit direction.
type End = ((f32, f32), (f32, f32));

/// Where an open path's start and end are and point: `None` for a closed path, or one that is a dot.
fn end_directions(segs: &[PathSeg]) -> (Option<End>, Option<End>) {
    let mut points: Vec<(f32, f32)> = Vec::with_capacity(segs.len());
    for seg in segs {
        match *seg {
            PathSeg::Move(x, y) if points.is_empty() => points.push((x, y)),
            PathSeg::Line(x, y) => points.push((x, y)),
            PathSeg::Cubic(a, b, c, d, e, f) => points.extend([(a, b), (c, d), (e, f)]),
            PathSeg::Move(..) | PathSeg::Close => return (None, None),
        }
    }
    let toward = |tip: Option<&(f32, f32)>, other: Option<(f32, f32)>| {
        let (tip, from) = (*tip?, other?);
        let (dx, dy) = (tip.0 - from.0, tip.1 - from.1);
        let length = dx.hypot(dy);
        (length.is_finite() && length > f32::EPSILON).then(|| (tip, (dx / length, dy / length)))
    };
    let (first, last) = (points.first(), points.last());
    let after = points.iter().copied().find(|p| Some(p) != first);
    let before = points.iter().rev().copied().find(|p| Some(p) != last);
    (toward(first, after), toward(last, before))
}

// Dash lengths use the effective width used by both path painters.
fn path_stroke_width(width: f32) -> f32 {
    if width.is_finite() && width > 0.0 { width.clamp(0.25, 200.0) } else { 0.75 }
}

/// An arrowhead with its tip at `tip`, pointing along unit vector `dir`: as long and as wide as
/// `style` makes it for a `stroke_width` line ([`ArrowStyle::dims`]). TagCraft: of the kind it says; a
/// diamond and an oval are centred on the line's end, as Word draws them.
fn arrowhead(tip: (f32, f32), (dx, dy): (f32, f32), stroke_width: f32, style: ArrowStyle, color: Rgb) -> Option<Draw> {
    let (len, wide) = style.dims(stroke_width);
    // `back` from the tip along the line, `out` to its side
    let at = |back: f32, out: f32| (tip.0 - dx * back - dy * out, tip.1 - dy * back + dx * out);
    let half = wide / 2.0;
    let corners = match style.kind {
        ArrowKind::Triangle => vec![at(0.0, 0.0), at(len, half), at(len, -half)],
        ArrowKind::Stealth => vec![at(0.0, 0.0), at(len, half), at(len * 0.6, 0.0), at(len, -half)],
        ArrowKind::Diamond => vec![at(-len / 2.0, 0.0), at(0.0, half), at(len / 2.0, 0.0), at(0.0, -half)],
        ArrowKind::Oval => {
            (0..24).map(|i| std::f32::consts::TAU * i as f32 / 24.0).map(|a| at(a.cos() * len / 2.0, a.sin() * half)).collect()
        }
        ArrowKind::Arrow => vec![at(len, half), at(0.0, 0.0), at(len, -half)],
    };
    if corners.iter().any(|(x, y)| !(x.is_finite() && y.is_finite())) {
        return None;
    }
    let open = style.kind == ArrowKind::Arrow;
    let mut segs: Vec<PathSeg> = corners.iter().enumerate().map(|(i, (x, y))| if i == 0 { PathSeg::Move(*x, *y) } else { PathSeg::Line(*x, *y) }).collect();
    if !open {
        segs.push(PathSeg::Close);
    }
    Some(Draw::Path {
        segs,
        fill: (!open).then(|| Paint::solid(color)),
        stroke: open.then_some(color),
        stroke_width: if open { path_stroke_width(stroke_width) } else { 0.0 },
        dash: Vec::new(),
        cap: if open { LineCap::Round } else { LineCap::Flat },
        join: None,
    })
}

/// A line or connector at `rect` (its unflipped frame: flips are the frame's turn), with its
/// arrowheads.
fn line_draws(
    rect: Rect,
    kind: ShapeKind,
    stroke: Option<Rgb>,
    stroke_width: f32,
    effects: wordcraft_doc::effects::ShapeEffects,
    extra: &wordcraft_doc::connector::ShapeExtra,
    out: &mut Vec<Draw>,
) {
    use wordcraft_doc::connector::{connector_segs, end_direction};
    let start_dir = end_direction(kind, rect.w, rect.h, false);
    let end_dir = end_direction(kind, rect.w, rect.h, true);
    // An arrowed end stops inside its head, which the stroke would otherwise stick out of.
    let inset = |on: bool, style| if on && stroke.is_some() { arrow_inset(stroke_width, style, extra.cap) } else { 0.0 };
    let ends = [(inset(extra.arrow_start, extra.start_style), start_dir), (inset(extra.arrow_end, extra.end_style), end_dir)];
    match connector_segs(kind, rect.w, rect.h) {
        Some(segs) => {
            let mut segs: Vec<PathSeg> = segs
                .into_iter()
                .map(|s| match s {
                    PathSeg::Move(x, y) => PathSeg::Move(rect.x + x, rect.y + y),
                    PathSeg::Line(x, y) => PathSeg::Line(rect.x + x, rect.y + y),
                    PathSeg::Cubic(a, b, c, d, e, f) => PathSeg::Cubic(rect.x + a, rect.y + b, rect.x + c, rect.y + d, rect.x + e, rect.y + f),
                    PathSeg::Close => PathSeg::Close,
                })
                .collect();
            shorten_ends(&mut segs, ends);
            let width = path_stroke_width(stroke_width);
            out.push(Draw::Path {
                segs,
                fill: None,
                stroke,
                stroke_width: width,
                dash: extra.dash.pattern_with_cap(width, extra.cap),
                cap: extra.cap,
                join: corner_of(extra),
            });
        }
        None => {
            // A line's frame is its diagonal, top left to bottom right: shortened, it stays one.
            let mut segs = [PathSeg::Move(rect.x, rect.y), PathSeg::Line(rect.right(), rect.bottom())];
            shorten_ends(&mut segs, ends);
            let line = match segs {
                [PathSeg::Move(x0, y0), PathSeg::Line(x1, y1)] => Rect::new(x0.min(x1), y0.min(y1), (x1 - x0).abs(), (y1 - y0).abs()),
                _ => rect,
            };
            out.push(Draw::Shape {
                rect: line,
                kind,
                fill: None,
                stroke,
                stroke_width,
                effects,
                corner: None,
                dash: extra.dash.pattern_with_cap(stroke_width, extra.cap),
                cap: extra.cap,
                join: corner_of(extra),
            });
        }
    }
    let Some(color) = stroke else { return };
    // A line runs from the top-left corner to the bottom-right, as it is drawn (DrawingML's
    // `line`), and so do connectors; flips are the frame's turn.
    let (start, end) = ((rect.x, rect.y), (rect.right(), rect.bottom()));
    for (on, tip, dir, style) in [(extra.arrow_start, start, start_dir, extra.start_style), (extra.arrow_end, end, end_dir, extra.end_style)] {
        if on {
            out.extend(arrowhead(tip, dir, stroke_width, style, color));
        }
    }
}

/// How far short of an arrowhead's tip a line `stroke_width` wide with `cap` ends stops, so that
/// none of its stroke shows outside the head (#6767): where the head is as wide as the stroke,
/// plus what the cap reaches past the end. A head is at least twice as wide as its line, so this
/// is inside the head; never past its base.
fn arrow_inset(stroke_width: f32, style: ArrowStyle, cap: LineCap) -> f32 {
    let width = path_stroke_width(stroke_width);
    let (len, wide) = style.dims(stroke_width);
    // A diamond and an oval are over the line's end, and an open head is its own two lines.
    match style.kind {
        ArrowKind::Diamond | ArrowKind::Oval => return 0.0,
        ArrowKind::Arrow => return width / 2.0,
        ArrowKind::Triangle | ArrowKind::Stealth => {}
    }
    let reach = if cap == LineCap::Flat { 0.0 } else { width / 2.0 };
    (len * width / wide.max(f32::EPSILON) + reach).clamp(0.0, len)
}

/// Draw the path `segs` (a line's or connector's, from its start to its end) short of its ends:
/// each end by its distance, back against its unit direction (where its arrowhead points). An end
/// moves at most half way to its neighbouring point, so the path keeps its shape, and a curve its
/// direction at the end. The two ends of a single straight segment share its length in proportion
/// to their distances instead, so an end without an arrowhead leaves its share to the other.
fn shorten_ends(segs: &mut [PathSeg], [(start, start_dir), (end, end_dir)]: [(f32, (f32, f32)); 2]) {
    let distance = |by: f32| if by.is_finite() { by.max(0.0) } else { 0.0 };
    let (start, end) = (distance(start), distance(end));
    let share = |by: f32| match segs {
        [PathSeg::Move(..), PathSeg::Line(..)] => by / (start + end).max(f32::EPSILON),
        _ => 0.5,
    };
    let (start_share, end_share) = (share(start), share(end));
    let pull = |(x, y): (f32, f32), toward: Option<(f32, f32)>, by: f32, share: f32, (dx, dy): (f32, f32)| {
        let room = toward.map_or(0.0, |(tx, ty)| (tx - x).hypot(ty - y) * share);
        let by = if room.is_finite() { by.min(room) } else { 0.0 };
        (x - dx * by, y - dy * by)
    };
    // The points next to each end, before either moves.
    let after_first = match segs.get(1) {
        Some(PathSeg::Line(x, y) | PathSeg::Cubic(x, y, ..)) => Some((*x, *y)),
        _ => None,
    };
    let before_last = match segs.len().checked_sub(1).map(|i| segs.split_at(i)) {
        Some((_, [PathSeg::Cubic(_, _, x, y, ..)])) => Some((*x, *y)),
        Some((head, [PathSeg::Line(..)])) => match head.last() {
            Some(PathSeg::Move(x, y) | PathSeg::Line(x, y) | PathSeg::Cubic(.., x, y)) => Some((*x, *y)),
            _ => None,
        },
        _ => None,
    };
    if let Some(PathSeg::Move(x, y)) = segs.first_mut() {
        (*x, *y) = pull((*x, *y), after_first, start, start_share, start_dir);
    }
    if let Some(PathSeg::Line(x, y) | PathSeg::Cubic(.., x, y)) = segs.last_mut() {
        (*x, *y) = pull((*x, *y), before_last, end, end_share, end_dir);
    }
}

pub fn seg_path(segs: &[PathSeg]) -> BezPath {
    let mut p = BezPath::new();
    for s in segs {
        match *s {
            PathSeg::Move(x, y) => p.move_to((x as f64, y as f64)),
            PathSeg::Line(x, y) => p.line_to((x as f64, y as f64)),
            PathSeg::Cubic(a, b, c, d, e, f) => p.curve_to((a as f64, b as f64), (c as f64, d as f64), (e as f64, f as f64)),
            PathSeg::Close => p.close_path(),
        }
    }
    p
}

/// One line of a `GraphicItem::Text` in `r`, shaped in its font (the document's body font when
/// unset) and aligned horizontally, centred vertically, at its size times `k`. Characters the font
/// lacks (Chinese in a chart drawn in Calibri's substitute, #4720) are drawn in a fallback face, as
/// in body text: one draw per run of a face, in reading order. Empty when there is nothing to draw,
/// or the item's rectangle or size isn't a finite number (a degenerate scale: `r` itself is always
/// finite, as [`Rect::new`] makes it).
fn text_glyphs(
    doc: &Document,
    r: Rect,
    it: &GraphicItem,
    alpha: f32,
    k: f32,
    resolved: Option<wordcraft_fonts::word::Resolved>,
    diagram_fallback: Option<&std::sync::Arc<wordcraft_fonts::FontFace>>,
) -> Vec<Draw> {
    let GraphicItem::Text { rect, text, size, color, bold, align, font, .. } = it else { return Vec::new() };
    let size = *size * k;
    if !rect.iter().chain([&size]).all(|v| v.is_finite()) {
        return Vec::new();
    }
    let size = size.clamp(1.0, 400.0);
    let resolved = resolved.unwrap_or_else(|| {
        let family = font.as_deref().filter(|f| !f.is_empty()).unwrap_or(&doc.settings.minor_font);
        wordcraft_fonts::word::resolve(family, *bold, false)
    });
    let primary = resolved.face;
    let scale = |f: FaceRef| size / f.upem.max(1.0) as f32;
    let runs: Vec<_> = face_runs(text, primary, *bold, diagram_fallback)
        .into_iter()
        .map(|(face, s)| (face, s, wordcraft_fonts::shape(face.get(), s, &[], |c| c)))
        .filter(|(_, _, shaped)| !shaped.is_empty())
        .collect();
    let width: f32 = runs.iter().map(|(f, _, shaped)| shaped.iter().map(|g| g.x_advance as f32).sum::<f32>() * scale(*f)).sum();
    // The font's own line metrics centre the line, whichever faces draw it.
    let (ascent, descent) = wordcraft_fonts::word::line_metrics(primary.get());
    let baseline = r.y + r.h / 2.0 + (ascent - descent) as f32 * scale(primary) / 2.0;
    let mut pen = match align {
        TextAlign::Left => r.x,
        TextAlign::Center => r.x + (r.w - width) / 2.0,
        TextAlign::Right => r.x + r.w - width,
    };
    let mut out = Vec::with_capacity(runs.len());
    for (face, s, shaped) in runs {
        let k = scale(face);
        let ranges = crate::missing::cluster_ranges(s, &shaped);
        let mut glyphs = Vec::with_capacity(shaped.len());
        for g in &shaped {
            glyphs.push((g.gid, pen + g.x_offset as f32 * k, baseline - g.y_offset as f32 * k));
            pen += g.x_advance as f32 * k;
        }
        // A fallback face is emboldened when it has no bold of its own, as in body text.
        let synth_bold = if face.id() == primary.id() { resolved.synth_bold } else { *bold && face.weight < 600.0 };
        out.push(Draw::Glyphs {
            face,
            size,
            glyphs,
            color: *color,
            alpha,
            synth_bold,
            synth_italic: false,
            text: s.to_string(),
            link: None,
            ranges,
            text_bg: None,
            x_scale: 1.0,
        });
    }
    out
}

/// `text` split into runs of the face that draws them: `primary` where it has the character, else a
/// fallback face. A run the primary lacks takes one face covering all of it when one does (so a
/// Chinese label doesn't mix serif and sans glyphs), else each character its own fallback. Spaces
/// and marks join the preceding run. If that face cannot shape a mark with its base, try a face
/// that draws the whole cluster.
fn face_runs<'a>(
    text: &'a str,
    primary: FaceRef,
    bold: bool,
    diagram_fallback: Option<&std::sync::Arc<wordcraft_fonts::FontFace>>,
) -> Vec<(FaceRef, &'a str)> {
    let joins = |c: char| c.is_whitespace() || wordcraft_doc::math_linear::is_combining(c);
    // (start, end, drawn by `primary`)
    let mut spans: Vec<(usize, usize, bool)> = Vec::new();
    let mut has_marks = false;
    for (i, c) in text.char_indices() {
        let end = i + c.len_utf8();
        let own = primary.covers(c);
        let mark = wordcraft_doc::math_linear::is_combining(c);
        has_marks |= mark;
        match spans.last_mut() {
            Some(last) if last.2 == own || c.is_whitespace() || mark => last.1 = end,
            _ => spans.push((i, end, own)),
        }
    }
    let db = wordcraft_fonts::FontDb::global();
    let df_face_for = |df: &std::sync::Arc<wordcraft_fonts::FontFace>, covered: &[char]| {
        if bold {
            let styled = db.face(&df.family, "Bold");
            if styled.can_style_fallback(df, covered) {
                return FaceRef::of(&styled);
            }
        }
        FaceRef::of(df)
    };
    let mut out: Vec<(FaceRef, &str)> = Vec::with_capacity(spans.len());
    for (start, end, own) in spans {
        let Some(s) = text.get(start..end) else { continue };
        if own {
            out.push((primary, s));
            continue;
        }
        let chars: Vec<char> = s.chars().filter(|c| !joins(*c)).collect();
        // A single SmartArt or chart diagram maintains a consistent fallback face across its labels (#5672).
        if let Some(df) = diagram_fallback
            && chars.iter().all(|c| df.covers(*c))
        {
            out.push((df_face_for(df, &chars), s));
            continue;
        }
        if diagram_fallback.is_none_or(|df| !chars.iter().any(|c| df.covers(*c)))
            && let Some(f) = db.fallback_for_run(&chars, primary.id(), bold, false)
        {
            out.push((FaceRef::of(&f), s));
            continue;
        }
        // No one face has them all: each character in its own fallback, neighbours sharing a face
        // in one run.
        let mut run: Option<(FaceRef, usize)> = None;
        for (i, c) in s.char_indices() {
            let face = if joins(c) {
                None
            } else if let Some(df) = diagram_fallback.filter(|df| df.covers(c)) {
                Some(df_face_for(df, &[c]))
            } else {
                Some(db.fallback_styled(c, primary.id(), bold, false).map(|f| FaceRef::of(&f)).unwrap_or(primary))
            };
            match (run, face) {
                (Some((cur, from)), Some(f)) if f.id() != cur.id() => {
                    out.extend(s.get(from..i).map(|t| (cur, t)));
                    run = Some((f, i));
                }
                (None, f) => run = Some((f.unwrap_or(primary), i)),
                _ => {}
            }
        }
        if let Some((cur, from)) = run {
            out.extend(s.get(from..).map(|t| (cur, t)));
        }
    }
    if !has_marks {
        return out;
    }
    combining_mark_runs(out, primary, bold, |cluster| {
        diagram_fallback.map(|df| {
            let chars: Vec<char> = cluster.chars().collect();
            df_face_for(df, &chars)
        })
    })
}

/// Repair only clusters whose chosen face cannot shape their marks. Keep adjacent clusters on the
/// same face together and leave the original run intact when no whole-cluster face is available.
fn combining_mark_runs(
    runs: Vec<(FaceRef, &str)>,
    primary: FaceRef,
    bold: bool,
    diagram_face: impl Fn(&str) -> Option<FaceRef>,
) -> Vec<(FaceRef, &str)> {
    let mut out = Vec::with_capacity(runs.len());
    for (face, text) in runs {
        let (mut from, mut active) = (0, face);
        for (at, cluster) in text.grapheme_indices(true) {
            let mut chars = cluster.chars();
            let has_base = chars.next().is_some_and(|c| !c.is_whitespace() && !wordcraft_doc::math_linear::is_combining(c));
            let missing_mark = has_base && chars.any(|c| wordcraft_doc::math_linear::is_combining(c) && !face.covers(c));
            let chosen = if missing_mark && !crate::para::draws_all(face, cluster) {
                crate::para::cluster_face(cluster, face, diagram_face(cluster), primary, bold, false).unwrap_or(face)
            } else {
                face
            };
            if chosen.id() != active.id() {
                if from < at {
                    out.push((active, &text[from..at]));
                }
                (from, active) = (at, chosen);
            }
        }
        out.push((active, &text[from..]));
    }
    out
}

/// `items` turned by `spin` about the centre of `rect` (as they are, unturned).
pub(super) fn spun(spin: Spin, rect: Rect, items: Vec<Draw>, out: &mut Vec<Draw>) {
    if spin.is_identity() {
        out.extend(items);
    } else {
        out.push(Draw::Rotated { cx: rect.x + rect.w / 2.0, cy: rect.y + rect.h / 2.0, spin, items });
    }
}

/// TagCraft: set on the picture drawn in `draws`, turned or not: its description, whether it is
/// decoration, the outline it is cut to and whether it is repeated.
fn picture_as(draws: &mut [Draw], set: &mut dyn FnMut(&mut String, &mut bool, &mut Vec<PathSeg>, &mut bool)) {
    for d in draws {
        match d {
            Draw::Image { alt, decorative, cut, tiled, .. } => set(alt, decorative, cut, tiled),
            Draw::Rotated { items, .. } => picture_as(items, set),
            _ => {}
        }
    }
}

/// TagCraft: the outline of `shape` for a picture at `rect` that is cut to it: nothing for a rectangle.
/// A picture that fills a shape lies in the shape's own frame, one with a line round it inside that.
pub(super) fn cut_outline(shape: Option<&InlineObject>, rect: Rect) -> Vec<PathSeg> {
    let Some(InlineObject::Shape { kind, freeform, extra, w, h, float, .. }) = shape else { return Vec::new() };
    // A strip of a reflection is cut to the outline of the whole picture it is part of.
    let scale = if *w > 0.0 { rect.w / w } else { 1.0 };
    let strip = float.z == word_shapes::framed::IN_SHAPE;
    let rect = if strip { Rect::new(rect.x, rect.y + float.y * scale, rect.w, h * scale) } else { rect };
    if let Some(f) = freeform.as_deref().filter(|_| *kind == ShapeKind::Freeform) {
        return freeform_segs(f, rect);
    }
    kind_outline(*kind, extra, rect)
}

/// The outline of a shape of kind `kind` at `rect`: nothing for a rectangle.
fn kind_outline(kind: ShapeKind, extra: &wordcraft_doc::connector::ShapeExtra, rect: Rect) -> Vec<PathSeg> {
    let named = |name: &str| Some(word_shapes::Preset { adj: extra.corner.iter().map(|c| f64::from(*c)).collect(), ..word_shapes::Preset::new(name) });
    let preset = match kind {
        ShapeKind::Freeform => extra.odf_geometry.as_deref().and_then(|note| word_shapes::Preset::from_note(note)),
        ShapeKind::RoundedRectangle => named("roundRect"),
        ShapeKind::Ellipse => named("ellipse"),
        ShapeKind::Frame => named("frame"),
        ShapeKind::Triangle => named("triangle"),
        ShapeKind::RightTriangle => named("rtTriangle"),
        ShapeKind::Diamond => named("diamond"),
        ShapeKind::Star => named("star5"),
        ShapeKind::Heart => named("heart"),
        ShapeKind::Arrow => named("rightArrow"),
        ShapeKind::ArrowLeft => named("leftArrow"),
        ShapeKind::ArrowUp => named("upArrow"),
        ShapeKind::ArrowDown => named("downArrow"),
        _ => None,
    };
    let Some(preset) = preset else { return Vec::new() };
    preset.faces(rect.w, rect.h).iter().filter(|f| f.fill.is_some()).flat_map(|f| path_segs(&f.path, rect)).collect()
}

/// TagCraft: the reflection of a shape at `rect` drawn by `draws`: each strip of it is the lower end of the
/// shape, upside down below it and as faint as it is there.
pub(super) fn reflection_draws(rect: Rect, r: word_shapes::framed::Reflection, draws: &[Draw], out: &mut Vec<Draw>) {
    // Lines go out over the shape's edges.
    const OVER: f32 = 100.0;
    let bottom = rect.y + rect.h;
    for strip in r.strips(1.0) {
        let items: Vec<Draw> = draws.iter().flat_map(|d| faint(d, strip.opacity)).collect();
        // Where the strip is before it is turned over.
        let below = if strip.start > 0.0 { 0.0 } else { OVER };
        let (top, end) = (bottom - rect.h * strip.end, bottom - rect.h * strip.start + below);
        let top = if strip.end >= 1.0 { top - OVER } else { top };
        let clip = Draw::Clip { rect: Rect::new(rect.x - OVER, top, rect.w + 2.0 * OVER, end - top), items };
        let spin = Spin { flip_v: true, ..Spin::default() };
        out.push(Draw::Rotated { cx: rect.x + rect.w / 2.0, cy: bottom + r.distance / 2.0, spin, items: vec![clip] });
    }
}

/// TagCraft: one part of a shape's drawing this much as opaque.
fn faint(d: &Draw, a: f32) -> Vec<Draw> {
    let lines = |segs: &[PathSeg], color: Option<Rgb>, width: f32, dash: &[f32]| -> Vec<Draw> {
        let Some(color) = color else { return Vec::new() };
        let stretches = word_shapes::stretches(&bez(segs), dash);
        stretches.into_iter().map(|pts| Draw::Ink { pts, color, width: path_stroke_width(width), alpha: a }).collect()
    };
    match d {
        Draw::Shape { rect, kind, fill, stroke, stroke_width, dash, corner, .. } => {
            let extra = wordcraft_doc::connector::ShapeExtra { corner: *corner, ..Default::default() };
            let segs = outline_segs(*kind, None, &extra, *rect);
            let mut out = lines(&segs, *stroke, *stroke_width, dash);
            let fill = fill.as_ref().map(|f| f.faded(a));
            out.insert(0, Draw::Path { segs, fill, stroke: None, stroke_width: 0.0, dash: Vec::new(), cap: Default::default(), join: None });
            out
        }
        Draw::Path { segs, fill, stroke, stroke_width, dash, cap, join } => {
            let mut out = lines(segs, *stroke, *stroke_width, dash);
            let fill = fill.as_ref().map(|f| f.faded(a));
            out.insert(0, Draw::Path { segs: segs.clone(), fill, stroke: None, stroke_width: 0.0, dash: Vec::new(), cap: *cap, join: *join });
            out
        }
        Draw::Ink { pts, color, width, alpha } => vec![Draw::Ink { pts: pts.clone(), color: *color, width: *width, alpha: alpha * a }],
        Draw::Line { x0, y0, x1, y1, width, color, stroke, alpha, text_bg } => {
            vec![Draw::Line { x0: *x0, y0: *y0, x1: *x1, y1: *y1, width: *width, color: *color, stroke: *stroke, alpha: alpha * a, text_bg: *text_bg }]
        }
        Draw::Fill { rect, color, alpha, text_bg } => vec![Draw::Fill { rect: *rect, color: *color, alpha: alpha * a, text_bg: *text_bg }],
        Draw::Art { path, fx, color, alpha, text_bg, bold } => {
            vec![Draw::Art { path: path.clone(), fx: fx.clone(), color: *color, alpha: alpha * a, text_bg: *text_bg, bold: *bold }]
        }
        // Letters as their outlines: they are read where they are, not in what mirrors them.
        Draw::Glyphs { face, size, glyphs, color, alpha, synth_bold, synth_italic, x_scale, .. } => {
            if *alpha <= 0.0 {
                return Vec::new();
            }
            let path = crate::wordart::glyph_path(face, *size, glyphs, *synth_italic, *x_scale);
            if path.elements().is_empty() && face.has_color_glyphs() {
                let mut glyphs = d.clone();
                if let Draw::Glyphs { alpha, link, .. } = &mut glyphs {
                    *alpha *= a;
                    *link = None;
                }
                return vec![glyphs];
            }
            let mut fx = Box::default();
            let bold = if *synth_bold { crate::wordart::embolden(&mut fx, *color, *size) } else { 0.0 };
            vec![Draw::Art { path, fx, color: *color, alpha: alpha * a, text_bg: None, bold }]
        }
        Draw::Image { alpha, .. } => {
            let mut picture = d.clone();
            if let Draw::Image { alpha: own, link, .. } = &mut picture {
                *own = alpha * a;
                *link = None;
            }
            vec![picture]
        }
        Draw::Figure { draws, .. } => draws.iter().flat_map(|d| faint(d, a)).collect(),
        Draw::Turned { x, y, turn, items } => vec![Draw::Turned { x: *x, y: *y, turn: *turn, items: items.iter().flat_map(|d| faint(d, a)).collect() }],
        Draw::Rotated { cx, cy, spin, items } => {
            vec![Draw::Rotated { cx: *cx, cy: *cy, spin: *spin, items: items.iter().flat_map(|d| faint(d, a)).collect() }]
        }
        Draw::Clip { rect, items } => vec![Draw::Clip { rect: *rect, items: items.iter().flat_map(|d| faint(d, a)).collect() }],
        // Marks are only for the screen.
        Draw::Mark { .. } | Draw::MarkText { .. } => Vec::new(),
    }
}

/// `segs` as a path.
fn bez(segs: &[PathSeg]) -> BezPath {
    let mut path = BezPath::new();
    for seg in segs {
        let p = |x: f32, y: f32| kurbo::Point::new(f64::from(x), f64::from(y));
        match *seg {
            PathSeg::Move(x, y) => path.move_to(p(x, y)),
            // (a path has to start somewhere)
            _ if path.elements().is_empty() => {}
            PathSeg::Line(x, y) => path.line_to(p(x, y)),
            PathSeg::Cubic(a, b, c, d, x, y) => path.curve_to(p(a, b), p(c, d), p(x, y)),
            PathSeg::Close => path.close_path(),
        }
    }
    path
}

/// TagCraft: a shape whose outline is several lines side by side: what it is filled with, then each
/// line, the shape made as much larger or smaller as the line is out from its outline.
fn compound_draws(rect: Rect, look: &ShapeLook, compound: word_shapes::framed::Compound, opts: &DisplayOptions, out: &mut Vec<Draw>) {
    let mut extra = look.extra.clone();
    extra.odf_geometry = extra.odf_geometry.as_deref().map(|n| std::sync::Arc::new(word_shapes::framed::Compound::without(n)));
    let width = path_stroke_width(look.stroke_width);
    if !look.kind.is_open() && (look.fill.is_some() || !look.effects.is_empty()) {
        shape_draws(rect, &ShapeLook { stroke: None, extra: &extra, ..*look }, opts, out);
    }
    for (at, part) in compound.lines() {
        let by = width * (0.5 - at);
        let frame = if look.kind.is_open() {
            // Beside each other, across the line's direction, from the top or the left.
            let by = if rect.h > rect.w { -by } else { by } / rect.w.hypot(rect.h).max(0.01);
            Rect::new(rect.x + rect.h * by, rect.y - rect.w * by, rect.w, rect.h)
        } else {
            Rect::new(rect.x - by, rect.y - by, (rect.w + 2.0 * by).max(0.0), (rect.h + 2.0 * by).max(0.0))
        };
        let line = ShapeLook { fill: None, stroke_width: width * part, effects: Default::default(), extra: &extra, ..*look };
        shape_draws(frame, &line, opts, out);
    }
}

/// A picture, shape or group drawn in `rect` (its unturned frame), turned by its own spin about
/// the rect's centre; a group's members are turned inside it. `outer` is the spin it is already
/// drawn inside (its group's). Nothing for anything else.
pub(super) fn object_draws(doc: &Document, o: &InlineObject, rect: Rect, outer: Spin, alpha: f32, opts: &DisplayOptions, link: Option<&str>, out: &mut Vec<Draw>) {
    let own = o.frame().map(|(_, _, f)| f.spin()).unwrap_or_default();
    match o {
        InlineObject::Image { media, crop, alt, fx, .. } => {
            let alpha = alpha * fx.opacity();
            let decorative = o.is_decorative();
            spun(
                own,
                rect,
                vec![Draw::Image {
                    rect,
                    media: media.clone(),
                    crop: *crop,
                    link: link.map(str::to_owned),
                    alpha,
                    alt: alt.clone(),
                    fx: *fx,
                    decorative,
                    cut: Vec::new(),
                    tiled: false,
                }],
                out,
            )
        }
        InlineObject::Shape { kind, fill, stroke, stroke_width, effects, freeform, extra, .. } => {
            let effects = effects_in(*effects, own.within(outer));
            let mut items = Vec::new();
            shape_draws(
                rect,
                &ShapeLook {
                    kind: *kind,
                    fill: fill.as_ref(),
                    stroke: *stroke,
                    stroke_width: *stroke_width,
                    effects,
                    freeform: freeform.as_deref(),
                    extra,
                    spin: own.within(outer),
                },
                opts,
                &mut items,
            );
            match crate::shape_figure_alt(o) {
                // A described shape is one figure with its description (tagged PDF).
                Some(alt) => {
                    let mut draws = Vec::new();
                    spun(own, rect, items, &mut draws);
                    out.push(Draw::Figure { alt: alt.to_string(), kind: None, draws })
                }
                None => spun(own, rect, items, out),
            }
        }
        InlineObject::Group { .. } => {
            let mut members = Vec::new();
            let parts: Vec<(Rect, &InlineObject)> = o
                .group_rects(rect.x, rect.y, rect.w, rect.h)
                .into_iter()
                .filter(|(_, c)| !c.frame().is_some_and(|(_, _, f)| f.hidden))
                .map(|([x, y, w, h], c)| (Rect::new(x, y, w, h), c))
                .collect();
            // TagCraft: what each is described as; the shape a picture is cut to; and the link of a
            // group that is one picture and its frame.
            let told = crate::floats::described(o, &parts);
            let one = parts.iter().filter(|(_, c)| matches!(c, InlineObject::Image { .. }) && !c.is_decorative()).count() == 1;
            for (i, (at, c)) in parts.iter().enumerate() {
                let from = members.len();
                object_draws(doc, c, *at, own.within(outer), alpha, opts, link.filter(|_| one), &mut members);
                let (text, skip) = told.get(i).cloned().unwrap_or_default();
                let place = crate::floats::cut_by(c, parts.get(i + 1).map(|(_, next)| *next)).map(|by| (by, parts[i + 1].0));
                let tile = c.frame().is_some_and(|(_, _, f)| f.z == word_shapes::framed::TILED);
                if matches!(c, InlineObject::Image { .. }) {
                    picture_as(&mut members[from..], &mut |alt, decorative, cut, tiled| {
                        (*alt, *decorative, *tiled) = (text.clone(), skip, tile);
                        *cut = cut_outline(place.map(|(by, _)| by), *at);
                    });
                } else if !text.is_empty() && crate::shape_figure_alt(c).is_none() {
                    let draws = members.split_off(from);
                    members.push(Draw::Figure { alt: text, kind: None, draws });
                }
            }
            match o.canvas_style() {
                // A Drawing Canvas: its background and outline, then its members clipped to its
                // frame, all inside its turn.
                Some(c) => spun(own, rect, vec![canvas_background(rect, c), Draw::Clip { rect, items: members }], out),
                None => spun(own, rect, members, out),
            }
        }
        // Native ink in a group (kept opaque): drawn as drawing-level ink is, from its pictures.
        InlineObject::Graphic { graphic, .. } if graphic.kind == GraphicKind::Ink => {
            let (sx, sy) = (scale_of(rect.w, graphic.w), scale_of(rect.h, graphic.h));
            let items = graphic
                .items
                .iter()
                .filter_map(|it| match it {
                    GraphicItem::Image { rect: r, media } => Some(Draw::Image {
                        rect: Rect::new(rect.x + r[0] * sx, rect.y + r[1] * sy, r[2] * sx, r[3] * sy),
                        media: media.clone(),
                        crop: [0.0; 4],
                        link: None,
                        alpha,
                        alt: String::new(),
                        fx: Default::default(),
                        decorative: false,
                        cut: Vec::new(),
                        tiled: false,
                    }),
                    _ => None,
                })
                .collect();
            spun(own, rect, items, out)
        }
        // TagCraft: a chart or a diagram in a group.
        InlineObject::Graphic { graphic, alt, .. } => {
            let mut draws = Vec::new();
            spun(own, rect, graphic_draws(doc, graphic, rect, alpha), &mut draws);
            out.push(Draw::Figure { alt: alt.clone(), kind: Some(graphic.kind), draws })
        }
        _ => {}
    }
}

/// A shape's `effects` as drawn turned by `spin` (all the turns it is drawn inside): glows and
/// soft edges turn with the shape, and so does a shadow's offset when it rotates with the shape
/// (`rotWithShape`); one that doesn't keeps its direction on the page, so its angle is turned back.
pub(crate) fn effects_in(effects: wordcraft_doc::effects::ShapeEffects, spin: Spin) -> wordcraft_doc::effects::ShapeEffects {
    let mut e = effects;
    if let Some(s) = e.shadow.as_mut().filter(|s| !s.rot_with_shape && !spin.is_identity()) {
        let a = s.angle.to_radians();
        let (dx, dy) = spin.unapply(0.0, 0.0, a.cos(), a.sin());
        s.angle = wordcraft_geom::normalize_degrees(dy.atan2(dx).to_degrees());
    }
    e
}

/// Where inline object `obj` is drawn, given its cluster's box (`adv` wide at `cx`, reaching
/// `obj_h` above the baseline and `obj_d` below it): inside the room kept for its effects.
/// A rotated one's unrotated frame, centred in that room.
///
/// `line` is the room a horizontal rule is placed in, from `cx`; `modern`: Word 2013+ layout
/// (see [`wordcraft_doc::para::Float::line_pad`]).
pub(crate) fn inline_rect(obj: Option<&InlineObject>, cx: f32, base: f32, adv: f32, (obj_h, obj_d): (f32, f32), line: f32, modern: bool) -> Rect {
    let frame = obj.and_then(InlineObject::frame);
    let [l, t, r, b] = frame.map_or([0.0; 4], |(_, _, float)| float.effect_extent());
    // Lowered further than its height, it is drawn with its top on the baseline (Word).
    let room = Rect::new(cx + l, base - obj_h.max(0.0) + t, (adv - l - r).max(0.0), (obj_h + obj_d - t - b).max(0.0));
    // A horizontal rule is as wide as its share of the paragraph's width, whatever narrows its
    // line, and is placed by its alignment in what the line has left: it runs past the margin
    // beside a float or a first-line indent, as in Word (see `ParaLayout::rule_room`).
    if let Some(InlineObject::Shape { w, extra, .. }) = obj
        && let Some(hr) = extra.hr
    {
        let rw = hr.width(room.w, *w);
        return Rect::new(hr.left(room.x, line, rw), room.y, rw, room.h);
    }
    let Some((w, h, float)) = frame.filter(|(_, _, f)| f.rot != 0.0) else { return room };
    // The room is what the line kept for the turned frame: undo that.
    let (w, h) = (wordcraft_geom::finite(w).clamp(1.0, 4000.0), wordcraft_geom::finite(h).clamp(1.0, 4000.0));
    let bw = w + 2.0 * float.line_pad(w, h, modern).0;
    let k = if bw > 0.0 { room.w / bw } else { 1.0 };
    let (fw, fh) = (w * k, h * k);
    Rect::new(room.x + (room.w - fw) / 2.0, room.y + (room.h - fh) / 2.0, fw, fh)
}

/// A Drawing Canvas's background and outline over its frame `rect`.
fn canvas_background(rect: Rect, c: &wordcraft_doc::para::CanvasStyle) -> Draw {
    Draw::Shape {
        rect,
        kind: ShapeKind::Rectangle,
        fill: c.fill.as_ref().and_then(|f| paint_for(f, rect, &BezPath::new, Spin::default())),
        stroke: c.stroke,
        stroke_width: c.stroke_width,
        effects: Default::default(),
        corner: None,
        dash: Vec::new(),
        cap: Default::default(),
        join: None,
    }
}

