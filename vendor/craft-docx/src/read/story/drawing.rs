use super::{
    AltText, Anchor, Arc, Blocks, CHARTEX_URI, ConnEnd, ContentTypes, El, Embedded, Float, FloatAlign, Glow, Graphic, GraphicItem, GraphicKind,
    INK_REL, INK_URI, InlineObject, MAX_STORY_DEPTH, Node, PartKind, Reader, Rels, Rgb, Shadow, ShapeEffects, ShapeExtra, ShapeKind, StoryCtx,
    TextWarp, Wrap, WrapText, cap_alt, children_of_choice, int, measure, on_off_attr, own_fill, preset_kind, rt, shape_paint, u32_of,
};
use word_shapes::edge::Corner;
use craft_wordmodel::para::{RelSize, SizeFrom};

impl Reader<'_> {
    // ---- drawings ----

    /// Read a `w:drawing` frame and dispatch its payload to the picture, shape or graphic reader.
    /// Frame dimensions are converted from EMUs to bounded point values; placement, alternative
    /// text and drawing ids are carried into the object. Returns `None` when the frame or payload
    /// cannot be read. Ink written by WordCraft keeps its tool's caps rather than an outline cap.
    pub(super) fn read_drawing(&mut self, sc: &mut StoryCtx, d: &El, rels: &Rels) -> Option<InlineObject> {
        let Frame { c, anchored, w, h, mut alt, mut float } = drawing_frame(d, self.file_orders)?;
        let gd = c.child("a:graphic").and_then(|g| g.child("a:graphicData"))?;
        // Checked by URI before the blip search: a diagram's data can hold a blip further down.
        let uri = gd.attr("uri").unwrap_or("");
        // TagCraft: a newer chart without the stand-in Word writes beside it.
        if uri == CHARTEX_URI {
            let source = self.keep_embedded(c.child("a:graphic")?, rels, &[])?;
            let choice = El { name: "mc:Choice".into(), attrs: Vec::new(), kids: vec![Node::El(d.clone())] };
            return self.chartex_placeholder(&choice, &no_fallback(), rels, source);
        }
        if uri == INK_URI {
            let content = gd.child("w14:contentPart")?;
            let part = crate::read::part_of(rels, content.attr("r:id")?, INK_REL)?;
            let pkg = self.pkg;
            if self.content_types.get_or_insert_with(|| ContentTypes::read(pkg)).of(&part) != Some("application/inkml+xml") {
                return None;
            }
            let source = self.keep_embedded(c.child("a:graphic")?, rels, &[])?;
            float.set_spin(xfrm_spin(content.child("w14:xfrm")));
            float.bare_turn = !anchored && float.rot != 0.0 && float.effect == [0.0; 4];
            let (px, py) = float.effect_spin_pad(w, h);
            for (e, p) in float.effect.iter_mut().zip([px, py, px, py]) {
                if *e != 0.0 {
                    *e = (*e - p).clamp(0.0, 1584.0);
                }
            }
            // The renderer's existing missing-picture box marks ink without a usable preview.
            // InkML stays opaque: no approximation of its strokes or conversion to freeforms.
            let items = vec![GraphicItem::Image { rect: [0.0, 0.0, w, h], media: String::new() }];
            let graphic = Arc::new(Graphic { kind: GraphicKind::Ink, items, w, h, source: Some(source), ..Default::default() });
            return Some(InlineObject::Graphic { w, h, alt, float, graphic });
        }
        let graphic_kind = if uri.ends_with("/chart") {
            Some(GraphicKind::Chart)
        } else if uri.ends_with("/diagram") {
            Some(GraphicKind::Diagram)
        } else {
            None
        };
        // TagCraft: a diagram's saved drawing is shapes and text like any others.
        if let Some(GraphicKind::Diagram) = graphic_kind
            && sc.story_depth < MAX_STORY_DEPTH
            && let Some(group) = self.read_diagram(sc, gd, rels, w, h, &float)
        {
            return Some(group);
        }
        if let Some(kind) = graphic_kind {
            // Kept so saving writes the chart or diagram back: the frame around it is written
            // from the object's (possibly moved or resized) size and position.
            let extra: Vec<String> = match kind {
                GraphicKind::Chart | GraphicKind::Ink => Vec::new(),
                GraphicKind::Diagram => self.diagram_drawing_rel(gd, rels).into_iter().collect(),
            };
            let source = c.child("a:graphic").and_then(|g| self.keep_embedded(g, rels, &extra));
            let graphic = self.graphic(kind, gd, rels, w, h, source);
            float.effect = float.effect.map(|e| e.max(0.0));
            return Some(InlineObject::Graphic { w, h, alt, float, graphic });
        }
        // A textbox may contain a picture; its descendant blip is not the outer payload.
        let direct_shape = gd.child("wps:wsp");
        let mut obj = if let Some(c) = gd.child("wpc:wpc") {
            self.read_canvas(sc, c, rels, w, h, float)
        } else if let Some(g) = gd.child("wpg:wgp") {
            self.read_group(sc, g, rels, w, h, float)?
        } else if let Some(lc) = gd.child("lc:lockedCanvas") {
            // Word 2007's shapes, pictures and text in a drawing: read as the group they are.
            // TagCraft: its text is drawn as much smaller than the sizes it gives as the drawing is.
            let (own, _) = group_xfrm(lc.child("a:grpSpPr")).ext;
            let scale = if own > 1.0 && w > 0.0 { f64::from(w / own).clamp(0.01, 100.0) } else { 1.0 };
            let g = self.with_drawing_text(scale, |cx| super::locked_canvas::as_group(lc, cx));
            self.read_group(sc, &g, rels, w, h, float)?
        } else if direct_shape.is_none() && gd.find("a:blip").is_some() {
            // Only a direct picture can supply missing frame metadata. Take it as a unit:
            // a stale decorative mark must not silence a description on the frame.
            if !c.child("wp:docPr").is_some_and(has_alt_properties)
                && let Some(pic) = gd.child("pic:pic")
            {
                (alt, float.alt) = nv_alt(pic.child("pic:nvPicPr").and_then(|p| p.child("pic:cNvPr")));
            }
            self.read_pic(gd, rels, w, h, alt.clone(), float)?
        } else {
            let wsp = direct_shape.or_else(|| gd.find("wps:wsp"))?;
            let obj = self.read_wsp(sc, wsp, rels, w, h, float);
            // TagCraft: filled with a picture or a pattern, it is a group of the two.
            let obj = self.picture_fill(obj, wsp.child("wps:spPr"), rels);
            let mut obj = self.relieved(obj, wsp.child("wps:spPr"), wsp.child("wps:style"));
            // A freeform: whether it's ink WordCraft wrote.
            if let InlineObject::Shape { freeform: Some(f), extra, .. } = &mut obj
                && let Some(name) = c.child("wp:docPr").and_then(|p| p.attr("name"))
                && let Some(tool) = crate::read::freeform::ink_tool(name)
            {
                let f = Arc::make_mut(f);
                f.ink = Some(tool);
                f.order = crate::read::freeform::ink_order(name);
                // Ink's round ends belong to its tool, not the optional shape outline. Keep
                // its canonical model unchanged when reading the round cap the writer adds.
                extra.cap = Default::default();
            }
            obj
        };
        if !alt.is_empty() {
            obj.set_alt_text(&alt);
        }
        self.set_shape_id(&mut obj, c.child("wp:docPr").and_then(|p| p.attr("id")));
        // Word's effect extent also covers a rotated object's overhang; the model keeps that
        // apart (it follows from the angle), so take it back out.
        // Shadow or glow room the file didn't record: saving records it (and the turn's room).
        let fx_room = matches!(&obj, InlineObject::Shape { effects, .. } if effects.extent() != [0.0; 4]);
        if let Some(f) = obj.float_mut() {
            // None recorded: Word keeps an inline one's line to the frame (see `Float::bare_turn`).
            f.bare_turn = !anchored && !fx_room && f.rot != 0.0 && f.effect == [0.0; 4];
            let (px, py) = f.effect_spin_pad(w, h);
            for (e, p) in f.effect.iter_mut().zip([px, py, px, py]) {
                // Zero adds no effects room when rotation contracts this axis.
                if *e != 0.0 {
                    *e = (*e - p).clamp(0.0, 1584.0);
                }
            }
        }
        Some(obj)
    }

    /// The hyperlink Word keeps on a drawing itself: its `wp:docPr`'s `a:hlinkClick` (ECMA-376
    /// Part 1 §20.4.2.5, §21.1.2.3.5) naming an external hyperlink relationship. Word stores a
    /// picture's link there rather than in a `w:hyperlink` around its run (#5267). Its `#name`
    /// part, when the address has one, stays part of the address.
    pub(super) fn drawing_link(&mut self, d: &El, rels: &Rels) -> Option<String> {
        let frame = d.child("wp:inline").or_else(|| d.child("wp:anchor"))?;
        self.drawing_property_link(frame.child("wp:docPr"), rels)
    }

    fn drawing_property_link(&mut self, nv: Option<&El>, rels: &Rels) -> Option<String> {
        let id = nv?.child("a:hlinkClick")?.attr("r:id")?;
        let rel = rels.by_id(id).filter(|r| r.external && crate::package::rel_is(&r.kind, rt::HYPERLINK))?;
        self.keep_drawing_link(&rel.target)
    }

    /// A template or relationship can be referenced many times. Charge each retained copy
    /// before allocating, using the same target and string ceilings as Flow.
    pub(super) fn keep_drawing_link(&mut self, target: &str) -> Option<String> {
        let target = target.trim();
        if target.is_empty() || target.len() > 8 << 10 || target.len() > (64 << 20) - self.drawing_link_bytes {
            return None;
        }
        self.drawing_link_bytes += target.len();
        Some(target.to_string())
    }

    /// Native ink or an Office 2016 chart kept with its fallback (`mc:AlternateContent`), and the
    /// [`Self::drawing_link`] of the choice it was read from, else of its fallback: another
    /// choice's link is not this object's.
    pub(super) fn read_alternate(&mut self, sc: &mut StoryCtx, ac: &El, rels: &Rels) -> Option<(InlineObject, Option<String>)> {
        if let Some(linked) = self.read_ink_alternate(sc, ac, rels) {
            return Some(linked);
        }
        let (object, choice) = (self.read_chartex_alternate(sc, ac, rels)?, chartex_choice(ac));
        let link =
            [choice, ac.child("mc:Fallback")].into_iter().flatten().filter_map(|e| e.child("w:drawing")).find_map(|d| self.drawing_link(d, rels));
        Some((object, link))
    }

    /// Keep the selected native-ink branch and its picture fallback as one object. Reading only
    /// the fallback flattens the ink; reading only the choice loses its preview on the next save.
    fn read_ink_alternate(&mut self, sc: &mut StoryCtx, ac: &El, rels: &Rels) -> Option<(InlineObject, Option<String>)> {
        let choice = children_of_choice(ac).filter(|e| e.name == "mc:Choice")?;
        let drawing = choice.child("w:drawing")?;
        if drawing.find("a:graphicData")?.attr("uri") != Some(INK_URI) {
            return None;
        }
        let fallback = ac.child("mc:Fallback");
        let native = self.read_drawing(sc, drawing, rels);
        // A lower-priority preview must not spend the native target's budget.
        let native_link = native.as_ref().and_then(|_| {
            self.drawing_link(drawing, rels).or_else(|| fallback.and_then(|f| f.child("w:drawing")).and_then(|d| self.drawing_link(d, rels)))
        });
        let preview = fallback
            .and_then(|f| f.child("w:pict"))
            .and_then(|p| if native.is_some() { self.read_vml_preview(sc, p, rels) } else { self.read_vml(sc, p, rels) });
        let Some(mut object) = native else {
            return preview.map(|(object, target)| (object, target.and_then(|target| self.keep_drawing_link(target))));
        };
        let (preview, preview_link) = preview.map(|(object, link)| (Some(object), link)).unwrap_or_default();
        if let InlineObject::Graphic { w, h, graphic, .. } = &mut object {
            let graphic = Arc::make_mut(graphic);
            if let Some(InlineObject::Image { media, .. }) = preview {
                graphic.items = vec![GraphicItem::Image { rect: [0.0, 0.0, *w, *h], media }];
            }
            if let Some(fallback) = fallback {
                let kept =
                    El { name: "mc:AlternateContent".into(), attrs: Vec::new(), kids: vec![Node::El(choice.clone()), Node::El(fallback.clone())] };
                if let Some(source) = self.keep_embedded(&kept, rels, &[]) {
                    graphic.source = Some(source);
                }
                // A malformed or over-budget fallback must not discard a valid native part.
            }
        }
        let link = native_link.or_else(|| preview_link.and_then(|target| self.keep_drawing_link(target)));
        Some((object, link))
    }

    /// An Office 2016 chart (`cx:chart`: waterfall, sunburst, box & whisker…) drawn from its
    /// fallback picture, keeping both branches so saving writes the chart back rather than only
    /// the picture. `None` (read the fallback alone) when it can't be kept whole.
    fn read_chartex_alternate(&mut self, sc: &mut StoryCtx, ac: &El, rels: &Rels) -> Option<InlineObject> {
        let choice = chartex_choice(ac)?;
        // A requirement in a namespace we can't name couldn't be written back.
        let requires = choice.attr("Requires").unwrap_or("");
        if requires.split_whitespace().next().is_none() || requires.split_whitespace().any(|p| p == "?") {
            return None;
        }
        // TagCraft: a chart with nothing to stand in for it is drawn too.
        let none = no_fallback();
        let fallback = ac.child("mc:Fallback").unwrap_or(&none);
        let kept = El { name: "mc:AlternateContent".into(), attrs: Vec::new(), kids: vec![Node::El(choice.clone()), Node::El(fallback.clone())] };
        let source = self.keep_embedded(&kept, rels, &[])?;
        let picture = fallback.child("w:drawing").and_then(|d| self.read_drawing(sc, d, rels));
        let Some(InlineObject::Image { media, w, h, alt, float, .. }) = picture else {
            return self.chartex_placeholder(choice, fallback, rels, source);
        };
        let items = vec![GraphicItem::Image { rect: [0.0, 0.0, w, h], media }];
        let graphic = Arc::new(Graphic { kind: GraphicKind::Chart, items, w, h, source: Some(source), ..Default::default() });
        Some(InlineObject::Graphic { w, h, alt, float, graphic })
    }

    /// An Office 2016 chart whose fallback holds no picture (only text, say "Chart not
    /// available"): a placeholder of the chart's own size (the `wp:extent` of its `mc:Choice`),
    /// so the page breaks where they do with the chart drawn. The fallback is written back as it
    /// was. `None` when the fallback has a picture or another drawing (read as before), or
    /// holds runs or paragraphs, which a writer can't put inside the run that holds the object.
    /// TagCraft: a chart that can be drawn is drawn, whatever stands in for it but a picture: most
    /// files hold a box there that says the chart isn't available in this version of Word.
    fn chartex_placeholder(&mut self, choice: &El, fallback: &El, rels: &Rels, source: Arc<Embedded>) -> Option<InlineObject> {
        const RUN_CONTENT: [&str; 6] = ["w:t", "w:tab", "w:br", "w:cr", "w:noBreakHyphen", "w:softHyphen"];
        let plain = fallback.find("a:graphic").is_none() && fallback.els().all(|e| RUN_CONTENT.contains(&e.name.as_str()));
        let Frame { c, w, h, alt, mut float, .. } = drawing_frame(choice.child("w:drawing")?, self.file_orders)?;
        let part = c
            .child("a:graphic")
            .and_then(|g| g.child("a:graphicData"))
            .and_then(|gd| gd.child("cx:chart"))
            .and_then(|cx| cx.attr("r:id"))
            .and_then(|id| crate::read::part_of(rels, id, "chartEx"));
        let space = part.as_ref().and_then(|p| self.graphic_part(p));
        let drawn = match (&part, &space) {
            (Some(path), Some(s)) => {
                self.chart_shot(path, s, w, h, |s, theme| crate::read::chart::chartex_drawn(Some(s), theme, w, h))
            }
            _ => None,
        };
        if drawn.is_none() && !plain {
            return None;
        }
        let items = drawn.unwrap_or_else(|| crate::read::chart::chartex_items(space.as_deref(), &self.doc.settings.theme_colors, w, h));
        float.effect = float.effect.map(|e| e.max(0.0));
        let graphic = Arc::new(Graphic { kind: GraphicKind::Chart, items, w, h, source: Some(source), ..Default::default() });
        Some(InlineObject::Graphic { w, h, alt, float, graphic })
    }

    /// A group or canvas member that is native ink (`content`, a `w14:contentPart`, inside
    /// `alternate` when it has a picture fallback): what to write back (the whole alternate when
    /// it can be kept, else the ink alone) and its fallback picture (a `Document::media` key).
    /// `None` when the ink's part is missing or isn't InkML.
    fn ink_member(&mut self, content: &El, alternate: Option<&El>, rels: &Rels) -> Option<(Arc<Embedded>, Option<String>)> {
        let InlineObject::Graphic { graphic, .. } = self.read_ink_content_part(content, rels)? else { return None };
        let mut source = graphic.source.clone()?;
        let mut preview = None;
        let choice = alternate.and_then(children_of_choice).filter(|c| c.name == "mc:Choice");
        if let (Some(choice), Some(fallback)) = (choice, alternate.and_then(|a| a.child("mc:Fallback"))) {
            let kept = El { name: "mc:AlternateContent".into(), attrs: Vec::new(), kids: vec![Node::El(choice.clone()), Node::El(fallback.clone())] };
            // A malformed or over-budget fallback must not discard a valid native part.
            if let Some(whole) = self.keep_embedded(&kept, rels, &[]) {
                source = whole;
                preview = match fallback.child("pic:pic").and_then(|p| self.read_pic(p, rels, 0.0, 0.0, String::new(), Float::default())) {
                    Some(InlineObject::Image { media, .. }) => Some(media),
                    _ => None,
                };
            }
        }
        Some((source, preview))
    }

    pub(super) fn read_ink_content_part(&mut self, content: &El, rels: &Rels) -> Option<InlineObject> {
        let part = crate::read::part_of(rels, content.attr("r:id")?, INK_REL)?;
        let pkg = self.pkg;
        if self.content_types.get_or_insert_with(|| ContentTypes::read(pkg)).of(&part) != Some("application/inkml+xml") {
            return None;
        }
        let source = self.keep_embedded(content, rels, &[])?;
        let graphic = Arc::new(Graphic { kind: GraphicKind::Ink, source: Some(source), ..Default::default() });
        Some(InlineObject::Graphic { w: 0.0, h: 0.0, alt: String::new(), float: Float::default(), graphic })
    }

    /// TagCraft: what `make` makes of a drawing's text, `scale` times as large as the file says; the
    /// lists in it are kept with the document's.
    fn with_drawing_text(&mut self, scale: f64, make: impl FnOnce(&super::locked_canvas::Text) -> El) -> El {
        let lists = std::cell::RefCell::new(Arc::unwrap_or_clone(std::mem::take(&mut self.doc.numbering)));
        let made = make(&super::locked_canvas::Text { theme: &self.doc.settings.theme_colors, scale, lists: &lists });
        self.doc.numbering = Arc::new(lists.into_inner());
        made
    }

    /// TagCraft: a SmartArt diagram as the group of shapes its saved drawing holds.
    fn read_diagram(&mut self, sc: &mut StoryCtx, gd: &El, rels: &Rels, w: f32, h: f32, float: &Float) -> Option<InlineObject> {
        let saved = self.diagram_part(gd, rels).and_then(|path| Some((self.graphic_part(&path)?, self.pkg.rels(&path))));
        let (root, own) = match saved.filter(|(root, _)| root.find("dsp:sp").is_some()) {
            Some(saved) => saved,
            // Word 2007 saves none: its texts, laid out much the same.
            None => {
                let data = crate::read::part_of(rels, gd.child("dgm:relIds")?.attr("r:dm")?, rt::DIAGRAM_DATA)?;
                let spec = crate::smart_art::nearest(self.graphic_part(&data)?.as_ref())?;
                (Arc::new(crate::xml::parse(crate::smart_art::drawing_xml(&spec, w, h).as_bytes()).ok()?), Rels::default())
            }
        };
        let tree = root.find("dsp:spTree")?;
        let fit = crate::read::diagram::fit(tree, w, h);
        let size = ((f64::from(w) / fit) as f32, (f64::from(h) / fit) as f32);
        let group = self.with_drawing_text(fit, |cx| super::locked_canvas::diagram(tree, size, cx));
        self.read_group(sc, &group, &own, w, h, float.clone())
    }

    /// The chart or SmartArt diagram in an `a:graphicData`, as items in points from its top-left
    /// corner. Charts are drawn from their cached data, SmartArt diagrams from the drawing Word
    /// stores beside them. Built once per part and size; once the file's graphic budget is spent,
    /// later ones are empty.
    fn graphic(&mut self, kind: GraphicKind, gd: &El, rels: &Rels, w: f32, h: f32, source: Option<Arc<Embedded>>) -> Arc<Graphic> {
        let part = match kind {
            GraphicKind::Chart => gd.child("c:chart").and_then(|c| c.attr("r:id")).and_then(|id| crate::read::part_of(rels, id, rt::CHART)),
            GraphicKind::Diagram => self.diagram_part(gd, rels),
            GraphicKind::Ink => None,
        };
        let Some(path) = part else { return Arc::new(Graphic { kind, items: Vec::new(), w, h, source, chart: None, smart_art: None }) };
        let key = (kind, path, w.to_bits(), h.to_bits());
        if let Some(g) = self.graphics.get(&key) {
            return g.clone();
        }
        let items = if self.chunks.graphic == 0 { Vec::new() } else { self.graphic_items(kind, &key.1, w, h) };
        self.chunks.graphic = self.chunks.graphic.saturating_sub(graphic_work(&items));
        // A chart or SmartArt that is exactly what WordCraft writes for its model can be edited
        // (and is written from the model); any other stays as it was read.
        let chart = match kind {
            GraphicKind::Chart if !items.is_empty() => self.graphic_part(&key.1).and_then(|space| crate::chart_spec::spec_of(&space)).map(Arc::new),
            _ => None,
        };
        let smart_art = match kind {
            GraphicKind::Diagram if !items.is_empty() => self.smart_art_spec(gd, rels).map(Arc::new),
            _ => None,
        };
        let source = if chart.is_some() || smart_art.is_some() { None } else { source };
        let g = Arc::new(Graphic { kind, items, w, h, source, chart, smart_art });
        self.graphics.insert(key, g.clone());
        g
    }

    /// The items of the chart part or diagram drawing part at `path`.
    fn graphic_items(&mut self, kind: GraphicKind, path: &str, w: f32, h: f32) -> Vec<GraphicItem> {
        match kind {
            GraphicKind::Chart => match self.graphic_part(path) {
                Some(space) => self.chart_shot(path, &space, w, h, |s, theme| Some(crate::read::chart::chart_items(s, theme, w, h))).unwrap_or_default(),
                None => Vec::new(),
            },
            GraphicKind::Diagram => self.diagram_drawing(path, w, h),
            GraphicKind::Ink => Vec::new(),
        }
    }

    /// TagCraft: the items `draw` makes of the chart `space` of the part at `path` and the theme's
    /// colours, drawn with the document's font, the part's pictures, the theme's fills and the shapes
    /// laid over it; a chart pasted from another file can have a theme of its own (`themeOverride`).
    /// What its items can't hold comes back as pictures of its own, kept with the document's.
    fn chart_shot(&mut self, path: &str, space: &El, w: f32, h: f32, draw: impl FnOnce(&El, &[Rgb]) -> Option<Vec<GraphicItem>>) -> Option<Vec<GraphicItem>> {
        use crate::read::chart::{Pictures, Stock, film_name, shoot};
        let pictures = |rels: &Rels| -> Pictures {
            let images = rels.list.iter().filter(|r| !r.external && r.kind.ends_with("/image"));
            images.filter_map(|r| Some((r.id.clone(), self.pkg.get_shared(&r.target)?.clone()))).collect()
        };
        let rels = self.pkg.rels(path);
        let own = pictures(&rels);
        let over = space.child("c:userShapes").and_then(|u| u.attr("r:id")).and_then(|id| crate::read::part_of(&rels, id, "chartUserShapes"));
        let over = over.map(|p| (pictures(&self.pkg.rels(&p)), p));
        let laid = over.as_ref().map(|(_, p)| p.clone());
        let shapes = over.and_then(|(pictures, p)| Some((self.graphic_part(&p)?, pictures)));
        let other = rels.list.iter().find(|r| !r.external && r.kind.ends_with("/themeOverride")).map(|r| r.target.clone());
        let other = other.and_then(|p| self.graphic_part(&p));
        let part = |name: &str| other.as_ref().and_then(|o| o.child(name));
        let set = &self.doc.settings;
        let mut theme = part("a:clrScheme").map_or_else(|| set.theme_colors.clone(), |cs| crate::read::parts::scheme_colors(cs, set.theme_colors.clone()));
        if let Some(map) = space.child("c:clrMapOvr") {
            theme = crate::read::parts::mapped_colors(map, &theme);
        }
        let face = |kind: &str| Some(part("a:fontScheme")?.child(kind)?.child("a:latin")?.attr("typeface")?.to_string()).filter(|f| !f.is_empty());
        let own_styles = part("a:fmtScheme").map(|f| crate::read::shape_style::ThemeFills::read(Some(f))).filter(|f| !f.fill.is_empty());
        let styles = own_styles.as_ref().unwrap_or(&self.theme_fills);
        let stock = Stock {
            font: face("a:minorFont").unwrap_or_else(|| set.minor_font.clone()),
            heading: face("a:majorFont").unwrap_or_else(|| set.major_font.clone()),
            pictures: own,
            fills: styles.fill.clone(),
            effects: styles.effect.clone(),
            hair: styles.line.first().and_then(|l| l.attr("w")).and_then(|w| crate::units::measure(w, 12_700.0)).filter(|w| *w > 0.0 && *w <= 20.0),
            shapes,
        };
        let (items, films) = shoot((w, h), stock, || draw(space, &theme));
        let mut items = items?;
        let names: Vec<String> = films
            .into_iter()
            .map(|f| {
                let key = (1..).map(|n| format!("chart{n}.emf")).find(|k| !self.doc.media.contains_key(k)).unwrap_or_default();
                self.doc.media.insert(key.clone(), Arc::new(f));
                key
            })
            .collect();
        for i in &mut items {
            if let GraphicItem::Image { media, .. } = i
                && let Some(k) = (0..names.len()).find(|k| *media == film_name(*k))
            {
                media.clone_from(&names[k]);
            }
        }
        if let Some(part) = laid {
            self.graphics_over(&mut items, &part, w, h);
        }
        Some(items)
    }

    /// TagCraft: the charts and diagrams among what the part at `path` lays over a chart of `w` by `h`
    /// points, drawn after its shapes.
    fn graphics_over(&mut self, items: &mut Vec<GraphicItem>, path: &str, w: f32, h: f32) {
        const MAX_DEEP: usize = 4;
        let Some(root) = self.graphic_part(path).filter(|_| self.charts_deep < MAX_DEEP) else { return };
        let rels = self.pkg.rels(path);
        for ([x, y, wide, high], frame) in crate::read::chart::frames_over(&root, w, h) {
            let Some(gd) = frame.find("a:graphicData") else { continue };
            let kind = match gd.attr("uri") {
                Some(uri) if uri.ends_with("/chart") => GraphicKind::Chart,
                Some(uri) if uri.ends_with("/diagram") => GraphicKind::Diagram,
                _ => continue,
            };
            self.charts_deep += 1;
            let drawn = self.graphic(kind, gd, &rels, wide, high, None);
            self.charts_deep -= 1;
            items.extend(drawn.items.iter().cloned().map(|i| crate::read::chart::moved(i, x, y)));
        }
    }

    /// A picture: the first `a:blip` in `pic` and its crop.
    fn read_pic(&mut self, pic: &El, rels: &Rels, w: f32, h: f32, alt: String, mut float: Float) -> Option<InlineObject> {
        let blip = pic.find("a:blip")?;
        let props = pic.find("pic:spPr");
        float.set_spin(xfrm_spin(props));
        // TagCraft: a picture that is only there as an SVG (`asvg:svgBlip`).
        let Some(embed) = blip.attr("r:embed").or_else(|| svg_of(blip)) else {
            // A linked picture holds no copy: nothing to draw, and nothing is fetched.
            if let Some(link) = blip.attr("r:link") {
                let target = rels.by_id(link).map_or_else(|| link.to_string(), |r| r.target.clone());
                self.note_missing_picture(&target, craft_wordmodel::MissingPictureReason::LinkOnly);
            }
            return None;
        };
        let media = self.media_for(rels, embed)?;
        let rect = pic.find("a:srcRect");
        let crop = ["l", "t", "r", "b"].map(|side| rect.and_then(|r| r.attr(side)).and_then(crop_fraction).unwrap_or(0.0));
        let radius = props
            .and_then(|e| e.child("a:effectLst"))
            .and_then(|e| e.child("a:softEdge"))
            .and_then(|e| e.attr("rad"))
            .and_then(|value| value.parse().ok())
            .unwrap_or(0);
        let fx = crate::units::blip_fx(blip).with_soft_edge_emu(radius);
        let picture = InlineObject::Image { media, w, h, alt, float, crop, fx, ole: None };
        let frame = self.picture_frame(props);
        Some(self.framed_picture(picture, props, frame))
    }

    /// TagCraft: what a picture's properties say of it beside its place: its outline, the shape it is
    /// cut to, what shows through it, its shadow and glow.
    fn picture_frame(&self, props: Option<&El>) -> word_shapes::framed::Frame {
        let Some(props) = props else { return Default::default() };
        let theme = &self.doc.settings.theme_colors;
        let paint = shape_paint(Some(props), None, theme, &self.theme_fills, self.group_fill.as_ref());
        let ln = props.child("a:ln");
        let mut extra = line_extra(ln, paint.outline_fill);
        let own = props.child("a:custGeom").and_then(|_| {
            let ext = props.child("a:xfrm").and_then(|x| x.child("a:ext"));
            let size = |n: &str| ext.and_then(|e| e.attr(n)).and_then(|v| measure(v, 12_700.0)).unwrap_or(0.0);
            crate::read::freeform::cust_geom(props, size("cx"), size("cy"))
        });
        let preset = props.child("a:prstGeom").and_then(|g| {
            let name = g.attr("prst").filter(|n| *n != "rect")?;
            Some(word_shapes::Preset::named(name, |adj| preset_adj(g, adj)))
        });
        let cut = own.is_some() || preset.as_ref().is_some_and(|p| !p.faces(100.0, 100.0).is_empty());
        if let Some(preset) = preset.filter(|_| cut) {
            preset.keep(&mut extra);
        }
        if let Some(c) = ln.and_then(|l| l.attr("cmpd")).and_then(word_shapes::framed::Compound::named) {
            c.keep(&mut extra);
        }
        // Soft edges are the picture's own (`PicFx`).
        let effects = ShapeEffects { soft_edge: None, ..props.child("a:effectLst").map(|l| effect_list(l, theme)).unwrap_or_default() };
        let reflection = reflection(props);
        word_shapes::framed::Frame {
            reflection,
            shape: cut.then_some(ShapeKind::Freeform),
            freeform: own.map(Arc::new),
            line: paint.stroke,
            line_width: paint.stroke_width,
            extra,
            fill: paint.fill,
            effects,
            ..Default::default()
        }
    }

    /// TagCraft: `shape` with the picture (`a:blipFill`) or pattern (`a:pattFill`) its properties fill
    /// it with.
    fn picture_fill(&mut self, shape: InlineObject, sppr: Option<&El>, rels: &Rels) -> InlineObject {
        use word_shapes::framed::{Filling, filled};
        let Some((w, h, _)) = shape.frame() else { return shape };
        let Some(f) = sppr.and_then(|p| p.els().find(|e| matches!(e.name.as_str(), "a:blipFill" | "a:pattFill"))) else { return shape };
        if f.name == "a:pattFill" {
            let ink = |name: &str, usual: Rgb| {
                f.child(name).and_then(|c| crate::read::drawing_color::color_alpha(c, &self.doc.settings.theme_colors, None)).unwrap_or((usual, 0.0))
            };
            let inks = [ink("a:fgClr", Rgb::BLACK), ink("a:bgClr", Rgb::WHITE)];
            let Some((png, crop)) = f.attr("prst").and_then(|name| word_shapes::patterns::preset(name, inks, w, h)) else { return shape };
            let media = self.own_picture(png);
            // The pattern stands in for the one colour the shape would have.
            let mut shape = shape;
            if let InlineObject::Shape { fill, .. } = &mut shape {
                *fill = None;
            }
            return filled(shape, Filling { media, place: [0.0, 0.0, w, h], crop, tiled: false, pattern: true, fx: Default::default() });
        }
        let Some(blip) = f.child("a:blip") else { return shape };
        let Some(media) = blip.attr("r:embed").or_else(|| svg_of(blip)).and_then(|id| self.media_for(rels, id)) else { return shape };
        let sides = |r: Option<&El>, of: &dyn Fn(&str) -> f32| r.map_or([0.0; 4], |r| ["l", "t", "r", "b"].map(|s| r.attr(s).map_or(0.0, of)));
        let crop = sides(f.child("a:srcRect"), &|v| crop_fraction(v).unwrap_or(0.0));
        let part = |v: &str| v.trim().strip_suffix('%').map_or_else(|| int(v).map(|v| v as f32 / 100_000.0), |p| p.parse::<f32>().ok().map(|p| p / 100.0)).unwrap_or(0.0);
        let inset = sides(f.child("a:stretch").and_then(|s| s.child("a:fillRect")), &part);
        let tiled = f.child("a:tile").is_some();
        filled(shape, Filling { tiled, fx: crate::units::blip_fx(blip), ..Filling::stretched(media, w, h, crop, inset) })
    }

    /// TagCraft: keeps a picture made here, not one of the file's.
    pub(crate) fn own_picture(&mut self, png: Vec<u8>) -> String {
        let key = (1..).map(|n| format!("pattern{n}.png")).find(|k| !self.doc.media.contains_key(k)).unwrap_or_default();
        self.doc.media.insert(key.clone(), Arc::new(png));
        key
    }

    /// A `wpg:wgp` group (`w` × `h`): its pictures, shapes and text boxes, nested groups
    /// flattened into it unless they carry their own hyperlink. `None` when it has no member we can show.
    fn read_group(&mut self, sc: &mut StoryCtx, g: &El, rels: &Rels, w: f32, h: f32, mut float: Float) -> Option<InlineObject> {
        let x = group_xfrm(g.child("wpg:grpSpPr"));
        float.set_spin(xfrm_spin(g.child("wpg:grpSpPr")));
        // The members' space; without `a:chExt` it is the group's own size.
        let (ch_w, ch_h) = match x.ch_ext {
            Some((cw, ch)) if cw > 0.0 && ch > 0.0 => (cw, ch),
            _ => (w.max(1.0), h.max(1.0)),
        };
        let (cx, cy) = x.ch_off.unwrap_or((0.0, 0.0));
        let mut children = Vec::new();
        let outer = self.group_fill.take();
        self.group_fill = own_fill(g.child("wpg:grpSpPr"), &self.doc.settings.theme_colors, None).flatten();
        let mut remaining = craft_wordmodel::para::MAX_GROUP_CHILDREN;
        self.group_members(sc, g, rels, (-cx, -cy, 1.0, 1.0), 0, (&mut children, &mut remaining));
        self.group_fill = outer;
        if children.is_empty() {
            return None;
        }
        Some(InlineObject::Group { w, h, float, ch_w, ch_h, children, canvas: None })
    }

    /// A `wpc:wpc` Drawing Canvas (`w` × `h`, ECMA-376 Part 1 §20.4 and the Word 2010 canvas
    /// schema): its `wpc:bg` fill, `wpc:whole` outline and members, which sit in the canvas's
    /// own space (offsets from its top-left corner, unscaled). An empty canvas is kept.
    /// The canvas schema has no `a:xfrm` of its own (nor does the anchor), so a turned or
    /// flipped canvas keeps its turn in our `wpc:extLst` extension ([`CANVAS_SPIN_EXT`]).
    fn read_canvas(&mut self, sc: &mut StoryCtx, c: &El, rels: &Rels, w: f32, h: f32, mut float: Float) -> InlineObject {
        let spin_ext = c.child("wpc:extLst").and_then(|l| l.els().find(|e| e.name == "a:ext" && e.attr("uri") == Some(crate::CANVAS_SPIN_EXT)));
        float.set_spin(xfrm_spin(spin_ext));
        // TagCraft: in the theme's colours too.
        let theme = self.doc.settings.theme_colors.clone();
        let ln = c.child("wpc:whole").and_then(|e| e.child("a:ln"));
        let line = ln.filter(|l| l.child("a:noFill").is_none()).and_then(|l| crate::read::drawing_color::fill_colour(l, &theme));
        // Dashes, a fade or several lines side by side: drawn as a shape round the canvas.
        let drawn = ln.filter(|l| {
            line.is_some() && (l.els().any(|e| matches!(e.name.as_str(), "a:prstDash" | "a:custDash" | "a:gradFill")) || l.attr("cmpd").is_some_and(|c| c != "sng"))
        });
        let style = craft_wordmodel::para::CanvasStyle {
            fill: own_fill(c.child("wpc:bg"), &self.doc.settings.theme_colors, None).flatten(),
            stroke: line.filter(|_| drawn.is_none()),
            stroke_width: ln.and_then(|l| l.attr("w")).and_then(|v| measure(v, 12_700.0)).unwrap_or(0.0).clamp(0.0, 100.0),
        };
        let mut children = Vec::new();
        let mut remaining = craft_wordmodel::para::MAX_GROUP_CHILDREN;
        // TagCraft: a picture or a pattern behind the members.
        if let Some(fill) = c.child("wpc:bg").and_then(|b| b.els().find(|e| matches!(e.name.as_str(), "a:blipFill" | "a:pattFill"))) {
            children.push(self.canvas_box(sc, Some(fill), None, rels, w, h));
        }
        self.group_members(sc, c, rels, (0.0, 0.0, 1.0, 1.0), 0, (&mut children, &mut remaining));
        let group = |float, children, canvas| InlineObject::Group { w, h, float, ch_w: w.max(1.0), ch_h: h.max(1.0), children, canvas };
        let Some(line) = drawn else { return group(float, children, Some(style)) };
        let line = self.canvas_box(sc, None, Some(line), rels, w, h);
        let canvas = group(Float::default(), children, Some(style));
        group(float, vec![craft_wordmodel::para::GroupChild { link: None, x: 0.0, y: 0.0, obj: canvas }, line], None)
    }

    /// TagCraft: a box as large as a Drawing Canvas, that only shows its `fill` or its line `ln`.
    fn canvas_box(&mut self, sc: &mut StoryCtx, fill: Option<&El>, ln: Option<&El>, rels: &Rels, w: f32, h: f32) -> craft_wordmodel::para::GroupChild {
        let bare = |name: &str| El { name: name.into(), ..El::default() };
        let geometry = El { attrs: vec![("prst".into(), "rect".into())], ..bare("a:prstGeom") };
        let line = ln.cloned().unwrap_or_else(|| El { kids: vec![Node::El(bare("a:noFill"))], ..bare("a:ln") });
        let kids = [geometry, fill.cloned().unwrap_or_else(|| bare("a:noFill")), line].map(Node::El).into();
        let props = El { kids, ..bare("wps:spPr") };
        let wsp = El { kids: vec![Node::El(props.clone())], ..bare("wps:wsp") };
        let mut float = Float::default();
        float.alt.decorative = true;
        let shape = self.read_wsp(sc, &wsp, rels, w, h, float);
        craft_wordmodel::para::GroupChild { link: None, x: 0.0, y: 0.0, obj: self.picture_fill(shape, Some(&props), rels) }
    }

    /// The members of group `g` into `out`, mapped into the outermost group's space by `t`
    /// (x0, y0, sx, sy: outer = x0 + inner × sx).
    fn group_members(
        &mut self,
        sc: &mut StoryCtx,
        g: &El,
        rels: &Rels,
        t: (f32, f32, f32, f32),
        depth: usize,
        output: (&mut Vec<craft_wordmodel::para::GroupChild>, &mut usize),
    ) {
        let (out, remaining) = output;
        let (x0, y0, sx, sy) = t;
        for e in g.els() {
            if *remaining == 0 {
                return;
            }
            // Native ink (`w14:contentPart`), alone or with a picture fallback: kept whole, in its
            // place among the members. Ink that can't be kept gives way to its fallback.
            let (e, ink) = match e.name.as_str() {
                "w14:contentPart" => (e, self.ink_member(e, None, rels)),
                "mc:AlternateContent" => {
                    let choice = children_of_choice(e);
                    match choice.filter(|c| c.name == "mc:Choice").and_then(|c| c.els().next()).filter(|c| c.name == "w14:contentPart") {
                        Some(content) => match self.ink_member(content, Some(e), rels) {
                            Some(ink) => (content, Some(ink)),
                            None => match e.child("mc:Fallback").and_then(|f| f.els().next()) {
                                Some(c) => (c, None),
                                None => continue,
                            },
                        },
                        None => match choice.and_then(|c| c.els().next()) {
                            Some(c) => (c, None),
                            None => continue,
                        },
                    }
                }
                _ => (e, None),
            };
            // TagCraft: a chart or a diagram among the members.
            let frame = matches!(e.name.as_str(), "wpg:graphicFrame" | "wpc:graphicFrame");
            let sppr = match e.name.as_str() {
                _ if frame => Some(e),
                "wps:wsp" => e.child("wps:spPr"),
                "pic:pic" => e.child("pic:spPr"),
                "w14:contentPart" if ink.is_some() => Some(e),
                // A group inside a canvas is a whole `wpg:wgp`.
                "wpg:grpSp" | "wpg:wgp" => e.child("wpg:grpSpPr"),
                _ => continue,
            };
            if e.name == "wpg:grpSp" || e.name == "wpg:wgp" {
                self.group_member_group(sc, e, rels, t, depth, (&mut *out, &mut *remaining));
                continue;
            }
            let x = group_xfrm(sppr);
            let ((ox, oy), (ew, eh)) = (x.off, x.ext);
            let nv = match e.name.as_str() {
                "pic:pic" => e.child("pic:nvPicPr").and_then(|p| p.child("pic:cNvPr")),
                "w14:contentPart" => e.child("w14:nvContentPartPr").and_then(|p| p.child("w14:cNvPr")),
                _ if frame => e.child("wpg:cNvPr"),
                _ => e.child("wps:cNvPr"),
            };
            let link = self.drawing_property_link(nv, rels);
            let max = crate::units::MAX_LEN_PT;
            let fit = |v: f32, lo: f32| craft_wordmodel::geom::finite(v).clamp(lo, max);
            let (w, h) = (fit(ew * sx, 0.0), fit(eh * sy, 0.0));
            let (alt, meta) = nv_alt(nv);
            let float = Float { alt: meta, hidden: nv.is_some_and(|p| on_off_attr(p, "hidden")), ..Float::default() };
            let obj = if let Some((source, preview)) = ink {
                let mut float = float;
                float.set_spin(xfrm_spin(e.child("w14:xfrm")));
                // As drawing-level ink: its fallback picture, else the missing-picture box.
                let items = vec![GraphicItem::Image { rect: [0.0, 0.0, w, h], media: preview.unwrap_or_default() }];
                let graphic = Arc::new(Graphic { kind: GraphicKind::Ink, items, w, h, source: Some(source), ..Default::default() });
                Some(InlineObject::Graphic { w, h, alt: alt.clone(), float, graphic })
            } else if frame {
                self.framed_graphic(sc, e, rels, (w, h), &alt, float)
            } else if e.name == "pic:pic" {
                self.read_pic(e, rels, w, h, alt.clone(), float)
            } else {
                let mut o = self.read_wsp(sc, e, rels, w, h, float);
                self.set_shape_id(&mut o, e.child("wps:cNvPr").and_then(|p| p.attr("id")));
                let o = self.picture_fill(o, sppr, rels);
                Some(self.relieved(o, sppr, e.child("wps:style")))
            };
            let obj = obj.map(|mut o| {
                o.set_alt_text(&alt);
                o
            });
            // TagCraft: a picture with a frame, or in a shape, is more than one member.
            for part in obj.map(|obj| word_shapes::framed::members(obj, x0 + ox * sx, y0 + oy * sy)).unwrap_or_default() {
                if *remaining == 0 {
                    break;
                }
                *remaining -= 1;
                out.push(craft_wordmodel::para::GroupChild { x: fit(part.x, -max), y: fit(part.y, -max), obj: part.obj, link: link.clone() });
            }
        }
    }

    /// TagCraft: the chart or the diagram of a group's `wpg:graphicFrame`, as one on its own is read.
    fn framed_graphic(&mut self, sc: &mut StoryCtx, e: &El, rels: &Rels, (w, h): (f32, f32), alt: &str, mut float: Float) -> Option<InlineObject> {
        let graphic = e.child("a:graphic")?;
        let gd = graphic.child("a:graphicData")?;
        float.set_spin(xfrm_spin(e.child("wpg:xfrm")));
        let uri = gd.attr("uri").unwrap_or("");
        let (kind, extra): (_, Vec<String>) = if uri.ends_with("/chart") {
            (GraphicKind::Chart, Vec::new())
        } else if uri.ends_with("/diagram") {
            if sc.story_depth < MAX_STORY_DEPTH
                && let Some(group) = self.read_diagram(sc, gd, rels, w, h, &float)
            {
                return Some(group);
            }
            (GraphicKind::Diagram, self.diagram_drawing_rel(gd, rels).into_iter().collect())
        } else {
            return None;
        };
        let source = self.keep_embedded(graphic, rels, &extra);
        let graphic = self.graphic(kind, gd, rels, w, h, source);
        Some(InlineObject::Graphic { w, h, alt: alt.to_string(), float, graphic })
    }

    /// Retain a linked nested group without turning the per-root limit into a per-level limit.
    fn group_member_group(
        &mut self,
        sc: &mut StoryCtx,
        e: &El,
        rels: &Rels,
        t: (f32, f32, f32, f32),
        depth: usize,
        output: (&mut Vec<craft_wordmodel::para::GroupChild>, &mut usize),
    ) {
        if depth >= 8 {
            return;
        }
        let (out, remaining) = output;
        let (x0, y0, sx, sy) = t;
        let sppr = e.child("wpg:grpSpPr");
        let x = group_xfrm(sppr);
        let ((ox, oy), (ew, eh)) = (x.off, x.ext);
        let (cox, coy) = x.ch_off.unwrap_or((0.0, 0.0));
        let (cw, ch) = x.ch_ext.filter(|(cw, ch)| *cw > 0.0 && *ch > 0.0).unwrap_or((ew.max(1.0), eh.max(1.0)));
        let nv = e.child("wpg:cNvPr");
        let link = self.drawing_property_link(nv, rels);
        // A group's own fill supplies its members' grpFill, otherwise its parent's does.
        let own = own_fill(sppr, &self.doc.settings.theme_colors, self.group_fill.as_ref()).unwrap_or_else(|| self.group_fill.clone());
        let outer = std::mem::replace(&mut self.group_fill, own);
        if link.is_none() {
            let (kx, ky) = (ew / cw, eh / ch);
            let nt = (x0 + (ox - cox * kx) * sx, y0 + (oy - coy * ky) * sy, sx * kx, sy * ky);
            self.group_members(sc, e, rels, nt, depth + 1, (out, remaining));
        } else {
            *remaining -= 1;
            let mut children = Vec::new();
            let max = crate::units::MAX_LEN_PT;
            let fit = |v: f32, lo: f32| craft_wordmodel::geom::finite(v).clamp(lo, max);
            let (w, h) = (fit(ew * sx, 0.0), fit(eh * sy, 0.0));
            // Store members in the group's displayed space. Clipping raw child coordinates
            // before scaling would move a valid member with a large rebased offset.
            let (kx, ky) = (w / cw, h / ch);
            self.group_members(sc, e, rels, (-cox * kx, -coy * ky, kx, ky), depth + 1, (&mut children, &mut *remaining));
            if children.is_empty() {
                *remaining += 1;
            } else {
                let (alt, meta) = nv_alt(nv);
                let mut float = Float { alt: meta, hidden: nv.is_some_and(|p| on_off_attr(p, "hidden")), ..Float::default() };
                float.set_spin(xfrm_spin(sppr));
                let mut obj = InlineObject::Group { w, h, float, ch_w: w, ch_h: h, children, canvas: None };
                obj.set_alt_text(&alt);
                out.push(craft_wordmodel::para::GroupChild { x: fit(x0 + ox * sx, -max), y: fit(y0 + oy * sy, -max), obj, link });
            }
        }
        self.group_fill = outer;
    }

    /// Build a shape from `wps:wsp`, using frame dimensions `w` and `h` in points and the caller's
    /// placement. Reads geometry, paint, effects and connector ends, and creates a text-box story
    /// when present within the nesting limit. Explicit outline caps are preserved; missing or
    /// unknown caps use flat ends, without resolving theme-inherited caps.
    fn read_wsp(&mut self, sc: &mut StoryCtx, wsp: &El, rels: &Rels, w: f32, h: f32, mut float: Float) -> InlineObject {
        let sppr = wsp.child("wps:spPr");
        float.set_spin(xfrm_spin(sppr));
        let prst = sppr.and_then(|s| s.child("a:prstGeom")).and_then(|g| g.attr("prst")).unwrap_or("rect");
        let txbx = wsp.child("wps:txbx").and_then(|t| t.child("w:txbxContent"));
        let mut kind = preset_kind(prst);
        // TagCraft: a ready-made shape the model has no kind for is drawn by the layout, from its
        // name and adjust values; its text keeps clear of its sides.
        let geom = sppr.and_then(|s| s.child("a:prstGeom"));
        let preset = word_shapes::Preset::named(prst, |name| geom.and_then(|g| preset_adj(g, name)));
        let outline = preset.is_outline();
        if outline {
            kind = ShapeKind::Freeform;
        }
        let is_tb = wsp.child("wps:cNvSpPr").and_then(|c| c.attr("txBox")).is_some_and(|v| v == "1" || v == "true");
        if is_tb || (txbx.is_some() && kind == ShapeKind::Rectangle) {
            kind = ShapeKind::TextBox;
        }
        // Explicit paint, else the theme's through the style references (#611).
        let paint = shape_paint(sppr, wsp.child("wps:style"), &self.doc.settings.theme_colors, &self.theme_fills, self.group_fill.as_ref());
        let (stroke, stroke_width) = (paint.stroke, paint.stroke_width);
        let fill = if kind.is_open() { None } else { paint.fill };
        // TagCraft: what the shape leaves out is the theme's.
        let ln = self.theme_fills.line_of(sppr, wsp.child("wps:style"));
        let ln = ln.as_ref();
        let effects = self.theme_fills.effects_of(sppr, wsp.child("wps:style"));
        let effects = effects.map(|l| effect_list(&l, &self.doc.settings.theme_colors)).unwrap_or_default();
        let story = match txbx {
            Some(t) if sc.story_depth < MAX_STORY_DEPTH => Some(self.read_textbox(sc, t, rels)),
            _ => None,
        };
        // A box continuing another's text (Create Link): its own, empty story, linked up once the
        // whole document is read.
        let linked = wsp.child("wps:linkedTxbx").filter(|_| txbx.is_none());
        let story = match linked {
            Some(l) => {
                kind = ShapeKind::TextBox;
                let id = l.attr("id").and_then(|v| v.trim().parse::<u32>().ok());
                let seq = l.attr("seq").and_then(|v| v.trim().parse::<u32>().ok());
                match (id, seq) {
                    (Some(id), Some(seq)) if seq > 0 => {
                        let part = self.doc.add_part(PartKind::TextBox, Blocks::new());
                        self.txbx_links.push((id, seq, part));
                        Some(part)
                    }
                    _ => story,
                }
            }
            None => {
                if let (Some(part), Some(id)) = (story, wsp.child("wps:txbx").and_then(|t| t.attr("id")).and_then(|v| v.trim().parse::<u32>().ok())) {
                    self.txbx_links.push((id, 0, part));
                }
                story
            }
        };
        // Text direction and alignment (`wps:bodyPr`).
        if let (Some(id), Some(bp)) = (story, wsp.child("wps:bodyPr"))
            && let Some(part) = self.doc.parts.get_mut(&id)
        {
            if let Some(v) = bp.attr("vert") {
                part.body.vert = craft_wordmodel::props::TextVert::from_ooxml(v);
            }
            if let Some(a) = bp.attr("anchor") {
                part.body.anchor = craft_wordmodel::props::valign_from_anchor(a);
            }
            // Internal margins, each defaulting to Word's (#743).
            let mut inset = craft_wordmodel::TEXT_BOX_INSET;
            for ((slot, n), room) in inset.iter_mut().zip(["lIns", "tIns", "rIns", "bIns"]).zip(preset.text(w, h)) {
                if let Some(v) = bp.attr(n).and_then(int) {
                    *slot = u32::try_from(v.clamp(0, i64::from(craft_wordmodel::MAX_TEXT_BOX_INSET))).unwrap_or(0);
                }
                *slot = slot.saturating_add((room * 12_700.0) as u32).min(craft_wordmodel::MAX_TEXT_BOX_INSET);
            }
            // TagCraft: text that does not wrap (see `word_shapes::unwrapped`).
            if bp.attr("wrap") == Some("none") {
                inset = word_shapes::unwrapped::mark(inset);
            }
            part.body.inset = (inset != craft_wordmodel::TEXT_BOX_INSET).then_some(inset);
            part.body.auto_fit = bp.child("a:spAutoFit").is_some();
        }
        // The shape style's text colour (`a:fontRef`, often `lt1`: white on the accent fill).
        if let Some(id) = story
            && let Some(c) = wsp.child("wps:style").and_then(|s| s.child("a:fontRef"))
            && let Some(rgb) = crate::read::drawing_color::color(c, &self.doc.settings.theme_colors)
            && let Some(part) = self.doc.parts.get_mut(&id)
        {
            part.body.auto_color = Some(rgb);
        }
        let mut extra = line_extra(ln, paint.outline_fill);
        // A rounded rectangle's own corner (`adj`, ECMA-376 §20.1.10.56), a frame's own border
        // width (`adj1`); other presets drawn as rounded rectangles keep the default.
        let adj = match prst {
            "roundRect" => Some("adj"),
            "frame" => Some("adj1"),
            _ => None,
        };
        if let Some(adj) = adj {
            extra.corner = sppr
                .and_then(|s| s.child("a:prstGeom"))
                .and_then(|g| preset_adj(g, adj))
                .and_then(|v| u32::try_from(v.clamp(0, i64::from(craft_wordmodel::connector::MAX_CORNER))).ok());
        }
        // Arrowheads: any end type but `none` (ECMA-376 §20.1.10.33) is drawn as a triangle of its
        // width and length.
        let arrow = |tag: &str| {
            let e = ln.and_then(|l| l.child(tag))?;
            let kind = e.attr("type").filter(|t| *t != "none")?;
            let size = |name: &str| craft_wordmodel::connector::ArrowSize::from_ooxml(e.attr(name).unwrap_or("med"));
            Some(craft_wordmodel::connector::ArrowStyle {
                kind: craft_wordmodel::connector::ArrowKind::from_ooxml(kind),
                width: size("w"),
                length: size("len"),
            })
        };
        if let Some(style) = arrow("a:headEnd") {
            extra.arrow_start = true;
            extra.start_style = style;
        }
        if let Some(style) = arrow("a:tailEnd") {
            extra.arrow_end = true;
            extra.end_style = style;
        }
        // A connector's glued ends (ECMA-376 §20.1.2.2.36, §20.1.2.2.13).
        if let Some(cn) = wsp.child("wps:cNvCnPr") {
            let end = |tag: &str| {
                let e = cn.child(tag)?;
                let id = e.attr("id").and_then(u32_of).filter(|v| *v != 0)?;
                let site = e.attr("idx").and_then(u32_of).unwrap_or(0).min(craft_wordmodel::connector::MAX_SITE);
                Some(ConnEnd { id, site })
            };
            extra.start = end("a:stCxn");
            extra.end = end("a:endCxn");
            self.glued.extend(extra.start.iter().chain(extra.end.iter()).map(|e| e.id));
        }
        extra.warp = wsp.child("wps:bodyPr").and_then(|b| b.child("a:prstTxWarp")).and_then(text_warp);
        // A freeform: its custom geometry (#743: in a group too).
        let freeform = sppr.and_then(|s| crate::read::freeform::cust_geom(s, w, h)).map(|mut f| {
            f.alpha = crate::read::freeform::line_alpha(ln);
            kind = ShapeKind::Freeform;
            Arc::new(f)
        });
        if outline && kind == ShapeKind::Freeform {
            preset.keep(&mut extra);
        }
        // TagCraft: an outline of several lines side by side.
        if let Some(c) = ln.and_then(|l| l.attr("cmpd")).and_then(word_shapes::framed::Compound::named).filter(|_| stroke.is_some()) {
            c.keep(&mut extra);
        }
        if let Some(r) = sppr.and_then(reflection) {
            r.keep(&mut extra);
        }
        InlineObject::Shape { kind, w, h, fill, stroke, stroke_width, float, story, freeform, effects, extra }
    }

    /// Keep drawing id `id` on a shape read from a file (see [`Reader::glued`]).
    fn set_shape_id(&mut self, obj: &mut InlineObject, id: Option<&str>) {
        if let InlineObject::Shape { extra, .. } = obj
            && let Some(id) = id.and_then(u32_of).filter(|v| *v != 0)
        {
            extra.id = id;
            self.shape_ids = true;
        }
    }

    pub(super) fn read_textbox(&mut self, sc: &StoryCtx, content: &El, rels: &Rels) -> u32 {
        let mut inner = StoryCtx { story_depth: sc.story_depth + 1, ..Default::default() };
        let mut blocks = Blocks::new();
        // Shapes in the text aren't members of a group the box may be in.
        let group = self.group_fill.take();
        self.read_blocks(&mut inner, content, rels, &mut blocks, self.chunks.depth);
        self.group_fill = group;
        self.flush_pending(&mut inner, &mut blocks);
        self.doc.add_part(PartKind::TextBox, blocks)
    }
}

