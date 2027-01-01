use super::{
    Anchor, Arc, CharProps, El, Float, FloatAlign, InlineObject, MAX_STORY_DEPTH, MAX_VML_GROUP_DEPTH, Paragraph, PartKind, Reader, Rels, Rgb,
    ShapeExtra, ShapeKind, StoryCtx, TextColor, Wrap, int, measure, para_block, vml_color, vml_fill, vml_fraction, vml_preset_kind,
};
use word_shapes::edge::Corner;

#[derive(Clone, Copy)]
struct VmlGroupSpace {
    origin: (f32, f32),
    scale: (f32, f32),
    depth: usize,
}

/// Borrowed templates for one picture. Build once so repeated missing IDs do not
/// rescan the picture's groups. Direct definitions keep their existing priority.
struct VmlLinks<'a> {
    pict: &'a El,
    templates: std::collections::HashMap<&'a str, Option<&'a str>>,
    member_links: bool,
}

impl<'a> VmlLinks<'a> {
    fn new(pict: &'a El, member_links: bool) -> Self {
        let mut links = Self { pict, templates: Default::default(), member_links };
        links.definitions(pict);
        for group in pict.els().filter(|e| e.name == "v:group") {
            links.group(group, 0);
        }
        links
    }

    fn definitions(&mut self, parent: &'a El) {
        for template in parent.els().filter(|e| e.name == "v:shapetype") {
            if let Some(id) = template.attr("id") {
                self.templates.entry(id).or_insert_with(|| template.attr("href"));
            }
        }
    }

    fn group(&mut self, group: &'a El, depth: usize) {
        self.definitions(group);
        if depth < MAX_VML_GROUP_DEPTH {
            for nested in group.els().filter(|e| e.name == "v:group") {
                self.group(nested, depth + 1);
            }
        }
    }

