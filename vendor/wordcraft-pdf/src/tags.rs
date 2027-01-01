use std::collections::{HashMap, HashSet, VecDeque};

use super::{ArtifactType, DocPath, Document, Draw, GraphicKind, ListNumbering, Node, NonZeroU32, StoryRef, TableHeaderScope, Tag, TagGroup, TagKind, TagTree};
use wordcraft_doc::{MAX_TEXT_BOX_DEPTH, PartKind, para::InlineObject};

/// A chart's or diagram's alt text: its own, else what it is ("chart", "diagram").
pub(crate) fn graphic_alt(alt: &str, kind: GraphicKind) -> &str {
    if alt.trim().is_empty() { kind.noun() } else { alt }
}

/// TagCraft: what the chart or diagram `graphic` is described as in the group `o`: itself, or, alone in it, by the group.
pub(crate) fn member_alt<'a>(o: &'a InlineObject, graphic: &std::sync::Arc<wordcraft_doc::graphic::Graphic>) -> Option<&'a str> {
    match o {
        InlineObject::Graphic { graphic: own, alt, .. } if std::sync::Arc::ptr_eq(own, graphic) => Some(alt),
        InlineObject::Group { children, .. } => {
            let own = children.iter().find_map(|c| member_alt(&c.obj, graphic))?;
            Some(if own.trim().is_empty() { o.alt_text() } else { own })
        }
        _ => None,
    }
}

/// A picture, or a rotation or clip holding one at any depth (a rotated group's turned members, a
/// turned picture cut at its line).
pub(crate) fn holds_picture(d: &Draw) -> bool {
    match d {
        Draw::Image { .. } => true,
        Draw::Rotated { items, .. } | Draw::Clip { items, .. } => items.iter().any(holds_picture),
        _ => false,
    }
}

/// Text, or a rotation (or clip) holding it at any depth: a turned text box's lines.
pub(crate) fn holds_text(d: &Draw) -> bool {
    match d {
        Draw::Glyphs { .. } | Draw::Turned { .. } => true,
        Draw::Rotated { items, .. } | Draw::Clip { items, .. } => items.iter().any(holds_text),
        _ => false,
    }
}

/// The alt text of an inline figure: a graphic's (see [`graphic_alt`]) or a described shape's.
pub(crate) fn figure_alt(alt: &str, kind: Option<GraphicKind>) -> &str {
    match kind {
        Some(k) => graphic_alt(alt, k),
        None => alt,
    }
}

/// A structure element being collected (one per paragraph or figure).
pub(crate) struct TagEntry {
    pub(crate) kind: TagKind,
    pub(crate) children: Vec<Node>,
    /// Paragraph this entry belongs to, for grouping text boxes and nesting table cells.
    pub(crate) source: Option<(StoryRef, DocPath)>,
    /// Where it is first read: the page (in the order pages are drawn) and the place there of
    /// the item it came from (`Page::reading`). The tree is in this order, not the drawing order.
    pub(crate) at: (usize, usize),
    /// TagCraft: what the entry is among its neighbours (a list item, a note's paragraph, a
    /// contents entry), which decides the elements it is put in.
    pub(crate) part: Part,
    /// TagCraft: the content of its label: a list item's number or bullet, a note's number.
    pub(crate) label: Vec<Node>,
    /// TagCraft: its language, when all its text is in one that is not the document's.
    pub(crate) lang: Option<String>,
}

/// TagCraft: what a structure entry is among its neighbours.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Part {
    /// A paragraph, heading or figure on its own.
    Plain,
    /// An item of list `num` at `level` (0 = outermost).
    ListItem { num: u32, level: u8, numbering: ListNumbering },
    /// A paragraph of the footnote or endnote with this part id.
    Note(u32),
    /// An entry of a table of contents.
    Toc,
    /// A link in a header or footer: it is read where its page is, and it does not end the
    /// list, note, contents or table that goes on around it.
    Float,
}

