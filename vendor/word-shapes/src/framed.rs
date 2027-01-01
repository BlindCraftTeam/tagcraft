//! Pictures that are more than a plain rectangle: with a line round them, cut to a shape, with a
//! shadow, or filling a shape. The model's picture has none of these, and its shape can't be filled
//! with one, so such a picture is a group of the parts drawn over each other: what is behind it, the
//! picture, its line. The layout cuts a picture marked [`IN_SHAPE`] to the outline of the group's next
//! member, and repeats one marked [`TILED`] over it.

use craft_wordmodel::connector::ShapeExtra;
use craft_wordmodel::effects::ShapeEffects;
use craft_wordmodel::fill::Fill;
use craft_wordmodel::freeform::Freeform;
use craft_wordmodel::line_dash::LineDash;
use craft_wordmodel::para::{Float, GroupChild, InlineObject, ShapeKind};
use craft_wordmodel::props::Rgb;
use std::sync::Arc;

/// Orders among floating objects no file gives, on a picture in a group (where the order says nothing).
pub const IN_SHAPE: u32 = 0x7A67_0001;
pub const TILED: u32 = 0x7A67_0002;

/// The rest of such a picture.
#[derive(Clone, Debug, Default)]
pub struct Frame {
    /// The shape it is cut to: `None` for its own rectangle.
    pub shape: Option<ShapeKind>,
    pub freeform: Option<Arc<Freeform>>,
    pub line: Option<Rgb>,
    pub line_width: f32,
    /// How the line is drawn, and what else says the shape ([`crate::Preset::note`]).
    pub extra: ShapeExtra,
    /// Behind the picture, where it is see-through.
    pub fill: Option<Fill>,
    /// The shadow and glow behind it.
    pub effects: ShapeEffects,
    /// A line of its own on each side (top, left, bottom, right), of a picture that is not cut.
    pub sides: [Option<Side>; 4],
    pub reflection: Option<Reflection>,
}

/// The picture upside down below itself, fading out downwards.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reflection {
    /// How much of the paper it covers at its top and at its end, of 1.
    pub opacity: [f32; 2],
    /// How much of the picture it shows, of 1.
    pub size: f32,
    /// How far below the picture it starts, points.
    pub distance: f32,
}

/// One strip of a reflection: where it starts and ends, of the picture's height from the reflection's top,
/// and how opaque it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strip {
    pub start: f32,
    pub end: f32,
    pub opacity: f32,
}

const REFLECTION_NOTE: &str = "reflection ";

impl Reflection {
    /// It fades in this many steps.
    const STEPS: usize = 24;

    /// The strips it is drawn in, of something that is itself this opaque. They lie over each other, all
    /// from the reflection's stronger end and each one longer than the last, so no line shows between
    /// them, as it would where one ended and the next began; together they cover the paper as much as
    /// the reflection does there.
    pub fn strips(self, opaque: f32) -> Vec<Strip> {
        let size = if self.size.is_finite() { self.size.clamp(0.0, 1.0) } else { 0.0 };
        let part = size / Self::STEPS as f32;
        // How much of the paper is covered at a step, counted from the stronger end.
        let up = self.opacity[1] > self.opacity[0];
        let [from, to] = if up { [self.opacity[1], self.opacity[0]] } else { self.opacity };
        let covers = |step: usize| {
            let faded = (step as f32 + 0.5) / Self::STEPS as f32;
            let of = (from + (to - from) * faded).clamp(0.0, 1.0) * opaque;
            if step < Self::STEPS && of >= 0.004 { of } else { 0.0 }
        };
        let strip = |step: usize| {
            let (here, next) = (covers(step), covers(step + 1));
            let long = part * (step + 1) as f32;
            let (start, end) = if up { (size - long, size) } else { (0.0, long) };
            (part > 0.0 && here > next).then(|| Strip { start, end, opacity: 1.0 - (1.0 - here) / (1.0 - next) })
        };
        (0..Self::STEPS).filter_map(strip).collect()
    }

