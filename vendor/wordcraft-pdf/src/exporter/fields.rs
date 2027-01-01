//! TagCraft: the form fields on a paragraph's lines (see [`crate::fields`]). For the piece of a
//! paragraph being drawn, [`Exporter::find_spots`] works out where each field is; the draws of
//! the piece then go through [`Exporter::field_item`], which leaves a `Form` tag where the field
//! is read and draws what the field shows apart from the page's own content.

use super::super::fields::{self, FormField, FormKind};
use super::super::krilla;
use super::super::paint::{fill, rect_path};
use super::super::tags::{Part, Role, TagEntry};
use super::{Artifact, ArtifactType, ClKind, ContentTag, DocPath, Draw, Exporter, InlineObject, LineStyle, Node, ShapeKind, StoryRef, Surface, Tag, TagGroup, TagKind};
use krilla::paint::FillRule;
use krilla::tagging::TagId;
use word_shapes::controls::{Control, Kind};
use wordcraft_doc::TextColor;
use wordcraft_geom::Rect;
use wordcraft_doc::props::TextDirection;
use wordcraft_layout::para::ParaLayout;

/// What a field's piece on a line is drawn as.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum SpotKind {
    /// A legacy check box: layout draws its square, and its cross when it is checked, as shapes.
    Box,
    /// A check box control: one character, the symbol of its state. `swap` when the other
    /// state's symbol comes from the same font.
    Tick { checked: bool, on: char, off: char, swap: bool },
    /// A control of the Control Toolbox: a picture.
    Control,
    /// The text the field shows.
    Value,
}

/// Whether the object is or starts a form field.
fn is_field(o: &InlineObject) -> bool {
    matches!(o, InlineObject::ControlStart { .. }) || o.legacy_form().is_some() || fields::control_of(o).is_some()
}

/// A field's piece on one line of the paragraph piece being drawn.
pub(crate) struct Spot {
    /// Index in [`Exporter::fields`].
    field: usize,
    kind: SpotKind,
    /// The line's room the field's own characters take, and the line's top and bottom: a glyph in
    /// it is the field's.
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
    /// The field's place on the page (left, top, right, bottom).
    rect: [f32; 4],
    /// The line holds right-to-left text: its draws are not in the order they are seen.
    bidi: bool,
    control: Option<Control>,
}

impl Spot {
    fn holds(&self, x: f32, y: f32) -> bool {
        self.left - 0.01 <= x && x < self.right - 0.01 && self.top <= y && y <= self.bottom
    }

    fn near(&self, x: f32, y: f32) -> bool {
        let [l, t, r, b] = self.rect;
        l - 0.5 <= x && x <= r + 0.5 && t - 0.5 <= y && y <= b + 0.5
    }
}

/// A field found in a paragraph: its object, and the characters of the paragraph that are its.
struct Found {
    object: usize,
    /// The field's place in the paragraph's text, its own markers included.
    span: (usize, usize),
    from: usize,
    to: usize,
    kind: FormKind,
    title: String,
    hint: String,
    name: String,
    /// A check box control's symbols: checked, unchecked, and whether one font has both.
    tick: Option<(char, char, bool)>,
    control: Option<Control>,
}