    fn target(&self, shape: &'a El) -> Option<&'a str> {
        shape
            .attr("href")
            .or_else(|| {
                let id = shape.attr("type")?.trim().trim_start_matches('#');
                self.templates.get(id).copied().flatten()
            })
            .map(str::trim)
            .filter(|target| !target.is_empty())
    }

    fn keep(&self, reader: &mut Reader<'_>, shape: &'a El) -> Option<String> {
        if !self.member_links {
            return None;
        }
        self.target(shape).and_then(|target| reader.keep_drawing_link(target))
    }
}

impl Reader<'_> {
    /// Every legacy VML drawing in one `w:pict`, in document order: a `w:pict` may hold any
    /// number of shapes (ECMA-376 Part 4, VML), and each one is its own object. A `v:group`
    /// becomes an [`InlineObject::Group`].
    pub(super) fn read_vml_all<'a>(&mut self, sc: &mut StoryCtx, pict: &'a El, rels: &Rels) -> Vec<(InlineObject, Option<&'a str>)> {
        self.vml_objects(sc, pict, rels, craft_wordmodel::para::MAX_GROUP_CHILDREN, true)
    }

    fn vml_objects<'a>(
        &mut self,
        sc: &mut StoryCtx,
        pict: &'a El,
        rels: &Rels,
        limit: usize,
        member_links: bool,
    ) -> Vec<(InlineObject, Option<&'a str>)> {
        let links = VmlLinks::new(pict, member_links);
        let mut out = Vec::new();
        for e in pict.els().filter(|e| e.name.starts_with("v:") && e.local() != "shapetype") {
            if out.len() >= limit {
                break;
            }
            if sc.in_hf
                && let Some(wm) = vml_watermark(e)
            {
                // The document's watermark (the first one found); drawn on every page, not as
                // a shape, so it is not one of the objects this picture contributes.
                self.doc.settings.watermark.get_or_insert(wm);
                continue;
            }
            let o = if e.local() == "group" { self.read_vml_group(sc, &links, e, rels) } else { self.read_vml_shape(sc, pict, e, rels, None) };
            out.extend(o.map(|o| (o, links.target(e))));
        }
        out
    }

    /// The first VML drawing and its own target in `pict`, for an OLE object's
    /// picture and a selected `mc:Fallback` preview.
    pub(super) fn read_vml<'a>(&mut self, sc: &mut StoryCtx, pict: &'a El, rels: &Rels) -> Option<(InlineObject, Option<&'a str>)> {
        self.vml_objects(sc, pict, rels, 1, true).into_iter().next()
    }

    /// A native ink preview needs its media and root target, not member targets
    /// belonging to a group the ink renderer will not retain.
    pub(super) fn read_vml_preview<'a>(&mut self, sc: &mut StoryCtx, pict: &'a El, rels: &Rels) -> Option<(InlineObject, Option<&'a str>)> {
        self.vml_objects(sc, pict, rels, 1, false).into_iter().next()
    }

    /// A `v:group`: its own box from its `style`, its members in the space `coordsize` and
    /// `coordorigin` give it. Unlinked nested groups are flattened; a linked group keeps its
    /// own node and target, as in DrawingML. `None` when it has no member we can show. `pict` is the picture the group sits
    /// in, where a member's `v:shapetype` is written.
    fn read_vml_group<'a>(&mut self, sc: &mut StoryCtx, links: &VmlLinks<'a>, grp: &'a El, rels: &Rels) -> Option<InlineObject> {
        let style = grp.attr("style").unwrap_or("");
        let len = |k: &str| vml_style(style, k).and_then(|v| measure(v, 1.0)).unwrap_or(0.0).clamp(0.0, crate::units::MAX_LEN_PT);
        let (w, h) = (len("width"), len("height"));
        let float = vml_float(grp, style, sc.in_hf && !sc.from_cells);
        // The members' space; without a usable `coordsize` it is the group's own box.
        let (ch_w, ch_h) = vml_coordpair(grp, "coordsize").filter(|(cw, ch)| *cw > 0.0 && *ch > 0.0).unwrap_or((w.max(1.0), h.max(1.0)));
        let (cx, cy) = vml_coordpair(grp, "coordorigin").unwrap_or((0.0, 0.0));
        // TagCraft: a space finer than points can hold more units than a length may have, so its
        // members are measured in points.
        let limit = crate::units::MAX_LEN_PT / 4.0;
        let (sx, sy) = if w > 0.0 && h > 0.0 && (ch_w > limit || ch_h > limit) { (w / ch_w, h / ch_h) } else { (1.0, 1.0) };
        let (ch_w, ch_h) = (ch_w * sx, ch_h * sy);
        let mut children = Vec::new();
        let mut remaining = craft_wordmodel::para::MAX_GROUP_CHILDREN;
        self.vml_group_members(
            sc,
            links,
            grp,
            rels,
            VmlGroupSpace { origin: (-cx * sx, -cy * sy), scale: (sx, sy), depth: 0 },
            (&mut children, &mut remaining),
        );
        if children.is_empty() {
            return None;
        }
        Some(InlineObject::Group { w, h, float, ch_w, ch_h, children, canvas: None })
    }

    /// The members of VML group `g` into `out`, mapped into the outermost group's space by `t`
    /// (x0, y0, sx, sy: outer = x0 + inner × sx). A member is placed by `left`/`top` in that
    /// space, except a `v:line`, which carries its own offset in `from`.
    fn vml_group_members<'a>(
        &mut self,
        sc: &mut StoryCtx,
        links: &VmlLinks<'a>,
        g: &'a El,
        rels: &Rels,
        space: VmlGroupSpace,
        output: (&mut Vec<craft_wordmodel::para::GroupChild>, &mut usize),
    ) {
        let (out, remaining) = output;
        let (x0, y0) = space.origin;
        let (sx, sy) = space.scale;
        let max = crate::units::MAX_LEN_PT;
        let fit = |v: f32, lo: f32| craft_wordmodel::geom::finite(v).clamp(lo, max);
        for e in g.els() {
            if *remaining == 0 {
                return;
            }
            if !e.name.starts_with("v:") || e.local() == "shapetype" {
                continue;
            }
            if e.local() == "group" {
                self.vml_group_member(sc, links, e, rels, space, (&mut *out, &mut *remaining));
                continue;
            }
            let style = e.attr("style").unwrap_or("");
            let num = |k: &str| vml_style(style, k).and_then(|v| crate::units::group_units(v)).map_or(0.0, craft_wordmodel::geom::finite);
            let (ox, oy) = (num("left"), num("top"));
            let link = links.keep(self, e);
            let Some(mut obj) = self.read_vml_shape(sc, links.pict, e, rels, Some((sx, sy))) else { continue };
            // A member is placed by `x`/`y`, so a line's own offset comes off the member itself.
            let (dx, dy) = match obj.float_mut() {
                Some(f) => {
                    let d = (f.x, f.y);
                    (f.x, f.y) = (0.0, 0.0);
                    d
                }
                None => (0.0, 0.0),
            };
            for part in word_shapes::framed::members(obj, x0 + (ox + dx) * sx, y0 + (oy + dy) * sy) {
                if *remaining == 0 {
                    break;
                }
                *remaining -= 1;
                out.push(craft_wordmodel::para::GroupChild { x: fit(part.x, -max), y: fit(part.y, -max), obj: part.obj, link: link.clone() });
            }
        }
    }

    /// An inner group shares its root's retained-member budget. Only a group with its
    /// own target needs a node; unlinked groups keep the established flattening path.
    fn vml_group_member<'a>(
        &mut self,
        sc: &mut StoryCtx,
        links: &VmlLinks<'a>,
        e: &'a El,
        rels: &Rels,
        space: VmlGroupSpace,
        output: (&mut Vec<craft_wordmodel::para::GroupChild>, &mut usize),
    ) {
        if space.depth >= MAX_VML_GROUP_DEPTH {
            return;
        }
        let (out, remaining) = output;
        let (x0, y0) = space.origin;
        let (sx, sy) = space.scale;
        let style = e.attr("style").unwrap_or("");
        let num = |k: &str| vml_style(style, k).and_then(|v| crate::units::group_units(v)).map_or(0.0, craft_wordmodel::geom::finite);
        let ((ox, oy), (ew, eh)) = ((num("left"), num("top")), (num("width"), num("height")));
        let (cw, ch) = vml_coordpair(e, "coordsize").filter(|(cw, ch)| *cw > 0.0 && *ch > 0.0).unwrap_or((ew.max(1.0), eh.max(1.0)));
        let (cox, coy) = vml_coordpair(e, "coordorigin").unwrap_or((0.0, 0.0));
        let link = links.keep(self, e);
        if link.is_none() {
            let (kx, ky) = (ew / cw, eh / ch);
            let nt = (x0 + (ox - cox * kx) * sx, y0 + (oy - coy * ky) * sy, sx * kx, sy * ky);
            self.vml_group_members(
                sc,
                links,
                e,
                rels,
                VmlGroupSpace { origin: (nt.0, nt.1), scale: (nt.2, nt.3), depth: space.depth + 1 },
                (out, remaining),
            );
            return;
        }
        *remaining -= 1;
        let mut children = Vec::new();
        let max = crate::units::MAX_LEN_PT;
        let fit = |v: f32, lo: f32| craft_wordmodel::geom::finite(v).clamp(lo, max);
        let (w, h) = (fit(ew * sx, 0.0), fit(eh * sy, 0.0));
        let (kx, ky) = (w / cw, h / ch);
        self.vml_group_members(
            sc,
            links,
            e,
            rels,
            VmlGroupSpace { origin: (-cox * kx, -coy * ky), scale: (kx, ky), depth: space.depth + 1 },
            (&mut children, &mut *remaining),
        );
        if children.is_empty() {
            *remaining += 1;
            return;
        }
        let mut float = vml_float(e, style, sc.in_hf && !sc.from_cells);
        (float.x, float.y) = (0.0, 0.0);
        let obj = InlineObject::Group { w, h, float, ch_w: w, ch_h: h, children, canvas: None };
        out.push(craft_wordmodel::para::GroupChild { x: fit(x0 + ox * sx, -max), y: fit(y0 + oy * sy, -max), obj, link });
    }

    /// TagCraft: [`Self::vml_shape`], filled with the picture (`type="frame"`), texture (`tile`) or
    /// `pattern` its `v:fill` names.
    fn read_vml_shape(&mut self, sc: &mut StoryCtx, pict: &El, shape: &El, rels: &Rels, grp: Option<(f32, f32)>) -> Option<InlineObject> {
        let o = self.vml_filled(sc, pict, shape, rels, grp)?;
        // The letters of WordArt have their depth already.
        let Some(block) = vml_block(shape).filter(|_| shape.child("v:textpath").is_none()) else { return Some(o) };
        let Some((w, h, _)) = o.frame() else { return Some(o) };
        Some(self.solid(o, block.looks(w, h)))
    }

    fn vml_filled(&mut self, sc: &mut StoryCtx, pict: &El, shape: &El, rels: &Rels, grp: Option<(f32, f32)>) -> Option<InlineObject> {
        use word_shapes::framed::{Filling, filled};
        let o = self.vml_shape(sc, pict, shape, rels, grp)?;
        let InlineObject::Shape { w, h, fill: Some(_), .. } = o else { return Some(o) };
        let Some((f, kind)) = shape.child("v:fill").and_then(|f| f.attr("type").map(|t| (f, t))) else { return Some(o) };
        if !matches!(kind, "frame" | "tile" | "pattern") {
            return Some(o);
        }
        let rid = f.attr("r:id").or_else(|| f.attr("o:relid"));
        let Some(media) = rid.and_then(|id| self.media_for(rels, id)) else { return Some(o) };
        let whole = Filling::stretched(media, w, h, [0.0; 4], [0.0; 4]);
        if kind != "pattern" {
            return Some(filled(o, Filling { tiled: kind == "tile", ..whole }));
        }
        let inks = super::super::shape_style::vml_inks(shape);
        let Some((png, crop)) = self.doc.media.get(&whole.media).and_then(|m| word_shapes::patterns::pictured(m, inks, w, h)) else { return Some(o) };
        let mut o = o;
        if let InlineObject::Shape { fill, .. } = &mut o {
            *fill = None;
        }
        Some(filled(o, Filling { media: self.own_picture(png), crop, pattern: true, ..whole }))
    }

    /// One legacy VML picture, text box, line, rectangle, oval or preset shape (best effort).
    /// `pict` is the picture it sits in, where its `v:shapetype` is written -- for a group's
    /// member too, since Word writes each shapetype once, beside the group rather than inside
    /// it. `grp` scales a member from its group's space, and leaves placing it to the caller.
    fn vml_shape(&mut self, sc: &mut StoryCtx, pict: &El, shape: &El, rels: &Rels, grp: Option<(f32, f32)>) -> Option<InlineObject> {
        let style = shape.attr("style").unwrap_or("");
        let (sx, sy) = grp.unwrap_or((1.0, 1.0));
        let len = |k: &str, by: f32| (vml_style(style, k).and_then(crate::units::group_units).unwrap_or(0.0) * by).clamp(0.0, crate::units::MAX_LEN_PT);
        let (mut w, mut h) = (len("width", sx), len("height", sy));
        // A member of a group never floats: the group does, and places it.
        let mut float = match grp {
            Some(_) => {
                let mut f = Float { hidden: vml_style(style, "visibility").is_some_and(|v| v.eq_ignore_ascii_case("hidden")), ..Float::default() };
                f.set_spin(vml_spin(style));
                f
            }
            None => vml_float(shape, style, sc.in_hf && !sc.from_cells),
        };
        if let Some(img) = shape.find("v:imagedata") {
            let Some(id) = img.attr("r:id").or_else(|| img.attr("r:pict")) else {
                // `r:href` names a file outside the package: never fetched.
                if let Some(href) = img.attr("r:href") {
                    let target = rels.by_id(href).map_or_else(|| href.to_string(), |r| r.target.clone());
                    self.note_missing_picture(&target, craft_wordmodel::MissingPictureReason::LinkOnly);
                }
                return None;
            };
            let media = self.media_for(rels, id)?;
            let alt = shape.attr("alt").or_else(|| img.attr("o:title")).unwrap_or("").to_string();
            // Brightness and contrast (Word's picture watermark "Washout" sets them, #1711).
            let frac = |k: &str| img.attr(k).and_then(crate::units::vml_number);
            let fx = craft_wordmodel::picfx::PicFx::from_vml(frac("gain").unwrap_or(1.0), frac("blacklevel").unwrap_or(0.0));
            let crop =
                ["cropleft", "croptop", "cropright", "cropbottom"].map(|key| img.attr(key).and_then(vml_fraction).unwrap_or(0.0).clamp(0.0, 1.0));
            // TagCraft: a picture has a line only where it says so itself.
            let picture = InlineObject::Image { media, w, h, alt, float, crop, fx, ole: None };
            return Some(word_shapes::framed::framed(picture, vml_picture_frame(shape), true));
        }
        // The shapetype the shape is drawn from (its `type`, ECMA-376 Part 4 VML), when written in
        // the same picture: what the shape leaves out, it takes from there.
        let type_id = shape.attr("type").map(|t| t.trim().trim_start_matches('#'));
        let shapetype = type_id.and_then(|id| pict.els().find(|e| e.name == "v:shapetype" && e.attr("id") == Some(id)));
        let attr = |name: &str| shape.attr(name).or_else(|| shapetype.and_then(|t| t.attr(name)));
        // A `v:stroke` switches the outline on or off (`on`), colours it (`color`) and can make it
        // fully transparent (`opacity`), as Google Docs writes its invisible horizontal rules
        // (ECMA-376 Part 4 §19.1.2.21). Word resolves each of these per property: the shape's own
        // `v:stroke`, then the shape's attribute (`stroked`, `strokecolor`), then the same two on
        // its shapetype. Freeforms keep the stroke's opacity themselves (below).
        let stroke_prop = |name: &str, shape_attr: Option<&str>| vml_stroke_prop(shape, shapetype, name, shape_attr);
        let enabled = stroke_prop("on", Some("stroked")).is_none_or(|v| {
            let t = v.trim();
            !(t.eq_ignore_ascii_case("f") || t.eq_ignore_ascii_case("false") || t == "0")
        });
        let freeform_stroke = enabled.then(|| stroke_prop("color", Some("strokecolor")).map_or(Some(Rgb::BLACK), vml_color)).flatten();
        let stroke_opacity = stroke_prop("opacity", None).and_then(vml_opacity).unwrap_or(1.0);
        // A fully transparent outline is kept as a shape without one, as Word keeps it.
        let transparent = stroke_opacity == 0.0;
        let stroke = freeform_stroke.filter(|_| !transparent);
        let stroke_width = attr("strokeweight").and_then(|v| measure(v, 1.0)).unwrap_or(0.75).clamp(0.0, 100.0);
        let fill = vml_fill(shape, shapetype);
        let cap = match stroke_prop("endcap", None) {
            Some("square") => craft_wordmodel::connector::LineCap::Square,
            Some("round") => craft_wordmodel::connector::LineCap::Round,
            _ => craft_wordmodel::connector::LineCap::Flat,
        };
        let kind = match shape.local() {
            "line" => Some(ShapeKind::Line),
            "rect" => Some(ShapeKind::Rectangle),
            "roundrect" => Some(ShapeKind::RoundedRectangle),
            "oval" => Some(ShapeKind::Ellipse),
            // A preset, unless the shape's own path replaces its shapetype's geometry.
            "shape" if shape.attr("path").is_none() && shape.child("v:path").and_then(|p| p.attr("v")).is_none() => {
                vml_spt(shape, shapetype, type_id).and_then(vml_preset_kind)
            }
            _ => None,
        };
        // TagCraft: the ready-made shape itself: one the model has no kind for is drawn by the layout
        // from its name and adjust values, and any shape's text keeps clear of its sides.
        let preset = match shape.local() {
            "roundrect" => Some(word_shapes::Preset::new("roundRect")),
            "oval" => Some(word_shapes::Preset::new("ellipse")),
            "shape" if kind.is_some() => vml_spt(shape, shapetype, type_id).filter(|spt| *spt != 202).and_then(|spt| {
                let given: Vec<Option<i32>> = shape.attr("adj").unwrap_or("").split(',').take(8).map(|v| v.trim().parse().ok()).collect();
                word_shapes::old(spt, w, h, &given)
            }),
            _ => None,
        };
        let outline = preset.as_ref().filter(|p| p.is_outline());
        let kind = if outline.is_some() { Some(ShapeKind::Freeform) } else { kind };
        let mut look = ShapeExtra { cap, ..vml_line(shape, shapetype) };
        if let Some(p) = &outline {
            p.keep(&mut look);
        }
        if let Some(c) = stroke_prop("linestyle", None).and_then(word_shapes::framed::Compound::named) {
            c.keep(&mut look);
        }
        // Word 2007 WordArt: a `v:shape` whose `v:textpath` draws its `string` (the header watermark
        // is taken before this). Shown as a text box holding that text, in the textpath's font and the
        // shape's `fillcolor`; the box itself has neither fill nor outline, as the letters are the art.
        if shape.local() == "shape"
            && let Some(tp) = shape.child("v:textpath")
            && !tp.attr("on").is_some_and(|v| matches!(v, "f" | "false" | "0"))
            && let Some(text) = tp.attr("string").map(|t| t.chars().take(200).collect::<String>()).filter(|t| !t.trim().is_empty())
            && sc.story_depth < MAX_STORY_DEPTH
        {
            let font = tp
                .attr("style")
                .and_then(|s| vml_style(s, "font-family"))
                .map(|f| css_string(f).chars().take(100).collect::<String>())
                .filter(|f| !f.is_empty());
            // The shapetype's WordArt shape (`o:spt` 136-175) bends the text like DrawingML's warp.
            let warp = vml_spt(shape, shapetype, type_id)
                .and_then(word_shapes::warp)
                .and_then(word_shapes::art::filling);
            // The letters fill the box (`fitshape`): sized to its height.
            // TagCraft: each of its lines is a paragraph of its own, as long as its words.
            let lines: Vec<&str> = text.split(['\n', '\r']).map(str::trim).filter(|l| !l.is_empty()).collect();
            let props = CharProps {
                font,
                size: Some((h * 0.75 / lines.len().max(1) as f32).clamp(8.0, 200.0)),
                color: attr("fillcolor").and_then(vml_color).map(TextColor::Rgb),
                // TagCraft: their fill, the line round them and their shadow
                text_effects: Some(Box::new(word_shapes::art::look(fill.clone(), stroke.map(|c| (c, stroke_width)), &look, vml_shadow(shape).shadow, vml_block(shape).map(|b| (b, [w, h]))))),
                ..CharProps::default()
            };
            let id = self.doc.add_part(PartKind::TextBox, lines.into_iter().map(|l| para_block(Paragraph::with_text(l, props.clone()))).collect());
            if let Some(part) = self.doc.parts.get_mut(&id) {
                part.body.anchor = craft_wordmodel::props::VAlign::Center;
                part.body.inset = Some(word_shapes::unwrapped::mark([0; 4]));
            }
            return Some(InlineObject::Shape {
                kind: ShapeKind::TextBox,
                w,
                h,
                fill: None,
                stroke: None,
                stroke_width,
                float,
                story: Some(id),
                freeform: None,
                effects: Default::default(),
                extra: ShapeExtra { warp, ..ShapeExtra::default() },
            });
        }
        // TagCraft: a shape drawn by its points: its own path, or its shapetype's when that is a shape of
        // someone's own making. Not WordArt (`v:textpath`).
        let path_of = |e: &El| e.attr("path").or_else(|| e.child("v:path").and_then(|p| p.attr("v"))).map(str::to_string);
        let own_path = path_of(shape).or_else(|| shapetype.filter(|_| kind.is_none()).and_then(path_of));
        let freeform = own_path.filter(|_| shape.local() == "shape" && shape.child("v:textpath").is_none()).and_then(|path| {
            let formulas: Vec<_> = [Some(shape), shapetype]
                .into_iter()
                .flatten()
                .find_map(|e| e.child("v:formulas"))
                .map(|f| f.els().map(|f| f.attr("eqn").and_then(word_shapes::guides::Guide::parse)).collect())
                .unwrap_or_default();
            // what the shape leaves out of its adjust values is its shapetype's
            let values = |e: Option<&El>| -> Vec<Option<f64>> {
                e.and_then(|e| e.attr("adj")).unwrap_or("").split(',').take(8).map(|v| v.trim().parse().ok().filter(|v: &f64| v.is_finite())).collect()
            };
            let (own, usual) = (values(Some(shape)), values(shapetype));
            let adjust: Vec<f64> = (0..8).map(|i| [&own, &usual].into_iter().find_map(|v| v.get(i).copied().flatten()).unwrap_or(0.0)).collect();
            let geometry = crate::read::freeform::VmlGeometry {
                path: &path,
                coordsize: attr("coordsize"),
                coordorigin: attr("coordorigin"),
                adjust: &adjust,
                formulas: &formulas,
            };
            let mut drawn = crate::read::freeform::vml_path(&geometry, w, h)?;
            drawn.freeform.alpha = stroke_opacity;
            Some(drawn)
        });
        if let Some((tb, t)) = vml_textbox(shape, 0)
            && sc.story_depth < MAX_STORY_DEPTH
        {
            let id = self.read_textbox(sc, t, rels);
            // TagCraft: a box whose text goes on in another.
            let next = tb.attr("style").and_then(|s| vml_style(s, "mso-next-textbox")).and_then(|n| n.strip_prefix('#')).map(str::to_string);
            let names = ["id", "o:spid"].map(|n| shape.attr(n).filter(|v| !v.is_empty()).map(str::to_string));
            self.vml_boxes.push((names, next, id));
            if let Some(part) = self.doc.parts.get_mut(&id) {
                // Text direction (#5193), as Word reads it: `mso-layout-flow-alt:bottom-to-top` is
                // `vert270` whatever `layout-flow` says; otherwise `layout-flow:vertical…` (also
                // `vertical-ideographic`, our `eaVert`) is `vert`, and anything else horizontal.
                let tb_style = tb.attr("style").unwrap_or("");
                if vml_style(tb_style, "mso-layout-flow-alt").is_some_and(|v| v.eq_ignore_ascii_case("bottom-to-top")) {
                    part.body.vert = craft_wordmodel::props::TextVert::Vert270;
                } else if vml_style(tb_style, "layout-flow").is_some_and(|v| v.to_ascii_lowercase().starts_with("vertical")) {
                    part.body.vert = craft_wordmodel::props::TextVert::Vert;
                }
                // Internal margins `inset="l,t,r,b"` (ECMA-376 Part 4 §19.1.2.22), each one left
                // out keeping Word's default; a bare number is in EMUs, VML's base unit.
                // `o:insetmode="auto"` leaves them to the application.
                let mut inset = craft_wordmodel::TEXT_BOX_INSET;
                let custom = tb.attr("o:insetmode").is_none_or(|m| !m.eq_ignore_ascii_case("auto"));
                for (slot, v) in inset.iter_mut().zip(tb.attr("inset").filter(|_| custom).unwrap_or("").split(',')) {
                    if let Some(pt) = measure(v, 12_700.0) {
                        *slot = (pt.max(0.0) * 12_700.0).round().min(craft_wordmodel::MAX_TEXT_BOX_INSET as f32) as u32;
                    }
                }
                if let Some(preset) = &preset {
                    for (slot, room) in inset.iter_mut().zip(preset.text(w, h)) {
                        *slot = slot.saturating_add((room * 12_700.0) as u32).min(craft_wordmodel::MAX_TEXT_BOX_INSET);
                    }
                }
                // TagCraft: text that does not wrap (see `word_shapes::unwrapped`).
                if vml_style(style, "mso-wrap-style").is_some_and(|v| v.trim().eq_ignore_ascii_case("none")) {
                    inset = word_shapes::unwrapped::mark(inset);
                }
                part.body.inset = (inset != craft_wordmodel::TEXT_BOX_INSET).then_some(inset);
                // Resize shape to fit text (DrawingML's `a:spAutoFit`).
                let fit = vml_style(tb.attr("style").unwrap_or(""), "mso-fit-shape-to-text").or_else(|| vml_style(style, "mso-fit-shape-to-text"));
                part.body.auto_fit = fit.is_some_and(|v| v.eq_ignore_ascii_case("t") || v.eq_ignore_ascii_case("true"));
                // Where the text sits between the box's top and bottom (DrawingML's `anchor`).
                if let Some(a) = vml_style(tb.attr("style").unwrap_or(""), "v-text-anchor").or_else(|| vml_style(style, "v-text-anchor")).filter(|_| !self.doc.passthrough.contains_key("tagcraft:old-boxes-from-the-top")) {
                    let al = a.trim().to_ascii_lowercase();
                    part.body.anchor = if al.starts_with("middle") || al == "center" {
                        craft_wordmodel::props::VAlign::Center
                    } else if al.starts_with("bottom") {
                        craft_wordmodel::props::VAlign::Bottom
                    } else {
                        craft_wordmodel::props::VAlign::Top
                    };
                }
            }
            let story = Some(id);
            // Text in a preset shape keeps the shape around it; otherwise it is a text box.
            let kind = match &freeform {
                Some(_) => ShapeKind::Freeform,
                None => kind.filter(|k| *k != ShapeKind::Rectangle && !k.is_open()).unwrap_or(ShapeKind::TextBox),
            };
            return Some(InlineObject::Shape {
                kind,
                w,
                h,
                fill: fill.filter(|_| !freeform.as_ref().is_some_and(|vp| vp.no_fill)),
                stroke: stroke.filter(|_| !freeform.as_ref().is_some_and(|vp| vp.no_stroke)),
                stroke_width,
                float,
                story,
                freeform: freeform.map(|vp| Arc::new(vp.freeform)),
                effects: vml_shadow(shape),
                extra: look,
            });
        }
        // A freeform: its `path`, in its `coordsize` space; a `v:fill` with no opacity
        // or `nf` in the path leaves it unfilled.
        if let Some(vp) = freeform {
            let opacity = |el: &str| shape.child(el).and_then(|e| e.attr("opacity")).and_then(vml_opacity).unwrap_or(1.0);
            let fill = fill.filter(|_| !vp.no_fill && opacity("v:fill") > 0.0);
            let stroke = freeform_stroke.filter(|_| !vp.no_stroke);
            if stroke.is_none() && fill.is_none() {
                return None;
            }
            return Some(InlineObject::Shape {
                kind: ShapeKind::Freeform,
                w,
                h,
                fill,
                stroke,
                stroke_width,
                float,
                story: None,
                freeform: Some(Arc::new(vp.freeform)),
                effects: vml_shadow(shape),
                extra: look,
            });
        }
        let kind = kind?;
        let mut extra = look;
        // A horizontal rule (`o:hr`, a pasted `<hr>`): across `o:hrpct` tenths of a percent of its
        // line, or its own width (`o:hrpct="0"`); a width of 0 with no percentage is the whole
        // line. `o:hralign` places a shorter one (Word, measured: 50 % centred, left, right).
        // Only a rule in the text, shown: a positioned or hidden one stays a plain shape, which
        // keeps its placement and visibility when saved.
        if attr("o:hr").is_some_and(|v| matches!(v.trim(), "t" | "true" | "1")) && float.wrap == Wrap::Inline && !float.hidden {
            let tenths = attr("o:hrpct").and_then(|v| v.trim().parse::<f32>().ok()).filter(|p| p.is_finite() && *p > 0.0);
            let pct = tenths.map_or(if w > 0.0 { 0.0 } else { 100.0 }, |t| (t / 10.0).min(100.0));
            let align = match attr("o:hralign").map(|a| a.trim().to_ascii_lowercase()).as_deref() {
                Some("center") => craft_wordmodel::props::Align::Center,
                Some("right") => craft_wordmodel::props::Align::Right,
                _ => craft_wordmodel::props::Align::Left,
            };
            let standard = attr("o:hrstd").is_some_and(|v| matches!(v.trim(), "t" | "true" | "1"));
            extra.hr = Some(craft_wordmodel::connector::HorizontalRule { pct, align, standard });
        }
        if shape.local() == "line" {
            // A line runs `from` → `to` (points, offsets from where its style places it). A preset
            // line (`v:shape`) runs corner to corner of the box its style gives it.
            // TagCraft: in a group these are the group's units, of which there can be many more.
            let most = if grp.is_some() { 1.0e9 } else { crate::units::MAX_LEN_PT };
            let pt = |name: &str| -> (f32, f32) {
                let v = shape.attr(name).unwrap_or("0,0");
                let (x, y) = v.split_once(',').unwrap_or((v, "0"));
                let m = |s: &str| crate::units::group_units(s).unwrap_or(0.0).clamp(-most, most);
                (m(x), m(y))
            };
            let ((x0, y0), (x1, y1)) = (pt("from"), pt("to"));
            let max = crate::units::MAX_LEN_PT;
            (w, h) = (((x1 - x0).abs() * sx).min(max), ((y1 - y0).abs() * sy).min(max));
            float.x = (float.x + x0.min(x1)).clamp(-most, most);
            float.y = (float.y + y0.min(y1)).clamp(-most, most);
            // Drawn top-left to bottom-right; flipped for the other directions.
            float.flip_h ^= x1 < x0;
            float.flip_v ^= y1 < y0;
        }
        if stroke.is_none() && !transparent && (fill.is_none() || kind == ShapeKind::Line) {
            return None;
        }
        Some(InlineObject::Shape {
            kind,
            w,
            h,
            fill: fill.filter(|_| kind != ShapeKind::Line),
            stroke,
            stroke_width,
            float,
            story: None,
            freeform: None,
            effects: vml_shadow(shape),
            extra,
        })
    }

    /// An OLE object (`w:object`, ECMA-376 §17.3.3.19): shown as its picture (VML, or a DrawingML
    /// picture in `w:drawing`), and kept whole so saving writes the object back.
    pub(super) fn read_object(&mut self, sc: &mut StoryCtx, obj: &El, rels: &Rels) -> Option<(InlineObject, Option<String>)> {
        let (mut o, link) = match self.read_vml(sc, obj, rels) {
            Some((object, target)) => (object, target.and_then(|target| self.keep_drawing_link(target))),
            // TagCraft: a control with a place and no picture, which is made for it
            None if obj.child("w:control").is_some() && obj.child("w:drawing").is_none() => (unseen(obj, sc.in_hf && !sc.from_cells)?, None),
            None => {
                let d = obj.child("w:drawing")?;
                (self.read_drawing(sc, d, rels)?, self.drawing_link(d, rels))
            }
        };
        if let InlineObject::Image { ole, .. } = &mut o {
            *ole = self.keep_embedded(obj, rels, &[]);
        }
        self.read_control(obj, rels, &mut o);
        Some((o, link))
    }

    /// TagCraft: the control of a form (`w:control`, ECMA-376 §17.3.3.3) that `obj` shows as a
    /// picture, with its properties from the control's own parts ([`word_shapes::controls`]). A
    /// control the file gives no picture of is drawn from its properties.
    pub(super) fn read_control(&mut self, obj: &El, rels: &Rels, o: &mut InlineObject) {
        let Some(control) = obj.child("w:control") else { return };
        let Some(rel) = control.attr("r:id").and_then(|id| rels.by_id(id)).filter(|r| !r.external) else { return };
        let Some(ocx) = self.pkg.xml(&rel.target).ok().flatten() else { return };
        let own = |name: &str| ocx.attrs.iter().find(|(n, _)| n.rsplit(':').next() == Some(name)).map(|(_, v)| v.to_string());
        let Some(id) = own("classid") else { return };
        let parts = self.pkg.rels(&rel.target);
        let bin = ocx.attr("r:id").and_then(|id| parts.by_id(id)).filter(|r| !r.external).and_then(|r| self.pkg.get_shared(&r.target).cloned());
        let contents = bin.map(|b| match craft_cfb::sniff(&b) {
            true => craft_cfb::CompoundFile::open(&b).and_then(|c| c.read_path_capped("contents", 16 << 20)).unwrap_or_default(),
            false => b.to_vec(),
        });
        let Some(c) = word_shapes::controls::Control::read(&id, control.attr("w:name").unwrap_or(""), &contents.unwrap_or_default()) else { return };
        if let InlineObject::Shape { w, h, float, .. } = o {
            let (w, h) = (*w, *h);
            if !(w > 1.0 && h > 1.0) {
                return;
            }
            let media = format!("control{}.emf", self.doc.media.len() + 1);
            self.doc.media.insert(media.clone(), Arc::new(c.picture(w, h)));
            *o = InlineObject::Image { media, w, h, alt: String::new(), float: float.clone(), crop: [0.0; 4], fx: Default::default(), ole: None };
        } else if let InlineObject::Image { media, w, h, .. } = o
            && media.is_empty()
        {
            *media = format!("control{}.emf", self.doc.media.len() + 1);
            self.doc.media.insert(media.clone(), Arc::new(c.picture(*w, *h)));
        }
        c.attach(o);
    }

    /// A Word signature line (Insert › Signature Line): a `w:pict` whose one VML picture carries
    /// an `o:signatureline` (the suggested signer, title, e-mail and instructions). Shown as its
    /// picture, and kept whole like an OLE object so saving writes the signature line back,
    /// still signable in Word, not a plain picture. `None` for any other `w:pict`.
    pub(super) fn read_signature_line(&mut self, sc: &mut StoryCtx, pict: &El, rels: &Rels) -> Option<(InlineObject, Option<String>)> {
        let mut drawings = pict.els().filter(|e| e.name.starts_with("v:") && e.local() != "shapetype");
        let shape = drawings.next().filter(|s| s.name == "v:shape")?;
        if drawings.next().is_some() || shape.child("o:signatureline").is_none() {
            return None;
        }
        let mut o = self.read_vml_shape(sc, pict, shape, rels, None)?;
        if let InlineObject::Image { ole, .. } = &mut o {
            *ole = self.keep_embedded(pict, rels, &[]);
        }
        Some((o, VmlLinks::new(pict, true).target(shape).and_then(|target| self.keep_drawing_link(target))))
    }
}