/// TagCraft: the reflection of a picture or shape with properties `props` (`a:reflection`).
fn reflection(props: &El) -> Option<word_shapes::framed::Reflection> {
    let r = props.child("a:effectLst")?.child("a:reflection")?;
    let part = |name: &str, usual: f32| r.attr(name).and_then(int).map_or(usual, |v| (v as f32 / 100_000.0).clamp(0.0, 1.0));
    Some(word_shapes::framed::Reflection {
        opacity: [part("stA", 1.0), part("endA", 0.0)],
        size: part("endPos", 1.0),
        distance: r.attr("dist").and_then(|v| measure(v, 12_700.0)).filter(|d| d.is_finite()).unwrap_or(0.0).clamp(0.0, 1000.0),
    })
}

/// An `a:srcRect` edge (ECMA-376 Part 1, `ST_Percentage`): `12.5%` and `12500` crop the same fraction.
fn crop_fraction(value: &str) -> Option<f32> {
    let value = value.trim();
    if value.len() > 40 {
        return None;
    }
    let fraction = match value.strip_suffix('%') {
        Some(percent) => craft_xml::value::to_f64(percent)? / 100.0,
        None => int(value)? as f64 / 100_000.0,
    };
    Some(fraction.clamp(0.0, 1.0) as f32)
}