impl Exporter<'_> {
    /// Notes where the form fields are on lines `lines` of a paragraph placed at `origin`.
    pub(super) fn find_spots(
        &mut self,
        (story, path): (StoryRef, &DocPath),
        pl: &ParaLayout,
        lines: std::ops::Range<usize>,
        (x, y): (f32, f32),
        turn: TextDirection,
    ) {
        self.spots.clear();
        if !(self.opts.tagged && self.opts.form_fields) || turn != TextDirection::Horizontal {
            return;
        }
        let doc = self.doc;
        let Some(p) = doc.para(story, path) else { return };
        if !p.objects.iter().any(is_field) {
            return;
        }
        // Where each object is in the paragraph's text.
        let at: Vec<usize> = p.text.char_indices().filter(|(_, c)| *c == wordcraft_doc::para::OBJ).map(|(i, _)| i).collect();
        let mut found: Vec<Found> = Vec::new();
        for (object, o) in p.objects.iter().enumerate() {
            let Some(&start) = at.get(object) else { break };
            // A control inside a control that is a field is part of that field.
            if found.iter().any(|f| f.from <= start && start < f.to) {
                continue;
            }
            if let Some((kind, title, name)) = fields::legacy(o) {
                let span = (start, start + wordcraft_doc::para::OBJ.len_utf8());
                found.push(Found { object, span, from: start, to: start + 1, kind, title, hint: name.clone(), name, tick: None, control: None });
            } else if let Some(c) = fields::control_of(o) {
                // a floating one is drawn on its own ([`Exporter::floating_control`])
                if matches!(o, InlineObject::Image { float, .. } if float.wrap != wordcraft_doc::para::Wrap::Inline) {
                    continue;
                }
                let (kind, title, _) = fields::toolbox(&c);
                let span = (start, start + wordcraft_doc::para::OBJ.len_utf8());
                found.push(Found { object, span, from: start, to: start + 1, kind, title, hint: c.name.clone(), name: c.name.clone(), tick: None, control: Some(c) });
            } else if let InlineObject::ControlStart { control } = o {
                let mut depth = 0usize;
                let mut end = None;
                for (j, q) in p.objects.iter().enumerate().skip(object + 1) {
                    match q {
                        InlineObject::ControlStart { .. } => depth += 1,
                        InlineObject::ControlEnd if depth == 0 => {
                            end = Some(j);
                            break;
                        }
                        InlineObject::ControlEnd => depth -= 1,
                        _ => {}
                    }
                }
                let Some(&stop) = end.and_then(|e| at.get(e)) else { continue };
                let content: String = p.text.get(start..stop).unwrap_or("").chars().filter(|c| *c != wordcraft_doc::para::OBJ).collect();
                let Some(kind) = fields::control(control, &content) else { continue };
                // one that holds a field's result, a picture or a formula is not empty
                let holds = p.objects.iter().zip(&at).any(|(o, k)| start < *k && *k < stop && (!o.plain_text().trim().is_empty() || o.frame().is_some() || matches!(o, InlineObject::Equation { .. })));
                if holds && matches!(kind, FormKind::Text { .. }) {
                    continue;
                }
                let tick = match &control.kind {
                    wordcraft_doc::ControlKind::CheckBox { checked_char, checked_font, unchecked_char, unchecked_font, .. } => {
                        Some((*checked_char, *unchecked_char, checked_font.eq_ignore_ascii_case(unchecked_font)))
                    }
                    _ => None,
                };
                // The words an empty control shows name it when its author wrote them ("First
                // name"), not when they are Word's own ("Click or tap here to enter text.").
                let shown = if control.showing_placeholder { content.trim() } else { "" };
                let words_of_word = shown == control.kind.default_placeholder() || ["Click ", "Choose an item", "Tap "].iter().any(|w| shown.starts_with(w));
                let hint = if shown.is_empty() { control.tag.trim() } else { shown };
                let title = match control.title.trim() {
                    "" if !shown.is_empty() && !words_of_word => shown,
                    t => t,
                };
                found.push(Found {
                    object,
                    span: (start, stop + wordcraft_doc::para::OBJ.len_utf8()),
                    from: start + 1,
                    to: stop,
                    kind,
                    title: title.to_string(),
                    hint: hint.to_string(),
                    name: control.tag.trim().to_string(),
                    tick,
                    control: None,
                });
            }
        }
        // The paragraph's own words around each field.
        let piece = |a: usize, b: usize| p.text.get(a..b.max(a)).unwrap_or("");
        let said = |t: &str| t.chars().any(|c| !c.is_whitespace() && c != wordcraft_doc::para::OBJ);
        let boxes = fields::Boxes {
            count: found.iter().filter(|f| matches!(f.kind, FormKind::Check { .. } | FormKind::Radio { .. })).count(),
            // nothing follows the last box, and words stand before the first
            words_first: found.last().is_some_and(|f| matches!(f.kind, FormKind::Check { .. } | FormKind::Radio { .. }) && !said(piece(f.span.1, p.text.len())))
                && found.first().is_some_and(|f| said(piece(0, f.span.0))),
        };
        let lead = piece(0, found.first().map_or(0, |f| f.span.0));
        // Check boxes with nothing before them answer the paragraph before theirs, when it asks
        // ("Does the trip need insurance?", then "☐ Yes  ☐ No").
        let asked = (boxes.count > 1 && !said(lead) && path.last() > 0)
            .then(|| doc.para(story, &path.with_last(path.last() - 1)))
            .flatten()
            .filter(|q| !q.objects.iter().any(is_field))
            .map(|q| q.text.trim())
            .filter(|q| q.ends_with(['?', ':']));
        let lead = asked.unwrap_or(lead);
        let labels: Vec<String> = (0..found.len())
            .map(|n| {
                let before = piece(n.checked_sub(1).and_then(|m| found.get(m)).map_or(0, |f| f.span.1), found[n].span.0);
                let after = piece(found[n].span.1, found.get(n + 1).map_or(p.text.len(), |f| f.span.0));
                fields::label(&found[n].kind, before, after, lead, boxes)
            })
            .collect();
        let Some(first) = pl.lines.get(lines.start) else { return };
        let page = self.at.0.saturating_sub(1);
        for li in lines.clone() {
            let Some(line) = pl.lines.get(li) else { continue };
            let top = y + (line.top - first.top);
            let base = top + (line.baseline - line.top);
            let bottom = top + line.height;
            let on_line = line.c0..line.c1.min(pl.clusters.len());
            for (f, label) in found.iter().zip(&labels) {
                let own = |k: &usize| pl.clusters.get(*k).is_some_and(|c| f.from <= c.start && c.start < f.to);
                let ks: Vec<usize> = on_line.clone().filter(own).collect();
                let (Some(&k0), Some(&k1)) = (ks.first(), ks.last()) else { continue };
                let l = ks.iter().filter_map(|k| line.cl_left(*k)).fold(f32::INFINITY, f32::min);
                let r = ks.iter().filter_map(|k| line.cl_right(*k)).fold(f32::NEG_INFINITY, f32::max);
                let (Some(c), true) = (pl.clusters.get(k0), l.is_finite() && r.is_finite()) else { continue };
                let style = pl.styles.get(c.style as usize);
                let size = style.map_or(10.0, |s| s.size).max(1.0);
                let (left, right) = (x + l, x + r);
                let (asc, desc) = match style {
                    _ if line.text_asc > 0.0 => (line.text_asc, line.text_desc.max(0.0)),
                    Some(s) => (s.ascent, s.descent),
                    None => (size * 0.8, size * 0.2),
                };
                let (kind, rect) = match (&f.kind, f.tick) {
                    _ if f.control.is_some() => (SpotKind::Control, [left, base - c.obj_h.max(0.0), right, base + c.obj_d]),
                    // only a control of the toolbox is one
                    (FormKind::Radio { .. }, _) => continue,
                    (FormKind::Check { checked, .. }, Some((on, off, swap))) => {
                        // The symbol's square: an em wide, standing a little below the baseline.
                        let side = (right - left).max(size * 0.5);
                        (SpotKind::Tick { checked: *checked, on, off, swap }, [left, base - side * 0.88, left + side, base + side * 0.12])
                    }
                    (FormKind::Check { .. }, None) => {
                        // As layout draws it: a square inset in the room the box takes on its line.
                        let (w, h) = (c.adv, c.obj_h.max(0.0) + c.obj_d);
                        let inset = wordcraft_layout::display::CHECK_BOX_INSET.min(w / 4.0).min(h / 4.0).max(0.0);
                        let frame_top = base - c.obj_h.max(0.0);
                        (SpotKind::Box, [left + inset, frame_top + inset, left + w - inset, frame_top + h - inset])
                    }
                    (FormKind::Text { .. }, _) | (FormKind::Choice { .. }, _) => {
                        // A field with the line to itself from where it starts takes the rest of the
                        // line, so there is room to write in; one with text after it keeps the room
                        // Word gives it, and no less than Word's five en spaces.
                        let whole = !pl.clusters.iter().any(|o| f.from <= o.start && o.start < f.to && !(line.start <= o.start && o.start < line.stop));
                        let follows = (k1 + 1..on_line.end).any(|k| {
                            pl.clusters.get(k).is_some_and(|o| match o.kind {
                                ClKind::Text => pl.shown.binary_search_by_key(&k, |(i, _, _)| *i).is_ok() || !fields::blank(p.text.get(o.start..o.end).unwrap_or("")),
                                ClKind::Object(_) => o.adv > 0.0,
                                _ => false,
                            })
                        });
                        let mut edge = right.max(left + size * 2.5);
                        if whole && !follows && line.vis.is_empty() && x + line.right > edge {
                            edge = x + line.right;
                        }
                        (SpotKind::Value, [left, base - asc, edge, base + desc])
                    }
                };
                let key = (story, path.clone(), f.object);
                let field = match self.field_index.get(&key) {
                    Some(i) => *i,
                    None => {
                        let i = self.fields.len();
                        let color = match style.map(|s| &s.rc.color) {
                            Some(TextColor::Rgb(c)) => [c.0, c.1, c.2],
                            _ => [0, 0, 0],
                        };
                        self.fields.push(FormField {
                            id: tag_id(i).as_bytes().to_vec(),
                            rects: Vec::new(),
                            page_height: self.page_h,
                            kind: f.kind.clone(),
                            title: f.title.clone(),
                            label: label.clone(),
                            hint: f.hint.clone(),
                            name: f.name.clone(),
                            size: f.control.as_ref().map_or(size, |c| c.size),
                            color: f.control.as_ref().map_or(color, |c| c.fore),
                            dress: f.control.as_ref().map(|c| fields::toolbox(c).2),
                        });
                        self.field_index.insert(key, i);
                        i
                    }
                };
                if let Some(ff) = self.fields.get_mut(field) {
                    ff.rects.push((page, f.control.as_ref().map_or(rect, |c| answers_in(c, rect))));
                }
                // A legacy check box is found by its square, anything else by its characters.
                let (left, right) = if kind == SpotKind::Box { (rect[0], rect[2]) } else { (left, right) };
                self.spots.push(Spot { field, kind, left, right, top, bottom, rect, bidi: !line.vis.is_empty(), control: f.control.clone() });
            }
        }
    }

    /// One draw of the paragraph piece: true when it is a field's (or holds one's characters) and
    /// has been dealt with here.
    pub(super) fn field_item(&mut self, s: &mut Surface, d: &Draw, idx: usize) -> bool {
        match d {
            Draw::Image { rect, .. } => {
                let (cx, cy) = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
                let Some(i) = self.spots.iter().position(|sp| sp.kind == SpotKind::Control && sp.near(cx, cy)) else { return false };
                let Some(c) = self.spots.get(i).and_then(|sp| sp.control.clone()) else { return false };
                self.form_node(idx, i);
                self.control_drawn(s, &c, [rect.x, rect.y, rect.x + rect.w, rect.y + rect.h], std::slice::from_ref(d));
                true
            }
            Draw::Shape { rect, kind: ShapeKind::Rectangle, fill: None, .. } => {
                let (cx, cy) = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
                let Some(i) = self.spots.iter().position(|sp| sp.kind == SpotKind::Box && sp.near(cx, cy)) else { return false };
                self.form_node(idx, i);
                // The square stays on the page; the cross is the field's "on" look.
                self.tagged(s, Role::Artifact(ArtifactType::Other), None, |me, s| me.draw(s, d));
                let Some(sp) = self.spots.get(i) else { return true };
                let ([l, t, r, b], color) = (sp.rect, self.field_color(sp.field));
                let cross = [stroke((l, t, r, b), 0.48, color), stroke((r, t, l, b), 0.48, color)];
                self.look(s, i, |me, s| {
                    for d in &cross {
                        me.draw(s, d);
                    }
                });
                true
            }
            // The cross layout draws in a checked legacy box.
            Draw::Line { x0, y0, x1, y1, .. } => self.spots.iter().any(|sp| sp.kind == SpotKind::Box && sp.near(*x0, *y0) && sp.near(*x1, *y1)),
            Draw::Glyphs { .. } => self.field_glyphs(s, d, idx),
            _ => false,
        }
    }

    /// The `Form` tags of the fields of this piece that no draw has placed yet (a field that
    /// shows nothing), read at the piece's end.
    pub(super) fn end_spots(&mut self, idx: usize) {
        for i in 0..self.spots.len() {
            self.form_node(idx, i);
        }
        self.spots.clear();
    }

    fn field_color(&self, field: usize) -> wordcraft_doc::Rgb {
        let [r, g, b] = self.fields.get(field).map_or([0, 0, 0], |f| f.color);
        wordcraft_doc::Rgb(r, g, b)
    }

    /// The field's `Form` tag, where it is read in the paragraph: once for each field.
    fn form_node(&mut self, idx: usize, spot: usize) {
        let Some(field) = self.spots.get(spot).map(|sp| sp.field) else { return };
        if !self.field_tagged.insert(field) {
            return;
        }
        let mut tag: TagKind = Tag::Form.into();
        tag.set_id(Some(tag_id(field)));
        if let Some(e) = self.tags.get_mut(idx) {
            e.children.push(Node::Group(TagGroup::new(tag)));
        }
    }

    /// Draws something a field shows: one group, in an artifact of type Page whose box is the
    /// field's piece (see [`crate::fields`]).
    fn look(&mut self, s: &mut Surface, spot: usize, f: impl FnOnce(&mut Self, &mut Surface)) {
        let Some(rect) = self.spots.get(spot).map(|sp| sp.rect) else { return };
        self.look_in(s, rect, f);
    }

    fn look_in(&mut self, s: &mut Surface, [l, t, r, b]: [f32; 4], f: impl FnOnce(&mut Self, &mut Surface)) {
        s.start_tagged(ContentTag::Artifact(Artifact::new(ArtifactType::Page, krilla::geom::Rect::from_ltrb(l, t, r, b))));
        s.push_isolated();
        f(self, s);
        s.pop();
        s.end_tagged();
    }

    /// A floating control of the Control Toolbox: a field of its own, read where a floating picture
    /// is.
    pub(super) fn floating_control(&mut self, s: &mut Surface, c: &Control, rect: [f32; 4], source: Option<(StoryRef, DocPath)>, draws: &[Draw]) {
        let (kind, title, dress) = fields::toolbox(c);
        let i = self.fields.len();
        self.fields.push(FormField {
            id: tag_id(i).as_bytes().to_vec(),
            rects: vec![(self.at.0.saturating_sub(1), answers_in(c, rect))],
            page_height: self.page_h,
            kind,
            title,
            label: String::new(),
            hint: c.name.clone(),
            name: c.name.clone(),
            size: c.size,
            color: c.fore,
            dress: Some(dress),
        });
        self.field_tagged.insert(i);
        let mut tag: TagKind = Tag::Form.into();
        tag.set_id(Some(tag_id(i)));
        let children = vec![Node::Group(TagGroup::new(tag))];
        self.tags.push(TagEntry { kind: Tag::Div.into(), children, source, at: self.at, part: Part::Plain, label: Vec::new(), lang: None });
        self.control_drawn(s, c, rect, draws);
    }

    /// Draws a control of the Control Toolbox, whose picture is `draws`: what never changes stays on
    /// the page, and what its answer changes is the field's. A box or a circle is drawn anew, so
    /// that both its looks are alike; its words stay as the picture has them.
    fn control_drawn(&mut self, s: &mut Surface, c: &Control, rect: [f32; 4], draws: &[Draw]) {
        let [l, t, r, b] = answers_in(c, rect);
        let whole = Rect::new(rect[0], rect[1], rect[2] - rect[0], rect[3] - rect[1]);
        let part = Rect::new(l, t, r - l, b - t);
        // a little more is left out than is drawn anew: the picture's own box may stand out
        let hole = Rect::new((l - 0.3).max(whole.x), (t - 0.3).max(whole.y), r - l + 0.6, b - t + 0.6);
        let grey = wordcraft_doc::Rgb(0x69, 0x69, 0x69);
        let rgb = |[r, g, b]: [u8; 3]| wordcraft_doc::Rgb(r, g, b);
        if matches!(c.kind, Kind::Check | Kind::Radio) {
            let around = {
                let mut p = krilla::geom::PathBuilder::new();
                for q in [&whole, &hole] {
                    if let Some(q) = krilla::geom::Rect::from_ltrb(q.x, q.y, q.x + q.w, q.y + q.h) {
                        p.push_rect(q);
                    }
                }
                p.finish()
            };
            self.tagged(s, Role::Artifact(ArtifactType::Other), None, |me, s| {
                let Some(around) = &around else { return };
                s.push_clip_path(around, &FillRule::EvenOdd);
                for d in draws {
                    me.draw(s, d);
                }
                s.pop();
            });
            let (m, side) = (0.4, r - l);
            let frame = [l + m, t + m, r - m, b - m];
            for on in [false, true] {
                self.look_in(s, [l, t, r, b], |me, s| {
                    let radio = c.kind == Kind::Radio;
                    area(s, frame, radio, Some(wordcraft_doc::Rgb(255, 255, 255)), Some(grey));
                    if on && radio {
                        let d = side * 0.3;
                        area(s, [l + d, t + d, r - d, b - d], true, Some(wordcraft_doc::Rgb(0, 0, 0)), None);
                    } else if on {
                        let at = |x: f32, y: f32| (l + side * x, t + side * y);
                        let ((ax, ay), (bx, by), (cx, cy)) = (at(0.22, 0.5), at(0.42, 0.72), at(0.8, 0.25));
                        let black = wordcraft_doc::Rgb(0, 0, 0);
                        for line in [(ax, ay, bx, by), (bx, by, cx, cy)] {
                            me.draw(s, &stroke(line, side * 0.15, black));
                        }
                    }
                });
            }
            return;
        }
        self.tagged(s, Role::Artifact(ArtifactType::Other), None, |_, s| {
            let line = c.edge.map(rgb).or(c.sunken.then_some(grey));
            let m = if line.is_some() { 0.4 } else { 0.0 };
            area(s, [rect[0] + m, rect[1] + m, rect[2] - m, rect[3] - m], false, Some(rgb(c.back)), line);
        });
        self.look_in(s, [l, t, r, b], |me, s| {
            let Some(clip) = rect_path(&part) else { return };
            s.push_clip_path(&clip, &FillRule::NonZero);
            for d in draws {
                me.draw(s, d);
            }
            s.pop();
        });
    }

    /// A run of glyphs: the glyphs of a field's piece go to the field, the others stay the
    /// paragraph's text, and each field of the line is read where it stands among them.
    fn field_glyphs(&mut self, s: &mut Surface, d: &Draw, idx: usize) -> bool {
        let Draw::Glyphs { glyphs, ranges, .. } = d else { return false };
        if glyphs.is_empty() || ranges.len() != glyphs.len() {
            return false;
        }
        let inside: Vec<Option<usize>> = glyphs.iter().map(|g| self.spots.iter().position(|sp| sp.kind != SpotKind::Box && sp.holds(g.1, g.2))).collect();
        // The fields of a glyph's line not read yet that stand at or before it.
        let due = |me: &Self, g: &(u32, f32, f32)| -> Vec<usize> {
            let waits = |sp: &Spot| !sp.bidi && !me.field_tagged.contains(&sp.field) && sp.top <= g.2 && g.2 <= sp.bottom && sp.left <= g.1 + 0.01;
            me.spots.iter().enumerate().filter(|(_, sp)| waits(sp)).map(|(i, _)| i).collect()
        };
        if inside.iter().all(Option::is_none) && glyphs.iter().all(|g| due(self, g).is_empty()) {
            return false;
        }
        let mut run: Vec<usize> = Vec::new();
        let mut run_in: Option<usize> = None;
        for (gi, g) in glyphs.iter().enumerate() {
            let now = due(self, g);
            if !now.is_empty() || inside.get(gi).copied().flatten() != run_in {
                self.field_run(s, d, idx, &run, run_in);
                run.clear();
                for i in now {
                    self.form_node(idx, i);
                }
                run_in = inside.get(gi).copied().flatten();
            }
            run.push(gi);
        }
        self.field_run(s, d, idx, &run, run_in);
        true
    }

    /// Glyphs `run` of a glyph draw: the paragraph's text, or what the field of `spot` shows.
    fn field_run(&mut self, s: &mut Surface, d: &Draw, idx: usize, run: &[usize], spot: Option<usize>) {
        if run.is_empty() {
            return;
        }
        let part = glyphs_of(d, run);
        let Some(i) = spot else {
            // What is left of a piece that shows no text is not read (as in `line_item`).
            match &part {
                Draw::Glyphs { link: None, .. } if self.blank_piece => self.tagged(s, Role::Artifact(ArtifactType::Layout), None, |me, s| me.draw(s, &part)),
                _ => self.draw_line_glyphs(s, &part, idx, None),
            }
            return;
        };
        match self.spots.get(i).map(|sp| sp.kind) {
            // The blanks an empty field of an old form holds show nothing.
            Some(SpotKind::Value) if matches!(&part, Draw::Glyphs { text, ranges, .. } if ranges.iter().all(|r| fields::blank(text.get(r.clone()).unwrap_or("")))) => {}
            // The words an empty control shows are drawn as Word prints them, but are not its value.
            Some(SpotKind::Value) => self.look(s, i, |me, s| me.draw(s, &part)),
            Some(SpotKind::Tick { checked, on, off, swap }) => {
                // The "off" look, then the "on" look: the symbol drawn for the state it is in, and
                // the other state's symbol in its place, or drawn in lines when its font is another.
                for (state, symbol) in [(false, off), (true, on)] {
                    let drawn = if state == checked { Some(part.clone()) } else { Some(symbol).filter(|_| swap).and_then(|ch| with_symbol(&part, ch)) };
                    let ([l, t, r, b], color) = self.spots.get(i).map_or(([0.0; 4], wordcraft_doc::Rgb(0, 0, 0)), |sp| (sp.rect, self.field_color(sp.field)));
                    self.look(s, i, |me, s| match drawn {
                        Some(d) => me.draw(s, &d),
                        None => {
                            let m = (r - l) * 0.12;
                            let (l, t, r, b) = (l + m, t + m, r - m, b - m);
                            let mut lines = vec![stroke((l, t, r, t), 0.6, color), stroke((r, t, r, b), 0.6, color), stroke((r, b, l, b), 0.6, color), stroke((l, b, l, t), 0.6, color)];
                            if state {
                                lines.extend([stroke((l, t, r, b), 0.6, color), stroke((r, t, l, b), 0.6, color)]);
                            }
                            for d in &lines {
                                me.draw(s, d);
                            }
                        }
                    });
                }
            }
            _ => {}
        }
    }
}

