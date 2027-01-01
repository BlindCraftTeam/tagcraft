//! TagCraft: the drawn objects of Word 6.0/95 files: lines, boxes, ellipses, arcs, polygons and
//! text boxes. The character 0x08 anchors one; a PLC of 6-byte entries (`FDOA`) gives, by the
//! anchor's place, where in the WordDocument stream its `DO` is: a 10-byte head (what the place is
//! measured from, the order of drawing), then its parts, each with a 12-byte head of its own (kind,
//! size, place and extent in twips). The parts of a group lie inside the group's, placed from its
//! corner. Text boxes take the stories of the text box PLC in turn.

use std::sync::Arc;

use craft_wordmodel::connector::{ArrowKind, ArrowSize, ArrowStyle, ShapeExtra};
use craft_wordmodel::effects::{Shadow, ShapeEffects};
use craft_wordmodel::fill::Fill;
use craft_wordmodel::freeform::{FreePath, Freeform};
use craft_wordmodel::line_dash::LineDash;
use craft_wordmodel::para::{Anchor, Float, InlineObject, ShapeKind, Wrap};
use craft_wordmodel::props::Rgb;

const CB_FDOA: usize = 6;
const CB_DO: usize = 10;
const CB_HEAD: usize = 12;
/// A group's head and the count of its parts.
const CB_GROUP: usize = 14;
/// Most anchors, and most parts of one drawing, read.
const MAX_ANCHORS: usize = 10_000;
const MAX_PARTS: usize = 4_096;
/// The colour of a shadow.
const SHADOW: Rgb = Rgb(0x80, 0x80, 0x80);
/// Straight pieces an arc is drawn with.
const ARC_PIECES: usize = 24;

/// The bytes of one part, read by offset.
#[derive(Clone, Copy)]
struct Part<'a>(&'a [u8]);

impl Part<'_> {
    fn u16(&self, at: usize) -> u16 {
        self.0.get(at..at + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]))
    }

    /// A length in twips, as points.
    fn pt(&self, at: usize) -> f32 {
        f32::from(self.u16(at) as i16) / 20.0
    }

    /// A colour: red, green, blue, and a byte whose lowest bit says the first is a grey instead, in
    /// 200ths of black.
    fn color(&self, at: usize) -> Rgb {
        match self.0.get(at..at + 4) {
            Some([k, _, _, flag]) if flag & 1 != 0 => {
                let grey = (u32::from(200 - (*k).min(200)) * 255 / 200) as u8;
                Rgb(grey, grey, grey)
            }
            Some([r, g, b, _]) => Rgb(*r, *g, *b),
            _ => Rgb::BLACK,
        }
    }
}

/// How a part's line is drawn: its colour and width (points), `None` for no line; and its dashes.
fn line(p: Part, at: usize) -> (Option<Rgb>, f32, LineDash) {
    let dash = match p.u16(at + 6) {
        1 => LineDash::Dash,
        2 => LineDash::Dot,
        3 => LineDash::DashDot,
        4 => LineDash::LongDashDotDot,
        _ => LineDash::Solid,
    };
    let width = f32::from(p.u16(at + 4).min(2_000)) / 20.0;
    let color = (p.u16(at + 6) != 5).then(|| p.color(at));
    // A line of no width is the thinnest there is.
    (color, if width > 0.0 { width } else { 0.25 }, dash)
}

/// A part's fill: none, its background colour, or a pattern of its two colours as one between them.
fn fill(p: Part, at: usize) -> Option<Fill> {
    let pattern = p.u16(at + 8);
    let (fore, back) = (p.color(at), p.color(at + 4));
    let color = match pattern {
        0 => return None,
        1 => back,
        _ => crate::fmt::pattern_rgb(Some(fore), Some(back), pattern)?,
    };
    Some(Fill::solid(color))
}