    /// Keep it with a shape, whose note may hold a preset.
    pub fn keep(self, extra: &mut ShapeExtra) {
        let shape = extra.odf_geometry.as_deref().map(String::as_str).unwrap_or("");
        let Reflection { opacity: [from, to], size, distance } = self;
        extra.odf_geometry = Some(Arc::new(format!("{shape}\n{REFLECTION_NOTE}{from} {to} {size} {distance}")));
    }

    /// The one a shape's note tells of, and the note without it.
    pub fn of(note: &str) -> Option<(Reflection, String)> {
        let line = note.lines().skip(1).find(|l| l.starts_with(REFLECTION_NOTE))?;
        let mut parts = line[REFLECTION_NOTE.len()..].split(' ').map(|v| v.parse::<f32>().ok().filter(|v| v.is_finite()));
        let mut next = || parts.next().flatten();
        let reflection = Reflection { opacity: [next()?, next()?], size: next()?, distance: next()? };
        Some((reflection, note.lines().filter(|l| *l != line).collect::<Vec<_>>().join("\n")))
    }

    /// Its parts, each a strip of `picture`, cut to `outline` (mirrored) where the picture is.
    pub fn parts(self, picture: &InlineObject, outline: Option<&InlineObject>) -> Vec<GroupChild> {
        let InlineObject::Image { media, w, h, crop, fx, .. } = picture else { return Vec::new() };
        let seen = 1.0 - crop[1] - crop[3];
        let mut out = Vec::new();
        for Strip { start, end, opacity } in self.strips(fx.opacity()) {
            let mut fx = *fx;
            fx.transparency = ((1.0 - opacity) * 100_000.0) as i32;
            let mut float = Float { flip_v: true, z: if outline.is_some() { IN_SHAPE } else { 0 }, ..Float::default() };
            float.alt.decorative = true;
            let crop = [crop[0], crop[1] + seen * (1.0 - end), crop[2], crop[3] + seen * start];
            let strip = InlineObject::Image { media: media.clone(), w: *w, h: h * (end - start), alt: String::new(), float, crop, fx, ole: None };
            out.push(GroupChild { link: None, x: 0.0, y: h + self.distance + h * start, obj: strip });
            if let Some(outline) = outline {
                let mut cut = outline.clone();
                if let Some(f) = cut.float_mut() {
                    // The strip is turned over where it is, its outline with it: before that, the
                    // whole picture's outline starts this far below the strip's top; the layout cuts it there.
                    (f.flip_v, f.z, f.y) = (true, IN_SHAPE, h * end - h);
                }
                out.push(GroupChild { link: None, x: 0.0, y: h + self.distance, obj: cut });
            }
        }
        out
    }
}

/// The line along one side of a picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Side {
    pub color: Rgb,
    /// Of all its lines and the gaps between them.
    pub width: f32,
    pub dash: LineDash,
    pub compound: Option<Compound>,
}

impl Side {
    /// A line of one of Word's kinds of border ([MS-DOC] §2.9.17 BrcType), `width` points wide as the
    /// file gives it: the width of each line, of the thick one, or of the gap.
    pub fn numbered(brc_type: u8, width: f32, color: Rgb) -> Side {
        let (compound, width) = match brc_type {
            0x03 => (Some(Compound::Double), 3.0 * width),
            0x0A => (Some(Compound::Triple), 5.0 * width),
            0x0B => (Some(Compound::ThinThick), width + 1.5),
            0x0C => (Some(Compound::ThickThin), width + 1.5),
            0x0D => (Some(Compound::Triple), width + 3.0),
            0x0E => (Some(Compound::ThinThick), 2.0 * width),
            0x0F => (Some(Compound::ThickThin), 2.0 * width),
            0x10 => (Some(Compound::Triple), 3.0 * width),
            0x11 => (Some(Compound::ThinThick), width + 2.25),
            0x12 => (Some(Compound::ThickThin), width + 2.25),
            0x13 => (Some(Compound::Triple), 2.0 * width + 3.0),
            _ => (None, if brc_type == 0x02 { width.max(1.5) } else { width }),
        };
        let dash = match brc_type {
            0x06 => LineDash::SystemDot,
            0x07 | 0x16 => LineDash::SystemDash,
            0x08 | 0x17 => LineDash::SystemDashDot,
            0x09 => LineDash::SystemDashDotDot,
            _ => LineDash::Solid,
        };
        Side { color, width, dash, compound }
    }
}