/// What the content being drawn is, for tagging.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Role<'a> {
    /// Paragraph content of the structure entry at this index.
    Para(usize),
    /// Header/footer, decorations: not part of the structure.
    Artifact(ArtifactType),
    /// A figure (its own `Figure`), optionally anchored to `(story, path)`.
    Figure(Option<(StoryRef, &'a DocPath)>),
}

enum StructNode {
    Leaf(TagGroup),
    /// TagCraft: a list item, with its label's content and its own.
    Item { num: u32, level: u8, numbering: ListNumbering, label: Vec<Node>, body: Vec<Node> },
    /// TagCraft: a paragraph of a note, with the note's number where this paragraph has it.
    NotePara { label: Vec<Node>, group: TagGroup },
    /// TagCraft: footnote or endnote `id`: its paragraphs, lists and tables.
    Note { id: u32, children: Vec<StructNode> },
    /// TagCraft: a contents entry's content.
    TocItem(Vec<Node>),
    /// TagCraft: a header's or footer's link.
    Float(TagGroup),
    Table(TableNode),
    TextBox { part: u32, page: usize, children: Vec<StructNode> },
}

struct TableNode {
    story: StoryRef,
    path: DocPath,
    /// The page (`TagEntry::at`) of the last entry put in it.
    page: usize,
    rows: Vec<RowNode>,
}

struct RowNode {
    index: usize,
    cells: Vec<CellNode>,
}

struct CellNode {
    index: usize,
    children: Vec<StructNode>,
}

/// The paragraph each text box is anchored in; `None` for a box anchored in more than one.
type Anchors = HashMap<u32, Option<(StoryRef, DocPath)>>;

/// From the paragraphs being tagged, so only what is exported is looked at.
fn box_anchors(doc: &Document, tags: &[TagEntry]) -> Anchors {
    let mut found = Anchors::new();
    if !doc.parts.values().any(|p| p.kind == PartKind::TextBox) {
        return found;
    }
    let mut seen = HashSet::new();
    for source in tags.iter().filter_map(|e| e.source.as_ref()).filter(|s| seen.insert(*s)) {
        let Some(para) = doc.para(source.0, &source.1) else { continue };
        for id in para.objects.iter().flat_map(InlineObject::text_boxes) {
            let anchor = found.entry(id).or_insert_with(|| Some(source.clone()));
            if anchor.as_ref() != Some(source) {
                *anchor = None;
            }
        }
    }
    found
}

fn is_box(doc: &Document, id: u32) -> bool {
    doc.parts.get(&id).is_some_and(|p| p.kind == PartKind::TextBox)
}

/// The paragraph in a table cell that box `id`'s section goes with, when that table is in a
/// story whose tables stand at the root (the body, a note). Otherwise the section stays at the
/// root: also for linked boxes and boxes anchored in a table inside a text box.
fn anchor_cell<'a>(doc: &Document, anchors: &'a Anchors, linked: &HashSet<u32>, mut id: u32) -> Option<&'a (StoryRef, DocPath)> {
    for _ in 0..=MAX_TEXT_BOX_DEPTH {
        if linked.contains(&id) {
            return None;
        }
        let anchor = anchors.get(&id)?.as_ref()?;
        // A cell's path: block, row, cell, block.
        let in_cell = anchor.1.0.len() >= 4;
        match anchor.0 {
            // A box anchored straight in another box's text goes where that one does.
            StoryRef::Part(outer) if is_box(doc, outer) && !in_cell => id = outer,
            StoryRef::Part(outer) if is_box(doc, outer) => return None,
            _ => return in_cell.then_some(anchor),
        }
    }
    None
}

