//! TagCraft: the looks of a picture or a shape that need dots: soft edges of a picture, the shadow
//! and glow of what is seen of one that can be seen through, slanted and inner shadows, and depth
//! (`a:scene3d`, `a:sp3d`). [`word_shapes::relief`] makes pictures of them, which go behind and over
//! the shape in a group.

use super::{El, Float, InlineObject, Reader, Rgb, ShapeEffects, int, measure, on_off_attr};
use craft_wordmodel::geom::Spin;
use craft_wordmodel::para::GroupChild;
use word_shapes::framed::Frame;
use word_shapes::relief::{Bevel, Body, Camera, Cast, Depth, Layer, Looks, Made, Rise, Seen, laid, made, needed, outline, relieved, square};

fn pt(e: &El, name: &str) -> f32 {
    e.attr(name).and_then(|v| measure(v, 12_700.0)).unwrap_or(0.0)
}

fn degrees(e: &El, name: &str) -> f32 {
    e.attr(name).and_then(int).map_or(0.0, |v| v.rem_euclid(21_600_000) as f32 / 60_000.0)
}

fn ink(e: &El, theme: &[Rgb]) -> Option<(Rgb, f32)> {
    crate::read::drawing_color::color_alpha(e, theme, None).map(|(c, clear)| (c, 1.0 - clear / 100.0))
}

fn cast(e: &El, theme: &[Rgb]) -> Cast {
    let (color, opacity) = ink(e, theme).unwrap_or((Rgb::BLACK, 1.0));
    let size = |name: &str| e.attr(name).and_then(int).map_or(1.0, |v| v as f32 / 100_000.0);
    let lean = |name: &str| e.attr(name).and_then(int).map_or(0.0, |v| (v as f32 / 60_000.0).clamp(-90.0, 90.0));
    let corner = e.attr("algn").unwrap_or("b");
    let from = match corner {
        "ctr" => [0.5; 2],
        c => [if c.contains('l') { 0.0 } else if c.contains('r') { 1.0 } else { 0.5 }, if c.starts_with('t') { 0.0 } else if c.starts_with('b') { 1.0 } else { 0.5 }],
    };
    Cast {
        color,
        opacity,
        blur: pt(e, "blurRad"),
        distance: pt(e, "dist"),
        angle: degrees(e, "dir"),
        turns: e.attr("rotWithShape").is_none() || on_off_attr(e, "rotWithShape"),
        scale: [size("sx"), size("sy")],
        lean: [lean("kx"), lean("ky")],
        from,
    }
}

fn depth(scene: Option<&El>, solid: Option<&El>, theme: &[Rgb]) -> Option<Depth> {
    let seen = scene.and_then(|s| s.child("a:camera"));
    let mut camera = Camera::named(seen.and_then(|c| c.attr("prst")).unwrap_or(""));
    if let Some(rot) = seen.and_then(|c| c.child("a:rot")) {
        (camera.lat, camera.lon, camera.rev) = (degrees(rot, "lat"), degrees(rot, "lon"), degrees(rot, "rev"));
    }
    if let Some(wide) = seen.filter(|c| c.attr("fov").is_some()) {
        camera = camera.wide(degrees(wide, "fov"));
    }
    let rig = scene.and_then(|s| s.child("a:lightRig"));
    let from = match rig.and_then(|r| r.attr("dir")).unwrap_or("t") {
        "tl" => 225.0,
        "tr" => 315.0,
        "l" => 180.0,
        "r" => 0.0,
        "bl" => 135.0,
        "b" => 90.0,
        "br" => 45.0,
        _ => 270.0,
    };
    let turn = rig.and_then(|r| r.child("a:rot")).map_or(0.0, |r| degrees(r, "rev"));
    let part = |name: &str| solid.and_then(|s| s.child(name));
    let bevel = part("a:bevelT").map(|b| {
        let size = |name: &str| if b.attr(name).is_some() { pt(b, name) } else { 6.0 };
        Bevel { width: size("w"), height: size("h"), rise: Rise::named(b.attr("prst").unwrap_or("circle")) }
    });
    let color = |name: &str| part(name).and_then(|e| ink(e, theme)).map(|(c, _)| c);
    let rim = solid.map_or(0.0, |s| pt(s, "contourW"));
    let gloss = match solid.and_then(|s| s.attr("prstMaterial")).unwrap_or("warmMatte") {
        "flat" | "legacyWireframe" => 0.0,
        "matte" | "powder" | "legacyMatte" => 0.6,
        "warmMatte" | "dkEdge" | "softEdge" => 0.8,
        _ => 1.0,
    };
    let depth = Depth {
        camera,
        light: from - turn,
        z: solid.map_or(0.0, |s| pt(s, "z")),
        thick: solid.map_or(0.0, |s| pt(s, "extrusionH")),
        side: color("a:extrusionClr"),
        rim: (rim > 0.0).then(|| (rim, color("a:contourClr").unwrap_or(Rgb::BLACK))),
        bevel: bevel.filter(|b| b.width > 0.0 && b.height > 0.0),
        gloss,
    };
    (scene.is_some() || solid.is_some()).then_some(depth)
}