impl Frame {
    /// A frame of the lines on a picture's sides (top, left, bottom, right): one line round it all when
    /// they are the same. `sides` name their lines from the top and the left.
    pub fn of_sides(sides: [Option<Side>; 4]) -> Frame {
        let [top, left, bottom, right] = sides;
        // From the outside in.
        let turned = |side: Option<Side>| {
            side.map(|s| {
                let compound = s.compound.map(|c| match c {
                    Compound::ThickThin => Compound::ThinThick,
                    Compound::ThinThick => Compound::ThickThin,
                    same => same,
                });
                Side { compound, ..s }
            })
        };
        let sides = [top, left, turned(bottom), turned(right)];
        match &sides[0] {
            Some(one) if sides.iter().all(|s| s.as_ref() == Some(one)) => {
                let mut extra = ShapeExtra { dash: one.dash.clone(), ..ShapeExtra::default() };
                if let Some(c) = one.compound {
                    c.keep(&mut extra);
                }
                Frame { line: Some(one.color), line_width: one.width, extra, ..Frame::default() }
            }
            _ => Frame { sides, ..Frame::default() },
        }
    }

    /// Whether there is a line round it, or along a side.
    pub fn has_line(&self) -> bool {
        self.line.is_some() || self.sides.iter().any(Option::is_some)
    }

    fn is_plain(&self) -> bool {
        self.sides.iter().all(Option::is_none) && self.shape.is_none() && self.line.is_none() && self.fill.is_none() && self.effects.is_empty() && self.reflection.is_none()
    }
}

/// What says how a shape `w` × `h` points looks, for one that is `grow` larger on every side: the corners
/// of a rounded rectangle keep their middles.
fn widened(extra: &ShapeExtra, w: f32, h: f32, grow: f32) -> ShapeExtra {
    let mut out = extra.clone();
    let preset = extra.odf_geometry.as_deref().and_then(|n| crate::Preset::from_note(n));
    if let Some(mut preset) = preset.filter(|p| p.name == "roundRect" && grow > 0.0) {
        let side = f64::from(w.min(h)).max(0.01);
        if let Some(adj) = preset.adj.first_mut() {
            let round = adj.clamp(0.0, 50_000.0) / 100_000.0 * side;
            *adj = (round + f64::from(grow)) / (side + 2.0 * f64::from(grow)) * 100_000.0;
        }
        preset.keep(&mut out);
    }
    out
}