/// A part's shadow: none, or a grey copy of it this far to the right and down (twips).
fn shadow(p: Part, at: usize) -> ShapeEffects {
    let (x, y) = (p.pt(at + 2), p.pt(at + 4));
    let shadow = (p.u16(at) != 0 && (x, y) != (0.0, 0.0)).then(|| Shadow {
        color: SHADOW,
        transparency: 0.0,
        blur: 0.0,
        distance: x.hypot(y),
        angle: y.atan2(x).to_degrees().rem_euclid(360.0),
        rot_with_shape: false,
    });
    ShapeEffects { shadow, ..ShapeEffects::default() }
}

/// The head of a line's end: `bits` hold its kind (0 none), then its width and its length.
fn arrow(bits: u16) -> Option<ArrowStyle> {
    let size = |v: u16| match v & 3 {
        0 => ArrowSize::Small,
        2 | 3 => ArrowSize::Large,
        _ => ArrowSize::Medium,
    };
    let kind = match bits & 3 {
        0 => return None,
        1 => ArrowKind::Arrow,
        _ => ArrowKind::Triangle,
    };
    Some(ArrowStyle { kind, width: size(bits >> 2), length: size(bits >> 4) })
}

fn arrows(extra: &mut ShapeExtra, start: u16, end: u16) {
    if let Some(style) = arrow(start) {
        (extra.arrow_start, extra.start_style) = (true, style);
    }
    if let Some(style) = arrow(end) {
        (extra.arrow_end, extra.end_style) = (true, style);
    }
}

/// A shape's look, before it has a place.
struct Look {
    kind: ShapeKind,
    fill: Option<Fill>,
    line: (Option<Rgb>, f32, LineDash),
    extra: ShapeExtra,
    path: Option<FreePath>,
    story: Option<u32>,
    flip: (bool, bool),
    effects: ShapeEffects,
}

impl Look {
    fn new(kind: ShapeKind, line: (Option<Rgb>, f32, LineDash), fill: Option<Fill>) -> Look {
        Look { kind, fill, line, extra: ShapeExtra::default(), path: None, story: None, flip: (false, false), effects: ShapeEffects::default() }
    }

    /// The shape at `x`, `y`, `w` by `h` points, placed as `float` says.
    fn at(self, [x, y, w, h]: [f32; 4], float: &Float) -> InlineObject {
        let mut extra = self.extra;
        extra.dash = self.line.2;
        let freeform = self.path.map(|path| Arc::new(Freeform { w, h, paths: vec![path], ..Freeform::default() }.sanitized()));
        InlineObject::Shape {
            kind: self.kind,
            w,
            h,
            fill: self.fill,
            stroke: self.line.0,
            stroke_width: self.line.1,
            float: Float { x: float.x + x, y: float.y + y, flip_h: self.flip.0, flip_v: self.flip.1, ..float.clone() },
            story: self.story,
            freeform,
            effects: self.effects,
            extra,
        }
    }
}

/// A path through `pts` with the box round it, whose corner the path is then measured from.
fn boxed(mut pts: Vec<[f32; 2]>, closed: bool) -> ([f32; 4], FreePath) {
    let edge = |i: usize, pick: fn(f32, f32) -> f32| pts.iter().map(|p| p[i]).reduce(pick).unwrap_or(0.0);
    let (x, y, right, bottom) = (edge(0, f32::min), edge(1, f32::min), edge(0, f32::max), edge(1, f32::max));
    for p in &mut pts {
        *p = [p[0] - x, p[1] - y];
    }
    ([x, y, right - x, bottom - y], FreePath { pts, closed })
}

/// A line of several pieces: its points are measured from its head's place.
fn polyline(p: Part) -> (Look, [f32; 4]) {
    let bits = p.u16(0x28);
    let closed = bits & 1 != 0;
    let count = usize::from(bits >> 1).min(p.0.len().saturating_sub(0x2A) / 4);
    let pts = (0..count).map(|i| [p.pt(0x2A + 4 * i), p.pt(0x2C + 4 * i)]).collect();
    let (frame, path) = boxed(pts, closed);
    let mut look = Look::new(ShapeKind::Freeform, line(p, 0x0C), fill(p, 0x14).filter(|_| closed));
    arrows(&mut look.extra, p.u16(0x1E), p.u16(0x20));
    look.effects = shadow(p, 0x22);
    look.path = Some(path);
    (look, frame)
}