/// Build the structure tree in reading order. A text box has its own section at its anchor.
/// Within it, paragraphs, figures and tables keep the same structure as in the body.
pub(crate) fn build_tag_tree(doc: &Document, tags: Vec<TagEntry>) -> TagTree {
    let anchors = box_anchors(doc, &tags);
    let linked: HashSet<u32> = doc.text_box_chains().into_iter().flatten().collect();
    let mut roots = Vec::new();
    for e in tags {
        // TagCraft: an entry becomes what its part says, not always a leaf.
        let group = (!e.children.is_empty() || !e.label.is_empty()).then(|| {
            let lang = e.lang;
            let plain = |children| {
                let mut g = TagGroup::with_children(e.kind, children);
                if let Some(l) = lang {
                    g.tag.set_lang(Some(l));
                }
                g
            };
            match e.part {
                Part::ListItem { num, level, numbering } => StructNode::Item { num, level, numbering, label: e.label, body: e.children },
                Part::Note(_) => StructNode::NotePara { label: e.label, group: plain(e.children) },
                Part::Toc => StructNode::TocItem(e.children),
                Part::Float => StructNode::Float(plain(e.children)),
                Part::Plain => StructNode::Leaf(plain(e.children)),
            }
        });
        // Skip empty paragraphs before opening a section. A blank cell still needs its TD/TH.
        if group.is_none() && e.source.as_ref().is_none_or(|(_, path)| path.0.len() < 4) {
            continue;
        }
        let page = e.at.0;
        let part = match e.source {
            Some((StoryRef::Part(id), _)) if is_box(doc, id) => Some(id),
            _ => None,
        };
        let add = |nodes: &mut Vec<StructNode>| match e.source {
            Some((story, path)) => insert_into_nodes(home(doc, nodes, story), story, &path, page, |cell| cell.extend(group)),
            None => nodes.extend(group),
        };
        let Some(id) = part else {
            add(&mut roots);
            continue;
        };
        let add_in_section = |nodes: &mut Vec<StructNode>| {
            // Only join consecutive entries on the same output page. A repeated page gets
            // its own section even when the box is the only content on it.
            if !matches!(nodes.last(), Some(StructNode::TextBox { part, page: p, .. }) if *part == id && *p == page) {
                nodes.push(StructNode::TextBox { part: id, page, children: Vec::new() });
            }
            if let Some(StructNode::TextBox { children, .. }) = nodes.last_mut() {
                add(children);
            }
        };
        match anchor_cell(doc, &anchors, &linked, id) {
            Some((story, path)) => insert_into_nodes(home(doc, &mut roots, *story), *story, path, page, add_in_section),
            None => add_in_section(&mut roots),
        }
    }
    // Where each later part of a table split across pages starts, in reading order: a part's row
    // spans stop where the next part starts.
    let mut parts = Parts::default();
    part_starts(doc, &roots, false, &mut parts);
    for later in parts.starts.values_mut() {
        later.pop_front();
    }
    parts.seen.clear();
    let mut tree = TagTree::new().with_lang(doc.styles.default_chr.lang.clone().filter(|l| super::exporter::names_a_language(l)));
    for node in fold(doc, roots, false, &mut parts) {
        tree.push(node);
    }
    tree
}

/// TagCraft: where in `nodes` what `story` holds goes: a note's in the note (headers' and footers' links
/// read since don't end it), all else in `nodes` itself.
fn home<'a>(doc: &Document, nodes: &'a mut Vec<StructNode>, story: StoryRef) -> &'a mut Vec<StructNode> {
    let StoryRef::Part(id) = story else { return nodes };
    if !doc.parts.get(&id).is_some_and(|p| matches!(p.kind, PartKind::Footnote | PartKind::Endnote)) {
        return nodes;
    }
    let last = nodes.iter().rposition(|n| !matches!(n, StructNode::Float(_)));
    let at = match last.filter(|at| matches!(&nodes[*at], StructNode::Note { id: of, .. } if *of == id)) {
        Some(at) => at,
        None => {
            nodes.push(StructNode::Note { id, children: Vec::new() });
            nodes.len() - 1
        }
    };
    match &mut nodes[at] {
        StructNode::Note { children, .. } => children,
        _ => unreachable!("the note just found or made"),
    }
}