/// The frame of a `w:drawing`: its `wp:inline` or `wp:anchor` element, the size in points,
/// the alternative text, and the placement with its effect extent (rotation not yet settled).
struct Frame<'a> {
    c: &'a El,
    anchored: bool,
    w: f32,
    h: f32,
    alt: String,
    float: Float,
}

fn drawing_frame(d: &El, file_orders: craft_wordmodel::para::FileOrders) -> Option<Frame<'_>> {
    let (c, anchored) = match d.child("wp:inline") {
        Some(c) => (c, false),
        None => (d.child("wp:anchor")?, true),
    };
    let ext = c.child("wp:extent");
    let dim = |n: &str| ext.and_then(|e| e.attr(n)).and_then(|v| measure(v, 12_700.0)).unwrap_or(0.0).clamp(0.0, crate::units::MAX_LEN_PT);
    let (w, h) = (dim("cx"), dim("cy"));
    let (alt, meta) = nv_alt(c.child("wp:docPr"));
    let mut float = if anchored { anchor_float(c, file_orders) } else { Float::default() };
    float.alt = meta;
    float.hidden = c.child("wp:docPr").is_some_and(|p| on_off_attr(p, "hidden"));
    if let Some(e) = c.child("wp:effectExtent") {
        for (slot, n) in float.effect.iter_mut().zip(["l", "t", "r", "b"]) {
            // Negative for a rotated object narrower than its frame; settled below.
            *slot = e.attr(n).and_then(|v| measure(v, 12_700.0)).unwrap_or(0.0).clamp(-1584.0, 1584.0);
        }
    }
    Some(Frame { c, anchored, w, h, alt, float })
}