/// TagCraft: a picture with nothing in it, as large as the VML shape of an object and in its place.
fn unseen(obj: &El, in_hf: bool) -> Option<InlineObject> {
    let shape = obj.els().find(|e| e.name.starts_with("v:") && e.local() != "shapetype")?;
    let style = shape.attr("style")?;
    let [w, h] = ["width", "height"].map(|k| vml_style(style, k).and_then(|v| measure(v, 1.0)));
    let (w, h) = (w?, h?);
    (w > 1.0 && h > 1.0).then(|| InlineObject::Image {
        media: String::new(),
        w,
        h,
        alt: String::new(),
        float: vml_float(shape, style, in_hf),
        crop: [0.0; 4],
        fx: Default::default(),
        ole: None,
    })
}

/// A VML shape's preset type (`o:spt`): its own, its shapetype's, or the number in Word's
/// shapetype id `_x0000_tNN` (`type_id`), Word writing each shapetype only at its first use.
fn vml_spt(shape: &El, shapetype: Option<&El>, type_id: Option<&str>) -> Option<u32> {
    let num = |v: &str| v.trim().parse::<u32>().ok();
    shape
        .attr("o:spt")
        .and_then(num)
        .or_else(|| shapetype.and_then(|t| t.attr("o:spt")).and_then(num))
        .or_else(|| type_id?.strip_prefix("_x0000_t").and_then(num))
}