/// TagCraft: a list being put together: its items, each with the lists inside it.
struct ListBuild {
    num: u32,
    level: u8,
    numbering: ListNumbering,
    items: Vec<(Vec<Node>, Vec<Node>)>,
}

impl ListBuild {
    /// `L` holding an `LI` for each item: its `Lbl`, then its `LBody` with the lists inside it.
    /// An item with a label and nothing else has the label as its body.
    fn group(self) -> TagGroup {
        let items = self
            .items
            .into_iter()
            .map(|(label, body)| {
                let mut li = TagGroup::new(Tag::LI);
                if body.is_empty() {
                    li.push(TagGroup::with_children(Tag::LBody, label));
                } else {
                    if !label.is_empty() {
                        li.push(TagGroup::with_children(Tag::Lbl, label));
                    }
                    li.push(TagGroup::with_children(Tag::LBody, body));
                }
                Node::Group(li)
            })
            .collect();
        TagGroup::with_children(Tag::L(self.numbering), items)
    }
}

/// TagCraft: the lists and contents that the entries being read are still part of.
#[derive(Default)]
struct Open {
    /// Lists, each inside the last item of the one before it.
    lists: Vec<ListBuild>,
    toc: Option<TagGroup>,
    /// Headers' and footers' links met meanwhile: they follow what is open.
    held: Vec<Node>,
}

impl Open {
    fn any(&self) -> bool {
        !self.lists.is_empty() || self.toc.is_some()
    }

    fn flush(&mut self, out: &mut Vec<Node>) {
        if !self.any() {
            out.append(&mut self.held);
        }
    }

    /// Ends the innermost list: it goes into the last item of the list around it, or out.
    fn close_list(&mut self, out: &mut Vec<Node>) {
        let Some(done) = self.lists.pop() else { return };
        let group = Node::Group(done.group());
        match self.lists.last_mut().and_then(|l| l.items.last_mut()) {
            Some((_, body)) => body.push(group),
            None => out.push(group),
        }
    }

    fn close_lists(&mut self, out: &mut Vec<Node>) {
        while !self.lists.is_empty() {
            self.close_list(out);
        }
        self.flush(out);
    }

    fn close_toc(&mut self, out: &mut Vec<Node>) {
        out.extend(self.toc.take().map(Node::Group));
        self.flush(out);
    }

    fn close_all(&mut self, out: &mut Vec<Node>) {
        self.close_lists(out);
        self.close_toc(out);
    }

    /// A list item: in the list it goes on, a list inside the item before it (a deeper level),
    /// or a new list.
    fn item(&mut self, out: &mut Vec<Node>, (num, level, numbering): (u32, u8, ListNumbering), label: Vec<Node>, body: Vec<Node>) {
        while self.lists.last().is_some_and(|top| top.level > level || (top.level == level && top.num != num)) {
            self.close_list(out);
        }
        if self.lists.last().is_none_or(|top| top.level < level) {
            self.flush(out);
            self.lists.push(ListBuild { num, level, numbering, items: Vec::new() });
        }
        if let Some(top) = self.lists.last_mut() {
            top.items.push((label, body));
        }
    }
}