/// TagCraft: the relationship of the SVG picture a blip has beside or in place of its own.
fn svg_of(blip: &El) -> Option<&str> {
    blip.child("a:extLst")?.children("a:ext").filter_map(|e| e.els().find(|k| k.name.ends_with(":svgBlip"))).find_map(|s| s.attr("r:embed"))
}

/// TagCraft: what stands in for a chart that has nothing to.
fn no_fallback() -> El {
    El { name: "mc:Fallback".into(), attrs: Vec::new(), kids: Vec::new() }
}

/// The `mc:Choice` holding an Office 2016 chart (`cx:chart`) in an `mc:AlternateContent`.
fn chartex_choice(ac: &El) -> Option<&El> {
    ac.children("mc:Choice").find(|c| c.child("w:drawing").and_then(|d| d.find("a:graphicData")).and_then(|g| g.attr("uri")) == Some(CHARTEX_URI))
}

/// The alternative text of a `wp:docPr`, `pic:cNvPr` or `wps:cNvPr` (ECMA-376
/// `CT_NonVisualDrawingProps`): the description (the title when there is none, as before), and
/// the title and decorative mark (the `adec:decorative` extension of [MS-ODRAWXML]).
fn nv_alt(p: Option<&El>) -> (String, AltText) {
    let Some(p) = p else { return Default::default() };
    let title = cap_alt(p.attr("title").unwrap_or(""));
    let descr = p.attr("descr").filter(|s| !s.is_empty()).map(cap_alt).unwrap_or_else(|| title.clone());
    let decorative = decorative_values(p).any(|v| !crate::units::is_off_val(v));
    (descr, AltText { text: String::new(), title, decorative })
}