/// The value of property `key` in a VML `style` attribute (CSS declarations; the last one wins).
/// The first `v:textbox` under `e` holding text, with its `w:txbxContent` (depth-first, bounded
/// like `El::find`): in a group, a member's margins go with that member's text.
/// A VML `coordsize="w,h"` or `coordorigin="x,y"` pair (ECMA-376 Part 4 §14.1.2): the member
/// space of a group, in its own unitless coordinates.
fn vml_coordpair(e: &El, name: &str) -> Option<(f32, f32)> {
    let v = e.attr(name)?;
    let (x, y) = v.split_once(',')?;
    let n = |s: &str| crate::units::group_units(s.trim());
    Some((n(x)?, n(y)?))
}

fn vml_textbox(e: &El, depth: usize) -> Option<(&El, &El)> {
    if depth > crate::xml::MAX_DEPTH {
        return None;
    }
    e.els().find_map(|c| match c.child("w:txbxContent") {
        Some(t) if c.name == "v:textbox" => Some((c, t)),
        _ => vml_textbox(c, depth + 1),
    })
}

fn vml_style<'a>(style: &'a str, key: &str) -> Option<&'a str> {
    style.rsplit(';').filter_map(|d| d.split_once(':')).find(|(k, _)| k.trim().eq_ignore_ascii_case(key)).map(|(_, v)| v.trim())
}