/// The part of a control's place on the page that its answer changes: the box or circle of a check
/// box or option button, the inside of anything else.
fn answers_in(c: &Control, [l, t, r, b]: [f32; 4]) -> [f32; 4] {
    if matches!(c.kind, Kind::Check | Kind::Radio) {
        let [x0, y0, x1, y1] = c.box_in(r - l, b - t);
        return [l + x0, t + y0, l + x1, t + y1];
    }
    let edge = if c.sunken { 1.5 } else if c.edge.is_some() { 0.75 } else { 0.0 };
    let edge = f32::min(edge, (r - l).min(b - t) / 4.0);
    [l + edge, t + edge, r - edge, b - edge]
}

/// A rectangle or an ellipse, filled and with a thin line round it.
fn area(s: &mut Surface, [l, t, r, b]: [f32; 4], round: bool, inside: Option<wordcraft_doc::Rgb>, line: Option<wordcraft_doc::Rgb>) {
    let path = if round {
        let (cx, cy, w, h) = ((l + r) / 2.0, (t + b) / 2.0, (r - l) / 2.0, (b - t) / 2.0);
        // how far a quarter circle's handles are
        let (kx, ky) = (w * 0.5523, h * 0.5523);
        let mut p = krilla::geom::PathBuilder::new();
        p.move_to(r, cy);
        p.cubic_to(r, cy + ky, cx + kx, b, cx, b);
        p.cubic_to(cx - kx, b, l, cy + ky, l, cy);
        p.cubic_to(l, cy - ky, cx - kx, t, cx, t);
        p.cubic_to(cx + kx, t, r, cy - ky, r, cy);
        p.close();
        p.finish()
    } else {
        rect_path(&Rect::new(l, t, r - l, b - t))
    };
    let Some(path) = path else { return };
    s.set_fill(inside.map(|c| fill(c, 1.0)));
    s.set_stroke(line.map(|c| krilla::paint::Stroke { paint: fill(c, 1.0).paint, width: 0.75, ..Default::default() }));
    s.draw_path(&path);
    s.set_fill(None);
    s.set_stroke(None);
}