/// TagCraft: the nodes as structure elements, in order. List items that follow one another make
/// a list (`L`, with the lists of deeper levels inside their items), a note's number a `Lbl`, contents entries a `TOC` of `TOCI`s.
fn fold(doc: &Document, nodes: Vec<StructNode>, copy: bool, parts: &mut Parts) -> Vec<Node> {
    let mut out = Vec::new();
    let mut open = Open::default();
    for node in nodes {
        match node {
            StructNode::Float(g) if open.any() => open.held.push(Node::Group(g)),
            StructNode::Float(g) => out.push(Node::Group(g)),
            StructNode::Item { num, level, numbering, label, body } => {
                open.close_toc(&mut out);
                open.item(&mut out, (num, level, numbering), label, body);
            }
            StructNode::NotePara { label, group } => {
                open.close_all(&mut out);
                if !label.is_empty() {
                    out.push(Node::Group(TagGroup::with_children(Tag::Lbl, label)));
                }
                out.push(Node::Group(group));
            }
            StructNode::TocItem(children) => {
                open.close_lists(&mut out);
                open.toc.get_or_insert_with(|| TagGroup::new(Tag::TOC)).push(TagGroup::with_children(Tag::TOCI, children));
            }
            other => {
                open.close_all(&mut out);
                out.push(Node::Group(into_tag_group(doc, other, copy, parts)));
            }
        }
    }
    open.close_all(&mut out);
    out
}

/// The parts of tables split across pages, met in reading order.
#[derive(Default)]
struct Parts {
    /// The first body row of each part of each table.
    starts: HashMap<(StoryRef, DocPath), VecDeque<usize>>,
    /// Tables met so far: one met again is a later part, whose header rows are repeated.
    seen: HashSet<(StoryRef, DocPath)>,
}

/// `copy`: inside a repeated header row, drawn whole again on a later page, so not a part.
fn part_starts(doc: &Document, nodes: &[StructNode], copy: bool, parts: &mut Parts) {
    for node in nodes {
        let t = match node {
            StructNode::Leaf(_) | StructNode::Item { .. } | StructNode::NotePara { .. } | StructNode::TocItem(_) | StructNode::Float(_) => continue,
            StructNode::TextBox { children, .. } | StructNode::Note { children, .. } => {
                part_starts(doc, children, copy, parts);
                continue;
            }
            StructNode::Table(t) => t,
        };
        let key = (t.story, t.path.clone());
        let later = !parts.seen.insert(key.clone());
        // A part starts at its first body row: header rows repeat at the top of each page.
        let header_rows = doc.table(t.story, &t.path).map_or(0, |dt| dt.rows.iter().take_while(|r| r.props.header).count());
        if !copy {
            let first = t.rows.iter().map(|r| r.index).find(|&i| i >= header_rows).or_else(|| t.rows.first().map(|r| r.index)).unwrap_or(0);
            parts.starts.entry(key).or_default().push_back(first);
        }
        for r in &t.rows {
            let copy = copy || (later && r.index < header_rows);
            for c in &r.cells {
                part_starts(doc, &c.children, copy, parts);
            }
        }
    }
}

/// Run `add` on the children of the cell holding `path` (`nodes` itself outside tables), making
/// the tables, rows and cells on the way.
fn insert_into_nodes(mut nodes: &mut Vec<StructNode>, story: StoryRef, path: &DocPath, page: usize, add: impl FnOnce(&mut Vec<StructNode>)) {
    let mut k = 0usize;
    while k.saturating_add(3) < path.0.len() {
        let Some(prefix) = path.0.get(..=k) else { break };
        let Some(&row_raw) = path.0.get(k + 1) else { break };
        let Some(&cell_raw) = path.0.get(k + 2) else { break };
        let table_path = DocPath(prefix.to_vec());
        let row_idx = row_raw as usize;
        let cell_idx = cell_raw as usize;

        // Rows continued on a later page go in a table of their own when something was read
        // after the table's earlier rows (a footer or header link), so they are read after it,
        // as a continued paragraph is (#8928).
        let table_pos = nodes
            .iter()
            .rposition(|n| matches!(n, StructNode::Table(t) if t.story == story && t.path == table_path))
            // TagCraft: a header's or footer's link read since doesn't end the table.
            .filter(|&pos| {
                nodes.get(pos + 1..).is_some_and(|after| after.iter().all(|n| matches!(n, StructNode::Float(_))))
                    || matches!(nodes.get(pos), Some(StructNode::Table(t)) if t.page == page)
            });
        let table_pos = match table_pos {
            Some(pos) => pos,
            None => {
                nodes.push(StructNode::Table(TableNode { story, path: table_path, page, rows: Vec::new() }));
                nodes.len() - 1
            }
        };
        let Some(StructNode::Table(table)) = nodes.get_mut(table_pos) else { return };
        table.page = page;

        let row_pos = match table.rows.binary_search_by_key(&row_idx, |r| r.index) {
            Ok(pos) => pos,
            Err(pos) => {
                table.rows.insert(pos, RowNode { index: row_idx, cells: Vec::new() });
                pos
            }
        };
        let Some(row) = table.rows.get_mut(row_pos) else { return };

        let cell_pos = match row.cells.binary_search_by_key(&cell_idx, |c| c.index) {
            Ok(pos) => pos,
            Err(pos) => {
                row.cells.insert(pos, CellNode { index: cell_idx, children: Vec::new() });
                pos
            }
        };
        let Some(cell) = row.cells.get_mut(cell_pos) else { return };

        nodes = &mut cell.children;
        k = k.saturating_add(3);
    }
    add(nodes);
}