/// A `v:textpath` style value with one pair of surrounding quotes removed and the writer's CSS
/// escapes mapped back: `\` + up to six hex digits + one optional space is that character, and
/// `\x` is `x` (#3994; `write::watermark::run` writes them). Only the surrounding pair goes, so a
/// font name that starts or ends with an apostrophe keeps it. Word writes font names raw, and a
/// lone trailing `\` none of CSS would accept stays literal.
fn css_string(v: &str) -> String {
    let v = v.trim();
    let v = ['"', '\''].into_iter().find_map(|q| v.strip_prefix(q)?.strip_suffix(q)).unwrap_or(v).trim();
    let mut out = String::with_capacity(v.len());
    let mut chars = v.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let mut hex = String::new();
        while hex.len() < 6 {
            match chars.clone().next() {
                Some(h) if h.is_ascii_hexdigit() => {
                    hex.push(h);
                    chars.next();
                }
                _ => break,
            }
        }
        if hex.is_empty() {
            match chars.next() {
                Some(e) => out.push(e),
                None => out.push('\\'),
            }
        } else {
            if let Some(d) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                out.push(d);
            }
            // One whitespace after the escape is its terminator, not part of the value.
            if chars.clone().next().is_some_and(char::is_whitespace) {
                chars.next();
            }
        }
    }
    out
}

