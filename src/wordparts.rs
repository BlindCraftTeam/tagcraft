//! The parts of a Word master document: files of their own that the master names, each put where it
//! belongs. The readers mark the places ([`MARK`]).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use wordcraft_doc::para::InlineObject;
use wordcraft_doc::{Block, Document, Paragraph};

/// What the name of the bookmark begins with that stands for a part, before its file's path.
pub const MARK: &str = "tagcraft:part:";
/// How deep master documents may be parts of one another, and how many files are read for one.
const DEEPEST: usize = 8;
const MOST: usize = 500;
/// The largest file read as a part.
const LARGEST: u64 = 512 << 20;

/// Reads the parts a master document at `master` names, for as long as there are any.
pub struct Parts<'a> {
    pub password: Option<&'a str>,
    /// The files being read, each a part of the one before it: none is a part of itself.
    pub open: Vec<PathBuf>,
    pub read: usize,
    /// The names of those that could not be read.
    pub missing: Vec<String>,
}

impl Parts<'_> {
    /// Puts the parts of `doc`, the file last opened, in their places.
    pub fn bring_in(&mut self, doc: &mut Document) {
        if !doc.body.iter().any(|b| !marks(b).is_empty()) {
            return;
        }
        let mut body = Vec::with_capacity(doc.body.len());
        for mut block in std::mem::take(&mut doc.body) {
            let named = marks(&block);
            if named.is_empty() {
                body.push(block);
                continue;
            }
            let Block::Para(p) = Arc::make_mut(&mut block) else {
                // in a table: no place for pages
                self.missing.extend(named.iter().map(|n| file_name(n)));
                unmark(Arc::make_mut(&mut block));
                body.push(block);
                continue;
            };
            let at = take_marks(p);
            let mut inside = Vec::new();
            for name in &named {
                match self.part(doc, name) {
                    Some(blocks) => inside.extend(blocks),
                    None => self.missing.push(file_name(name)),
                }
            }
            if !p.is_empty() {
                // words beside the mark are the master's own
                let first = at == 0;
                if first {
                    body.append(&mut inside);
                }
                body.push(block);
                body.append(&mut inside);
                continue;
            }
            // A paragraph that only holds the place, and the break to the next section with it: the
            // part's last paragraph ends the section.
            let section = p.section.take();
            let last = inside.last_mut().filter(|b| matches!(&***b, Block::Para(p) if p.section.is_none()));
            match (section, last) {
                (Some(section), Some(last)) => {
                    if let Block::Para(l) = Arc::make_mut(last) {
                        l.section = Some(section);
                        l.touch();
                    }
                    body.append(&mut inside);
                }
                (section @ Some(_), None) => {
                    p.section = section;
                    body.append(&mut inside);
                    body.push(block);
                }
                (None, _) => body.append(&mut inside),
            }
        }
        // a document ends with a paragraph
        if !matches!(body.last().map(|b| &**b), Some(Block::Para(_))) {
            body.push(Arc::new(Block::Para(Paragraph::new())));
        }
        doc.body = body;
    }

    /// The body of the part `name` of the file last opened, as blocks of `doc`.
    fn part(&mut self, doc: &mut Document, name: &str) -> Option<Vec<Arc<Block>>> {
        let master = self.open.last()?;
        let path = place(master.parent()?, name)?;
        if self.read >= MOST || self.open.len() > DEEPEST || self.open.contains(&path) || std::fs::metadata(&path).ok()?.len() > LARGEST {
            return None;
        }
        self.read += 1;
        let bytes = std::fs::read(&path).ok()?;
        let mut part = crate::word::parse(&bytes, self.password).ok()?;
        self.open.push(path);
        self.bring_in(&mut part);
        self.open.pop();
        Some(adopt(doc, part))
    }
}

/// The marks of parts in a block, in their order.
fn marks(block: &Block) -> Vec<String> {
    match block {
        Block::Para(p) => p
            .objects
            .iter()
            .filter_map(|o| match o {
                InlineObject::BookmarkStart { name } => name.strip_prefix(MARK).map(str::to_string),
                _ => None,
            })
            .collect(),
        Block::Table(t) => t.rows.iter().flat_map(|r| &r.cells).flat_map(|c| &c.blocks).flat_map(|b| marks(b)).collect(),
    }
}

/// Takes the marks out of a block.
fn unmark(block: &mut Block) {
    match block {
        Block::Para(p) => {
            take_marks(p);
        }
        Block::Table(t) => t.rows.iter_mut().flat_map(|r| &mut r.cells).flat_map(|c| &mut c.blocks).for_each(|b| unmark(Arc::make_mut(b))),
    }
}