pub(in crate::read) fn looks(effects: Option<&El>, scene: Option<&El>, solid: Option<&El>, theme: &[Rgb]) -> Looks {
    let one = |name: &str| effects.and_then(|e| e.child(name));
    Looks {
        shadow: one("a:outerShdw").map(|e| cast(e, theme)),
        glow: one("a:glow").and_then(|e| ink(e, theme).map(|(c, a)| (c, a, pt(e, "rad")))),
        soft: one("a:softEdge").map_or(0.0, |e| pt(e, "rad")),
        inner: one("a:innerShdw").map(|e| cast(e, theme)),
        depth: depth(scene, solid, theme),
    }
}

/// A picture of the file as dots, unless it is none, or far too large.
pub(in crate::read) fn decoded(file: &[u8]) -> Option<image::DynamicImage> {
    let mut read = image::ImageReader::new(std::io::Cursor::new(file)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    (limits.max_image_width, limits.max_image_height, limits.max_alloc) = (Some(20_000), Some(20_000), Some(256 << 20));
    read.limits(limits);
    read.decode().ok()
}

/// Whether its format can hold dots that are seen through.
fn may_be_clear(file: &[u8]) -> bool {
    file.starts_with(b"\x89PNG") || file.starts_with(b"GIF8")
}

/// Most of these looks drawn in one document, each a picture of its own.
const MOST: usize = 400;

impl Reader<'_> {
    fn layer(&mut self, l: Layer) -> GroupChild {
        let media = self.own_picture(l.png);
        laid(l.at, media)
    }

    fn relief(&mut self, body: &Body, looks: &Looks) -> Option<Made> {
        self.reliefs += 1;
        (self.reliefs <= MOST).then(|| made(body, looks)).flatten()
    }

    /// `picture` with the frame and the looks its properties give it.
    pub(super) fn framed_picture(&mut self, picture: InlineObject, props: Option<&El>, mut frame: Frame) -> InlineObject {
        let InlineObject::Image { media, w, h, alt, float, crop, fx, ole } = picture else { return picture };
        let whole = |frame, media, float, alt, ole| word_shapes::framed::framed(InlineObject::Image { media, w, h, alt, float, crop, fx, ole }, frame, false);
        let theme = self.doc.settings.theme_colors.clone();
        let part = |name: &str| props.and_then(|p| p.child(name));
        let mut looks = looks(part("a:effectLst"), part("a:scene3d"), part("a:sp3d"), &theme);
        let file = self.doc.media.get(&media).cloned().unwrap_or_default();
        let casts = looks.shadow.is_some() || looks.glow.is_some();
        if !(needed(&looks) || looks.soft > 0.0 || casts && (may_be_clear(&file) || fx.opacity() < 1.0)) {
            return whole(frame, media, float, alt, ole);
        }
        let Some(mut dots) = decoded(&file).map(|p| p.to_rgba8()) else {
            // A drawing (WMF, EMF): what lies behind and on it needs only its outline.
            if !needed(&looks) || looks.is_turned() {
                return whole(frame, media, float, alt, ole);
            }
            (looks.shadow, looks.glow, looks.soft) = (None, None, 0.0);
            let rings = match &frame.shape {
                Some(kind) => outline(*kind, frame.freeform.as_deref(), &frame.extra, w, h).unwrap_or_default(),
                None => Vec::new(),
            };
            let line = (if frame.line.is_some() { frame.line_width.max(0.0) } else { 0.0 }, frame.line.unwrap_or(Rgb::BLACK));
            let body = Body { w, h, spin: Spin::new(float.rot, float.flip_h, float.flip_v), rings, line, square: square(&frame.extra), picture: None, color: Rgb(0x80, 0x80, 0x80) };
            let Some(made) = self.relief(&body, &looks) else { return whole(frame, media, float, alt, ole) };
            let mut children: Vec<GroupChild> = made.behind.into_iter().map(|l| self.layer(l)).collect();
            match whole(frame, media, Float { alt: float.alt.clone(), ..Float::default() }, alt, ole) {
                InlineObject::Group { children: parts, .. } => children.extend(parts),
                obj => children.push(GroupChild { link: None, x: 0.0, y: 0.0, obj }),
            }
            children.extend(made.over.map(|l| self.layer(l)));
            return InlineObject::Group { w, h, float: Float { alt: Default::default(), ..float }, ch_w: w, ch_h: h, children, canvas: None };
        };
        fx.apply_rgba(&mut dots);
        // A frame round a plain picture casts what the frame does.
        let clear = frame.fill.is_none() && (fx.opacity() < 1.0 || dots.pixels().any(|p| p.0[3] < 250));
        let baked = needed(&looks) && looks.depth.is_some_and(|d| d.thick > 0.0) || looks.is_turned() || looks.soft > 0.0 || clear || looks.shadow.is_some_and(|s| s.is_bent());
        if !baked {
            (looks.shadow, looks.glow) = (None, None);
            if !needed(&looks) {
                return whole(frame, media, float, alt, ole);
            }
        }
        let outline = match &frame.shape {
            Some(kind) => outline(*kind, frame.freeform.as_deref(), &frame.extra, w, h).unwrap_or_default(),
            None => Vec::new(),
        };
        let line = (if frame.line.is_some() { frame.line_width.max(0.0) } else { 0.0 }, frame.line.unwrap_or(Rgb::BLACK));
        let seen = Seen { picture: &dots, crop, opacity: fx.opacity() };
        let body = Body { w, h, spin: Spin::new(float.rot, float.flip_h, float.flip_v), rings: outline, line, square: square(&frame.extra), picture: Some(seen), color: Rgb::WHITE };
        let Some(made) = self.relief(&body, &looks) else { return whole(frame, media, float, alt, ole) };
        if baked {
            frame.effects = ShapeEffects::default();
        }
        let mut children: Vec<GroupChild> = made.behind.into_iter().map(|l| self.layer(l)).collect();
        let own = Float { alt: float.alt.clone(), ..Float::default() };
        if let Some(face) = made.face {
            let mut face = self.layer(face);
            if let InlineObject::Image { alt: words, float, ole: object, .. } = &mut face.obj {
                (*words, *float, *object) = (alt, own, ole);
            }
            if let Some(r) = frame.reflection {
                children.extend(r.parts(&face.obj, None).into_iter().map(|c| GroupChild { x: c.x + face.x, y: c.y + face.y, ..c }));
            }
            children.push(face);
        } else {
            match whole(frame, media, own, alt, ole) {
                InlineObject::Group { children: parts, .. } => children.extend(parts),
                obj => children.push(GroupChild { link: None, x: 0.0, y: 0.0, obj }),
            }
        }
        children.extend(made.over.map(|l| self.layer(l)));
        let mut float = Float { alt: Default::default(), ..float };
        if made.turned {
            float.set_spin(Spin::default());
        }
        InlineObject::Group { w, h, float, ch_w: w, ch_h: h, children, canvas: None }
    }

    /// `shape`, whose properties are `sppr` and whose style is `style`, with its looks that need
    /// dots. It may be a group already: one filled with a picture.
    pub(super) fn relieved(&mut self, shape: InlineObject, sppr: Option<&El>, style: Option<&El>) -> InlineObject {
        let effects = self.theme_fills.effects_of(sppr, style);
        let themed = self.theme_fills.effect_style(style);
        let part = |name: &str| sppr.and_then(|p| p.child(name)).or_else(|| themed.as_ref().and_then(|t| t.child(name)));
        let looks = looks(effects.as_ref(), part("a:scene3d"), part("a:sp3d"), &self.doc.settings.theme_colors);
        self.solid(shape, looks)
    }

    /// A shape filled with a picture ([`word_shapes::framed::filled`]) as it is seen from the side: the
    /// picture is turned with it. `Err`: it isn't one, or its picture can't be read as dots.
    fn turned_filling(&mut self, shape: InlineObject, looks: &Looks) -> Result<InlineObject, InlineObject> {
        let InlineObject::Group { w, h, float, children, canvas: None, .. } = &shape else { return Err(shape) };
        let (w, h) = (*w, *h);
        if !looks.is_turned() || !(w > 0.5 && h > 0.5) {
            return Err(shape);
        }
        let picture = children.iter().find_map(|c| match &c.obj {
            InlineObject::Image { media, w, h, alt, float, crop, fx, .. } => Some((media, [c.x, c.y, *w, *h], alt, float, *crop, fx)),
            _ => None,
        });
        let Some((media, place, alt, own, crop, fx)) = picture else { return Err(shape) };
        let Some(InlineObject::Shape { kind, freeform, extra, stroke, stroke_width, story, .. }) = children.last().map(|c| &c.obj) else { return Err(shape) };
        let Some(rings) = outline(*kind, freeform.as_deref(), extra, w, h) else { return Err(shape) };
        let Some(mut dots) = self.doc.media.get(media).and_then(|f| decoded(f)).map(|p| p.to_rgba8()) else { return Err(shape) };
        fx.apply_rgba(&mut dots);
        // The shape's whole rectangle, with the picture in its place on it.
        let (iw, ih) = (dots.width() as f32, dots.height() as f32);
        let [l, t, r, b] = crop.map(|v| if v.is_finite() { v.clamp(0.0, 0.99) } else { 0.0 });
        let cut = image::imageops::crop_imm(&dots, (l * iw) as u32, (t * ih) as u32, ((1.0 - l - r) * iw).max(1.0) as u32, ((1.0 - t - b) * ih).max(1.0) as u32).to_image();
        let fine = (cut.width() as f32 / place[2].max(1.0)).clamp(1.0, 300.0 / 72.0).min((3_000_000.0 / (w * h)).sqrt());
        let size = |v: f32| ((v * fine).round() as u32).max(1);
        let mut whole = image::RgbaImage::new(size(w), size(h));
        let seen = image::imageops::resize(&cut, size(place[2]), size(place[3]), image::imageops::FilterType::Triangle);
        image::imageops::overlay(&mut whole, &seen, (place[0] * fine).round() as i64, (place[1] * fine).round() as i64);
        let line = (if stroke.is_some() { stroke_width.max(0.0) / 2.0 } else { 0.0 }, stroke.unwrap_or(Rgb::BLACK));
        // Its sides are in the colour the picture makes.
        let one = image::imageops::thumbnail(&seen, 1, 1).get_pixel(0, 0).0;
        let looks = Looks { depth: looks.depth.map(|d| Depth { side: d.side.or(Some(Rgb(one[0], one[1], one[2]))), ..d }), ..*looks };
        let seen = Seen { picture: &whole, crop: [0.0; 4], opacity: fx.opacity() };
        let body = Body { w, h, spin: Spin::new(float.rot, float.flip_h, float.flip_v), rings, line, square: square(extra), picture: Some(seen), color: Rgb::WHITE };
        let Some(made) = made(&body, &looks) else { return Err(shape) };
        let Some(face) = made.face else { return Err(shape) };
        let (words, about) = (alt.clone(), Float { alt: own.alt.clone(), ..Float::default() });
        let text = story.is_some().then(|| {
            let mut last = children.last().map(|c| c.obj.clone());
            if let Some(InlineObject::Shape { stroke, .. }) = &mut last {
                *stroke = None;
            }
            last
        });
        let mut float = float.clone();
        float.set_spin(Spin::default());
        let mut children: Vec<GroupChild> = made.behind.into_iter().map(|l| self.layer(l)).collect();
        let mut face = self.layer(face);
        if let InlineObject::Image { alt, float, .. } = &mut face.obj {
            (*alt, *float) = (words, about);
        }
        children.push(face);
        children.extend(made.over.map(|l| self.layer(l)));
        children.extend(text.flatten().map(|obj| GroupChild { link: None, x: 0.0, y: 0.0, obj }));
        Ok(InlineObject::Group { w, h, float, ch_w: w, ch_h: h, children, canvas: None })
    }

    /// `shape` with `looks`.
    pub(super) fn solid(&mut self, shape: InlineObject, looks: Looks) -> InlineObject {
        if !needed(&looks) || self.reliefs >= MOST {
            return shape;
        }
        self.reliefs += 1;
        let shape = match self.turned_filling(shape, &looks) {
            Ok(done) => return done,
            Err(shape) => shape,
        };
        relieved(shape, looks, &mut |png| Some(self.own_picture(png)))
    }
}
