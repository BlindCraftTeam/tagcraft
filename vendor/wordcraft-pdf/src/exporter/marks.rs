//! TagCraft: text of a paragraph that is tagged apart from the text around it: words in another
//! language than the paragraph's (a `Span` with that language), a note's number where the text
//! refers to the note (a `Reference`), an equation (a `Formula`, with the equation as text), and a
//! word whose first letters are dropped (a `Span` that says the word, which is in two places on the
//! page). For the piece of a paragraph being drawn, [`Exporter::find_marks`] works out where such text is on its lines; a run of glyphs then goes
//! through [`Exporter::mark_glyphs`], which puts the glyphs of each mark in the mark's tag.

use super::{ClKind, ContentTag, DocPath, Draw, Exporter, Node, SpanTag, StoryRef, Surface, Tag, TagGroup, TagKind};
use wordcraft_doc::para::InlineObject;
use wordcraft_doc::props::TextDirection;
use wordcraft_layout::para::{Cluster, ParaLayout};

/// What a mark's text is.
#[derive(Clone, PartialEq)]
pub(crate) enum MarkKind {
    /// Text in this language.
    Lang(String),
    /// A reference to this note.
    Note(u32),
    /// The equation that is this object of the paragraph, and what it says.
    Formula(usize, String),
    /// This word, its first letters large and lower than the rest of it.
    Word(String),
}

/// Marked text on one line of the paragraph piece being drawn.
pub(crate) struct Mark {
    kind: MarkKind,
    /// The line's top and bottom, and the room the marked characters take on it, left to right.
    top: f32,
    bottom: f32,
    parts: Vec<(f32, f32)>,
}

impl Mark {
    fn holds(&self, x: f32, y: f32) -> bool {
        self.top <= y && y <= self.bottom && self.parts.iter().any(|(l, r)| l - 0.01 <= x && x < r - 0.01)
    }
}

/// Whether a character is written in a script of East Asia (Chinese, Japanese, Korean), whose
/// language Word keeps apart from the language of other text.
fn east_asian(c: char) -> bool {
    matches!(c as u32, 0x1100..=0x11FF | 0x2E80..=0x30FF | 0x3100..=0x318F | 0x31A0..=0x31FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0x20000..=0x323AF)
}

