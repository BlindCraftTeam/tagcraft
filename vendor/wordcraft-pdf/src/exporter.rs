use super::export::Fit;
use super::glyphs::{baseline, cluster_ends, glyph_id, glyph_outlines, left_to_right, split_clusters_with_actual, visual_order};
use super::options::{PdfError, PdfOptions};
use super::paint::{append_path, fill, grown, norm, ok, paint_area, paint_fill, pdf_line_cap, pdf_line_join, rect_path, shape_effects, shape_path};
use super::picture::{Vector, build_vector, load_image, paint_of, vector_picture};
use super::tags::{Part, Role, TagEntry, build_tag_tree, figure_alt, graphic_alt, holds_picture, holds_text};
use super::{
    Annotation, Arc, Artifact, ArtifactType, ClKind, ContentTag, DocLayout, DocPath, Document, Draw, FaceRef, Fill, FillRule, Font, HashMap, HashSet,
    Identifier, Image, InlineObject, ItemDisplay, KrillaGlyph, LineCap, LineEnd, LineJoin, LineStyle, LinkAnnotation, ListNumbering, Node, NonZeroU16,
    Outline,
    OutlineNode, Page, PathBuilder, Placed, Point, Rect, Rgb, ShapeKind, Size, SpanTag, StoryRef, Stroke, StrokeDash, Surface, Tag, TagGroup,
    TagKind, TagTree, Target, Transform, WriteError, XyzDestination, krilla, rgb, write,
};
use wordcraft_doc::picfx::PicFx;

mod draw;
use draw::TextClip;
mod fields;
mod marks;
mod nav;
mod objects;
pub(crate) use objects::ObjectLookup;
mod text;

/// Where a link annotation's `OBJR` attaches in the structure tree.
#[derive(Clone, Copy)]
pub(crate) enum LinkTag {
    /// Inside an existing `Tag::Link` group at `(para, child)` in `Exporter::tags`, with
    /// reading-order position `at` as fallback.
    Group { para: usize, child: usize, at: (usize, usize) },
    /// Outside any paragraph (for example a header or footer artifact), as its own `Link`
    /// structure element placed at reading-order position `at`.
    Standalone((usize, usize)),
}

pub(crate) struct LinkRect {
    pub(crate) x0: f32,
    pub(crate) y0: f32,
    pub(crate) x1: f32,
    pub(crate) y1: f32,
    pub(crate) quad: Option<krilla::geom::Quadrilateral>,
    pub(crate) target: String,
    /// Adjacent horizontal text can share a rectangle. Pictures keep their own.
    pub(crate) merge_horizontal: bool,
    /// Neighbouring axis-aligned turned text with the same target can share a rectangle.
    pub(crate) merge_turned: bool,
    /// `(para_idx, child_idx)` in `Exporter::tags` for this link's `Tag::Link` group.
    pub(crate) tag: Option<(usize, usize)>,
    /// Reading-order position ([`TagEntry::at`]) where this link was drawn.
    pub(crate) at: (usize, usize),
}

pub(crate) struct Exporter<'a> {
    pub(crate) doc: &'a Document,
    pub(crate) lay: &'a DocLayout,
    pub(crate) opts: &'a PdfOptions,
    /// Layout page index to the first output sheet side and its placement transform.
    pub(crate) out_index: HashMap<usize, (usize, Fit)>,
    /// Embedded fonts by face id (`None`: krilla can't read it).
    pub(crate) fonts: HashMap<u32, (FaceRef, Option<Font>)>,
    /// TagCraft: see [`Exporter::soft_hyphen_font`].
    pub(crate) soft_hyphen_fonts: HashMap<u32, Font>,
    pub(crate) font_error: Option<PdfError>,
    /// Faces whose glyphs are drawn as outlines because krilla can't subset them.
    pub(crate) outlined: &'a HashSet<u32>,
    pub(crate) cmaps: HashMap<u32, Arc<HashMap<u32, char>>>,
    /// Embedded pictures by media key and the brightness and contrast baked into them, so one
    /// picture with the same corrections is embedded once however often it's drawn.
    pub(crate) images: HashMap<(String, i32, i32), Option<Image>>,
    /// Parsed metafiles by media key (`None`: not readable).
    pub(crate) vectors: HashMap<String, Option<Arc<Vector>>>,
    pub(crate) tags: Vec<TagEntry>,
    pub(crate) tag_index: HashMap<(StoryRef, DocPath), usize>,
    /// Object offsets of paragraphs whose floating figures are tagged, shared across pages for
    /// this export only. Repeated `object_at` calls would recount each paragraph prefix.
    pub(crate) objects: ObjectLookup<'a>,
    /// Where the item being drawn is read ([`TagEntry::at`]).
    pub(crate) at: (usize, usize),
    /// Link rectangles on the current page.
    pub(crate) links: Vec<LinkRect>,
    /// Index in `links` touched by the most recent `Draw::Glyphs` item, if any.
    pub(crate) last_link: Option<usize>,
    /// The linked pictures of the item being drawn: each `Draw::Image`'s address to its index
    /// in `links`.
    pub(crate) picture_link_at: HashMap<usize, usize>,
    /// Indices in `links` of the linked pictures drawn inside the figure being tagged.
    pub(crate) figure_links: Vec<usize>,
    /// Bookmark positions by name (the first of a name wins), gathered once: looking each internal
    /// link up by walking the whole document made a long document with a linked table of contents
    /// take seconds to export.
    /// Bookmarks by exact name, and by ASCII-lowercased name for the case-blind fallback; the
    /// first in document order wins either way.
    pub(crate) bookmarks: std::cell::OnceCell<(HashMap<String, wordcraft_doc::Pos>, HashMap<String, wordcraft_doc::Pos>)>,
    /// TagCraft: the text of the label runs still to come in the paragraph piece being drawn (a
    /// list item's number or bullet, a note's number), in the order layout draws them.
    pub(crate) label_runs: std::collections::VecDeque<String>,
    /// TagCraft: how many of each paragraph's lines have been drawn. A piece that starts before
    /// that is drawn again (a table's header row at the top of a later page): an artifact.
    pub(crate) lines_drawn: HashMap<(StoryRef, DocPath), usize>,
    /// TagCraft: the body's tables of contents, each from the paragraph its field starts in (and
    /// where in it) to its last paragraph.
    pub(crate) toc_ranges: std::cell::OnceCell<Vec<(DocPath, usize, DocPath)>>,
    /// TagCraft: the paragraph piece being drawn shows no text (see [`shows_text`]).
    pub(crate) blank_piece: bool,
    /// TagCraft: the document's form fields met so far (see [`crate::fields`]), each by the
    /// paragraph and object it is, and which of them have their `Form` tag.
    pub(crate) fields: Vec<crate::FormField>,
    pub(crate) field_index: HashMap<(StoryRef, DocPath, usize), usize>,
    pub(crate) field_tagged: HashSet<usize>,
    /// TagCraft: where the fields are in the paragraph piece being drawn.
    pub(crate) spots: Vec<fields::Spot>,
    /// TagCraft: the height of the page being drawn.
    pub(crate) page_h: f32,
    /// TagCraft: the text to tag apart in the paragraph piece being drawn (see [`marks`]), the
    /// tag of the mark drawn last (entry, child, kind), and the child of the entry that the
    /// content being drawn goes into, when it is not the entry itself.
    pub(crate) marks: Vec<marks::Mark>,
    pub(crate) mark_last: Option<(usize, usize, marks::MarkKind)>,
    pub(crate) sink: Option<usize>,
}