/// A quarter of an ellipse in a `w` by `h` box. `left` and `up` say which one: which corner of the
/// box the ellipse's centre is in, and so which way the curve bends.
fn arc(w: f32, h: f32, left: bool, up: bool) -> FreePath {
    let (cx, cy) = (if up { 0.0 } else { w }, if left { h } else { 0.0 });
    let from = match (left, up) {
        (false, false) => 180.0_f32,
        (false, true) => 270.0,
        (true, false) => 90.0,
        (true, true) => 0.0,
    };
    let pts = (0..=ARC_PIECES)
        .map(|i| {
            let a = (from + 90.0 * i as f32 / ARC_PIECES as f32).to_radians();
            [cx + w * a.cos(), cy - h * a.sin()]
        })
        .collect();
    FreePath { pts, closed: false }
}

/// The parts of one drawing as shapes, in the order they are drawn. `next_story` gives the next
/// text box's text, told the margin inside the box (twips).
fn shapes(parts: &[u8], float: &Float, next_story: &mut dyn FnMut(u16) -> Option<u32>) -> Vec<InlineObject> {
    let mut out = Vec::new();
    // The corners of the groups the part being read is in.
    let mut corners: Vec<(f32, f32)> = Vec::new();
    let mut at = 0usize;
    for _ in 0..MAX_PARTS {
        let Some(p) = parts.get(at..).filter(|b| b.len() >= CB_HEAD).map(Part) else { break };
        let (kind, cb) = (p.u16(0) & 0xFF, usize::from(p.u16(2)));
        let (x, y, w, h) = (p.pt(4), p.pt(6), p.pt(8).abs(), p.pt(10).abs());
        let (gx, gy) = corners.last().copied().unwrap_or((0.0, 0.0));
        let (x, y) = (gx + x, gy + y);
        if kind == 0 {
            corners.push((x, y));
            at += CB_GROUP;
            continue;
        }
        if cb < CB_HEAD {
            break;
        }
        at += cb;
        let p = Part(p.0.get(..cb).unwrap_or(p.0));
        match kind {
            1 => {
                let (x0, y0, x1, y1) = (p.pt(0x0C), p.pt(0x0E), p.pt(0x10), p.pt(0x12));
                let mut look = Look::new(ShapeKind::Line, line(p, 0x14), None);
                look.effects = shadow(p, 0x20);
                arrows(&mut look.extra, p.u16(0x1C), p.u16(0x1E));
                look.flip = (x0 > x1, y0 > y1);
                out.push(look.at([x + x0.min(x1), y + y0.min(y1), (x1 - x0).abs(), (y1 - y0).abs()], float));
            }
            2 | 3 => {
                let round = p.u16(0x24) & 1 != 0;
                let kind = match (kind, round) {
                    (_, true) => ShapeKind::RoundedRectangle,
                    (2, _) => ShapeKind::TextBox,
                    _ => ShapeKind::Rectangle,
                };
                let mut look = Look::new(kind, line(p, 0x0C), fill(p, 0x14));
                look.effects = shadow(p, 0x1E);
                if p.u16(0) & 0xFF == 2 {
                    look.story = next_story(p.u16(0x26));
                }
                out.push(look.at([x, y, w, h], float));
            }
            // An ellipse is all its shared fields; an arc says after them which quarter it is.
            4 => {
                let mut look = Look::new(ShapeKind::Ellipse, line(p, 0x0C), fill(p, 0x14));
                look.effects = shadow(p, 0x1E);
                out.push(look.at([x, y, w, h], float));
            }
            5 => {
                let sides = p.u16(0x24);
                let mut look = Look::new(ShapeKind::Freeform, line(p, 0x0C), None);
                look.effects = shadow(p, 0x1E);
                look.path = Some(arc(w, h, sides & 0xFF != 0, sides >> 8 != 0));
                out.push(look.at([x, y, w, h], float));
            }
            6 => {
                let (look, [px, py, w, h]) = polyline(p);
                if look.path.as_ref().is_some_and(|path| path.pts.len() > 1) {
                    out.push(look.at([x + px, y + py, w, h], float));
                }
            }
            // A text box with a line that points at what it is about: each has a head of its own,
            // measured from the pair's.
            7 => {
                let text = Part(p.0.get(0x14..0x3C).unwrap_or_default());
                let mut look = Look::new(ShapeKind::TextBox, line(text, 0x0C), fill(text, 0x14));
                look.effects = shadow(text, 0x1E);
                look.story = next_story(text.u16(0x26));
                let frame = [x + text.pt(4), y + text.pt(6), text.pt(8).abs(), text.pt(10).abs()];
                let pointer = Part(p.0.get(0x3C..).unwrap_or_default());
                let (line, [px, py, w, h]) = polyline(pointer);
                if line.path.as_ref().is_some_and(|path| path.pts.len() > 1) {
                    out.push(line.at([x + pointer.pt(4) + px, y + pointer.pt(6) + py, w, h], float));
                }
                out.push(look.at(frame, float));
            }
            8 => {
                corners.pop();
            }
            _ => {}
        }
    }
    out
}