/// `picture` with `frame` round it: itself when there is nothing to add. The line goes round the
/// outside of the picture. An inline one keeps room for its line when `room` (a file that says how
/// much room it takes has said so already).
pub fn framed(picture: InlineObject, frame: Frame, room: bool) -> InlineObject {
    let InlineObject::Image { media, w, h, alt, float, crop, fx, ole } = picture else { return picture };
    if frame.is_plain() || w <= 0.0 || h <= 0.0 {
        return InlineObject::Image { media, w, h, alt, float, crop, fx, ole };
    }
    let width = if frame.line.is_some() { frame.line_width.max(0.0) } else { 0.0 };
    let shape = |grow: f32, fill: Option<Fill>, line: Option<Rgb>, effects: ShapeEffects| GroupChild {
        link: None,
        x: -grow,
        y: -grow,
        obj: InlineObject::Shape {
            kind: frame.shape.unwrap_or(ShapeKind::Rectangle),
            w: w + 2.0 * grow,
            h: h + 2.0 * grow,
            fill,
            stroke: line,
            stroke_width: width,
            float: Float::default(),
            story: None,
            freeform: frame.freeform.clone(),
            effects,
            extra: widened(&frame.extra, w, h, grow),
        },
    };
    let mut children = Vec::with_capacity(3);
    if frame.fill.is_some() || !frame.effects.is_empty() {
        // What casts a shadow is the picture; the paper's white stands for it.
        children.push(shape(width, Some(frame.fill.clone().unwrap_or(Fill::Solid { color: Rgb::WHITE, transparency: 0.0 })), None, frame.effects));
    }
    let own = Float { alt: float.alt.clone(), z: if frame.shape.is_some() { IN_SHAPE } else { 0 }, ..Float::default() };
    let picture = InlineObject::Image { media, w, h, alt, float: own, crop, fx, ole };
    if let Some(r) = frame.reflection {
        let outline = frame.shape.is_some().then(|| shape(0.0, None, None, ShapeEffects::default()).obj);
        children.extend(r.parts(&picture, outline.as_ref()));
    }
    children.push(GroupChild { link: None, x: 0.0, y: 0.0, obj: picture });
    if frame.shape.is_some() {
        // (the picture is cut to the shape after it)
        children.push(shape(0.0, None, None, ShapeEffects::default()));
    }
    if frame.line.is_some() {
        children.push(shape(width / 2.0, None, frame.line, ShapeEffects::default()));
    }
    let wide = frame.sides.each_ref().map(|s| s.as_ref().map_or(0.0, |s| s.width.max(0.0)));
    let [t, l, b, r] = wide;
    // Across at the top and bottom, corners and all; down the sides, from the left and from the bottom
    // end on the right, so that each one's outer line is on its left.
    let bars = [(-l, -t / 2.0, w + l + r, 0.0), (-l / 2.0, 0.0, 0.0, h), (-l, h + b / 2.0, w + l + r, 0.0), (w + r / 2.0, 0.0, 0.0, h)];
    for (i, (side, (x, y, w, h))) in frame.sides.iter().zip(bars).enumerate() {
        let Some(side) = side else { continue };
        let mut extra = ShapeExtra { dash: side.dash.clone(), ..ShapeExtra::default() };
        // A line has no inside: its lines are named from the top and the left again.
        let compound = side.compound.map(|c| match c {
            Compound::ThickThin if i > 1 => Compound::ThinThick,
            Compound::ThinThick if i > 1 => Compound::ThickThin,
            same => same,
        });
        if let Some(c) = compound {
            c.keep(&mut extra);
        }
        let obj = InlineObject::Shape {
            kind: ShapeKind::Line,
            w,
            h,
            fill: None,
            stroke: Some(side.color),
            stroke_width: side.width,
            float: Float::default(),
            story: None,
            freeform: None,
            effects: ShapeEffects::default(),
            extra,
        };
        children.push(GroupChild { link: None, x, y, obj });
    }
    let mut float = Float { alt: Default::default(), ..float };
    if room {
        let [el, et, er, eb] = float.effect;
        float.effect = [el.max(l.max(width)), et.max(t.max(width)), er.max(r.max(width)), eb.max(b.max(width))];
    }
    InlineObject::Group { w, h, float, ch_w: w, ch_h: h, children, canvas: None }
}

/// A picture that fills a shape.
pub struct Filling {
    pub media: String,
    /// Where it lies from the shape's top left, and its size, points.
    pub place: [f32; 4],
    /// What is cropped off its left, top, right and bottom, of 1.
    pub crop: [f32; 4],
    pub tiled: bool,
    /// One of Word's patterns, not a picture of anything.
    pub pattern: bool,
    pub fx: craft_wordmodel::picfx::PicFx,
}