/// TagCraft: whether a draw of a paragraph's line shows text: a character that draws, at any
/// depth of clips and turns.
fn shows_text(d: &Draw) -> bool {
    match d {
        Draw::Glyphs { text, .. } => text.chars().any(wordcraft_layout::para::draws_something),
        Draw::Clip { items, .. } | Draw::Rotated { items, .. } | Draw::Turned { items, .. } => items.iter().any(shows_text),
        _ => false,
    }
}

/// TagCraft: whether a language a run is set in names one: Word writes `x-none` for "no
/// language", which a screen reader has no voice for.
pub fn names_a_language(lang: &str) -> bool {
    let first = lang.split('-').next().unwrap_or("");
    lang.is_ascii() && matches!(first.len(), 2 | 3) && first.chars().all(|c| c.is_ascii_alphabetic()) && !first.eq_ignore_ascii_case("zxx") && !first.eq_ignore_ascii_case("und")
}

/// TagCraft: what a bullet drawn with a symbol font's private character reads as.
pub(crate) fn bullet_text(label: &str) -> Option<&'static str> {
    let private = |c: char| ('\u{E000}'..='\u{F8FF}').contains(&c);
    let first = label.chars().find(|c| private(*c))?;
    Some(match first {
        '\u{F0A7}' | '\u{F06E}' | '\u{F071}' => "\u{25AA}",
        '\u{F0D8}' => "\u{27A2}",
        '\u{F0FC}' => "\u{2713}",
        '\u{F076}' => "\u{2756}",
        _ => "\u{2022}",
    })
}