/// The drawn objects of one story, by the CP of their anchors (`cp_base` added, the story's own
/// start), sorted. `next_story` gives each text box in turn the part that holds its text, told the
/// margin inside the box (twips).
pub(crate) fn anchors(word: &[u8], pair: Option<(u32, u32)>, cp_base: u32, next_story: &mut dyn FnMut(u16) -> Option<u32>) -> Vec<(u32, InlineObject)> {
    let Some(plc) = pair.and_then(|(fc, lcb)| word.get(fc as usize..(fc as usize).checked_add(lcb as usize)?)) else { return Vec::new() };
    let n = (plc.len().saturating_sub(4) / (4 + CB_FDOA)).min(MAX_ANCHORS);
    let u32_at = |b: &[u8], at: usize| b.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    // The PLC's own count places its entries, however many of them are read.
    let entries = 4 * (plc.len().saturating_sub(4) / (4 + CB_FDOA) + 1);
    for i in 0..n {
        let (Some(cp), Some(fc)) = (u32_at(plc, 4 * i), u32_at(plc, entries + CB_FDOA * i)) else { break };
        // Each drawing belongs to one anchor.
        if fc == 0 || !seen.insert(fc) {
            continue;
        }
        let Some(head) = word.get(fc as usize..).filter(|b| b.len() >= CB_DO) else { continue };
        let cb = usize::from(u16::from_le_bytes([head[2], head[3]]));
        let Some(parts) = head.get(CB_DO..cb.min(head.len())) else { continue };
        let order = u16::from_le_bytes([head[6], head[7]]);
        let float = Float {
            // The order's bit 13 is set in front of the text and clear behind it.
            wrap: if order & 0x2000 != 0 { Wrap::InFrontOfText } else { Wrap::BehindText },
            h_rel: match head[4] {
                1 => Anchor::Page,
                2 => Anchor::Column,
                _ => Anchor::Margin,
            },
            v_rel: match head[5] {
                1 => Anchor::Page,
                2 => Anchor::Paragraph,
                _ => Anchor::Margin,
            },
            z: u32::from(order & 0x1FFF),
            ..Float::default()
        };
        out.extend(shapes(parts, &float, next_story).into_iter().map(|shape| (cp_base.saturating_add(cp), shape)));
    }
    out.sort_by_key(|(cp, _)| *cp);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(v: &[i16]) -> Vec<u8> {
        v.iter().flat_map(|n| n.to_le_bytes()).collect()
    }

    /// Each shape's kind, place and size.
    fn frames(parts: &[u8]) -> Vec<(ShapeKind, [f32; 4])> {
        let mut story = Some(7);
        shapes(parts, &Float::default(), &mut |_| story.take())
            .iter()
            .map(|o| match o {
                InlineObject::Shape { kind, w, h, float, .. } => (*kind, [float.x, float.y, *w, *h]),
                _ => panic!("not a shape"),
            })
            .collect()
    }

    #[test]
    fn the_parts_of_a_group_are_placed_from_its_corner() {
        // a group at 200, 100 twips with one line in it, its end mark, and a box after it
        let mut parts = words(&[0x1900, 66, 200, 100, 400, 400, 2]);
        parts.extend(words(&[1, 38, 20, 40, 100, 0, 100, 0, 0, 60, 0, 0, 15, 0, 0, 0, 0, 0, 0]));
        parts.extend(words(&[0x0108, 14, 0, 0, 0, 0, 0]));
        parts.extend(words(&[3, 38, 20, 20, 200, 100, 0, 0, 15, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
        assert_eq!(frames(&parts), [(ShapeKind::Line, [11.0, 7.0, 5.0, 3.0]), (ShapeKind::Rectangle, [1.0, 1.0, 10.0, 5.0])]);
    }

    #[test]
    fn a_text_box_takes_the_next_story() {
        let parts = words(&[2, 40, 0, 0, 200, 100, 0, 0, 15, 0, 0, 0, 0, 0, 0, 1, 60, 80, 0, 144]);
        let shape = &shapes(&parts, &Float::default(), &mut |margin| (margin == 144).then_some(7))[0];
        let InlineObject::Shape { kind, story, fill, effects, .. } = shape else { panic!("not a shape") };
        assert_eq!((*kind, *story, fill.is_none()), (ShapeKind::TextBox, Some(7), true));
        assert!(effects.shadow.is_some_and(|s| s.distance == 5.0 && (s.angle - 53.13).abs() < 0.01));
    }

    #[test]
    fn an_arc_runs_between_two_corners_of_its_box() {
        let ends = |left, up| {
            let pts = arc(10.0, 20.0, left, up).pts;
            [pts[0], pts[ARC_PIECES]].map(|p| p.map(|v| v.round()))
        };
        assert_eq!(ends(false, false), [[0.0, 0.0], [10.0, 20.0]]);
        assert_eq!(ends(true, true), [[10.0, 20.0], [0.0, 0.0]]);
        assert_eq!(ends(false, true), [[0.0, 20.0], [10.0, 0.0]]);
        assert_eq!(ends(true, false), [[10.0, 0.0], [0.0, 20.0]]);
    }

    #[test]
    fn an_ellipse_and_an_arc_are_told_apart() {
        let ellipse = words(&[4, 36, 0, 0, 200, 100, 0, 0, 20, 0, -1, 255, 0, 0, 0, 0, 0, 0]);
        assert_eq!(frames(&ellipse), [(ShapeKind::Ellipse, [0.0, 0.0, 10.0, 5.0])]);
        let arc = words(&[5, 38, 0, 0, 200, 100, 0, 0, 20, 0, -1, 255, 0, 0, 0, 0, 0, 0, 1]);
        assert_eq!(frames(&arc), [(ShapeKind::Freeform, [0.0, 0.0, 10.0, 5.0])]);
    }

    #[test]
    fn a_drawing_cut_short_gives_what_is_whole() {
        assert!(frames(&words(&[3, 38, 20, 20])).is_empty());
        assert!(frames(&words(&[3, 0, 20, 20, 200, 100])).is_empty());
        assert_eq!(anchors(&[0; 40], Some((0, 400)), 0, &mut |_| None).len(), 0);
    }
}