impl Filling {
    /// Stretched over a shape `w` × `h` points, drawn in from its sides (left, top, right, bottom, of 1;
    /// below zero past them), after `crop` is taken off the picture.
    pub fn stretched(media: String, w: f32, h: f32, crop: [f32; 4], inset: [f32; 4]) -> Filling {
        let mut crop = crop;
        let mut place = [0.0, 0.0, w, h];
        for (axis, size) in [w, h].into_iter().enumerate() {
            let (first, last) = (inset[axis], inset[axis + 2]);
            let span = 1.0 - first - last;
            if !(span.is_finite() && span > 0.001) {
                continue;
            }
            // What lies past the shape is taken off the picture.
            let seen = 1.0 - crop[axis] - crop[axis + 2];
            crop[axis] += (-first).max(0.0) / span * seen;
            crop[axis + 2] += (-last).max(0.0) / span * seen;
            place[axis] = first.max(0.0) * size;
            place[axis + 2] = (1.0 - first.max(0.0) - last.max(0.0)).max(0.0) * size;
        }
        Filling { media, place, crop, tiled: false, pattern: false, fx: Default::default() }
    }
}

/// `shape` filled with `picture`. The picture is decoration where the shape has text, and else what the
/// shape's description tells of; a photograph that has none still counts as a picture, so that whoever
/// checks the PDF is told to describe it, while a pattern or a texture is only a colour.
pub fn filled(shape: InlineObject, picture: Filling) -> InlineObject {
    let Filling { media, place: [x, y, w, h], crop, tiled, pattern, fx } = picture;
    let InlineObject::Shape { kind, w: sw, h: sh, fill, stroke, stroke_width, float, story, freeform, effects, extra } = shape else { return shape };
    if sw <= 0.0 || sh <= 0.0 {
        return InlineObject::Shape { kind, w: sw, h: sh, fill, stroke, stroke_width, float, story, freeform, effects, extra };
    }
    let mut alt = float.alt.clone();
    let text = std::mem::take(&mut alt.text);
    alt.decorative |= story.is_some() || (tiled || pattern) && text.trim().is_empty();
    let part = |fill, stroke, story, effects| InlineObject::Shape {
        kind,
        w: sw,
        h: sh,
        fill,
        stroke,
        stroke_width,
        float: Float::default(),
        story,
        freeform: freeform.clone(),
        effects,
        extra: extra.clone(),
    };
    let at = |x: f32, y: f32, obj| GroupChild { link: None, x, y, obj };
    let mut children = Vec::with_capacity(3);
    if fill.is_some() || !effects.is_empty() {
        children.push(at(0.0, 0.0, part(fill.or(Some(Fill::Solid { color: Rgb::WHITE, transparency: 0.0 })), None, None, effects)));
    }
    let own = Float { alt, z: if tiled { TILED } else { IN_SHAPE }, ..Float::default() };
    children.push(at(x, y, InlineObject::Image { media, w, h, alt: text, float: own, crop, fx, ole: None }));
    children.push(at(0.0, 0.0, part(None, stroke, story, ShapeEffects::default())));
    let float = Float { alt: Default::default(), ..float };
    InlineObject::Group { w: sw, h: sh, float, ch_w: sw, ch_h: sh, children, canvas: None }
}

/// The parts of `object`, a member of a group at (`x`, `y`), as members of that group: a group in a
/// group is not drawn. Parts of a turned one are turned about the same middle.
pub fn members(object: InlineObject, x: f32, y: f32) -> Vec<GroupChild> {
    // The whole's description goes to its picture, or to its last part, the outline, when its picture is
    // decoration.
    let picture = |c: &GroupChild| matches!(c.obj, InlineObject::Image { .. }) && !c.obj.is_decorative();
    let (carrier, told) = match &object {
        InlineObject::Group { children, float, .. } => (children.iter().position(picture).unwrap_or(children.len().saturating_sub(1)), float.alt.text.is_empty() || children.iter().any(|c| matches!(c.obj, InlineObject::Image { .. }) && !c.obj.alt_text().is_empty())),
        _ => (0, true),
    };
    match object {
        InlineObject::Group { float, children, canvas: None, .. } if children.iter().all(|c| !matches!(c.obj, InlineObject::Group { .. })) => children
            .into_iter()
            .enumerate()
            .map(|(i, mut c)| {
                if i == carrier && !told {
                    c.obj.set_alt_text(&float.alt.text);
                }
                if let Some(f) = c.obj.float_mut() {
                    // (the strips of a reflection are upside down already)
                    (f.rot, f.flip_h, f.flip_v, f.hidden) = (float.rot, float.flip_h, float.flip_v != f.flip_v, float.hidden);
                }
                GroupChild { x: x + c.x, y: y + c.y, ..c }
            })
            .collect(),
        obj => vec![GroupChild { link: None, x, y, obj }],
    }
}