/// `copy` as for [`part_starts`], which met the tables in this same order.
fn into_tag_group(doc: &Document, node: StructNode, copy: bool, parts: &mut Parts) -> TagGroup {
    match node {
        StructNode::Leaf(g) | StructNode::Float(g) => g,
        // TagCraft: these three are put together by `fold`, which never passes them on.
        StructNode::Item { label, body, .. } => TagGroup::with_children(Tag::P, label.into_iter().chain(body).collect()),
        StructNode::NotePara { group, .. } => group,
        StructNode::TocItem(children) => TagGroup::with_children(Tag::P, children),
        StructNode::Note { children, .. } => TagGroup::with_children(Tag::Note, fold(doc, children, copy, parts)),
        StructNode::TextBox { children, .. } => TagGroup::with_children(Tag::Section, fold(doc, children, copy, parts)),
        StructNode::Table(t) => {
            let doc_table = doc.table(t.story, &t.path);
            // Only the unbroken run of header rows at the top of the table are headers, as layout
            // counts them (`take_while(|r| r.props.header)`); a row marked as a header further down
            // is a body row, so its cells get TD and not TH.
            let header_rows = doc_table.map(|dt| dt.rows.iter().take_while(|r| r.props.header).count()).unwrap_or(0);
            // A table continued on a later page is split (`insert_into_nodes`): a row span stops
            // where the table's next part starts, but still reaches this part's last row, which the
            // next part holds too when that row breaks across the page.
            let key = (t.story, t.path.clone());
            let later = !parts.seen.insert(key.clone());
            let next = if copy { None } else { parts.starts.get_mut(&key).and_then(VecDeque::pop_front) };
            let until = next.map(|first| t.rows.last().map_or(first, |r| first.max(r.index.saturating_add(1))));
            let columns = doc_table.map_or(0, |dt| dt.rows.iter().map(|r| row_end(r).saturating_add(r.grid_after())).max().unwrap_or(0));
            let shown: Vec<usize> = t.rows.iter().map(|r| r.index).collect();
            let mut covered = HashMap::new();
            let row_nodes = t
                .rows
                .into_iter()
                .map(|r| {
                    let is_header = r.index < header_rows;
                    let room = until.map_or(u32::MAX, |u| u32::try_from(u.saturating_sub(r.index).max(1)).unwrap_or(u32::MAX));
                    let cx = RowContext { doc, table: doc_table, columns, shown: &shown, index: r.index, is_header, room, copy: copy || (later && is_header) };
                    let cell_nodes = build_row_cells(&cx, r, parts, &mut covered);
                    Node::Group(TagGroup::with_children(Tag::TR, cell_nodes))
                })
                .collect();
            TagGroup::with_children(Tag::Table, row_nodes)
        }
    }
}