/// TagCraft: whether a header's or footer's shapes are placed from the table cells they stand in: one
/// of them, measured from the page, would be wholly above it (a case study template's bands of colour,
/// whose places fit their rows to a tenth of a point).
pub(in crate::read) fn places_from_cells(root: &El) -> bool {
    let mut left = vec![(root, false)];
    while let Some((e, in_cell)) = left.pop() {
        let in_cell = in_cell || e.name == "w:tc";
        if in_cell && e.name.starts_with("v:") {
            let style = e.attr("style").unwrap_or("");
            let len = |k: &str| vml_style(style, k).and_then(|v| measure(v, 1.0)).unwrap_or(0.0);
            let on_page = vml_style(style, "mso-position-vertical-relative").is_some_and(|v| v.trim().eq_ignore_ascii_case("page"));
            if on_page && len("top") + len("margin-top") + len("height") < 0.0 {
                return true;
            }
            continue;
        }
        left.extend(e.els().map(|k| (k, in_cell)));
    }
    false
}

/// Placement of a VML shape (ECMA-376 Part 4, VML): `position:absolute` in its style makes it
/// float, offset by `left`/`margin-left` and `top`/`margin-top` from the area named by
/// `mso-position-horizontal-relative` / `mso-position-vertical-relative` (unless aligned with
/// `mso-position-horizontal` / `mso-position-vertical`), wrapped as its `w10:wrap` says. Without
/// wrapping (`none`, or no `w10:wrap`) it's in front of the text, or behind it at a negative
/// `z-index`. Anything else stays inline.
fn vml_float(shape: &El, style: &str, in_hf: bool) -> Float {
    let get = |k: &str| vml_style(style, k);
    let hidden = get("visibility").is_some_and(|v| v.eq_ignore_ascii_case("hidden"));
    if !get("position").is_some_and(|p| p.eq_ignore_ascii_case("absolute")) {
        // Inline: only the turn (an OLE object turned in WordCraft is saved so, #319).
        let mut f = Float { hidden, ..Float::default() };
        f.set_spin(vml_spin(style));
        return f;
    }
    let off = |k: &str| get(k).and_then(|v| measure(v, 1.0)).unwrap_or(0.0);
    let max = crate::units::MAX_LEN_PT;
    let index = get("z-index").and_then(int);
    let behind = index.is_some_and(|z| z < 0);
    // TagCraft: shapes lie over each other in this order. Word counts those behind the text down
    // from twice where it starts the others, so both agree with DrawingML's `relativeHeight`.
    let z = index.map_or(0, |z| u32::try_from(if behind { i64::from(z).saturating_add(0x1E00_0000) } else { i64::from(z) }.max(0).saturating_add(1)).unwrap_or(0));
    let wrap_el = shape.child("w10:wrap");
    let wrap_type = wrap_el.and_then(|w| w.attr("type")).unwrap_or("none");
    let wrap = match wrap_type {
        t if t.eq_ignore_ascii_case("square") => Wrap::Square,
        t if t.eq_ignore_ascii_case("tight") => Wrap::Tight,
        t if t.eq_ignore_ascii_case("through") => Wrap::Through,
        t if t.eq_ignore_ascii_case("topAndBottom") || t.eq_ignore_ascii_case("top-and-bottom") => Wrap::TopAndBottom,
        _ if behind => Wrap::BehindText,
        _ => Wrap::InFrontOfText,
    };
    let wrap_text = wrap_el.and_then(|w| w.attr("side")).and_then(craft_wordmodel::para::WrapText::from_ooxml).unwrap_or_default();
    let h_rel_str = get("mso-position-horizontal-relative").unwrap_or("text");
    let h_rel = match h_rel_str {
        s if s.eq_ignore_ascii_case("page") => Anchor::Page,
        s if s.eq_ignore_ascii_case("margin") => Anchor::Margin,
        s if s.eq_ignore_ascii_case("char") => Anchor::Character,
        s if s.eq_ignore_ascii_case("left-margin-area") => Anchor::LeftMargin,
        s if s.eq_ignore_ascii_case("right-margin-area") => Anchor::RightMargin,
        s if s.eq_ignore_ascii_case("inner-margin-area") => Anchor::InsideMargin,
        s if s.eq_ignore_ascii_case("outer-margin-area") => Anchor::OutsideMargin,
        _ => Anchor::Column,
    };
    let v_rel_str = get("mso-position-vertical-relative").unwrap_or("text");
    let v_rel = match v_rel_str {
        s if s.eq_ignore_ascii_case("page") => Anchor::Page,
        s if s.eq_ignore_ascii_case("margin") => Anchor::Margin,
        s if s.eq_ignore_ascii_case("line") => Anchor::Line,
        s if s.eq_ignore_ascii_case("top-margin-area") => Anchor::TopMargin,
        s if s.eq_ignore_ascii_case("bottom-margin-area") => Anchor::BottomMargin,
        s if s.eq_ignore_ascii_case("inner-margin-area") => Anchor::InsideMargin,
        s if s.eq_ignore_ascii_case("outer-margin-area") => Anchor::OutsideMargin,
        _ => Anchor::Paragraph,
    };
    let dist = |k: &str| get(k).and_then(|v| measure(v, 1.0)).unwrap_or(0.0).clamp(0.0, 1584.0);
    let mut f = Float {
        wrap,
        wrap_text,
        h_rel,
        v_rel,
        x: (off("left") + off("margin-left")).clamp(-max, max),
        y: (off("top") + off("margin-top")).clamp(-max, max),
        h_align: get("mso-position-horizontal").and_then(FloatAlign::from_ooxml),
        v_align: get("mso-position-vertical").and_then(FloatAlign::from_ooxml),
        dist: dist("mso-wrap-distance-left").max(dist("mso-wrap-distance-right")),
        dist_top: dist("mso-wrap-distance-top"),
        dist_bottom: dist("mso-wrap-distance-bottom"),
        hidden,
        // Word for Mac draws a VML shape anchored in a header table cell on the page whatever
        // `o:allowincell` says (user-checked), as for Word's picture and text watermarks. In the
        // body, Layout in table cell off (`o:allowincell="f"`) places the shape outside its cell,
        // and the cell's text doesn't wrap around it (user-checked in Word for Windows); without
        // the attribute the shape is laid out in its cell.
        outside_cell: in_hf || shape.attr("o:allowincell").is_some_and(|v| matches!(v.trim(), "f" | "false" | "0")),
        // TagCraft: whether it may lie over another.
        page: word_shapes::apart::page(!shape.attr("o:allowoverlap").is_some_and(|v| matches!(v.trim(), "f" | "false" | "0"))),
        z,
        ..Float::default()
    };
    f.set_spin(vml_spin(style));
    f
}