/// An empty description or title and an explicit `decorative` off are not omissions.
fn has_alt_properties(p: &El) -> bool {
    p.attr("descr").is_some() || p.attr("title").is_some() || decorative_values(p).next().is_some()
}

fn decorative_values(p: &El) -> impl Iterator<Item = &str> {
    p.child("a:extLst")
        .into_iter()
        .flat_map(|l| l.children("a:ext"))
        .filter(|x| x.attr("uri").is_some_and(|u| u.eq_ignore_ascii_case(crate::xml::DECORATIVE_EXT)))
        .flat_map(|x| x.els())
        .filter(|d| d.local() == "decorative")
        .filter_map(|d| d.attr("val"))
}

fn anchor_float(c: &El, orders: craft_wordmodel::para::FileOrders) -> Float {
    // `relativeHeight`: the stacking order Word draws floating objects in (higher on top), which
    // need not be their order in the file. Kept one more (see `Float::z`): 0, the lowest a file
    // can give, isn't the 0 of an object without one, which stacks above them all.
    let z = orders.model_order(c.attr("relativeHeight").and_then(|v| v.trim().parse::<u32>().ok()));
    let mut f = Float { wrap: Wrap::Square, z, ..Float::default() };
    let behind = on_off_attr(c, "behindDoc");
    // Word wraps a position relative to the page's size (`wp14:pctPosVOffset`) in
    // `mc:AlternateContent`; its Fallback gives the same position as an offset (#743).
    let kids = c.els().flat_map(|k| match k.name.as_str() {
        "mc:AlternateContent" => k.child("mc:Fallback").map(|f| f.els().collect()).unwrap_or_default(),
        _ => vec![k],
    });
    for k in kids {
        match k.name.as_str() {
            "wp:wrapSquare" => {
                f.wrap = Wrap::Square;
                f.wrap_text = k.attr("wrapText").and_then(WrapText::from_ooxml).unwrap_or_default();
            }
            "wp:wrapTight" | "wp:wrapThrough" => {
                f.wrap = if k.name == "wp:wrapTight" { Wrap::Tight } else { Wrap::Through };
                f.wrap_text = k.attr("wrapText").and_then(WrapText::from_ooxml).unwrap_or_default();
                f.wrap_polygon = k.child("wp:wrapPolygon").and_then(wrap_polygon).map(Arc::new);
            }
            "wp:wrapTopAndBottom" => f.wrap = Wrap::TopAndBottom,
            "wp14:sizeRelH" | "wp14:sizeRelV" => {
                let horiz = k.name == "wp14:sizeRelH";
                let pct = k.child(if horiz { "wp14:pctWidth" } else { "wp14:pctHeight" }).and_then(|p| p.text().trim().parse::<u32>().ok());
                let rel = k.attr("relativeFrom").and_then(|v| SizeFrom::from_ooxml(v, horiz)).zip(pct);
                let rel = rel.map(|(from, pct)| RelSize { from, pct: pct.min(RelSize::MAX_PCT) });
                if horiz {
                    f.rel_w = rel;
                } else {
                    f.rel_h = rel;
                }
            }
            "wp:wrapNone" => f.wrap = if behind { Wrap::BehindText } else { Wrap::InFrontOfText },
            "wp:positionH" | "wp:positionV" => {
                let horiz = k.name == "wp:positionH";
                let rel = match (k.attr("relativeFrom").unwrap_or(""), horiz) {
                    ("page", _) => Anchor::Page,
                    ("margin", _) => Anchor::Margin,
                    ("leftMargin", true) => Anchor::LeftMargin,
                    ("rightMargin", true) => Anchor::RightMargin,
                    ("insideMargin", _) => Anchor::InsideMargin,
                    ("outsideMargin", _) => Anchor::OutsideMargin,
                    ("character", true) => Anchor::Character,
                    ("topMargin", false) => Anchor::TopMargin,
                    ("bottomMargin", false) => Anchor::BottomMargin,
                    ("line", false) => Anchor::Line,
                    ("paragraph", false) => Anchor::Paragraph,
                    (_, true) => Anchor::Column,
                    (_, false) => Anchor::Paragraph,
                };
                let align = k.child("wp:align").and_then(|a| FloatAlign::from_ooxml(a.text().trim()));
                let off = k.child("wp:posOffset").and_then(|o| measure(&o.text(), 12_700.0)).unwrap_or(0.0);
                if horiz {
                    f.h_rel = rel;
                    f.h_align = align;
                    f.x = off;
                } else {
                    f.v_rel = rel;
                    f.v_align = align;
                    f.y = off;
                }
            }
            _ => {}
        }
    }
    let dist = |n: &str| c.attr(n).and_then(|v| measure(v, 12_700.0)).unwrap_or(0.0).clamp(0.0, 1584.0);
    f.dist = dist("distL").max(dist("distR"));
    f.dist_top = dist("distT");
    f.dist_bottom = dist("distB");
    // Required by the schema; a file leaving it out lays out in the cell, as before.
    f.outside_cell = !on_off_attr(c, "layoutInCell") && c.attr("layoutInCell").is_some();
    // TagCraft: whether it may lie over another.
    f.page = word_shapes::apart::page(on_off_attr(c, "allowOverlap") || c.attr("allowOverlap").is_none());
    f
}