/// TagCraft: the column after a row's last cell.
fn row_end(r: &wordcraft_doc::Row) -> usize {
    r.first_grid().saturating_add(r.cells.iter().map(wordcraft_doc::Cell::span).sum())
}

struct RowContext<'a> {
    doc: &'a Document,
    table: Option<&'a wordcraft_doc::Table>,
    /// TagCraft: how many columns the table has: a row that ends early need not say so.
    columns: usize,
    /// TagCraft: the rows that are tagged: one wholly under cells merged from above is not.
    shown: &'a [usize],
    index: usize,
    is_header: bool,
    room: u32,
    copy: bool,
}

/// Build a row's `TH`/`TD` cells, filling empty cells for columns absent from this table part (such
/// as cells that stayed on an earlier page when a row breaks across pages) so later cells keep
/// their column positions.
fn build_row_cells(cx: &RowContext<'_>, r: RowNode, parts: &mut Parts, covered: &mut HashMap<usize, usize>) -> Vec<Node> {
    let Some(dr) = cx.table.and_then(|dt| dt.rows.get(cx.index)) else {
        return r.cells.into_iter().map(|c| build_cell_node(cx, c.index, None, c.children, None, (0, 0), parts, covered)).collect();
    };
    let mut present = r.cells.into_iter().peekable();
    // TagCraft: the cells the row is given, each with its index, its first column and its content.
    let mut given: Vec<(usize, &wordcraft_doc::Cell, usize, Vec<StructNode>)> = Vec::with_capacity(dr.cells.len());
    let mut grid_col = dr.first_grid();
    for (ci, dc) in dr.cells.iter().enumerate() {
        let span = dc.span();
        if let Some(c) = present.next_if(|c| c.index == ci) {
            given.push((ci, dc, grid_col, c.children));
        } else {
            let is_covered = dc.props.vmerge == wordcraft_doc::props::VMerge::Continue
                && (grid_col..grid_col.saturating_add(span)).all(|g| covered.get(&g).is_some_and(|&end| cx.index < end));
            if !is_covered {
                given.push((ci, dc, grid_col, Vec::new()));
            }
        }
        grid_col = grid_col.saturating_add(span);
    }
    // TagCraft: a row can be set in from the table's edges (its first cell starts after the first
    // column, or its last cell ends before the last). The columns it leaves empty are counted to
    // its first and its last cell, so that every row has as many columns as the others, which
    // PDF/UA-1 asks of a table (7.2); a title row a little narrower than the table still spans it.
    let (before, after) = (dr.first_grid(), cx.columns.saturating_sub(row_end(dr)));
    // They go to those cells only where they are the ones beside them; under a cell merged from
    // above that took such columns they are taken, and elsewhere they are an empty cell.
    let first = given.first().is_some_and(|(ci, ..)| *ci == 0);
    let last = given.last().is_some_and(|(ci, ..)| ci + 1 == dr.cells.len());
    let empty = |from: usize, columns: usize| {
        let taken = covered.get(&from).is_some_and(|&end| cx.index < end);
        NonZeroU32::new(columns as u32).filter(|_| !taken).map(|n| Node::Group(TagGroup::new(TagKind::from(Tag::TD.with_col_span(Some(n).filter(|n| n.get() > 1))))))
    };
    let start = if first { None } else { empty(0, before) };
    let end = if last { None } else { empty(row_end(dr), after) };
    let count = given.len();
    let mut cell_nodes = Vec::with_capacity(count + 2);
    cell_nodes.extend(start);
    for (k, (ci, dc, first_col, children)) in given.into_iter().enumerate() {
        let more = (if k == 0 && first { before } else { 0 }, if k + 1 == count && last { after } else { 0 });
        cell_nodes.push(build_cell_node(cx, ci, Some(dc), children, Some(first_col), more, parts, covered));
    }
    cell_nodes.extend(end);
    for c in present {
        cell_nodes.push(build_cell_node(cx, c.index, None, c.children, None, (0, 0), parts, covered));
    }
    cell_nodes
}