fn tag_id(field: usize) -> TagId {
    TagId::from(format!("tcfield{field}").bytes())
}

fn stroke((x0, y0, x1, y1): (f32, f32, f32, f32), width: f32, color: wordcraft_doc::Rgb) -> Draw {
    Draw::Line { x0, y0, x1, y1, width, color, stroke: LineStyle::Solid, alpha: 1.0, text_bg: None }
}

/// A glyph draw cut down to glyphs `run`, with the text they show.
pub(super) fn glyphs_of(d: &Draw, run: &[usize]) -> Draw {
    let Draw::Glyphs { face, size, glyphs, color, alpha, synth_bold, synth_italic, text, link, ranges, text_bg, x_scale } = d else { return d.clone() };
    let own = || run.iter().filter_map(|i| ranges.get(*i));
    let mut lo = own().map(|r| r.start).min().unwrap_or(0).min(text.len());
    let mut hi = own().map(|r| r.end).max().unwrap_or(lo).clamp(lo, text.len());
    while lo > 0 && !text.is_char_boundary(lo) {
        lo -= 1;
    }
    while hi < text.len() && !text.is_char_boundary(hi) {
        hi += 1;
    }
    let within = |n: usize| n.clamp(lo, hi) - lo;
    Draw::Glyphs {
        face: *face,
        size: *size,
        glyphs: run.iter().filter_map(|i| glyphs.get(*i).copied()).collect(),
        color: *color,
        alpha: *alpha,
        synth_bold: *synth_bold,
        synth_italic: *synth_italic,
        text: text.get(lo..hi).unwrap_or("").to_string(),
        link: link.clone(),
        ranges: own().map(|r| within(r.start)..within(r.end).max(within(r.start))).collect(),
        text_bg: *text_bg,
        x_scale: *x_scale,
    }
}

/// A glyph draw with its glyphs replaced by the font's glyph for `symbol`; `None` when the font
/// has none.
fn with_symbol(d: &Draw, symbol: char) -> Option<Draw> {
    let mut d = d.clone();
    let Draw::Glyphs { face, glyphs, .. } = &mut d else { return None };
    let gid = face.glyph_for(symbol);
    if gid == 0 {
        return None;
    }
    for g in glyphs.iter_mut() {
        g.0 = gid;
    }
    Some(d)
}