/// A `wp:wrapPolygon`: `wp:start`, then the `wp:lineTo` points (ECMA-376 Part 1, §20.4.2.16).
fn wrap_polygon(e: &El) -> Option<craft_wordmodel::wrap::WrapPolygon> {
    let pts = e
        .els()
        .filter(|k| k.name == "wp:start" || k.name == "wp:lineTo")
        .take(craft_wordmodel::wrap::MAX_WRAP_POINTS + 1)
        .filter_map(|k| Some((int(k.attr("x")?)?, int(k.attr("y")?)?)));
    let mut pts: Vec<(i64, i64)> = pts.collect();
    // The last point usually repeats the start to close the polygon.
    if pts.len() > 3 && pts.first() == pts.last() {
        pts.pop();
    }
    let edited = on_off_attr(e, "edited");
    // An unedited polygon round the whole frame says nothing the object doesn't (it's what we
    // write when there's no outline): keep deriving the outline.
    let s = i64::from(craft_wordmodel::wrap::WRAP_SPACE);
    let mut corners = pts.clone();
    corners.sort_unstable();
    if !edited && corners == [(0, 0), (0, s), (s, 0), (s, s)] {
        return None;
    }
    craft_wordmodel::wrap::WrapPolygon::new(edited, pts)
}

/// What a graphic's items cost to keep and draw: one per item, plus one per path segment.
fn graphic_work(items: &[GraphicItem]) -> usize {
    items.iter().map(|it| if let GraphicItem::Path { segs, .. } = it { segs.len() + 1 } else { 1 }).sum()
}