impl Exporter<'_> {
    fn font(&mut self, face: &FaceRef) -> Option<Font> {
        if self.outlined.contains(&face.id()) {
            return None;
        }
        let font_error = &mut self.font_error;
        self.fonts
            .entry(face.id())
            .or_insert_with(|| {
                let variations = face.is_variable().then_some(face.coords.as_slice());
                let font = match write::font(face.data(), face.index(), variations) {
                    Ok(font) => Some(font),
                    // Keep WordCraft's existing policy: unreadable faces are skipped.
                    Err(WriteError::InvalidFont) => None,
                    Err(error) => {
                        // Allocation, validation or backend failures must fail the export,
                        // rather than return a PDF with missing text.
                        font_error.get_or_insert_with(|| error.into());
                        None
                    }
                };
                (*face, font)
            })
            .1
            .clone()
    }

    /// TagCraft: `face` as a font apart from [`Self::font`]'s, for the soft hyphens drawn with its
    /// hyphen. What tells the two apart is a value for an axis no font has.
    fn soft_hyphen_font(&mut self, face: &FaceRef) -> Option<Font> {
        let plain = self.font(face)?;
        self.soft_hyphen_fonts
            .entry(face.id())
            .or_insert_with(|| {
                let mut coords = if face.is_variable() { face.coords.clone() } else { Vec::new() };
                coords.push((*b"SHYP", 1.0));
                write::font(face.data(), face.index(), Some(&coords)).unwrap_or(plain)
            })
            .clone()
            .into()
    }

    fn cmap(&mut self, face: &FaceRef) -> Arc<HashMap<u32, char>> {
        self.cmaps
            .entry(face.id())
            .or_insert_with(|| {
                let mut m = HashMap::new();
                for (c, g) in face.chars() {
                    m.entry(g).or_insert(c);
                }
                Arc::new(m)
            })
            .clone()
    }

    /// The metafile picture for a media key, parsed once. None when the bytes are not a metafile
    /// (the raster path takes them) or do not parse (the raster path then draws the grey box).
    fn vector(&mut self, key: &str) -> Option<Arc<Vector>> {
        let doc = self.doc;
        let bytes = doc.media.get(key)?;
        if !craft_metafile::is_metafile(bytes) && !craft_metafile::pict::is_pict(bytes) {
            return None;
        }
        if let Some(v) = self.vectors.get(key) {
            return v.clone();
        }
        let v = build_vector(bytes).map(Arc::new);
        if v.is_none() {
            // The key comes from the document: quoted and escaped, it stays one log record.
            log::warn!("PDF: metafile {key:?} could not be read");
        }
        self.vectors.insert(key.to_string(), v.clone());
        v
    }

    fn image(&mut self, key: &str, fx: PicFx) -> Option<Image> {
        // Corrected pixels are embedded apart from the picture's own (#1711, #1766).
        let fx = fx.clamped();
        let cache_key = (key.to_string(), fx.bright, fx.contrast);
        if let Some(i) = self.images.get(&cache_key) {
            return i.clone();
        }
        let img = self.doc.media.get(key).and_then(|d| load_image(d, fx));
        if img.is_none() {
            log::warn!("PDF: picture {key:?} could not be decoded");
        }
        self.images.insert(cache_key, img.clone());
        img
    }

    /// Run `f` inside a marked-content section for `role`.
    fn tagged(&mut self, s: &mut Surface, role: Role, alt: Option<&str>, f: impl FnOnce(&mut Self, &mut Surface)) {
        if !self.opts.tagged {
            f(self, s);
            return;
        }
        match role {
            Role::Artifact(kind) => {
                s.start_tagged(ContentTag::Artifact(Artifact::new(kind, None)));
                f(self, s);
                s.end_tagged();
            }
            Role::Para(i) => {
                let id = s.start_tagged(ContentTag::Span(SpanTag::empty()));
                f(self, s);
                s.end_tagged();
                self.para_leaf(i, id);
            }
            Role::Figure(source) => {
                self.figure_links.clear();
                let id: Identifier = s.start_tagged(ContentTag::Other);
                f(self, s);
                s.end_tagged();
                // TagCraft: a picture with no description gets none, so the checker asks for one.
                let alt = alt.map(str::to_string).filter(|a| !a.trim().is_empty());
                let mut g = TagGroup::with_children(Tag::Figure(alt), vec![Node::Leaf(id)]);
                // A linked picture's Figure goes inside its Link, which `attach_link_annotation`
                // then gives the annotation's OBJR, as linked text's spans are.
                if let [li] = self.figure_links[..]
                    && let Some(link) = self.links.get_mut(li)
                {
                    link.tag = Some((self.tags.len(), 0));
                    g = TagGroup::with_children(Tag::Link, vec![Node::Group(g)]);
                }
                self.figure_links.clear();
                // A figure in a text box belongs to its section even outside a table.
                let source = source.filter(|(st, p)| matches!(st, StoryRef::Part(_)) || p.0.len() >= 4).map(|(st, p)| (st, p.clone()));
                let (part, label, lang) = (Part::Plain, Vec::new(), None);
                self.tags.push(TagEntry { kind: Tag::Div.into(), children: vec![Node::Group(g)], source, at: self.at, part, label, lang });
            }
        }
    }

    /// A rotated inline picture or group: turned as a whole, with each picture in it tagged on its
    /// own, so a decorative picture is an artifact while the others stay figures with their alt
    /// text. A described shape's figure keeps its description; anything else is an artifact.
    fn rotated_pictures(&mut self, s: &mut Surface, d: &Draw, source: Option<(StoryRef, &DocPath)>) {
        match d {
            Draw::Rotated { cx, cy, spin, items } => {
                if !ok(*cx) || !ok(*cy) {
                    return;
                }
                let [a, b, c, d, e, f] = spin.matrix(*cx, *cy);
                s.push_transform(&Transform::from_row(a, b, c, d, e, f));
                for it in items {
                    self.rotated_pictures(s, it, source);
                }
                s.pop();
            }
            // A turned picture cut at its line's top and bottom.
            Draw::Clip { rect, items } => {
                let Some(clip) = rect_path(rect) else { return };
                s.push_clip_path(&clip, &FillRule::NonZero);
                for it in items {
                    self.rotated_pictures(s, it, source);
                }
                s.pop();
            }
            Draw::Image { decorative: true, .. } => self.tagged(s, Role::Artifact(ArtifactType::Other), None, |me, s| me.draw(s, d)),
            Draw::Image { alt, .. } => self.tagged(s, Role::Figure(source), Some(alt), |me, s| me.draw(s, d)),
            Draw::Figure { alt, draws, .. } => self.tagged(s, Role::Figure(source), Some(alt), |me, s| {
                for d in draws {
                    me.draw(s, d);
                }
            }),
            _ => self.tagged(s, Role::Artifact(ArtifactType::Other), None, |me, s| me.draw(s, d)),
        }
    }

    /// TagCraft: content `id` of paragraph entry `idx`: in the tag being filled (see [`marks`])
    /// when there is one, else the paragraph's own.
    pub(crate) fn para_leaf(&mut self, idx: usize, id: Identifier) {
        let Some(e) = self.tags.get_mut(idx) else { return };
        match self.sink.and_then(|c| e.children.get_mut(c)) {
            Some(Node::Group(g)) => g.push(Node::Leaf(id)),
            _ => e.children.push(Node::Leaf(id)),
        }
    }

    /// Attach a paragraph's marked-content `id` to its `Tag::Link` group when `draw` recorded a
    /// link rectangle, or directly to the paragraph entry otherwise.
    fn attach_para_link(&mut self, idx: usize, id: Identifier) {
        if let Some(li) = self.last_link.take()
            && let Some(link) = self.links.get_mut(li)
        {
            if let Some((p_idx, c_idx)) = link.tag
                && let Some(Node::Group(g)) = self.tags.get_mut(p_idx).and_then(|e| e.children.get_mut(c_idx))
            {
                g.push(Node::Leaf(id));
                return;
            }
            if let Some(e) = self.tags.get_mut(idx) {
                let c_idx = e.children.len();
                e.children.push(Node::Group(TagGroup::with_children(Tag::Link, vec![Node::Leaf(id)])));
                link.tag = Some((idx, c_idx));
                return;
            }
        }
        if let Some(e) = self.tags.get_mut(idx) {
            e.children.push(Node::Leaf(id));
        }
    }

    /// Attach a link annotation's `OBJR` identifier to its `Tag::Link` group, or add a standalone
    /// `Div -> Link` entry holding just the `OBJR` when the link has no paragraph group (such as
    /// a link drawn inside a header or footer artifact).
    pub(crate) fn attach_link_annotation(&mut self, tag: LinkTag, annot_id: Identifier) {
        if let LinkTag::Group { para, child, .. } = tag
            && let Some(Node::Group(g)) = self.tags.get_mut(para).and_then(|e| e.children.get_mut(child))
        {
            g.children.insert(0, Node::Leaf(annot_id));
            return;
        }
        let at = match tag {
            LinkTag::Group { at, .. } | LinkTag::Standalone(at) => at,
        };
        let g = TagGroup::with_children(Tag::Link, vec![Node::Leaf(annot_id)]);
        let (part, label, lang) = (Part::Float, Vec::new(), None);
        self.tags.push(TagEntry { kind: Tag::Div.into(), children: vec![Node::Group(g)], source: None, at, part, label, lang });
    }

    /// One draw of a paragraph's line, tagged for what it is: text as the paragraph's content
    /// (structure entry `idx`), pictures and figures on their own, anything else an artifact.
    fn line_item(&mut self, s: &mut Surface, d: &Draw, idx: usize, story: StoryRef, path: &DocPath, clip: Option<&TextClip<'_>>) {
        // TagCraft: what a form field shows is the field's, not the paragraph's text.
        if !self.spots.is_empty() && self.field_item(s, d, idx) {
            return;
        }
        match d {
            // TagCraft: a tab's leader (the dots before a page number) has no text of its own and
            // is not read.
            Draw::Glyphs { text, link: None, .. } if text.is_empty() || self.blank_piece => {
                self.tagged(s, Role::Artifact(ArtifactType::Layout), None, |me, s| me.draw(s, d));
            }
            Draw::Glyphs { .. } => self.draw_line_glyphs(s, d, idx, None),
            // TagCraft: a picture for a bullet is the item's label.
            Draw::Image { decorative: true, alt, .. } if self.opts.tagged && self.label_runs.front() == Some(alt) => {
                self.label_runs.pop_front();
                let id = s.start_tagged(ContentTag::Span(SpanTag::empty().with_actual_text(Some(alt))));
                self.draw(s, d);
                s.end_tagged();
                if let Some(e) = self.tags.get_mut(idx) {
                    e.label.push(Node::Leaf(id));
                }
            }
            // A picture marked decorative: an artifact screen readers skip.
            Draw::Image { decorative: true, .. } => self.tagged(s, Role::Artifact(ArtifactType::Other), None, |me, s| me.draw(s, d)),
            Draw::Image { alt, .. } => self.tagged(s, Role::Figure(Some((story, path))), Some(alt), |me, s| me.draw(s, d)),
            // A rotated inline picture, or a rotated group holding pictures: turned as a
            // whole, each picture tagged on its own (see `rotated_pictures`).
            Draw::Rotated { items, .. } if items.iter().any(holds_picture) => self.rotated_pictures(s, d, Some((story, path))),
            Draw::Turned { .. } | Draw::Rotated { .. } if self.opts.links && draw::has_turned_link(d) => self.draw_linked_turn(s, d, idx, clip),
            Draw::Turned { .. } => self.tagged(s, Role::Para(idx), None, |me, s| me.draw(s, d)),
            // A clip (a turned picture cut at its line, an exact-height cell's lines, a canvas's
            // members): each draw in it tagged as it would be outside it.
            Draw::Clip { rect, items } => {
                let Some(path_clip) = rect_path(rect) else { return };
                s.push_clip_path(&path_clip, &FillRule::NonZero);
                let clip = TextClip::new(rect, kurbo::Affine::IDENTITY, clip);
                for it in items {
                    self.line_item(s, it, idx, story, path, Some(&clip));
                }
                s.pop();
            }
            // A turned text box's line: still the paragraph's text. A rotated shape
            // without text falls to the artifacts below.
            Draw::Rotated { items, .. } if items.iter().any(holds_text) => self.tagged(s, Role::Para(idx), None, |me, s| me.draw(s, d)),
            // An inline chart, diagram or described shape: its text is part of the figure, not the paragraph.
            Draw::Figure { alt, kind, draws: inner } => self.tagged(s, Role::Figure(Some((story, path))), Some(figure_alt(alt, *kind)), |me, s| {
                for d in inner {
                    me.draw(s, d);
                }
            }),
            _ => self.tagged(s, Role::Artifact(ArtifactType::Other), None, |me, s| me.draw(s, d)),
        }
    }

    /// Draws the content of a single page (background, watermark, headers, footers, body items, and comments) onto the surface.
    pub(crate) fn page(&mut self, s: &mut Surface, page: &Page, w: f32, h: f32) {
        self.at = (self.at.0.saturating_add(1), 0);
        self.page_h = h;
        // TagCraft: a paragraph that goes on over the page keeps its one entry (upstream gave the
        // continuation its own, so the paragraph was read as two); headers' and footers' links are
        // read after it.
        if let Some(c) = self.doc.settings.page_color
            && let Some(p) = rect_path(&Rect::new(0.0, 0.0, w, h))
        {
            self.tagged(s, Role::Artifact(ArtifactType::Other), None, |_, s| {
                s.set_stroke(None);
                s.set_fill(Some(fill(c, 1.0)));
                s.draw_path(&p);
                s.set_fill(None);
            });
        }
        // TagCraft: a page filled with a gradient.
        if let Some(Ok(fade)) = self.doc.passthrough.get(word_shapes::fades::PAGE_FADE).map(|json| serde_json::from_slice(json))
            && let Some(p) = rect_path(&Rect::new(0.0, 0.0, w, h))
            && let Some(paint) = wordcraft_layout::display::paint_for(&fade, wordcraft_geom::Rect { x: 0.0, y: 0.0, w, h }, &Default::default, Default::default())
        {
            self.tagged(s, Role::Artifact(ArtifactType::Other), None, |_, s| {
                s.set_stroke(None);
                paint_area(s, &p, &paint, FillRule::NonZero);
                s.set_fill(None);
            });
        }
        if let Some(pic) = self.doc.settings.page_picture.clone() {
            self.tagged(s, Role::Artifact(ArtifactType::Other), None, |me, s| me.page_picture(s, &pic, w, h));
        }
        if let Some(wm) = self.doc.settings.watermark.clone()
            && !wm.text.trim().is_empty()
        {
            let area = page.body;
            self.tagged(s, Role::Artifact(ArtifactType::Watermark), None, |me, s| me.watermark(s, &wm, w, h, area));
        }
        let dopts = self.opts.display_options();
        // What the items share (the authors' colours, the clipped cells) is worked out once per page.
        let shown = ItemDisplay::new(self.doc, page);
        let page_bounds = kurbo::Rect::new(0.0, 0.0, f64::from(page.w), f64::from(page.h));
        // TagCraft: some files want the text painted first, under its header and footer.
        let text_first = self.doc.passthrough.contains_key("tagcraft:printBodyTextBeforeHeader");
        if !text_first {
            self.header_and_footer(s, page, &shown, &dopts);
        }
        for (i, it) in page.items.iter().enumerate() {
            self.at.1 = page.reading.get(i).copied().unwrap_or(i).saturating_add(1).min(usize::MAX - 1);
            let draws = shown.draws(it, &dopts);
            self.picture_links(&draws, page_bounds);
            match it {
                // Note continuation notices share the decoration story but carry a block path.
                Placed::Lines { story, path, para, l0, l1, x, y, turn } if *story != wordcraft_layout::DECOR_STORY || !path.0.is_empty() => {
                    // TagCraft: lines drawn before are drawn again (a table's header row on a later
                    // page): an artifact. So are the spaces of a piece that shows no text at all (a
                    // blank line, a blank to fill in made of spaces or tabs); its pictures stay figures.
                    // The lines and notices round notes are stories of one name: each is its own.
                    if *story == wordcraft_layout::DECOR_STORY {
                        let key = (*story, path.clone());
                        self.lines_drawn.remove(&key);
                        self.tag_index.remove(&key);
                    }
                    let drawn = self.lines_drawn.entry((*story, path.clone())).or_insert(0);
                    let again = *l0 < *drawn;
                    *drawn = (*drawn).max(*l1);
                    let idx = self.entry(*story, path, para, *l0..*l1);
                    if again {
                        self.tagged(s, Role::Artifact(ArtifactType::Other), None, |me, s| {
                            for d in &draws {
                                me.draw(s, d);
                            }
                        });
                        continue;
                    }
                    self.blank_piece = !draws.iter().any(shows_text);
                    self.find_spots((*story, path), para, *l0..*l1, (*x, *y), *turn);
                    self.find_marks(idx, (*story, path), para, *l0..*l1, (*x, *y), *turn);
                    self.expect_label(idx, *story, para, *l0..*l1);
                    for i in visual_text_order(&draws) {
                        if let Some(d) = draws.get(i) {
                            self.line_item(s, d, idx, *story, path, None);
                        }
                    }
                    self.end_spots(idx);
                    self.marks.clear();
                    self.label_runs.clear();
                    self.blank_piece = false;
                }
                Placed::Image { story, path, off, member, .. } => {
                    let obj = self.objects.get(*story, path, *off);
                    // TagCraft: a floating control of a form.
                    if let (true, None, Some(c)) = (self.opts.tagged && self.opts.form_fields, member, obj.and_then(super::fields::control_of))
                        && let [Draw::Image { rect, .. }] = &draws[..]
                    {
                        let rect = [rect.x, rect.y, rect.x + rect.w, rect.y + rect.h];
                        self.floating_control(s, &c, rect, Some((*story, path.clone())), &draws);
                        continue;
                    }
                    // A cell's background picture (no object of its own) is decoration too.
                    let role = if obj.is_some_and(InlineObject::is_decorative) || *off == usize::MAX || member.as_ref().is_some_and(|m| m.decorative) {
                        Role::Artifact(ArtifactType::Other)
                    } else {
                        Role::Figure(Some((*story, path)))
                    };
                    let alt = match (obj, member) {
                        (_, Some(m)) => m.alt.clone(),
                        (Some(InlineObject::Image { alt, .. }), None) => alt.clone(),
                        _ => String::new(),
                    };
                    self.tagged(s, role, Some(&alt), |me, s| {
                        for d in &draws {
                            me.draw(s, d);
                        }
                    });
                }
                // A floating shape with a description: a figure (see `shape_figure_alt`).
                Placed::Shape { alt, .. } if !alt.is_empty() => self.tagged(s, Role::Figure(None), Some(alt), |me, s| {
                    for d in &draws {
                        me.draw(s, d);
                    }
                }),
                Placed::Graphic { story, path, off, graphic, .. } => {
                    let alt = match self.objects.get(*story, path, *off) {
                        Some(InlineObject::Graphic { alt, .. }) => graphic_alt(alt, graphic.kind).to_string(),
                        Some(o) => graphic_alt(crate::tags::member_alt(o, graphic).unwrap_or_default(), graphic.kind).to_string(),
                        _ => graphic.kind.noun().to_string(),
                    };
                    self.tagged(s, Role::Figure(Some((*story, path))), Some(&alt), |me, s| {
                        for d in &draws {
                            me.draw(s, d);
                        }
                    });
                }
                _ => self.tagged(s, Role::Artifact(ArtifactType::Other), None, |me, s| {
                    for d in &draws {
                        me.draw(s, d);
                    }
                }),
            }
        }
        if text_first {
            self.header_and_footer(s, page, &shown, &dopts);
        }
    }

    /// TagCraft: draw a page's header and footer: artifacts.
    fn header_and_footer(&mut self, s: &mut Surface, page: &Page, shown: &ItemDisplay, dopts: &wordcraft_layout::display::DisplayOptions) {
        let page_bounds = kurbo::Rect::new(0.0, 0.0, f64::from(page.w), f64::from(page.h));
        self.at.1 = 0;
        for it in &page.header {
            let draws = shown.draws(it, dopts);
            self.picture_links(&draws, page_bounds);
            self.tagged(s, Role::Artifact(ArtifactType::Other), None, |me, s| {
                for d in &draws {
                    me.draw(s, d);
                }
            });
        }
        self.at.1 = usize::MAX;
        for it in &page.footer {
            let draws = shown.draws(it, dopts);
            self.picture_links(&draws, page_bounds);
            self.tagged(s, Role::Artifact(ArtifactType::Other), None, |me, s| {
                for d in &draws {
                    me.draw(s, d);
                }
            });
        }
    }

    /// A heading's text for bookmarks and tags: what the pages show. That leaves out what its
    /// layout `pl` left out (hidden text, resolved as laid out, so table formatting counts too) and,
    /// without markup, tracked deletions.
    fn title_text(&self, p: &wordcraft_doc::Paragraph, pl: &wordcraft_layout::para::ParaLayout) -> String {
        let mut dropped = pl.left_out.clone();
        if !self.opts.include_markup {
            dropped.extend(p.deleted_ranges());
        }
        p.text_without(&dropped)
    }

    /// The structure entry for a paragraph on this page. A heading starts at its first visible line.
    fn entry(&mut self, story: StoryRef, path: &DocPath, pl: &wordcraft_layout::para::ParaLayout, lines: std::ops::Range<usize>) -> usize {
        let key = (story, path.clone());
        let existing = self.tag_index.get(&key).copied();
        let heading: Option<TagKind> = match self.doc.para(story, path).map(|p| self.doc.styles.resolve_para(&p.props).outline_level) {
            Some(Some(l)) if l < 6 && lines.contains(&nav::first_heading_line(pl)) => {
                let title = self.doc.para(story, path).map(|p| self.title_text(p, pl).trim().chars().take(200).collect::<String>());
                Some(Tag::Hn(NonZeroU16::new(u16::from(l) + 1).unwrap_or(NonZeroU16::MIN), title).into())
            }
            _ => None,
        };
        if let Some(i) = existing {
            // A break-only piece in an earlier column can already have opened an entry: empty, or
            // holding only the list number the layout still draws before a column break.
            if let Some(kind) = heading
                && !matches!(self.tags[i].kind, TagKind::Hn(..))
            {
                self.tags[i].kind = kind;
                // TagCraft: a heading, not a list item: its number, drawn before, is part of it.
                self.tags[i].part = self.note_part(story).unwrap_or(Part::Plain);
                if self.tags[i].part == Part::Plain {
                    let number = std::mem::take(&mut self.tags[i].label);
                    self.tags[i].children.splice(0..0, number);
                }
                if self.tags[i].children.is_empty() {
                    self.tags[i].at = self.at;
                }
            }
            return i;
        }
        let part = if heading.is_some() { self.note_part(story).unwrap_or(Part::Plain) } else { self.part(story, path, pl) };
        let lang = self.para_lang(story, path);
        self.tags.push(TagEntry {
            kind: heading.unwrap_or_else(|| Tag::P.into()),
            children: Vec::new(),
            source: Some(key.clone()),
            at: self.at,
            part,
            label: Vec::new(),
            lang,
        });
        let i = self.tags.len() - 1;
        self.tag_index.insert(key, i);
        i
    }

    /// TagCraft: the note a story is, if it is a footnote's or an endnote's.
    fn note_part(&self, story: StoryRef) -> Option<Part> {
        let StoryRef::Part(id) = story else { return None };
        let kind = self.doc.parts.get(&id)?.kind;
        matches!(kind, wordcraft_doc::PartKind::Footnote | wordcraft_doc::PartKind::Endnote).then_some(Part::Note(id))
    }

    /// TagCraft: what a paragraph that is not a heading is: a note's one with its number, a contents entry,
    /// a list item (it has a number or bullet), or a paragraph on its own.
    fn part(&self, story: StoryRef, path: &DocPath, pl: &wordcraft_layout::para::ParaLayout) -> Part {
        if let Some(Part::Note(id)) = self.note_part(story)
            && pl.notes.iter().any(|(_, to)| *to == id)
        {
            return Part::Note(id);
        }
        let Some(p) = self.doc.para(story, path) else { return Part::Plain };
        if story == StoryRef::Body && self.in_toc(p, path) {
            return Part::Toc;
        }
        let Some(n) = p.props.numbering.or_else(|| self.doc.styles.resolve_para(&p.props).numbering).filter(|n| n.num != 0) else {
            return Part::Plain;
        };
        let level = n.level.min(8);
        let (Some(label), Some(def)) = (&pl.label, self.doc.numbering.level(n.num, level)) else { return Part::Plain };
        use wordcraft_doc::section::NumFormat;
        let numbering = match def.format {
            NumFormat::None => return Part::Plain,
            NumFormat::Bullet => match bullet_text(&label.text).unwrap_or(label.text.trim()) {
                "o" | "\u{25CB}" | "\u{25E6}" => ListNumbering::Circle,
                "\u{25AA}" | "\u{25A0}" | "\u{25AB}" | "\u{25A1}" => ListNumbering::Square,
                _ => ListNumbering::Disc,
            },
            NumFormat::UpperRoman => ListNumbering::UpperRoman,
            NumFormat::LowerRoman => ListNumbering::LowerRoman,
            NumFormat::UpperLetter => ListNumbering::UpperAlpha,
            NumFormat::LowerLetter => ListNumbering::LowerAlpha,
            _ => ListNumbering::Decimal,
        };
        Part::ListItem { num: n.num, level, numbering }
    }

    /// TagCraft: whether a body paragraph is an entry of a table of contents: by its style (TOC 1
    /// to TOC 9), or by standing inside a TOC field.
    fn in_toc(&self, p: &wordcraft_doc::Paragraph, path: &DocPath) -> bool {
        let level = |s: &str| s.strip_prefix("TOC").is_some_and(|n| matches!(n, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9"));
        if p.props.style.as_deref().is_some_and(level) {
            return true;
        }
        let ranges = self.toc_ranges.get_or_init(|| {
            self.doc
                .field_ranges(StoryRef::Body)
                .into_iter()
                .filter(|f| f.instr.split_whitespace().next().is_some_and(|k| k.eq_ignore_ascii_case("TOC")))
                .map(|f| (f.start.path, f.start.off, f.end.path))
                .collect()
        });
        // The paragraph the field starts in is an entry only when the field starts it: text
        // before the field ("Contents") is the table's heading.
        ranges.iter().any(|(first, off, last)| (first < path || (first == path && *off == 0)) && path <= last)
    }

    /// TagCraft: a paragraph's language, when every run of its text names the same one and it is
    /// not the document's.
    fn para_lang(&self, story: StoryRef, path: &DocPath) -> Option<String> {
        let p = self.doc.para(story, path)?;
        let own = self.doc.styles.default_chr.lang.as_deref().unwrap_or("");
        let mut found: Option<&str> = None;
        for r in p.runs.iter().filter(|r| r.len > 0) {
            let lang = r.props.lang.as_deref().filter(|l| names_a_language(l))?;
            if found.is_some_and(|f| !f.eq_ignore_ascii_case(lang)) {
                return None;
            }
            found = Some(lang);
        }
        found.filter(|l| !l.eq_ignore_ascii_case(own)).map(str::to_string)
    }

    /// TagCraft: notes which label runs the piece about to be drawn starts with: a list item's
    /// number or bullet on its label line, a note's own number in the note.
    fn expect_label(&mut self, idx: usize, story: StoryRef, pl: &wordcraft_layout::para::ParaLayout, lines: std::ops::Range<usize>) {
        self.label_runs.clear();
        match self.tags.get(idx).map(|e| e.part) {
            Some(Part::ListItem { .. }) if lines.contains(&pl.label_line()) => {
                self.label_runs.extend(pl.label.iter().flat_map(|l| l.runs.iter().map(|r| r.text.clone())));
            }
            Some(Part::Note(id)) if story == StoryRef::Part(id) => {
                // The note's number is a note reference to the note itself.
                let own = pl.notes.iter().find(|(_, to)| *to == id).map(|(cluster, _)| *cluster);
                let on_these_lines = |c: usize| pl.lines.get(lines.clone()).is_some_and(|ls| ls.iter().any(|l| (l.c0..l.c1).contains(&c)));
                if let Some(c) = own.filter(|c| on_these_lines(*c))
                    && let Ok(i) = pl.shown.binary_search_by_key(&c, |(cluster, _, _)| *cluster)
                    && let Some((_, text, _)) = pl.shown.get(i)
                {
                    self.label_runs.push_back(text.clone());
                }
            }
            _ => {}
        }
    }

    pub(crate) fn tag_tree(&mut self) -> TagTree {
        // In reading order: a floating object drawn over the text after it is read after its
        // anchor (#5534). The sort is stable, so what is read at one place keeps its order.
        let mut tags = std::mem::take(&mut self.tags);
        tags.sort_by_key(|e| e.at);
        self.tag_index.clear();
        self.lines_drawn.clear();
        build_tag_tree(self.doc, tags)
    }

    /// The watermark text stretched over its box (Word's `v:textpath fitshape`): its advance across
    /// the box's width, its em down the box's height with the em's foot (the font's descent below
    /// the baseline) on the box's bottom; the box centred on the margins (`area`, else the page)
    /// and, when diagonal, turned 45° counterclockwise.
    fn watermark(&mut self, s: &mut Surface, wm: &wordcraft_doc::Watermark, w: f32, h: f32, area: Rect) {
        let Some((face, text, shaped)) = wordcraft_layout::watermark_run(wm, super::WATERMARK_MAX_CHARS) else { return };
        let upem = face.upem.max(1.0) as f32;
        let raw_w: f32 = shaped.iter().map(|g| g.x_advance as f32).sum::<f32>() / upem;
        if raw_w <= 0.0 || !raw_w.is_finite() {
            return;
        }
        let [bw, bh] = wm.frame(w, h);
        let size = bh.min(2000.0);
        let stretch = bw / (raw_w * size);
        let descent = (wordcraft_fonts::word::line_metrics(&face).1 / face.upem.max(1.0)) as f32;
        let angle = if wm.diagonal { -std::f32::consts::FRAC_PI_4 } else { 0.0 };
        let (c, sn) = (angle.cos(), angle.sin());
        let (dx, dy) = (-bw / 2.0, bh / 2.0 - descent.clamp(0.0, 1.0) * bh);
        let (cx, cy) = if area.w > 0.0 && area.h > 0.0 { (area.x + area.w / 2.0, area.y + area.h / 2.0) } else { (w / 2.0, h.min(2000.0) / 2.0) };
        let font = self.font(&face);
        if font.is_none() && !self.outlined.contains(&face.id()) {
            return;
        }
        let ends = cluster_ends(&shaped.iter().map(|g| g.cluster).collect::<Vec<_>>(), text.len());
        let glyphs: Vec<KrillaGlyph> = shaped
            .iter()
            .enumerate()
            .map(|(i, g)| {
                let end = ends.get(i).copied().unwrap_or(text.len());
                let start = g.cluster.min(end);
                KrillaGlyph::new(
                    glyph_id(g.gid),
                    g.x_advance as f32 / upem,
                    g.x_offset as f32 / upem,
                    g.y_offset as f32 / upem,
                    0.0,
                    start..end,
                    None,
                )
            })
            .collect();
        s.push_transform(&Transform::from_row(c * stretch, sn * stretch, -sn, c, c * dx - sn * dy + cx, sn * dx + c * dy + cy));
        s.set_stroke(None);
        s.set_fill(Some(fill(wm.color, if wm.semitransparent { 0.5 } else { 1.0 })));
        match font {
            Some(font) => {
                s.draw_glyphs(Point::from_xy(0.0, 0.0), &glyphs, font, &text, size, false);
            }
            None => {
                let k = size / upem;
                let mut x = 0.0;
                let mut pen = Vec::with_capacity(shaped.len());
                for g in &shaped {
                    pen.push((g.gid, x + g.x_offset as f32 * k, -(g.y_offset as f32) * k));
                    x += g.x_advance as f32 * k;
                }
                if let Some(path) = glyph_outlines(&face, size, &pen) {
                    s.draw_path(&path);
                }
            }
        }
        s.set_fill(None);
        s.pop();
    }
}

/// The order to write a paragraph's draws in: as given, except that the glyph runs of a line holding
/// right-to-left text go left to right as they appear. Layout gives a line's runs in reading order,
/// but PDF viewers read the runs as written and take them to be in visual order, as each run's own
/// glyphs are (`visual_order`): a right-to-left word in another face than the Latin around it came
/// out in the wrong place. A line's runs are the glyph draws one after another whose baselines are
/// within half a size of each other (a raised or lowered run stays on its line).
fn visual_text_order(draws: &[Draw]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..draws.len()).collect();
    let runs: Vec<(usize, f32, f32, f32, bool)> = draws
        .iter()
        .enumerate()
        .filter_map(|(i, d)| match d {
            Draw::Glyphs { glyphs, size, text, .. } => {
                let y = baseline(glyphs)?;
                let left = glyphs.iter().map(|g| g.1).fold(f32::INFINITY, f32::min);
                Some((i, y, *size, left, text.chars().any(wordcraft_fonts::is_rtl)))
            }
            _ => None,
        })
        .collect();
    let mut start = 0;
    while start < runs.len() {
        let mut end = start + 1;
        while let (Some(a), Some(b)) = (runs.get(end - 1), runs.get(end))
            && (a.1 - b.1).abs() < a.2.max(b.2) / 2.0
        {
            end += 1;
        }
        if let Some(line) = runs.get(start..end)
            && line.iter().any(|r| r.4)
        {
            let mut sorted = line.to_vec();
            sorted.sort_by(|a, b| a.3.total_cmp(&b.3));
            for (slot, run) in line.iter().zip(&sorted) {
                if let Some(o) = order.get_mut(slot.0) {
                    *o = run.0;
                }
            }
        }
        start = end;
    }
    order
}