/// Word's text watermark (Design › Watermark): a VML shape in a header whose `v:textpath` draws
/// its `string` as text (ECMA-376 Part 4, VML `textpath`), in the textpath's `font-family`, filled
/// with the shape's `fillcolor`, semitransparent when its `v:fill` has an `opacity` below 1, and
/// diagonal when the shape is turned. Only Word's watermark shape counts (its `id`), or text
/// placed absolutely and centred both ways; other header WordArt (a logo or a title) is None.
fn vml_watermark(shape: &El) -> Option<craft_wordmodel::Watermark> {
    let tp = shape.child("v:textpath")?;
    if tp.attr("on").is_some_and(|v| matches!(v, "f" | "false" | "0")) {
        return None;
    }
    let style = shape.attr("style").unwrap_or("");
    let centred = |k: &str| vml_style(style, k).is_some_and(|v| v.eq_ignore_ascii_case("center"));
    let word = shape.attr("id").is_some_and(|id| id.starts_with("PowerPlusWaterMarkObject"));
    let placed = vml_style(style, "position").is_some_and(|p| p.eq_ignore_ascii_case("absolute"))
        && centred("mso-position-horizontal")
        && centred("mso-position-vertical");
    if !word && !placed {
        return None;
    }
    let text: String = tp.attr("string")?.chars().take(200).collect();
    if text.trim().is_empty() {
        return None;
    }
    let default = craft_wordmodel::Watermark::default();
    let font = tp
        .attr("style")
        .and_then(|s| vml_style(s, "font-family"))
        .map(|f| css_string(f).chars().take(100).collect::<String>())
        .filter(|f| !f.is_empty())
        .unwrap_or(default.font);
    let color = shape.attr("fillcolor").and_then(vml_color).unwrap_or(default.color);
    let opacity = shape.child("v:fill").and_then(|f| f.attr("opacity")).and_then(vml_opacity).unwrap_or(1.0);
    // The box the text is stretched to (`fitshape`).
    let len = |k: &str| vml_style(style, k).and_then(|v| measure(v, 1.0)).filter(|v| v.is_finite() && *v > 0.0).map(|v| v.min(4000.0));
    let size = len("width").zip(len("height")).map(|(w, h)| [w, h]);
    Some(craft_wordmodel::Watermark { text, font, color, diagonal: vml_spin(style).deg != 0.0, semitransparent: opacity < 1.0, size })
}

/// A VML `opacity`, 0..=1.
fn vml_opacity(v: &str) -> Option<f32> {
    vml_fraction(v).map(|f| f.clamp(0.0, 1.0))
}

/// One stroke property as Word resolves it: the shape's own `v:stroke` attribute `name`, then the
/// shape's attribute `shape_attr` (`stroked`, `strokecolor`), then the same two on its shapetype.
fn vml_stroke_prop<'a>(shape: &'a El, shapetype: Option<&'a El>, name: &str, shape_attr: Option<&str>) -> Option<&'a str> {
    let level = move |e: &'a El| e.child("v:stroke").and_then(|s| s.attr(name)).or_else(move || shape_attr.and_then(|a| e.attr(a)));
    level(shape).or_else(|| shapetype.and_then(level))
}

