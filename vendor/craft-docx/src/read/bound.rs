//! TagCraft: content controls bound to data in the file (`w:dataBinding`, ECMA-376 §17.5.2.6): a
//! control shows what its data says, not what was saved in its place, as Word does when it opens
//! the file. The data is a custom XML part, or the document's own properties.

use super::{El, Reader, rt};
use crate::xml::Node;
use std::borrow::Cow;

/// The identifiers under which Word binds to the document's own properties.
const CORE: &str = "{6C3C8BC8-F283-45AE-878A-BAB7291924A1}";
const EXTENDED: &str = "{6668398D-A668-4E3E-A5EB-62B293D839F1}";
/// Most parts of data looked at.
const MAX_PARTS: usize = 64;
/// Most steps of a path followed.
const MAX_STEPS: usize = 64;

/// One part of data: its identifier and its root.
pub struct Data {
    id: String,
    root: El,
}

impl Reader<'_> {
    /// The content of control `sdt`, with the value of the data it is bound to.
    pub(super) fn bound<'e>(&mut self, sdt: &El, content: &'e El) -> Cow<'e, El> {
        self.bound_value(sdt).map_or(Cow::Borrowed(content), |value| Cow::Owned(filled(sdt, content, &value)))
    }

    fn bound_value(&mut self, sdt: &El) -> Option<String> {
        let pr = sdt.child("w:sdtPr")?;
        let binding = pr.child("w:dataBinding").or_else(|| pr.child("w15:dataBinding"))?;
        // only words can be put in: not a picture, a building block or a date as the data writes it
        let list = pr.child("w:dropDownList").or_else(|| pr.child("w:comboBox"));
        if pr.child("w:text").is_none() && list.is_none() {
            return None;
        }
        let path = steps(binding.attr("w:xpath")?)?;
        if self.data.is_none() {
            self.data = Some(self.read_data());
        }
        let wanted = binding.attr("w:storeItemID").unwrap_or("").trim();
        let all = self.data.as_deref().unwrap_or_default();
        let named = all.iter().find(|d| !wanted.is_empty() && d.id.eq_ignore_ascii_case(wanted));
        let value = match named {
            Some(d) => find(&d.root, &path),
            // no part has that identifier: Word looks in the others
            None => all.iter().find_map(|d| find(&d.root, &path)),
        }?;
        let shown = |i: &El| i.attr("w:displayText").map(str::to_string);
        let value = list.and_then(|l| l.children("w:listItem").find(|i| i.attr("w:value") == Some(value.as_str()))).and_then(shown).unwrap_or(value);
        (!value.trim().is_empty()).then_some(value)
    }

    fn read_data(&mut self) -> Vec<Data> {
        let mut out = Vec::new();
        let root_rels = self.pkg.rels("");
        for (id, kind, usual) in [(CORE, rt::CORE, "docProps/core.xml"), (EXTENDED, rt::APP, "docProps/app.xml")] {
            let path = root_rels.by_type(kind).map_or(usual.to_string(), |r| r.target.clone());
            if let Ok(Some(root)) = self.xml(&path) {
                out.push(Data { id: id.into(), root });
            }
        }
        for n in 1..=MAX_PARTS {
            let Ok(Some(root)) = self.xml(&format!("customXml/item{n}.xml")) else { continue };
            let props = self.pkg.rels(&format!("customXml/item{n}.xml")).list.first().map(|r| r.target.clone());
            let props = self.xml(&props.unwrap_or_else(|| format!("customXml/itemProps{n}.xml"))).ok().flatten();
            let id = props.and_then(|p| p.attrs.iter().find(|(k, _)| k.ends_with("itemID")).map(|(_, v)| v.clone()));
            out.push(Data { id: id.unwrap_or_default(), root });
        }
        out
    }
}

/// A step of a path: the element or attribute it goes to, and what it asks of an element.
#[derive(Debug, PartialEq)]
struct Step {
    /// The local name; empty for any.
    name: String,
    attribute: bool,
    /// Which of the elements that match.
    nth: Option<usize>,
    /// Attributes and their values.
    with: Vec<(String, String)>,
}

fn local(name: &str) -> String {
    name.trim().rsplit(':').next().unwrap_or("").to_string()
}

/// The steps of the paths Word writes: `/ns0:a[1]/*[name()='b' and @ref='c']/@d`. `None` for a path
/// with anything else in it.
fn steps(path: &str) -> Option<Vec<Step>> {
    let mut parts = vec![String::new()];
    let (mut depth, mut quote) = (0usize, None);
    for c in path.trim().chars() {
        match (quote, c) {
            (Some(q), c) if q == c => quote = None,
            (None, '"' | '\'') => quote = Some(c),
            (None, '[') => depth += 1,
            (None, ']') => depth = depth.checked_sub(1)?,
            (None, '/') if depth == 0 => {
                parts.push(String::new());
                continue;
            }
            _ => {}
        }
        parts.last_mut()?.push(c);
    }
    if parts.len() < 2 || parts.len() > MAX_STEPS || !parts.first()?.trim().is_empty() {
        return None;
    }
    let mut out = Vec::new();
    for part in parts.iter().skip(1).filter(|p| p.trim() != "text()") {
        let (name, tests) = part.split_once('[').map_or((part.as_str(), ""), |(n, t)| (n, t));
        let name = name.trim();
        let attribute = name.starts_with('@');
        let name = name.trim_start_matches('@');
        if name.is_empty() || name.contains('(') {
            return None;
        }
        let mut step = Step { name: if name == "*" { String::new() } else { local(name) }, attribute, nth: None, with: Vec::new() };
        for test in tests.split('[').flat_map(|t| t.trim_end().trim_end_matches(']').split(" and ")).map(str::trim).filter(|t| !t.is_empty()) {
            if let Ok(n) = test.parse::<usize>() {
                step.nth = Some(n);
                continue;
            }
            let (what, value) = test.split_once('=')?;
            let value = value.trim().trim_matches(['"', '\'']);
            match what.trim() {
                "name()" | "local-name()" => step.name = local(value),
                "namespace-uri()" => {}
                a => step.with.push((local(a.strip_prefix('@')?), value.to_string())),
            }
        }
        out.push(step);
    }
    (!out.is_empty()).then_some(out)
}