/// A shape's `a:effectLst` (ECMA-376 Part 1 §20.1.8.26): its outer shadow, glow and soft edges.
/// Other effects are dropped.
/// A preset text warp (`a:prstTxWarp`, ECMA-376 §20.1.9.19) and its adjust values
/// (`a:avLst/a:gd` with `fmla="val N"`). Unknown presets are dropped.
fn text_warp(e: &El) -> Option<TextWarp> {
    let mut w = TextWarp::new(e.attr("prst")?)?;
    for gd in e.child("a:avLst").into_iter().flat_map(|l| l.children("a:gd")) {
        let (Some(name), Some(f)) = (gd.attr("name"), gd.attr("fmla")) else { continue };
        if let Some(v) = f.trim().strip_prefix("val").and_then(|v| v.trim().parse::<i64>().ok()) {
            w.set_adj(name, v);
        }
    }
    Some(w)
}

/// A preset geometry's adjust value `name` (`a:avLst/a:gd` with `fmla="val N"`).
pub(super) fn preset_adj(geom: &El, name: &str) -> Option<i64> {
    let gd = geom.child("a:avLst")?.children("a:gd").find(|g| g.attr("name") == Some(name))?;
    gd.attr("fmla")?.trim().strip_prefix("val")?.trim().parse::<i64>().ok()
}