impl Exporter<'_> {
    /// The language of a cluster's text, as far as the document says: Word names the language of
    /// East Asian text and of right-to-left text apart from the language of other text.
    fn lang_of(&self, p: &wordcraft_doc::Paragraph, runs: &std::cell::OnceCell<Vec<usize>>, pl: &ParaLayout, c: &Cluster, text: &str) -> Option<String> {
        // Its run, found among where the runs end (`runs`): a paragraph can have very many.
        let props = || {
            let ends = runs.get_or_init(|| p.run_ranges().map(|(r, _)| r.end).collect());
            p.runs.get(ends.partition_point(|end| *end <= c.start)).map_or(&p.mark, |r| &r.props)
        };
        let lang = match text.chars().find(|ch| ch.is_alphabetic()) {
            Some(ch) if wordcraft_fonts::is_rtl(ch) => props().lang_bidi.as_ref(),
            Some(ch) if east_asian(ch) => props().lang_ea.as_ref(),
            _ => pl.styles.get(c.style as usize).and_then(|s| s.rc.lang.as_ref()),
        };
        // what a run says of its letters may be kept behind the name (`word_shapes::letters`)
        lang.and_then(|l| l.split('\t').next()).filter(|l| super::names_a_language(l)).map(str::to_string)
    }

    /// Notes the text to tag apart on lines `lines` of a paragraph (structure entry `idx`) placed
    /// at `origin`.
    pub(super) fn find_marks(&mut self, idx: usize, (story, path): (StoryRef, &DocPath), pl: &ParaLayout, lines: std::ops::Range<usize>, (x, y): (f32, f32), turn: TextDirection) {
        self.marks.clear();
        if !self.opts.tagged || turn != TextDirection::Horizontal {
            return;
        }
        let doc = self.doc;
        let Some(p) = doc.para(story, path) else { return };
        let base = self.tags.get(idx).and_then(|e| e.lang.clone()).or_else(|| doc.styles.default_chr.lang.clone()).unwrap_or_default();
        // A note's own number, in the note, is its label.
        let own_note = match story {
            StoryRef::Part(id) => Some(id),
            _ => None,
        };
        let Some(first) = pl.lines.get(lines.start) else { return };
        let runs = Default::default();
        for li in lines {
            let Some(line) = pl.lines.get(li) else { continue };
            let top = y + (line.top - first.top);
            let bottom = top + line.height;
            // The mark being gathered: its kind, its room, and whether it has a word in it (a
            // space or a full stop alone in another language is not worth a tag).
            let mut open: Option<(MarkKind, Vec<(f32, f32)>, bool)> = None;
            let mut done: Vec<Mark> = Vec::new();
            let mut close = |open: &mut Option<(MarkKind, Vec<(f32, f32)>, bool)>| {
                if let Some((kind, parts, true)) = open.take() {
                    done.push(Mark { kind, top, bottom, parts });
                }
            };
            for k in line.c0..line.c1.min(pl.clusters.len()) {
                let Some(c) = pl.clusters.get(k) else { continue };
                let text = p.text.get(c.start..c.end).unwrap_or("");
                let note = pl.notes.iter().find(|(cluster, to)| *cluster == k && Some(*to) != own_note).map(|(_, to)| MarkKind::Note(*to));
                let kind = note.or_else(|| match c.kind {
                    ClKind::Object(oi) => match p.objects.get(oi) {
                        Some(InlineObject::Equation { linear, math, .. }) => Some(MarkKind::Formula(oi, crate::formula::as_text(math, linear))),
                        _ => None,
                    },
                    ClKind::Text | ClKind::Space => self.lang_of(p, &runs, pl, c, text).filter(|l| !l.eq_ignore_ascii_case(&base)).map(MarkKind::Lang),
                    _ => None,
                });
                if open.as_ref().map(|o| &o.0) != kind.as_ref() {
                    close(&mut open);
                    open = kind.map(|kind| (kind, Vec::new(), false));
                }
                let room = line.cl_left(k).zip(line.cl_right(k)).map(|(l, r)| (x + l.min(r), x + l.max(r)));
                if let (Some((kind, parts, said)), Some((l, r))) = (open.as_mut(), room) {
                    match parts.last_mut() {
                        Some(last) if (last.1 - l).abs() < 0.05 => last.1 = r,
                        _ => parts.push((l, r)),
                    }
                    *said |= matches!(kind, MarkKind::Note(_) | MarkKind::Formula(..)) || text.chars().any(char::is_alphabetic);
                }
            }
            close(&mut open);
            self.marks.extend(done);
            if li == 0 {
                self.mark_dropped_word(p, pl, (x, top));
            }
        }
    }

    /// Notes the word a paragraph with dropped letters starts with, its first line's top left at
    /// (`x`, `top`): its letters are large and stand lines below the rest of it, so it would be read
    /// as two words.
    fn mark_dropped_word(&mut self, p: &wordcraft_doc::Paragraph, pl: &ParaLayout, (x, top): (f32, f32)) {
        let (Some((letters, _, _)), Some(line)) = (pl.drop_cap, pl.lines.first()) else { return };
        let said = |c: &Cluster| p.text.get(c.start..c.end).unwrap_or("");
        let in_word = |c: &&Cluster| c.kind == ClKind::Text && !said(c).chars().any(char::is_whitespace);
        let word: Vec<&Cluster> = pl.clusters.iter().take_while(in_word).collect();
        let (n, top) = (word.len(), top - line.top);
        // Whole on the first line, and not already tagged apart for what it says.
        if n <= letters || n > line.c1 {
            return;
        }
        let mut marks = Vec::new();
        for (k, c) in word.iter().enumerate() {
            let Some((l, r)) = line.cl_left(k).zip(line.cl_right(k)).map(|(l, r)| (x + l.min(r), x + l.max(r))) else { return };
            if k >= letters {
                marks.push((top + line.top, top + line.top + line.height, (l, r)));
                continue;
            }
            // A dropped letter takes no room on the line: it is known by where its glyphs are.
            for g in pl.glyphs.get(c.g0 as usize..c.g1 as usize).unwrap_or(&[]) {
                let (gx, gy) = (l + g.dx, top + line.baseline - g.dy);
                marks.push((gy - 0.5, gy + 0.5, (gx - 0.05, gx + 0.05)));
            }
        }
        if marks.iter().any(|(t, b, (l, r))| self.marks.iter().any(|m| m.holds((l + r) / 2.0, (t + b) / 2.0))) {
            return;
        }
        let kind = MarkKind::Word(word.iter().map(|c| said(c)).collect());
        self.marks.extend(marks.into_iter().map(|(top, bottom, part)| Mark { kind: kind.clone(), top, bottom, parts: vec![part] }));
    }

    /// A run of glyphs of the paragraph's text: true when some of it is marked text and it has
    /// been drawn here, each mark's glyphs in the mark's tag and the others as the paragraph's.
    pub(super) fn mark_glyphs(&mut self, s: &mut Surface, d: &Draw, idx: usize) -> bool {
        let Draw::Glyphs { glyphs, ranges, text, .. } = d else { return false };
        // The hyphen of a broken word goes with the letter before it.
        let back = if text == "\u{AD}" { 0.5 } else { 0.0 };
        let inside: Vec<Option<usize>> = glyphs.iter().map(|g| self.marks.iter().position(|m| m.holds(g.1 - back, g.2))).collect();
        let Some(first) = inside.first().copied() else { return false };
        if inside.iter().all(Option::is_none) {
            return false;
        }
        let kind_of = |me: &Self, m: Option<usize>| m.and_then(|m| me.marks.get(m)).map(|m| m.kind.clone());
        if inside.iter().all(|m| *m == first) {
            self.marked_run(s, d, idx, kind_of(self, first));
            return true;
        }
        // Without the text of each glyph the run can't be cut.
        if ranges.len() != glyphs.len() {
            return false;
        }
        let mut at = 0;
        while at < glyphs.len() {
            let m = inside.get(at).copied().flatten();
            // (marks side by side can be parts of one)
            let of = |m: Option<usize>| m.and_then(|m| self.marks.get(m)).map(|m| &m.kind);
            let end = (at..glyphs.len()).find(|i| inside.get(*i).is_none_or(|o| *o != m && of(*o) != of(m))).unwrap_or(glyphs.len());
            let kind = kind_of(self, m);
            let run: Vec<usize> = (at..end).collect();
            let part = super::fields::glyphs_of(d, &run);
            self.marked_run(s, &part, idx, kind);
            at = end;
        }
        true
    }

    /// Draws a run of glyphs that is all of one mark, or of none.
    fn marked_run(&mut self, s: &mut Surface, d: &Draw, idx: usize, kind: Option<MarkKind>) {
        let Some(kind) = kind else {
            self.text_run(s, d, idx, None, None);
            return;
        };
        // A link's text stays the link's: its language is said on the content itself.
        if self.opts.links && matches!(d, Draw::Glyphs { link: Some(_), .. }) {
            let lang = match &kind {
                MarkKind::Lang(l) => Some(l.as_str()),
                MarkKind::Note(_) | MarkKind::Formula(..) | MarkKind::Word(_) => None,
            };
            self.text_run(s, d, idx, None, lang);
            return;
        }
        let Some(child) = self.mark_group(idx, &kind) else {
            self.text_run(s, d, idx, None, None);
            return;
        };
        self.sink = Some(child);
        self.text_run(s, d, idx, None, None);
        self.sink = None;
        // A mark whose glyphs could not be drawn leaves no empty tag behind.
        if let Some(e) = self.tags.get_mut(idx)
            && e.children.len() == child + 1
            && matches!(e.children.last(), Some(Node::Group(g)) if g.children.is_empty())
        {
            e.children.pop();
            self.mark_last = None;
        }
    }

    /// The tag of a mark in paragraph entry `idx`, as the entry's child: the one being filled
    /// when the mark goes on from the glyphs before (over a change of font, or onto the next
    /// line), else a new one.
    fn mark_group(&mut self, idx: usize, kind: &MarkKind) -> Option<usize> {
        let e = self.tags.get_mut(idx)?;
        if let Some((entry, child, last)) = &self.mark_last
            && *entry == idx
            && child + 1 == e.children.len()
            && last == kind
        {
            return Some(*child);
        }
        let tag: TagKind = match kind {
            MarkKind::Lang(lang) => {
                let mut tag: TagKind = Tag::Span.into();
                tag.set_lang(Some(lang.clone()));
                tag
            }
            MarkKind::Word(word) => {
                let mut tag: TagKind = Tag::Span.into();
                tag.set_actual_text(Some(word.clone()));
                tag
            }
            MarkKind::Note(_) => Tag::Reference.into(),
            MarkKind::Formula(_, text) => Tag::Formula(Some(text.clone()).filter(|t| !t.trim().is_empty())).into(),
        };
        let child = e.children.len();
        e.children.push(Node::Group(TagGroup::new(tag)));
        self.mark_last = Some((idx, child, kind.clone()));
        Some(child)
    }

    /// TagCraft: a run of glyphs as the paragraph's text: a link's text in the link's tag (with
    /// `lang` on its content when it is in another language), any other text as the paragraph's.
    pub(super) fn text_run(&mut self, s: &mut Surface, d: &Draw, idx: usize, turn: Option<super::draw::TextFrame<'_>>, lang: Option<&str>) {
        if self.opts.tagged && self.opts.links && matches!(d, Draw::Glyphs { link: Some(_), .. }) {
            self.last_link = None;
            let boxes = super::text::said_for_drawn(d);
            let id = s.start_tagged(ContentTag::Span(SpanTag::empty().with_lang(lang).with_actual_text(boxes.as_deref())));
            self.draw_glyphs_item(s, d, None, turn);
            s.end_tagged();
            self.attach_para_link(idx, id);
        } else {
            self.draw_glyphs_item(s, d, Some(idx), turn);
        }
    }
}