/// Takes the marks out of a paragraph: where the first one was.
fn take_marks(p: &mut Paragraph) -> usize {
    let found: Vec<usize> = p
        .objects_with_offsets()
        .filter(|(_, o)| matches!(o, InlineObject::BookmarkStart { name } | InlineObject::BookmarkEnd { name } if name.starts_with(MARK)))
        .map(|(at, _)| at)
        .collect();
    for at in found.iter().rev() {
        let _ = p.delete(*at, at + wordcraft_doc::para::OBJ.len_utf8());
    }
    found.first().copied().unwrap_or(0)
}

/// The last name of a path written on any system.
fn file_name(path: &str) -> String {
    let path = decoded(path);
    path.rsplit(['/', '\\']).next().unwrap_or(&path).to_string()
}

/// A path without the `%20`s of an address.
fn decoded(path: &str) -> String {
    let mut out = Vec::with_capacity(path.len());
    let mut rest = path.as_bytes();
    while let Some((&c, after)) = rest.split_first() {
        let code = after.get(..2).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
        match code.filter(|_| c == b'%') {
            Some(code) => {
                out.push(code);
                rest = &after[2..];
            }
            None => {
                out.push(c);
                rest = after;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| path.to_string())
}

/// Where the file a master document in `folder` names is: where the name says, seen from that folder,
/// else beside the master document, for files that were moved together. A name on another computer
/// (`\\server\share`) is only looked for beside it: nothing is asked of the network.
fn place(folder: &Path, name: &str) -> Option<PathBuf> {
    let name = decoded(name.trim());
    let local = name.strip_prefix("file:///").or_else(|| name.strip_prefix("file:")).unwrap_or(&name);
    let remote = local.starts_with("\\\\") || local.starts_with("//") || local.contains("://");
    // `file:///home/…` keeps its first slash
    let rooted = if name.starts_with("file:///") && !local.contains(':') { format!("/{local}") } else { local.to_string() };
    let said = PathBuf::from(if cfg!(windows) { rooted } else { rooted.replace('\\', "/") });
    let beside = folder.join(file_name(&name));
    let there = [(!remote).then(|| folder.join(said)), Some(beside.clone())].into_iter().flatten().find(|p| p.is_file());
    // names on Windows are the same in capitals
    let in_capitals = || {
        let wanted = beside.file_name()?.to_str()?.to_lowercase();
        std::fs::read_dir(folder).ok()?.flatten().map(|e| e.path()).find(|p| p.is_file() && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.to_lowercase() == wanted))
    };
    there.or_else(in_capitals)?.canonicalize().ok()
}

/// The body of `part` with all it refers to taken into `doc`, its sections with their headers and
/// footers. Its last section's page is the master document's there, as is every style both have.
fn adopt(doc: &mut Document, mut part: Document) -> Vec<Arc<Block>> {
    if let Some(note) = part.passthrough.remove("tagcraft:font-table") {
        Arc::make_mut(doc.passthrough.entry("tagcraft:font-table".into()).or_default()).extend_from_slice(&note);
    }
    // the headers go along at the body's end
    let mut stories: Vec<(u32, usize)> = Vec::new();
    let mut tails = Vec::new();
    let own = part.body.len();
    for b in &part.body {
        let Block::Para(p) = &**b else { continue };
        let Some(s) = &p.section else { continue };
        let of = |h: &wordcraft_doc::section::HeaderSet| [h.default, h.first, h.even];
        for id in of(&s.headers).into_iter().chain(of(&s.footers)).flatten() {
            if stories.iter().any(|(known, _)| *known == id) {
                continue;
            }
            if let Some(story) = part.parts.get(&id) {
                stories.push((id, story.blocks.len()));
                tails.extend(story.blocks.iter().cloned());
            }
        }
    }
    part.body.append(&mut tails);
    let kinds: Vec<_> = stories.iter().map(|(id, _)| part.parts[id].kind).collect();
    let mut blocks: Vec<Arc<Block>> = doc.adopt_blocks(part, false, &mut 0).into_iter().map(Arc::new).collect();
    let mut rest = blocks.split_off(own.min(blocks.len()));
    let mut now = std::collections::HashMap::new();
    for ((id, len), kind) in stories.into_iter().zip(kinds) {
        let after = rest.split_off(len.min(rest.len()));
        now.insert(id, doc.add_part(kind, std::mem::replace(&mut rest, after)));
    }
    for b in &mut blocks {
        if !matches!(&**b, Block::Para(p) if p.section.is_some()) {
            continue;
        }
        let Block::Para(p) = Arc::make_mut(b) else { continue };
        let Some(s) = p.section.as_deref_mut() else { continue };
        s.fmt_change = None;
        for set in [&mut s.headers, &mut s.footers] {
            for id in [&mut set.default, &mut set.first, &mut set.even] {
                *id = id.and_then(|old| now.get(&old).copied());
            }
        }
    }
    blocks
}