/// How outline `ln` is drawn, beside its colour and width.
fn line_extra(ln: Option<&El>, outline_fill: Option<craft_wordmodel::fill::Fill>) -> ShapeExtra {
    let mut extra = ShapeExtra {
        dash: crate::read::shape_style::line_dash(ln),
        cap: craft_wordmodel::connector::LineCap::from_ooxml(ln.and_then(|e| e.attr("cap")).unwrap_or("flat")),
        outline_fill,
        ..ShapeExtra::default()
    };
    // TagCraft: corners are round where neither the shape nor its theme says.
    if let Some(ln) = ln {
        let corner = if ln.child("a:bevel").is_some() {
            Corner::Bevel
        } else if let Some(m) = ln.child("a:miter") {
            Corner::Miter(m.attr("lim").and_then(int).map_or(8.0, |v| v.clamp(0, 100_000_000) as f32 / 100_000.0))
        } else {
            Corner::Round
        };
        corner.keep(&mut extra);
    }
    extra
}

fn effect_list(l: &El, theme: &[Rgb]) -> ShapeEffects {
    let pt = |e: &El, n: &str| e.attr(n).and_then(|v| measure(v, 12_700.0)).unwrap_or(0.0);
    let shadow = l.child("a:outerShdw").map(|e| {
        let (color, transparency) = effect_color(e, theme);
        // `dir`: 60000ths of a degree, clockwise.
        let angle = e.attr("dir").and_then(int).map(|v| (v.rem_euclid(21_600_000) as f32) / 60_000.0).unwrap_or(0.0);
        // `rotWithShape` is true unless it says otherwise (ECMA-376 §20.1.8.49).
        let rot_with_shape = e.attr("rotWithShape").is_none_or(|v| !matches!(v, "0" | "false" | "off"));
        Shadow { color: color.unwrap_or(Rgb::BLACK), transparency, blur: pt(e, "blurRad"), distance: pt(e, "dist"), angle, rot_with_shape }
    });
    let glow = l.child("a:glow").map(|e| {
        let (color, transparency) = effect_color(e, theme);
        Glow { color: color.unwrap_or(Glow::default().color), size: pt(e, "rad"), transparency }
    });
    let soft_edge = l.child("a:softEdge").map(|e| pt(e, "rad"));
    ShapeEffects { shadow, glow, soft_edge }.sanitized()
}

/// The colour inside an effect and its transparency, percent (from `a:alpha`, opaque when absent).
/// TagCraft: a theme's colour too, with what changes it.
fn effect_color(e: &El, theme: &[Rgb]) -> (Option<Rgb>, f32) {
    crate::read::drawing_color::color_alpha(e, theme, None).map_or((None, 0.0), |(rgb, clear)| (Some(rgb), clear))
}

/// A DrawingML `a:xfrm` (ECMA-376 §20.1.7.5/6) in points: offset, extent and, for a group, its
/// members' offset and extent.
struct Xfrm {
    off: (f32, f32),
    ext: (f32, f32),
    ch_off: Option<(f32, f32)>,
    ch_ext: Option<(f32, f32)>,
}

/// The rotation and flips of the `a:xfrm` in shape properties `sppr` (ECMA-376 §20.1.7.6:
/// `rot` in 60000ths of a degree, clockwise; `flipH`, `flipV`). None when missing or junk.
fn xfrm_spin(sppr: Option<&El>) -> craft_wordmodel::geom::Spin {
    let Some(x) = sppr.and_then(|s| if matches!(s.name.as_str(), "a:xfrm" | "w14:xfrm" | "wpg:xfrm") { Some(s) } else { s.child("a:xfrm") }) else {
        return craft_wordmodel::geom::Spin::default();
    };
    let rot = x.attr("rot").and_then(int).map(|v| v.rem_euclid(21_600_000) as f32 / 60_000.0).unwrap_or(0.0);
    craft_wordmodel::geom::Spin::new(rot, on_off_attr(x, "flipH"), on_off_attr(x, "flipV"))
}

/// The `a:xfrm` in shape properties `sppr` (zeros when missing).
fn group_xfrm(sppr: Option<&El>) -> Xfrm {
    // A content part (native ink) has its own `w14:xfrm`.
    let x = sppr.and_then(|s| s.child("a:xfrm").or_else(|| s.child("w14:xfrm")).or_else(|| s.child("wpg:xfrm")));
    let pair = |name: &str, a: &str, b: &str, lim: f32| {
        let e = x.and_then(|x| x.child(name))?;
        let v = |n: &str| e.attr(n).and_then(|v| measure(v, 12_700.0)).map(|v| v.clamp(-lim, lim)).unwrap_or(0.0);
        Some((v(a), v(b)))
    };
    let max = crate::units::MAX_LEN_PT;
    let pos = |p: Option<(f32, f32)>| p.map(|(a, b)| (a.max(0.0), b.max(0.0)));
    Xfrm {
        off: pair("a:off", "x", "y", max).unwrap_or((0.0, 0.0)),
        ext: pos(pair("a:ext", "cx", "cy", max)).unwrap_or((0.0, 0.0)),
        ch_off: pair("a:chOff", "x", "y", max),
        ch_ext: pos(pair("a:chExt", "cx", "cy", max)),
    }
}
