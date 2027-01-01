use super::text::GlyphPaint;
use super::{
    ContentTag, Draw, Exporter, Fill, FillRule, LineCap, LineJoin, LineStyle, PathBuilder, Rect, Rgb, Role, ShapeKind, Size, SpanTag, Stroke,
    StrokeDash, Surface, Transform, append_path, fill, grown, krilla, norm, ok, paint_area, paint_fill, pdf_line_cap, pdf_line_join, rect_path, rgb, shape_effects, shape_path,
    vector_picture,
};
use wordcraft_doc::picfx::PicFx;

pub(super) struct TextClip<'a> {
    rect: kurbo::Rect,
    transform: kurbo::Affine,
    parent: Option<&'a TextClip<'a>>,
}

impl<'a> TextClip<'a> {
    pub(super) fn new(rect: &Rect, transform: kurbo::Affine, parent: Option<&'a Self>) -> Self {
        let [x0, y0, x1, y1] = [rect.x, rect.y, rect.right(), rect.bottom()].map(f64::from);
        Self { rect: kurbo::Rect::new(x0, y0, x1, y1), transform, parent }
    }
}

#[derive(Clone, Copy)]
pub(super) struct TextFrame<'a> {
    /// The transform from local drawing coordinates to the layout page.
    transform: kurbo::Affine,
    paragraph: Option<usize>,
    turned: bool,
    clip: Option<&'a TextClip<'a>>,
}

impl<'a> TextFrame<'a> {
    fn new(paragraph: Option<usize>, clip: Option<&'a TextClip<'a>>) -> Self {
        Self { transform: kurbo::Affine::IDENTITY, paragraph, turned: false, clip }
    }

    fn inside(self, matrix: [f32; 6]) -> Self {
        Self { transform: self.transform * kurbo::Affine::new(matrix.map(f64::from)), ..self }
    }

    pub(super) fn project_link(self, mut rect: kurbo::Rect) -> Option<(kurbo::Rect, Option<krilla::geom::Quadrilateral>)> {
        // In the glyphs' frame a cell's clip follows the same surrounding rotation as its text.
        // Intersect before taking the page bounding box, so a rotated box cannot restore hidden text.
        let to_text = self.transform.inverse();
        let mut clip = self.clip;
        while let Some(active) = clip {
            rect = rect.intersect((to_text * active.transform).transform_rect_bbox(active.rect));
            if rect.is_zero_area() {
                return None;
            }
            clip = active.parent;
        }
        let [a, b, c, d, ..] = self.transform.as_coeffs();
        // A right-angle rotation from the display list can carry f32 trigonometric roundoff.
        let axis_aligned = b.abs().max(c.abs()) < 1e-6 || a.abs().max(d.abs()) < 1e-6;
        let quad = (!axis_aligned).then(|| {
            // Preserve the clipped rectangle's four corners so a neighboring diagonal link
            // cannot claim the empty area of its bounding box. Krilla maps these to PDF space.
            let mut corners = [(rect.x0, rect.y1), (rect.x1, rect.y1), (rect.x1, rect.y0), (rect.x0, rect.y0)];
            if self.transform.determinant() < 0.0 {
                corners.swap(0, 1);
                corners.swap(2, 3);
            }
            krilla::geom::Quadrilateral(corners.map(|corner| {
                let p = self.transform * kurbo::Point::from(corner);
                krilla::geom::Point::from_xy(p.x as f32, p.y as f32)
            }))
        });
        Some((self.transform.transform_rect_bbox(rect), quad))
    }
}

fn has_linked_glyphs(draw: &Draw) -> bool {
    match draw {
        Draw::Glyphs { link, .. } => link.is_some(),
        Draw::Clip { items, .. } | Draw::Rotated { items, .. } | Draw::Turned { items, .. } => items.iter().any(has_linked_glyphs),
        _ => false,
    }
}