/// TagCraft: the lines round a VML picture: its own outline (`stroked`), or the borders Word gives an
/// inline one (`w10:bordertop` and the others, whose colours are the shape's own `o:bordertopcolor`...).
fn vml_picture_frame(shape: &El) -> word_shapes::framed::Frame {
    use word_shapes::framed::{Compound, Frame, Side};
    let on = |v: &str| matches!(v.trim(), "t" | "true" | "1" | "on");
    if shape.attr("stroked").is_some_and(on) && !shape.child("v:stroke").and_then(|s| s.attr("on")).is_some_and(|v| !on(v)) {
        let mut extra = vml_line(shape, None);
        if let Some(c) = vml_stroke_prop(shape, None, "linestyle", None).and_then(Compound::named) {
            c.keep(&mut extra);
        }
        return Frame {
            line: Some(vml_stroke_prop(shape, None, "color", Some("strokecolor")).and_then(vml_color).unwrap_or(Rgb::BLACK)),
            line_width: shape.attr("strokeweight").and_then(|v| measure(v, 1.0)).unwrap_or(0.75).clamp(0.0, 100.0),
            extra,
            ..Frame::default()
        };
    }
    Frame::of_sides(["top", "left", "bottom", "right"].map(|side| {
        let border = shape.child(&format!("w10:border{side}"))?;
        let number = match border.attr("type").unwrap_or("none") {
            "none" => return None,
            "thick" => 2,
            "double" => 3,
            "hairline" => 5,
            "dot" => 6,
            "dash" => 7,
            "dotDash" => 8,
            "dashDotDot" => 9,
            "triple" => 10,
            "thinThickSmall" => 11,
            "thickThinSmall" => 12,
            "thickBetweenThinSmall" => 13,
            "thinThick" => 14,
            "thickThin" => 15,
            "thickBetweenThin" => 16,
            "thinThickLarge" => 17,
            "thickThinLarge" => 18,
            "thickBetweenThinLarge" => 19,
            "dashedSmall" => 22,
            _ => 1,
        };
        let eighths = border.attr("width").and_then(|v| v.trim().parse::<f32>().ok()).filter(|w| w.is_finite()).unwrap_or(4.0);
        let color = shape.attr(&format!("o:border{side}color")).and_then(vml_color).unwrap_or(Rgb::BLACK);
        Some(Side::numbered(number, (eighths / 8.0).clamp(0.25, 31.0), color))
    }))
}

/// TagCraft: a VML outline's dashes and arrowheads (`v:stroke` `dashstyle`, `startarrow`,
/// `endarrow` with their width and length; any but `none` is drawn).
fn vml_line(shape: &El, shapetype: Option<&El>) -> ShapeExtra {
    use craft_wordmodel::connector::{ArrowKind, ArrowSize, ArrowStyle};
    use craft_wordmodel::line_dash::LineDash;
    let prop = |name: &str| vml_stroke_prop(shape, shapetype, name, None).map(str::trim);
    let arrow = |end: &str| {
        let kind = prop(&format!("{end}arrow")).filter(|v| *v != "none")?;
        let size = |what: &str| ArrowSize::from_vml(prop(&format!("{end}arrow{what}")).unwrap_or("medium"));
        Some(ArrowStyle { kind: ArrowKind::from_vml(kind), width: size("width"), length: size("length") })
    };
    let (start, end) = (arrow("start"), arrow("end"));
    // A pattern of numbers: how long each dash and each space is, in widths of the line.
    let pattern = |v: &str| {
        let stops: Vec<u32> = v.split_whitespace().take(16).map(|n| n.parse::<f32>().ok().map(|n| (n.clamp(0.0, 100.0) * 100_000.0) as u32)).collect::<Option<_>>()?;
        let pairs: Vec<(u32, u32)> = stops.as_chunks::<2>().0.iter().map(|[d, s]| (*d, *s)).collect();
        (!pairs.is_empty()).then_some(LineDash::Custom(pairs))
    };
    let dash = match prop("dashstyle").unwrap_or("solid").to_ascii_lowercase().as_str() {
        "shortdash" => LineDash::SystemDash,
        "shortdot" => LineDash::SystemDot,
        "shortdashdot" => LineDash::SystemDashDot,
        "shortdashdotdot" => LineDash::SystemDashDotDot,
        "dot" => LineDash::Dot,
        "dash" => LineDash::Dash,
        "longdash" => LineDash::LongDash,
        "dashdot" => LineDash::DashDot,
        "longdashdot" => LineDash::LongDashDot,
        "longdashdotdot" => LineDash::LongDashDotDot,
        other => pattern(other).unwrap_or_default(),
    };
    let mut extra = ShapeExtra {
        arrow_start: start.is_some(),
        arrow_end: end.is_some(),
        start_style: start.unwrap_or_default(),
        end_style: end.unwrap_or_default(),
        dash,
        ..ShapeExtra::default()
    };
    // Boxes have pointed corners where the file does not say, and other shapes round ones.
    let corner = prop("joinstyle").and_then(Corner::named).or_else(|| (!matches!(shape.local(), "rect" | "roundrect")).then_some(Corner::Round));
    if let Some(corner) = corner {
        corner.keep(&mut extra);
    }
    extra
}

/// TagCraft: a VML shape's depth (`o:extrusion`).
fn vml_block(shape: &El) -> Option<word_shapes::relief::Block> {
    let e = shape.child("o:extrusion").filter(|e| e.attr("on").is_some_and(|v| matches!(v.trim(), "t" | "true" | "1")))?;
    let usual = word_shapes::relief::Block::default();
    let several = |name: &str, unit: f32| -> Vec<Option<f32>> { e.attr(name).unwrap_or("").split(',').map(|v| measure(v, unit)).collect() };
    let one = |name: &str, unit: f32, usual: f32| e.attr(name).and_then(|v| measure(v, unit)).unwrap_or(usual);
    let (view, origin, turn) = (several("viewpoint", 1.0), several("viewpointorigin", 1.0), several("rotationangle", 1.0));
    let at = |list: &[Option<f32>], i: usize, usual: f32| list.get(i).copied().flatten().unwrap_or(usual);
    Some(word_shapes::relief::Block {
        parallel: e.attr("type") != Some("perspective"),
        skew: one("skewangle", 1.0, usual.skew),
        amount: e.attr("skewamt").and_then(vml_fraction).unwrap_or(usual.amount),
        back: one("backdepth", 1.0, usual.back),
        front: one("foredepth", 1.0, usual.front),
        color: e.attr("color").and_then(vml_color),
        turn: [at(&turn, 0, 0.0), at(&turn, 1, 0.0)],
        view: std::array::from_fn(|i| at(&view, i, usual.view[i])),
        origin: std::array::from_fn(|i| at(&origin, i, usual.origin[i])),
    })
}

/// TagCraft: a VML shape's shadow (`v:shadow`), a hard copy of it: 2 pt right and down where the file
/// does not say.
fn vml_shadow(shape: &El) -> craft_wordmodel::effects::ShapeEffects {
    let on = |s: &&El| s.attr("on").is_some_and(|v| matches!(v.trim(), "t" | "true" | "1"));
    let shadow = shape.child("v:shadow").filter(on).map(|s| {
        let mut at = s.attr("offset").unwrap_or("").split(',').map(|v| measure(v, 1.0));
        let (x, y) = (at.next().flatten().unwrap_or(2.0), at.next().flatten().unwrap_or(2.0));
        craft_wordmodel::effects::Shadow {
            color: s.attr("color").and_then(vml_color).unwrap_or(Rgb(0x80, 0x80, 0x80)),
            transparency: (1.0 - s.attr("opacity").and_then(vml_opacity).unwrap_or(1.0)) * 100.0,
            blur: 0.0,
            distance: x.hypot(y),
            angle: y.atan2(x).to_degrees().rem_euclid(360.0),
            rot_with_shape: false,
        }
    });
    craft_wordmodel::effects::ShapeEffects { shadow, ..Default::default() }.sanitized()
}

/// A VML shape's turn: `rotation` in degrees, or 65536ths of one with an `fd` suffix; `flip`: `x`
/// and/or `y`.
fn vml_spin(style: &str) -> craft_wordmodel::geom::Spin {
    let get = |k: &str| vml_style(style, k);
    let rot = get("rotation").and_then(|v| match v.strip_suffix("fd") {
        Some(fd) => fd.trim().parse::<f32>().ok().map(|f| f / 65_536.0),
        None => v.trim().parse::<f32>().ok(),
    });
    let flip = get("flip").unwrap_or("");
    craft_wordmodel::geom::Spin::new(rot.unwrap_or(0.0), flip.contains('x'), flip.contains('y'))
}