/// Lines side by side instead of one: how far the middle of each is from the outline's outer edge, and
/// its width, both of the whole width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compound {
    Double,
    /// Thick outside.
    ThickThin,
    ThinThick,
    Triple,
}

const COMPOUND_NOTE: &str = "line ";

impl Compound {
    /// By its name in DrawingML (`cmpd`) or VML (`linestyle`).
    pub fn named(name: &str) -> Option<Compound> {
        Some(match name {
            "dbl" | "thinThin" => Compound::Double,
            "thickThin" => Compound::ThickThin,
            "thinThick" => Compound::ThinThick,
            "tri" | "thickBetweenThin" => Compound::Triple,
            _ => return None,
        })
    }

    /// By its number in a .doc file ([MS-ODRAW] §2.4.14 MSOLINESTYLE).
    pub fn numbered(n: u32) -> Option<Compound> {
        Some(match n {
            1 => Compound::Double,
            2 => Compound::ThickThin,
            3 => Compound::ThinThick,
            4 => Compound::Triple,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Compound::Double => "dbl",
            Compound::ThickThin => "thickThin",
            Compound::ThinThick => "thinThick",
            Compound::Triple => "tri",
        }
    }

    pub fn lines(self) -> &'static [(f32, f32)] {
        const THIRD: f32 = 1.0 / 3.0;
        match self {
            Compound::Double => &[(THIRD / 2.0, THIRD), (1.0 - THIRD / 2.0, THIRD)],
            Compound::ThickThin => &[(0.3, 0.6), (0.9, 0.2)],
            Compound::ThinThick => &[(0.1, 0.2), (0.7, 0.6)],
            Compound::Triple => &[(THIRD / 4.0, THIRD / 2.0), (0.5, THIRD), (1.0 - THIRD / 4.0, THIRD / 2.0)],
        }
    }

    /// Keep it with a shape, whose note may hold a preset.
    pub fn keep(self, extra: &mut ShapeExtra) {
        let shape = extra.odf_geometry.as_deref().map(String::as_str).unwrap_or("");
        extra.odf_geometry = Some(Arc::new(format!("{shape}\n{COMPOUND_NOTE}{}", self.name())));
    }

    /// A shape's note without it.
    pub fn without(note: &str) -> String {
        note.lines().enumerate().filter(|(i, l)| *i == 0 || !l.starts_with(COMPOUND_NOTE)).map(|(_, l)| l).collect::<Vec<_>>().join("\n")
    }