pub(super) fn has_turned_link(draw: &Draw) -> bool {
    match draw {
        Draw::Turned { items, .. } => items.iter().any(has_linked_glyphs),
        Draw::Clip { items, .. } | Draw::Rotated { items, .. } => items.iter().any(has_turned_link),
        _ => false,
    }
}

impl Exporter<'_> {
    pub(super) fn draw_glyphs_item(&mut self, s: &mut Surface, d: &Draw, para_tag: Option<usize>, turn: Option<TextFrame<'_>>) {
        let Draw::Glyphs { face, size, glyphs, color, alpha, synth_bold, synth_italic, text, link, ranges, x_scale, .. } = d else {
            return;
        };
        let paint = GlyphPaint { color: *color, alpha: *alpha, bold: *synth_bold, italic: *synth_italic };
        let scale = if x_scale.is_finite() && *x_scale > 0.0 && (x_scale - 1.0).abs() > 1e-4 { *x_scale } else { 1.0 };
        match glyphs.first().map(|g| g.1).filter(|_| scale != 1.0) {
            // Scaled letters (`w:w`): drawn stretched across from the run's start, their
            // positions brought back so the stretch puts each where the layout has it.
            Some(x0) => {
                let moved: Vec<(u32, f32, f32)> = glyphs.iter().map(|&(g, x, y)| (g, x0 + (x - x0) / scale, y)).collect();
                s.push_transform(&Transform::from_row(scale, 0.0, 0.0, 1.0, x0 * (1.0 - scale), 0.0));
                self.glyphs(s, (face, *size), &moved, paint, (text, ranges), para_tag);
                s.pop();
            }
            None => self.glyphs(s, (face, *size), glyphs, paint, (text, ranges), para_tag),
        }
        if self.opts.links
            && let Some(l) = link
        {
            self.link_rect(face, *size, glyphs, l, turn, scale);
        }
    }

    pub(super) fn draw_line_glyphs(&mut self, s: &mut Surface, d: &Draw, idx: usize, turn: Option<TextFrame<'_>>) {
        // TagCraft: the paragraph's number or bullet is its label, not its text. A bullet from a
        // symbol font's private characters reads as the bullet it shows.
        if self.opts.tagged
            && let Draw::Glyphs { text, link: None, .. } = d
            && self.label_runs.front() == Some(text)
        {
            self.label_runs.pop_front();
            let boxes = super::text::said_for_drawn(d);
            let said = super::bullet_text(text).or(boxes.as_deref());
            let id = s.start_tagged(ContentTag::Span(SpanTag::empty().with_actual_text(said)));
            self.draw_glyphs_item(s, d, None, turn);
            s.end_tagged();
            if let Some(e) = self.tags.get_mut(idx) {
                e.label.push(super::Node::Leaf(id));
            }
            return;
        }
        // TagCraft: words in another language and note references get their own tags.
        if turn.is_none() && self.opts.tagged && !self.marks.is_empty() && self.mark_glyphs(s, d, idx) {
            return;
        }
        self.text_run(s, d, idx, turn, None);
    }

    pub(super) fn draw_linked_turn(&mut self, s: &mut Surface, d: &Draw, idx: usize, clip: Option<&TextClip<'_>>) {
        let paragraph = self.opts.tagged.then_some(idx);
        self.draw_in_frame(s, d, Some(TextFrame::new(paragraph, clip)));
    }

    pub(super) fn draw(&mut self, s: &mut Surface, d: &Draw) {
        self.draw_in_frame(s, d, None);
    }

    /// Paint one display item on the PDF surface in its current point-coordinate system.
    /// Nested clips and turns are pushed and popped around their child items. Shape and path
    /// outlines set their own dash and cap state, then clear their fill and stroke; ink retains
    /// round caps independently of the optional shape-outline setting.
    fn draw_in_frame(&mut self, s: &mut Surface, d: &Draw, frame: Option<TextFrame<'_>>) {
        let paragraph = frame.and_then(|frame| frame.paragraph);
        if let Some(idx) = paragraph
            && !matches!(d, Draw::Glyphs { .. } | Draw::Clip { .. } | Draw::Turned { .. } | Draw::Rotated { .. })
        {
            self.tagged(s, Role::Para(idx), None, |me, s| me.draw(s, d));
            return;
        }
        match d {
            Draw::Figure { draws, .. } => {
                for d in draws {
                    self.draw(s, d);
                }
            }
            Draw::Glyphs { .. } => {
                let turn = frame.filter(|frame| frame.turned);
                if let Some(idx) = paragraph {
                    self.draw_line_glyphs(s, d, idx, turn);
                } else {
                    self.draw_glyphs_item(s, d, None, turn);
                }
            }
            Draw::Fill { rect, color, alpha, .. } => {
                if let Some(p) = rect_path(rect) {
                    s.set_stroke(None);
                    s.set_fill(Some(fill(*color, *alpha)));
                    s.draw_path(&p);
                    s.set_fill(None);
                }
            }
            Draw::Line { x0, y0, x1, y1, width, color, stroke, alpha, .. } => self.line(s, (*x0, *y0, *x1, *y1), *width, *color, *stroke, *alpha),
            Draw::Image { rect, media, crop, alpha, fx, cut, tiled, .. } => {
                if let Some(&li) = self.picture_link_at.get(&std::ptr::from_ref(d).addr()) {
                    self.figure_links.push(li);
                }
                // TagCraft: a picture cut to a shape's outline, or repeated over it.
                let outline = Some(cut).filter(|c| !c.is_empty()).and_then(|cut| {
                    let mut pb = PathBuilder::new();
                    append_path(&mut pb, &wordcraft_layout::display::seg_path(cut));
                    pb.finish()
                });
                if let Some(path) = &outline {
                    s.push_clip_path(path, &FillRule::NonZero);
                }
                if *tiled {
                    self.tiles(s, rect, media, *alpha, *fx);
                } else {
                    self.picture(s, rect, media, crop, *alpha, *fx);
                }
                if outline.is_some() {
                    s.pop();
                }
            }
            Draw::Path { segs, fill: f, stroke, stroke_width, dash, cap, join } => {
                let mut pb = PathBuilder::new();
                append_path(&mut pb, &wordcraft_layout::display::seg_path(segs));
                let Some(p) = pb.finish() else { return };
                if let Some(f) = f {
                    paint_area(s, &p, f, FillRule::NonZero);
                }
                s.set_stroke(stroke.map(|c| Stroke {
                    paint: rgb::Color::new(c.0, c.1, c.2).into(),
                    // Width 0 (or none) is a hairline.
                    width: if stroke_width.is_finite() && *stroke_width > 0.0 { stroke_width.clamp(0.25, 200.0) } else { 0.75 },
                    dash: (!dash.is_empty()).then(|| StrokeDash { array: dash.clone(), offset: 0.0 }),
                    line_cap: pdf_line_cap(*cap),
                    line_join: pdf_line_join(*join).0,
                    miter_limit: pdf_line_join(*join).1,
                    ..Default::default()
                }));
                if stroke.is_some() {
                    s.draw_path(&p);
                }
                s.set_fill(None);
                s.set_stroke(None);
            }
            Draw::Ink { pts, color, width, alpha } => {
                let mut pb = PathBuilder::new();
                let mut used = 0usize;
                let mut last = (0.0, 0.0);
                for &(x, y) in pts.iter().filter(|(x, y)| ok(*x) && ok(*y)) {
                    if used > 0 {
                        pb.line_to(x, y);
                    } else {
                        pb.move_to(x, y);
                    }
                    used += 1;
                    last = (x, y);
                }
                // A tap (one usable point): a zero-length line, which round caps draw as a dot.
                if used == 1 {
                    pb.line_to(last.0, last.1);
                }
                let Some(p) = pb.finish() else { return };
                s.set_fill(None);
                s.set_stroke(Some(Stroke {
                    paint: rgb::Color::new(color.0, color.1, color.2).into(),
                    width: if width.is_finite() { width.clamp(0.25, 200.0) } else { 1.0 },
                    opacity: norm(*alpha),
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Default::default()
                }));
                s.draw_path(&p);
                s.set_stroke(None);
            }
            Draw::Shape { rect, kind, fill: f, stroke, stroke_width, effects, corner, dash, cap, join } => {
                let Some(p) = shape_path(*kind, rect, *corner) else { return };
                let can_fill = *kind != ShapeKind::Line;
                let fx = effects.sanitized();
                if !fx.is_empty() && (f.is_some() && can_fill || stroke.is_some()) {
                    shape_effects(s, (*kind, *corner), rect, &fx, (f.is_some() && can_fill, stroke.is_some(), *stroke_width));
                }
                // Soft edges: the fill fades out toward the outline (which fades with it).
                if let (Some(rad), Some(c), true) = (fx.soft_edge, f.as_ref(), can_fill) {
                    let rad = rad.min(rect.w.min(rect.h) / 2.0).max(0.0);
                    s.set_stroke(None);
                    for (g, paint) in c.soft_bands(rad) {
                        if let Some(p) = shape_path(*kind, &grown(rect, g, 0.0, 0.0), *corner) {
                            paint_area(s, &p, &paint, FillRule::NonZero);
                        }
                    }
                    s.set_fill(None);
                    return;
                }
                if let Some(f) = f.as_ref().filter(|_| can_fill) {
                    paint_area(s, &p, f, FillRule::NonZero);
                }
                s.set_stroke(stroke.map(|c| Stroke {
                    paint: rgb::Color::new(c.0, c.1, c.2).into(),
                    width: if stroke_width.is_finite() { stroke_width.clamp(0.25, 200.0) } else { 0.75 },
                    dash: (!dash.is_empty()).then(|| StrokeDash { array: dash.clone(), offset: 0.0 }),
                    line_cap: pdf_line_cap(*cap),
                    line_join: pdf_line_join(*join).0,
                    miter_limit: pdf_line_join(*join).1,
                    ..Default::default()
                }));
                if stroke.is_some() {
                    s.draw_path(&p);
                }
                s.set_fill(None);
                s.set_stroke(None);
            }
            Draw::Art { path, fx, color, alpha, bold, .. } => {
                for l in wordcraft_layout::wordart::art_layers(path, fx, *color, *alpha, *bold) {
                    let mut pb = PathBuilder::new();
                    if l.paint.pieces().is_some() {
                        // A line in such a paint is the area it covers.
                        let area = l.stroke.map(|w| kurbo::stroke(&l.path, &kurbo::Stroke::new(f64::from(w)), &kurbo::StrokeOpts::default(), 0.02));
                        append_path(&mut pb, area.as_ref().unwrap_or(&l.path));
                        if let Some(p) = pb.finish() {
                            paint_area(s, &p, &l.paint, FillRule::NonZero);
                        }
                        continue;
                    }
                    append_path(&mut pb, &l.path);
                    let Some(p) = pb.finish() else { continue };
                    let Fill { paint, opacity, .. } = paint_fill(&l.paint);
                    // TagCraft: the light and shade on raised letters stay on them.
                    let seen = l.clip.as_ref().and_then(|c| {
                        let mut pb = PathBuilder::new();
                        append_path(&mut pb, c);
                        pb.finish()
                    });
                    if let Some(seen) = &seen {
                        s.push_clip_path(seen, &FillRule::NonZero);
                    }
                    match l.stroke {
                        Some(w) => {
                            s.set_fill(None);
                            s.set_stroke(Some(Stroke {
                                paint,
                                width: w.clamp(0.1, 400.0),
                                opacity,
                                line_join: LineJoin::Round,
                                ..Default::default()
                            }));
                        }
                        None => {
                            s.set_stroke(None);
                            s.set_fill(Some(Fill { paint, opacity, rule: if seen.is_some() { FillRule::EvenOdd } else { FillRule::NonZero } }));
                        }
                    }
                    s.draw_path(&p);
                    if seen.is_some() {
                        s.pop();
                    }
                }
                s.set_fill(None);
                s.set_stroke(None);
            }
            Draw::Mark { .. } | Draw::MarkText { .. } => {}
            Draw::Clip { rect, items } => {
                let Some(path) = rect_path(rect) else { return };
                s.push_clip_path(&path, &FillRule::NonZero);
                let parent = frame.unwrap_or(TextFrame::new(None, None));
                let clip = TextClip::new(rect, parent.transform, parent.clip);
                let frame = self.opts.links.then_some(TextFrame { clip: Some(&clip), ..parent });
                for it in items {
                    self.draw_in_frame(s, it, frame);
                }
                s.pop();
            }
            Draw::Turned { x, y, turn, items } => {
                if !ok(*x) || !ok(*y) {
                    return;
                }
                let [a, b, c, d, e, f] = Draw::turn_matrix(*turn, *x, *y);
                s.push_transform(&Transform::from_row(a, b, c, d, e, f));
                let frame = self.opts.links.then(|| {
                    let frame = frame.unwrap_or(TextFrame::new(None, None)).inside([a, b, c, d, e, f]);
                    TextFrame { turned: true, ..frame }
                });
                for it in items {
                    self.draw_in_frame(s, it, frame);
                }
                s.pop();
            }
            Draw::Rotated { cx, cy, spin, items } => {
                if !ok(*cx) || !ok(*cy) {
                    return;
                }
                let [a, b, c, d, e, f] = spin.matrix(*cx, *cy);
                s.push_transform(&Transform::from_row(a, b, c, d, e, f));
                let frame = self.opts.links.then(|| frame.unwrap_or(TextFrame::new(None, None)).inside([a, b, c, d, e, f]));
                for it in items {
                    self.draw_in_frame(s, it, frame);
                }
                s.pop();
            }
        }
    }

    fn line(&mut self, s: &mut Surface, (x0, y0, x1, y1): (f32, f32, f32, f32), width: f32, c: Rgb, style: LineStyle, alpha: f32) {
        if ![x0, y0, x1, y1].iter().all(|v| ok(*v)) {
            return;
        }
        let w = if width.is_finite() { width.clamp(0.1, 100.0) } else { 0.5 };
        let paint: krilla::paint::Paint = rgb::Color::new(c.0, c.1, c.2).into();
        let stroke = |width: f32, dash: Option<StrokeDash>, cap: LineCap| Stroke {
            paint: paint.clone(),
            width,
            opacity: norm(alpha),
            dash,
            line_cap: cap,
            ..Default::default()
        };
        let seg = |s: &mut Surface, dx: f32, dy: f32| {
            let mut pb = PathBuilder::new();
            pb.move_to(x0 + dx, y0 + dy);
            pb.line_to(x1 + dx, y1 + dy);
            if let Some(p) = pb.finish() {
                s.draw_path(&p);
            }
        };
        s.set_fill(None);
        match style {
            LineStyle::Solid => {
                s.set_stroke(Some(stroke(w, None, LineCap::Butt)));
                seg(s, 0.0, 0.0);
            }
            LineStyle::Dotted | LineStyle::Dashed | LineStyle::BorderDotted | LineStyle::BorderDashed | LineStyle::BorderDotDash | LineStyle::BorderDotDotDash => {
                let array = style.dashes().unwrap_or(&[]).iter().map(|k| k * w).collect();
                s.set_stroke(Some(stroke(w, Some(StrokeDash { array, offset: 0.0 }), LineCap::Butt)));
                seg(s, 0.0, 0.0);
            }
            LineStyle::Double => {
                // Two thinner lines either side of the centre line.
                let (dx, dy) = (x1 - x0, y1 - y0);
                let len = (dx * dx + dy * dy).sqrt().max(1e-3);
                let (nx, ny) = (-dy / len * w * 0.9, dx / len * w * 0.9);
                s.set_stroke(Some(stroke(w * 0.6, None, LineCap::Butt)));
                seg(s, nx, ny);
                seg(s, -nx, -ny);
            }
            LineStyle::Triple => {
                // Three thin lines, spaced as a double's, across the line's direction.
                let (dx, dy) = (x1 - x0, y1 - y0);
                let len = (dx * dx + dy * dy).sqrt().max(1e-3);
                let (nx, ny) = (-dy / len * w * 1.8, dx / len * w * 1.8);
                s.set_stroke(Some(stroke(w * 0.6, None, LineCap::Butt)));
                seg(s, nx, ny);
                seg(s, 0.0, 0.0);
                seg(s, -nx, -ny);
            }
            LineStyle::Wave => {
                let amp = (w * 1.2).max(0.8);
                let step = amp * 2.0;
                let (dx, dy) = (x1 - x0, y1 - y0);
                let len = (dx * dx + dy * dy).sqrt();
                if len >= 1e-3 {
                    let (ux, uy) = (dx / len, dy / len);
                    let (nx, ny) = (-uy, ux);
                    let mut pb = PathBuilder::new();
                    pb.move_to(x0, y0);
                    let mut t = 0.0;
                    let mut up = true;
                    while t < len && t < 20_000.0 {
                        let nt = (t + step).min(len);
                        let mid_t = (t + nt) / 2.0;
                        let sign = if up { -1.0 } else { 1.0 };
                        let cx = x0 + ux * mid_t + nx * amp * sign;
                        let cy = y0 + uy * mid_t + ny * amp * sign;
                        let ex = x0 + ux * nt;
                        let ey = y0 + uy * nt;
                        pb.quad_to(cx, cy, ex, ey);
                        t = nt;
                        up = !up;
                    }
                    s.set_stroke(Some(stroke(w * 0.8, None, LineCap::Round)));
                    if let Some(p) = pb.finish() {
                        s.draw_path(&p);
                    }
                }
            }
        }
        s.set_stroke(None);
    }

    /// The page's picture or texture fill: tiled at 96 dpi for a `tile` fill (when that is a sane
    /// number of tiles), else stretched over the page.
    pub(super) fn page_picture(&mut self, s: &mut Surface, pic: &wordcraft_doc::PagePicture, w: f32, h: f32) {
        const MAX_TILES: f32 = 4096.0;
        if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
            return;
        }
        let dims = self.doc.media.get(&pic.media).and_then(|b| wordcraft_geom::picture::dimensions(b.as_slice()));
        // Centred once at its natural size (an ODT page background that doesn't repeat).
        if let Some((pw, ph)) = dims.filter(|_| pic.fill_type.eq_ignore_ascii_case("center")) {
            let (iw, ih) = centred_size(pw, ph, w, h);
            self.picture(s, &Rect::new((w - iw) / 2.0, (h - ih) / 2.0, iw, ih), &pic.media, &[0.0; 4], 1.0, PicFx::default());
            return;
        }
        if let Some((pw, ph)) = dims.filter(|_| pic.fill_type.eq_ignore_ascii_case("tile")) {
            let (tw, th) = (pw as f32 * 0.75, ph as f32 * 0.75);
            if tw >= 1.0 && th >= 1.0 && (w / tw).ceil() * (h / th).ceil() <= MAX_TILES {
                let mut y = 0.0;
                while y < h {
                    let mut x = 0.0;
                    while x < w {
                        self.picture(s, &Rect::new(x, y, tw, th), &pic.media, &[0.0; 4], 1.0, PicFx::default());
                        x += tw;
                    }
                    y += th;
                }
                return;
            }
        }
        self.picture(s, &Rect::new(0.0, 0.0, w, h), &pic.media, &[0.0; 4], 1.0, PicFx::default());
    }

    /// TagCraft: a picture at its own size (96 dots an inch), over and over in `rect`; once over all of it
    /// when that would be too many.
    fn tiles(&mut self, s: &mut Surface, rect: &Rect, media: &str, alpha: f32, fx: PicFx) {
        const MAX_TILES: f32 = 4096.0;
        let size = self.doc.media.get(media).and_then(|b| wordcraft_geom::picture::dimensions(b.as_slice()));
        let (tw, th) = size.map_or((0.0, 0.0), |(w, h)| (w as f32 * 0.75, h as f32 * 0.75));
        if tw < 1.0 || th < 1.0 || (rect.w / tw).ceil() * (rect.h / th).ceil() > MAX_TILES {
            return self.picture(s, rect, media, &[0.0; 4], alpha, fx);
        }
        let Some(area) = rect_path(rect) else { return };
        s.push_clip_path(&area, &FillRule::NonZero);
        for row in 0..(rect.h / th).ceil() as usize {
            for col in 0..(rect.w / tw).ceil() as usize {
                let at = Rect::new(rect.x + col as f32 * tw, rect.y + row as f32 * th, tw, th);
                self.picture(s, &at, media, &[0.0; 4], alpha, fx);
            }
        }
        s.pop();
    }

    fn picture(&mut self, s: &mut Surface, rect: &Rect, media: &str, crop: &[f32; 4], alpha: f32, fx: PicFx) {
        let Some(clip) = rect_path(rect) else { return };
        if let Some(v) = self.vector(media) {
            vector_picture(self, s, &v, rect, crop, &clip, alpha);
            return;
        }
        let Some(img) = self.image(media, fx) else {
            s.set_stroke(None);
            s.set_fill(Some(fill(Rgb(0xD0, 0xD0, 0xD0), 1.0)));
            s.draw_path(&clip);
            s.set_fill(None);
            return;
        };
        let [cl, ct, vis_w, vis_h] = wordcraft_layout::crop_window(*crop).map(|v| v as f32);
        let (fw, fh) = (rect.w / vis_w, rect.h / vis_h);
        let Some(size) = Size::from_wh(fw.max(0.01), fh.max(0.01)) else { return };
        let fade = alpha < 0.999;
        if fade {
            s.push_opacity(norm(alpha));
        }
        s.push_clip_path(&clip, &FillRule::NonZero);
        s.push_transform(&Transform::from_translate(rect.x - cl * fw, rect.y - ct * fh));
        s.draw_image(img, size);
        s.pop();
        s.pop();
        if fade {
            s.pop();
        }
    }
}

/// A centred page picture's size: its natural size (pixels at 96 dpi), scaled down by one factor
/// for both sides when it is more than four pages wide or tall, so it keeps its shape.
fn centred_size(pw: u32, ph: u32, w: f32, h: f32) -> (f32, f32) {
    let (nw, nh) = (pw as f32 * 0.75, ph as f32 * 0.75);
    if !(nw > 0.0 && nh > 0.0) {
        return (0.0, 0.0);
    }
    let k = ((w * 4.0) / nw).min((h * 4.0) / nh).min(1.0);
    (nw * k, nh * k)
}

#[cfg(test)]
mod centred_tests {
    #[test]
    fn a_centred_picture_too_big_keeps_its_shape() {
        // Fits: natural size.
        assert_eq!(super::centred_size(400, 200, 612.0, 792.0), (300.0, 150.0));
        // Very wide: scaled by one factor to four pages wide, height in proportion.
        let (w, h) = super::centred_size(40_000, 1_000, 100.0, 100.0);
        assert!((w - 400.0).abs() < 0.01 && (h - 10.0).abs() < 0.01, "{w} x {h}");
        assert_eq!(super::centred_size(0, 10, 100.0, 100.0), (0.0, 0.0));
    }
}