fn attribute<'e>(e: &'e El, name: &str) -> Option<&'e str> {
    e.attrs.iter().find(|(k, _)| k.rsplit(':').next() == Some(name)).map(|(_, v)| v.as_str())
}

fn find(root: &El, path: &[Step]) -> Option<String> {
    let suits = |e: &El, s: &Step| (s.name.is_empty() || e.local() == s.name) && s.with.iter().all(|(a, v)| attribute(e, a) == Some(v.as_str()));
    let (first, rest) = path.split_first()?;
    let mut at = Some(root).filter(|r| !first.attribute && suits(r, first))?;
    for step in rest {
        if step.attribute {
            return attribute(at, &step.name).map(str::to_string);
        }
        at = at.els().filter(|e| suits(e, step)).nth(step.nth.unwrap_or(1).checked_sub(1)?)?;
    }
    Some(at.deep_text())
}

/// The control's content with `value` as its text, which looks as its first letters did, or as the
/// control says where it showed only what to type.
fn filled(sdt: &El, content: &El, value: &str) -> El {
    let named = |n: &str, kids: Vec<Node>| El { name: n.into(), attrs: Vec::new(), kids };
    let pr = sdt.child("w:sdtPr");
    let empty = pr.and_then(|p| p.child("w:showingPlcHdr")).is_some();
    let look = if empty { pr.and_then(|p| p.child("w:rPr")) } else { content.find("w:r").and_then(|r| r.child("w:rPr")) };
    let mut kids: Vec<Node> = look.map(|l| Node::El(l.clone())).into_iter().collect();
    for (i, line) in value.lines().enumerate() {
        if i > 0 {
            kids.push(Node::El(named("w:br", Vec::new())));
        }
        let text = El { attrs: vec![("xml:space".into(), "preserve".into())], ..named("w:t", vec![Node::Text(line.to_string())]) };
        kids.push(Node::El(text));
    }
    let mut run = Some(named("w:r", kids));
    let mut out = content.clone();
    put(&mut out, &mut run, 0);
    if let Some(run) = run {
        out.kids.push(Node::El(run));
    }
    out
}

/// Puts `run` where the first run is, and takes the others out.
fn put(e: &mut El, run: &mut Option<El>, depth: usize) {
    if depth > crate::xml::MAX_DEPTH {
        return;
    }
    let mut kids = Vec::with_capacity(e.kids.len());
    for k in std::mem::take(&mut e.kids) {
        match k {
            Node::El(k) if k.name == "w:r" => kids.extend(run.take().map(Node::El)),
            // What was deleted or moved away is not what the control shows.
            Node::El(k) if matches!(k.name.as_str(), "w:del" | "w:moveFrom") => {}
            Node::El(mut k) => {
                put(&mut k, run, depth + 1);
                kids.push(Node::El(k));
            }
            k => kids.push(k),
        }
    }
    e.kids = kids;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_value_does_not_go_into_deleted_words() {
        let xml = r#"<w:sdt xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:sdtPr/><w:sdtContent><w:p><w:del><w:r><w:delText>old</w:delText></w:r></w:del><w:ins><w:r><w:t>saved</w:t></w:r></w:ins></w:p></w:sdtContent></w:sdt>"#;
        let sdt = crate::xml::parse(xml.as_bytes()).unwrap();
        let out = filled(&sdt, sdt.child("w:sdtContent").unwrap(), "new");
        assert!(out.find("w:del").is_none());
        assert_eq!(out.find("w:ins").map(|i| i.deep_text()).as_deref(), Some("new"));
    }

    #[test]
    fn a_path_leads_to_its_data() {
        let xml = r#"<f:fields xmlns:f="u"><f:record><f:field ref="a" text="one"/><f:field ref="b" text="two"/><f:name>Ada</f:name><f:name>Bo</f:name></f:record></f:fields>"#;
        let root = crate::xml::parse(xml.as_bytes()).unwrap();
        let value = |p: &str| steps(p).and_then(|s| find(&root, &s));
        assert_eq!(value("/*[name()='f:fields']/*[name()='f:record']/*[name()='f:field' and @ref='b']/@text").as_deref(), Some("two"));
        assert_eq!(value("/ns0:fields[1]/ns0:record[1]/ns0:name[2]").as_deref(), Some("Bo"));
        assert_eq!(value("/ns0:fields[1]/ns0:record[1]/ns0:name[1]/text()").as_deref(), Some("Ada"));
        for p in ["/ns0:other[1]/ns0:record[1]", "/ns0:fields/ns0:record/ns0:name[3]", "fields/record", "//name", "/fields/count(record)"] {
            assert_eq!(value(p), None, "{p}");
        }
    }
}