fn build_cell_node(
    cx: &RowContext<'_>,
    ci: usize,
    doc_cell: Option<&wordcraft_doc::Cell>,
    children: Vec<StructNode>,
    grid_col: Option<usize>,
    // TagCraft: empty columns before and after the cell that are counted to it (see `build_row_cells`).
    (before, after): (usize, usize),
    parts: &mut Parts,
    covered: &mut HashMap<usize, usize>,
) -> Node {
    let span = doc_cell.map_or(1, wordcraft_doc::Cell::span);
    let col_span = doc_cell.and_then(|_| NonZeroU32::new(span.saturating_add(before).saturating_add(after) as u32)).filter(|n| n.get() > 1);
    let rows_down = cx.table.and_then(|dt| cell_row_span(dt, cx.index, ci)).map(|n| n.min(cx.room)).and_then(NonZeroU32::new).filter(|n| n.get() > 1);
    let row_span = rows_down.and_then(|n| {
        let rows = cx.index..cx.index.saturating_add(n.get() as usize);
        NonZeroU32::new(cx.shown.iter().filter(|i| rows.contains(i)).count() as u32).filter(|n| n.get() > 1)
    });
    if let (Some(g0), Some(rs)) = (grid_col, rows_down) {
        let end = cx.index.saturating_add(rs.get() as usize);
        for g in g0.saturating_sub(before)..g0.saturating_add(span).saturating_add(after) {
            covered.entry(g).and_modify(|e| *e = (*e).max(end)).or_insert(end);
        }
    }
    let tag: TagKind = if cx.is_header {
        Tag::TH(TableHeaderScope::Column).with_col_span(col_span).with_row_span(row_span).into()
    } else {
        Tag::TD.with_col_span(col_span).with_row_span(row_span).into()
    };
    Node::Group(TagGroup::with_children(tag, fold(cx.doc, children, cx.copy, parts)))
}

fn cell_row_span(table: &wordcraft_doc::Table, row_idx: usize, cell_idx: usize) -> Option<u32> {
    let row = table.rows.get(row_idx)?;
    let cell = row.cells.get(cell_idx)?;
    if cell.props.vmerge != wordcraft_doc::props::VMerge::Restart {
        return None;
    }
    let grid_col = row.first_grid().saturating_add(row.cells.get(..cell_idx)?.iter().map(wordcraft_doc::Cell::span).sum::<usize>());
    let mut span = 1u32;
    for next_row in table.rows.get(row_idx.saturating_add(1)..)? {
        let mut g = next_row.first_grid();
        let mut matched = false;
        for nc in &next_row.cells {
            if g == grid_col && nc.props.vmerge == wordcraft_doc::props::VMerge::Continue {
                matched = true;
                break;
            }
            g = g.saturating_add(nc.span());
            if g > grid_col {
                break;
            }
        }
        if matched {
            span = span.saturating_add(1);
        } else {
            break;
        }
    }
    (span > 1).then_some(span)
}

#[cfg(test)]
mod holds_tests {
    use super::{Draw, holds_text};

    /// A rotated shape with no text isn't the paragraph's text; a turned text box's lines are.
    #[test]
    fn only_a_rotation_holding_text_holds_text() {
        let turned = |items| Draw::Rotated { cx: 0.0, cy: 0.0, spin: Default::default(), items };
        let text = Draw::Turned { x: 0.0, y: 0.0, turn: Default::default(), items: Vec::new() };
        assert!(!holds_text(&turned(Vec::new())));
        assert!(!holds_text(&turned(vec![turned(Vec::new())])));
        assert!(holds_text(&turned(vec![text.clone()])));
        assert!(holds_text(&turned(vec![Draw::Clip { rect: Default::default(), items: vec![turned(vec![text])] }])));
    }
}