    /// The one a shape's note tells of.
    pub fn of(note: &str) -> Option<Compound> {
        note.lines().skip(1).find_map(|l| Compound::named(l.strip_prefix(COMPOUND_NOTE)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture() -> InlineObject {
        let float = Float { rot: 30.0, ..Float::default() };
        InlineObject::Image { media: "a.png".into(), w: 100.0, h: 50.0, alt: "A kestrel".into(), float, crop: [0.0; 4], fx: Default::default(), ole: None }
    }

    #[test]
    fn a_reflection_is_the_picture_upside_down_in_fading_strips() {
        let picture = InlineObject::Image {
            media: "a.png".into(),
            w: 100.0,
            h: 80.0,
            alt: "A wren".into(),
            float: Float::default(),
            crop: [0.0, 0.1, 0.0, 0.1],
            fx: Default::default(),
            ole: None,
        };
        let reflection = Some(Reflection { opacity: [0.5, 0.0], size: 0.5, distance: 4.0 });
        for shape in [None, Some(ShapeKind::Ellipse)] {
            let InlineObject::Group { children, h, .. } = framed(picture.clone(), Frame { shape, reflection, ..Frame::default() }, false) else { panic!("a group") };
            assert_eq!(h, 80.0, "it takes no room");
            let strips: Vec<_> = children.iter().filter(|c| c.obj.is_decorative()).collect();
            assert_eq!(strips.len(), Reflection::STEPS);
            let seen: Vec<([f32; 4], f32)> = strips
                .iter()
                .map(|c| match &c.obj {
                    InlineObject::Image { crop, fx, float, .. } if float.flip_v => (*crop, fx.opacity()),
                    _ => panic!("a strip"),
                })
                .collect();
            assert!(strips.iter().all(|s| (s.y - 84.0).abs() < 0.001));
            // from the picture's bottom to its middle
            assert!(seen.iter().all(|s| (s.0[3] - 0.1).abs() < 0.001) && (seen[23].0[1] - 0.5).abs() < 0.001, "{seen:?}");
            // each one longer; together they cover nearly half at the top, less and less below it
            assert!(seen.windows(2).all(|s| s[0].0[1] > s[1].0[1]));
            let covered = |from: usize| 1.0 - seen[from..].iter().map(|s| 1.0 - s.1).product::<f32>();
            assert!((covered(0) - 0.49).abs() < 0.005 && (covered(12) - 0.24).abs() < 0.005 && covered(23) < 0.02, "{seen:?}");
            assert_eq!(children.iter().filter(|c| c.obj.alt_text() == "A wren").count(), 1);
            // a strip is cut to the whole picture's outline, which ends where the first strip does
            if shape.is_some() {
                let InlineObject::Shape { h, float, .. } = &children[1].obj else { panic!("its outline") };
                assert!((float.z, *h) == (IN_SHAPE, 80.0) && (float.y + 80.0 - 40.0 / 24.0).abs() < 0.001, "{}", float.y);
            }
        }
    }

    #[test]
    fn a_reflection_that_grows_stronger_downwards_is_strongest_at_its_end() {
        let r = Reflection { opacity: [0.0, 0.5], size: 0.5, distance: 0.0 };
        let parts = r.parts(&picture(), None);
        // they all end where the reflection does, 25 points below the picture
        let ends = |c: &GroupChild| matches!(c.obj, InlineObject::Image { h, .. } if (c.y + h - 75.0).abs() < 0.001);
        assert!(parts.len() > 20 && parts.iter().all(ends));
        let InlineObject::Image { crop, .. } = &parts[0].obj else { panic!("a strip") };
        assert!((crop[1] - 0.5).abs() < 0.001 && (crop[3] - 0.5 * 23.0 / 24.0).abs() < 0.001, "{crop:?}");
    }

    #[test]
    fn a_framed_picture_is_a_group_that_keeps_its_description() {
        assert_eq!(framed(picture(), Frame::default(), true), picture());
        let frame = Frame { line: Some(Rgb::BLACK), line_width: 6.0, shape: Some(ShapeKind::Ellipse), ..Frame::default() };
        let whole = framed(picture(), frame, true);
        let InlineObject::Group { float, children, .. } = &whole else { panic!("a group") };
        assert_eq!((float.rot, float.effect), (30.0, [6.0; 4]));
        let InlineObject::Image { alt, float: own, .. } = &children[0].obj else { panic!("the picture first") };
        assert_eq!((alt.as_str(), own.z, own.rot), ("A kestrel", IN_SHAPE, 0.0));
        let InlineObject::Shape { w, stroke: None, .. } = &children[1].obj else { panic!("what it is cut to") };
        assert_eq!((*w, children[1].x), (100.0, 0.0));
        let InlineObject::Shape { w, stroke: Some(_), .. } = &children[2].obj else { panic!("its line") };
        assert_eq!((*w, children[2].x), (106.0, -3.0));
        // in another group its parts are members, each turned
        let parts = members(whole, 10.0, 20.0);
        assert_eq!((parts.len(), parts[2].x, parts[2].obj.frame().map(|(_, _, f)| f.rot)), (3, 7.0, Some(30.0)));
    }

    #[test]
    fn sides_that_differ_are_lines_of_their_own() {
        let side = |width, compound| Some(Side { color: Rgb::BLACK, width, dash: LineDash::Solid, compound });
        let (thin_out, thick_out) = (Some(Compound::ThinThick), Some(Compound::ThickThin));
        // Word names the lines of each side from the top and the left: thin outside on all four
        let one = Frame::of_sides([side(3.0, thin_out), side(3.0, thin_out), side(3.0, thick_out), side(3.0, thick_out)]);
        assert_eq!((one.line, one.line_width, one.extra.odf_geometry.as_deref().and_then(|n| Compound::of(n))), (Some(Rgb::BLACK), 3.0, thin_out));
        let InlineObject::Group { children, float, .. } = framed(picture(), Frame::of_sides([side(2.0, None), None, side(4.0, thick_out), None]), true) else {
            panic!("a group")
        };
        assert_eq!((children.len(), float.effect), (3, [0.0, 2.0, 0.0, 4.0]));
        assert_eq!((children[2].x, children[2].y), (0.0, 52.0));
        let InlineObject::Shape { extra, .. } = &children[2].obj else { panic!("a line") };
        assert_eq!(extra.odf_geometry.as_deref().and_then(|n| Compound::of(n)), thick_out);
    }

    #[test]
    fn a_picture_fills_a_shape_past_its_sides_or_short_of_them() {
        let f = Filling::stretched("a.png".into(), 100.0, 50.0, [0.0, 0.2, 0.0, 0.0], [-0.5, 0.1, 0.0, 0.1]);
        assert_eq!(f.place.map(f32::round), [0.0, 5.0, 100.0, 40.0]);
        assert!((f.crop[0] - 1.0 / 3.0).abs() < 1e-6 && f.crop[1..] == [0.2, 0.0, 0.0], "{:?}", f.crop);
        let float = Float::default();
        let shape = InlineObject::Shape {
            kind: ShapeKind::Ellipse, w: 100.0, h: 50.0, fill: None, stroke: Some(Rgb::BLACK), stroke_width: 1.0, float,
            story: None, freeform: None, effects: Default::default(), extra: Default::default(),
        };
        let mut whole = filled(shape, f);
        whole.set_alt_text("A pond");
        let parts = members(whole, 0.0, 0.0);
        assert!(!parts[0].obj.is_decorative() && parts[0].obj.alt_text() == "A pond" && parts[1].obj.alt_text().is_empty());
        let pattern = Filling { pattern: true, ..Filling::stretched("a.png".into(), 100.0, 50.0, [0.0; 4], [0.0; 4]) };
        let mut whole = filled(parts[1].obj.clone(), pattern);
        whole.set_alt_text("A pond");
        let parts = members(whole, 0.0, 0.0);
        assert!(parts[0].obj.is_decorative() && parts[1].obj.alt_text() == "A pond");
    }

    #[test]
    fn a_compound_line_is_kept_beside_the_shape() {
        let mut extra = ShapeExtra { odf_geometry: Some(Arc::new(crate::Preset::new("heart").note())), ..ShapeExtra::default() };
        Compound::ThickThin.keep(&mut extra);
        let note = extra.odf_geometry.as_deref().expect("a note");
        assert_eq!(crate::Preset::from_note(note).map(|p| p.name), Some("heart".to_string()));
        assert_eq!(Compound::of(note), Some(Compound::ThickThin));
        for c in [Compound::Double, Compound::ThickThin, Compound::ThinThick, Compound::Triple] {
            assert_eq!(Compound::named(c.name()), Some(c));
            assert!(c.lines().iter().all(|(at, w)| at - w / 2.0 > -0.001 && at + w / 2.0 < 1.001));
        }
    }
}
