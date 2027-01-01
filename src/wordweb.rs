//! Web pages as Word saves them, and as many websites make their "Word" files: what they say of pages,
//! headers and footers, lists, tabs and page numbers in Word's own words (`@page`, `mso-…`), which a
//! reader of web pages passes over. The text is changed before WordCraft's reader reads it, with marks
//! where these things are ([`prepare`]), and the marks become the things themselves after ([`finish`]).

use std::collections::HashMap;
use std::sync::Arc;
use wordcraft_doc::numbering::{AbstractNum, Level, Num};
use wordcraft_doc::para::{InlineObject, NoteKind, Paragraph};
use wordcraft_doc::props::{CharProps, NumRef};
use wordcraft_doc::section::{HeaderSet, NumFormat, SectionProps, SectionStart};
use wordcraft_doc::{Block, Blocks, Document, PartKind};
use wordcraft_formats::html;

/// The marks: characters set aside for private use, which no font here draws and Word's symbols
/// (U+F020 to U+F0FF) don't use.
const LABEL: char = '\u{F8E4}';
const LABEL_END: char = '\u{F8E5}';
const TAB: char = '\u{F8E6}';
const START: char = '\u{F8E7}';
const SECTION: char = '\u{F8E8}';
const NOTE: char = '\u{F8E9}';
const FIELDS: [(char, &str); 4] = [('\u{F8E0}', "PAGE"), ('\u{F8E1}', "NUMPAGES"), ('\u{F8E2}', "SECTIONPAGES"), ('\u{F8E3}', "SECTION")];
/// Tables in cells further in than this are left as they are.
const DEEPEST: usize = 32;

/// One kind of page (`@page`), and the names of its headers and footers: usual, first page, even pages.
#[derive(Clone, Default)]
struct Page {
    props: SectionProps,
    headers: [Option<String>; 3],
    footers: [Option<String>; 3],
}

/// What was found beside the text.
#[derive(Default)]
pub struct Found {
    pages: Vec<(String, Page)>,
    /// The kind of page each section of the text has, and whether it goes on on the same page.
    sections: Vec<(Option<usize>, bool)>,
    /// The headers and footers, by name.
    pub parts: HashMap<String, String>,
    /// How the lists at each depth count, where the page says.
    kinds: Vec<Option<NumFormat>>,
}

/// The value of attribute `name` in the text of a tag.
fn attr(tag: &str, name: &str) -> Option<String> {
    let mut rest = tag.trim_start_matches('<').trim_start_matches(|c: char| !c.is_ascii_whitespace());
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>');
        if rest.is_empty() {
            return None;
        }
        let end = rest.find(|c: char| c == '=' || c == '>' || c.is_ascii_whitespace()).unwrap_or(rest.len());
        let (key, after) = rest.split_at(end);
        let after = after.trim_start();
        let Some(value) = after.strip_prefix('=').map(str::trim_start) else {
            rest = if end == 0 { rest.get(1..).unwrap_or("") } else { after };
            continue;
        };
        let (value, after) = match value.chars().next() {
            Some(q @ ('"' | '\'')) => value[1..].split_once(q).unwrap_or((&value[1..], "")),
            _ => value.split_at(value.find(|c: char| c.is_ascii_whitespace() || c == '>').unwrap_or(value.len())),
        };
        if key.eq_ignore_ascii_case(name) {
            return Some(html::unescape(value).to_string());
        }
        rest = after;
    }
}

/// The declarations of a style, in lower-case names.
fn declared(css: &str) -> impl Iterator<Item = (String, &str)> {
    css.split(';').filter_map(|d| d.split_once(':')).map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim()))
}

fn said<'a>(css: &'a str, name: &str) -> Option<&'a str> {
    declared(css).filter(|(k, _)| k == name).last().map(|(_, v)| v)
}

fn points(v: &str) -> Option<f32> {
    let v = v.trim();
    // A plain number other than 0 is no length.
    if v.chars().all(|c| c.is_ascii_digit() || c == '.') && v != "0" {
        return None;
    }
    html::css_len_pt(v).filter(|p| p.is_finite() && p.abs() <= 1584.0)
}

/// Where the tag at the start of `s` ends (after its `>`), past what stands in quotation marks.
fn tag_end(s: &str) -> usize {
    let mut quote = None;
    for (i, c) in s.char_indices().take(1 << 16) {
        match (quote, c) {
            (None, '>') => return i + 1,
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if q == c => quote = None,
            _ => {}
        }
    }
    // An odd mark in the text of a tag, or a picture written out in it: it ends at the first `>`.
    s.find('>').map_or(s.len(), |i| i + 1)
}

/// The name of a tag, in lower case, with its `/` when it ends an element.
fn name_of(tag: &str) -> String {
    let t = tag.trim_start_matches('<');
    let end = t.char_indices().find(|(i, c)| !(c.is_ascii_alphanumeric() || *c == ':' || (*i == 0 && *c == '/'))).map_or(t.len(), |(i, _)| i);
    t[..end].to_ascii_lowercase()
}

/// Where the element that `s` starts with (its first tag, `name`) ends: what is in it, and after it.
fn element<'a>(s: &'a str, name: &str) -> (&'a str, &'a str) {
    let first = tag_end(s);
    let (mut at, mut deep) = (first, 1usize);
    while let Some(i) = s[at..].find('<').map(|i| i + at) {
        let len = tag_end(&s[i..]);
        let tag = name_of(&s[i..i + len]);
        if tag == name && !s[i..i + len].ends_with("/>") {
            deep += 1;
        } else if tag.strip_prefix('/') == Some(name) {
            deep -= 1;
            if deep == 0 {
                return (&s[first..i], &s[i + len..]);
            }
        }
        at = i + len;
    }
    (&s[first..], "")
}

/// The words of a piece of a page.
fn words(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        rest = &rest[i + tag_end(&rest[i..])..];
    }
    out.push_str(rest);
    html::unescape(&out).to_string()
}

fn field(code: &str) -> Option<char> {
    let first = code.trim().trim_matches('"').split_whitespace().next()?.to_ascii_uppercase();
    FIELDS.iter().find(|(_, name)| *name == first).map(|(c, _)| *c)
}

impl Found {
    /// The kinds of page in a style sheet (`@page WordSection1 {…}`), and what uses each
    /// (`div.WordSection1 {page:WordSection1;}`).
    fn sheet(&mut self, css: &str, uses: &mut HashMap<String, String>) {
        let mut rest = css;
        while let Some(open) = rest.find('{') {
            let from = rest[..open].rfind(['}', ';']).map_or(0, |i| i + 1);
            let selector = rest[from..open].rsplit("*/").next().unwrap_or("").trim().trim_start_matches("<!--").trim();
            let body = &rest[open + 1..];
            let end = body.find('}').unwrap_or(body.len());
            let css = &body[..end];
            let at_page = selector.get(..5).filter(|s| s.eq_ignore_ascii_case("@page")).map(|_| selector[5..].trim());
            if let Some(name) = at_page.filter(|n| !n.starts_with(':')) {
                let page = Page::of(css);
                let room = self.pages.len() < 1000;
                match self.pages.iter_mut().find(|(n, _)| n == name) {
                    Some((_, p)) => *p = page,
                    None if room => self.pages.push((name.to_string(), page)),
                    None => {}
                }
            } else if let (Some(class), Some(page)) = (selector.split_once('.').map(|(_, c)| c.trim()), said(css, "page")) {
                uses.insert(class.to_string(), page.to_string());
            }
            rest = body.get(end + 1..).unwrap_or("");
        }
    }

    fn page_named(&self, name: &str) -> Option<usize> {
        self.pages.iter().position(|(n, _)| n == name)
    }
}

impl Page {
    fn of(css: &str) -> Page {
        let mut page = Page::default();
        let s = &mut page.props;
        for (k, v) in declared(css) {
            let lower = v.to_ascii_lowercase();
            match k.as_str() {
                "size" => {
                    let sizes: Vec<f32> = v.split_whitespace().filter_map(points).filter(|p| *p >= 36.0).collect();
                    let named = [("a3", (841.9, 1190.55)), ("a4", (595.3, 841.9)), ("a5", (419.55, 595.3)), ("letter", (612.0, 792.0)), ("legal", (612.0, 1008.0)), ("ledger", (1224.0, 792.0))];
                    if let Some((_, size)) = named.iter().find(|(n, _)| lower.split_whitespace().any(|w| w == *n)) {
                        (s.page_w, s.page_h) = *size;
                    }
                    match sizes[..] {
                        [w, h, ..] => (s.page_w, s.page_h) = (w, h),
                        [w] => (s.page_w, s.page_h) = (w, w),
                        _ => {}
                    }
                    if lower.contains("landscape") && s.page_w < s.page_h {
                        (s.page_w, s.page_h) = (s.page_h, s.page_w);
                    }
                }
                "margin" => {
                    let m: Vec<f32> = v.split_whitespace().filter_map(points).collect();
                    let all = match m[..] {
                        [a] => [a; 4],
                        [a, b] => [a, b, a, b],
                        [a, b, c] => [a, b, c, b],
                        [a, b, c, d, ..] => [a, b, c, d],
                        _ => continue,
                    };
                    [s.margin_top, s.margin_right, s.margin_bottom, s.margin_left] = all;
                }
                "margin-top" => s.margin_top = points(v).unwrap_or(s.margin_top),
                "margin-right" => s.margin_right = points(v).unwrap_or(s.margin_right),
                "margin-bottom" => s.margin_bottom = points(v).unwrap_or(s.margin_bottom),
                "margin-left" => s.margin_left = points(v).unwrap_or(s.margin_left),
                "mso-header-margin" => s.header = points(v).unwrap_or(s.header),
                "mso-footer-margin" => s.footer = points(v).unwrap_or(s.footer),
                "mso-gutter-margin" => s.gutter = points(v).unwrap_or(s.gutter),
                "mso-title-page" => s.title_page = lower == "yes",
                "mso-page-numbers" => s.page_num_start = lower.split_whitespace().last().and_then(|n| n.parse().ok()).or(s.page_num_start),
                "mso-columns" => {
                    let mut parts = lower.split_whitespace();
                    if let Some(n @ 2..=45) = parts.next().and_then(|n| n.parse::<u32>().ok()) {
                        s.columns.count = n as _;
                        if let Some(space) = parts.find_map(points) {
                            s.columns.space = space;
                        }
                    }
                }
                _ => {
                    // The name is after the file it is in: `url("notes_files/header.htm") h1`.
                    let name = v.rsplit(')').next().map(|n| n.trim().to_string()).filter(|n| !n.is_empty() && !n.contains(' '));
                    let set = [("mso-header", 0, 0), ("mso-first-header", 0, 1), ("mso-even-header", 0, 2), ("mso-footer", 1, 0), ("mso-first-footer", 1, 1), ("mso-even-footer", 1, 2)];
                    if let Some((_, foot, which)) = set.iter().find(|(n, ..)| *n == k) {
                        let of = if *foot == 1 { &mut page.footers } else { &mut page.headers };
                        of[*which] = name;
                    }
                }
            }
        }
        s.landscape = s.page_w > s.page_h;
        page
    }
}

/// The page with marks for what its reader passes over, and what was found.
pub fn prepare(text: &str) -> (String, Found) {
    let text = &clean(text);
    let mut uses = HashMap::new();
    let mut found = Found::default();
    let mut from = 0;
    while let Some(i) = find(text, "<style", from) {
        let end = find(text, "</style", i).unwrap_or(text.len());
        found.sheet(&text[i + tag_end(&text[i..end])..end], &mut uses);
        from = end;
    }
    let mut out = String::with_capacity(text.len() + text.len() / 16);
    let mut pass = Pass { found, uses, ..Pass::default() };
    pass.go(text, &mut out, 0);
    let mut found = pass.found;
    if found.sections.is_empty() {
        found.sections.push((None, false));
    }
    // A page that names no kind of page has the one it describes.
    let only = found.page_named("").or((!found.pages.is_empty()).then_some(0));
    for (page, _) in &mut found.sections {
        *page = page.or(only);
    }
    (out, found)
}

/// The headers, footers and notes in another part of a web archive.
pub fn parts_of(text: &str) -> HashMap<String, String> {
    prepare(text).1.parts
}

/// Without the characters the marks are made of.
fn clean(text: &str) -> String {
    text.chars().filter(|c| !('\u{F8E0}'..='\u{F8EF}').contains(c)).collect()
}

fn find(text: &str, what: &str, from: usize) -> Option<usize> {
    let (t, w) = (text.as_bytes(), what.as_bytes());
    (from..=t.len().checked_sub(w.len())?).find(|i| t[*i..*i + w.len()].eq_ignore_ascii_case(w))
}

/// A walk through a page that writes it anew.
#[derive(Default)]
struct Pass {
    found: Found,
    uses: HashMap<String, String>,
    /// The list the paragraph is in, as `mso-list` names it, and the font of what stands before its text.
    list: Option<String>,
    font: String,
    /// Fields being read: their code so far, then whether their result is left out.
    fields: Vec<(String, Option<bool>)>,
    /// The lists that are open, and whether they count.
    lists: Vec<bool>,
    /// The number the next item starts at.
    start: Option<u32>,
    heads: usize,
    /// Where the words of the paragraph start, and the level its indent stands for, when its first line
    /// hangs out: a list, in the pages Word saves without its own words ("filtered").
    hangs: Option<(usize, usize)>,
    /// The section before ended on the page the next one starts on.
    goes_on: bool,
}

impl Pass {
    fn text(&mut self, text: &str, out: &mut String) {
        if self.fields.iter().any(|(_, left_out)| *left_out == Some(true)) {
            return;
        }
        if !text.trim().is_empty() {
            if let Some(n) = self.start.take() {
                out.push_str(&format!("{START}{n}{START}"));
            }
        }
        out.push_str(text);
    }

    fn go(&mut self, text: &str, out: &mut String, depth: usize) {
        let mut rest = text;
        while let Some(i) = rest.find('<') {
            self.text(&rest[..i], out);
            rest = &rest[i..];
            if let Some(comment) = rest.strip_prefix("<!--") {
                let (inside, after) = comment.split_once("-->").unwrap_or((comment, ""));
                if inside.trim_start().to_ascii_lowercase().starts_with("[if supportfields]") {
                    self.fields_in(inside, out);
                }
                rest = after;
                continue;
            }
            let len = tag_end(rest);
            let (tag, name) = (&rest[..len], name_of(&rest[..len]));
            if tag.starts_with("<![") {
                // What Word writes for programs that don't have what it has: the number of a list stays,
                // as the mark it is; the number of a note, the line over the notes and the like go.
                let low = tag.to_ascii_lowercase();
                let gone = ["footnotes", "endnotes", "annotations", "linebreaknewline", "misalignedcolumns", "misalignedrows"];
                rest = &rest[len..];
                if gone.iter().any(|g| low.contains(&format!("!support{g}"))) {
                    rest = find(rest, "<![endif]", 0).map_or("", |i| &rest[i..]);
                }
                continue;
            }
            if name == "script" || name == "style" {
                let end = find(rest, &format!("</{name}"), 0).unwrap_or(rest.len());
                out.push_str(&rest[..end]);
                rest = &rest[end..];
                continue;
            }
            match self.tag(rest, len, tag, &name, out, depth) {
                Some(after) => rest = after,
                None => {
                    out.push_str(tag);
                    rest = &rest[len..];
                    if name == "p" {
                        self.hangs = hanging(&attr(tag, "style").unwrap_or_default()).map(|level| (out.len(), level));
                        self.font.clear();
                    }
                }
            }
        }
        self.text(rest, out);
    }

    /// Writes what stands for the tag that `rest` starts with, and gives what comes after it; `None`: the
    /// tag stays as it is.
    fn tag<'a>(&mut self, rest: &'a str, len: usize, tag: &str, name: &str, out: &mut String, depth: usize) -> Option<&'a str> {
        match name {
            "/ul" | "/ol" => {
                self.lists.pop();
                return None;
            }
            "/thead" => {
                self.heads = self.heads.saturating_sub(1);
                return None;
            }
            "/td" if self.heads > 0 => {
                out.push_str("</th>");
                return Some(&rest[len..]);
            }
            "thead" => {
                self.heads += 1;
                return None;
            }
            _ if name.starts_with('/') => return None,
            _ => {}
        }
        let style = attr(tag, "style").unwrap_or_default();
        let id = || attr(tag, "id").unwrap_or_default();
        match name {
            "ul" | "ol" => {
                if name == "ol" {
                    let kind = attr(tag, "type").and_then(|t| match t.trim() {
                        "1" => Some(NumFormat::Decimal),
                        "a" => Some(NumFormat::LowerLetter),
                        "A" => Some(NumFormat::UpperLetter),
                        "i" => Some(NumFormat::LowerRoman),
                        "I" => Some(NumFormat::UpperRoman),
                        _ => None,
                    });
                    let kind = kind.or_else(|| match said(&style, "list-style-type").or(said(&style, "list-style"))?.to_ascii_lowercase().as_str() {
                        "lower-alpha" | "lower-latin" => Some(NumFormat::LowerLetter),
                        "upper-alpha" | "upper-latin" => Some(NumFormat::UpperLetter),
                        "lower-roman" => Some(NumFormat::LowerRoman),
                        "upper-roman" => Some(NumFormat::UpperRoman),
                        "decimal" => Some(NumFormat::Decimal),
                        _ => None,
                    });
                    let level = self.lists.len().min(8);
                    if self.found.kinds.len() <= level {
                        self.found.kinds.resize(level + 1, None);
                    }
                    if self.found.kinds[level].is_none() {
                        self.found.kinds[level] = kind;
                    }
                    self.start = attr(tag, "start").and_then(|n| n.trim().parse().ok()).filter(|n| (2..=32_767).contains(n));
                }
                self.lists.push(name == "ol");
                return None;
            }
            "table" if id().to_ascii_lowercase().contains("hrdftr") => {
                // Websites put the headers and footers in a table far off the page.
                let (inside, after) = element(rest, name);
                if depth < DEEPEST {
                    self.go(inside, &mut String::new(), depth + 1);
                }
                return Some(after);
            }
            "td" if self.heads > 0 => {
                out.push_str(&format!("<th style=\"font-weight:normal;{}\" {}", html::esc(&style), tag.get(3..).unwrap_or(">")));
                return Some(&rest[len..]);
            }
            "br" => {
                let always = |k| said(&style, k).is_some_and(|v| v.eq_ignore_ascii_case("always") || v.eq_ignore_ascii_case("page"));
                let page = always("page-break-before") || always("page-break-after") || always("break-before") || always("break-after");
                if said(&style, "mso-break-type").is_some_and(|v| v.eq_ignore_ascii_case("section-break")) {
                    self.goes_on = !page;
                    return Some(&rest[len..]);
                }
                if page {
                    out.push_str("<span style=\"page-break-after:always\"></span>");
                    return Some(&rest[len..]);
                }
                return None;
            }
            _ => {}
        }
        // The section a `div` is, by its class.
        if name == "div" {
            let used = attr(tag, "class").and_then(|c| self.uses.get(c.trim()).cloned()).or_else(|| said(&style, "page").map(str::to_string));
            if let Some(page) = used.and_then(|u| self.found.page_named(&u)) {
                if !self.found.sections.is_empty() {
                    out.push_str(&format!("<p>{SECTION}</p>"));
                }
                self.found.sections.push((Some(page), std::mem::take(&mut self.goes_on)));
            }
        }
        if name == "span" && style.replace(' ', "").starts_with("font:7.0pt\"TimesNewRoman\"") {
            // The space between a number or bullet and the words of its item.
            if let Some((from, level)) = self.hangs.take() {
                let (inside, after) = element(rest, name);
                let label = words(&out[from..]).trim().to_string();
                let short = (1..=12).contains(&label.chars().count()) && !label.contains(|c: char| c.is_whitespace() || c == LABEL);
                if short && words(inside).trim().is_empty() {
                    out.truncate(from);
                    out.push_str(&format!("{LABEL}filtered level{level}|{}|{}{LABEL_END}", html::esc(&self.font), html::esc(&label)));
                    return Some(after);
                }
            }
        }
        if !style.to_ascii_lowercase().contains("mso-") {
            self.font_of(name, &style);
            return None;
        }
        if let Some(what) = said(&style, "mso-element").map(str::to_ascii_lowercase) {
            match what.as_str() {
                "header" | "footer" | "footnote" | "endnote" => {
                    let (inside, after) = element(rest, name);
                    let mut part = String::new();
                    if depth < DEEPEST {
                        self.go(inside, &mut part, depth + 1);
                    }
                    self.found.parts.insert(id(), part);
                    return Some(after);
                }
                "comment-list" | "comment" => return Some(element(rest, name).1),
                _ => {}
            }
        }
        if let Some(note) = said(&style, "mso-footnote-id").or(said(&style, "mso-endnote-id")) {
            let (inside, after) = element(rest, name);
            // A mark of the file's own stays as it is written.
            let own = !inside.to_ascii_lowercase().contains("mso-special-character");
            let own = if own { words(inside) } else { String::new() };
            out.push_str(&format!("<sup>{NOTE}{}|{}{NOTE}</sup>", html::esc(note), html::esc(own.trim())));
            return Some(after);
        }
        if let Some(c) = said(&style, "mso-field-code").and_then(field) {
            out.push(c);
            return Some(element(rest, name).1);
        }
        if let Some(n) = said(&style, "mso-tab-count") {
            out.extend(std::iter::repeat_n(TAB, n.split_whitespace().next().and_then(|n| n.parse().ok()).unwrap_or(1).clamp(1, 60)));
            return Some(element(rest, name).1);
        }
        if let Some(list) = said(&style, "mso-list") {
            if list.eq_ignore_ascii_case("ignore") {
                let (inside, after) = element(rest, name);
                let label = words(inside);
                let label = label.trim_matches(|c: char| c.is_whitespace());
                match &self.list {
                    Some(list) if !label.is_empty() => out.push_str(&format!("{LABEL}{}|{}|{}{LABEL_END}", html::esc(list), html::esc(&self.font), html::esc(label))),
                    _ => out.push_str(inside),
                }
                return Some(after);
            }
            self.list = list.to_ascii_lowercase().contains("level").then(|| list.replace('|', " "));
            self.font.clear();
        }
        self.font_of(name, &style);
        None
    }

    fn font_of(&mut self, name: &str, style: &str) {
        if name == "span" && (self.list.is_some() || self.hangs.is_some()) {
            if let Some(f) = said(style, "font-family") {
                self.font = f.split(',').next().unwrap_or("").trim().trim_matches(['"', '\'']).replace('|', " ");
            }
        }
    }

    /// The parts of a field Word writes in a comment.
    fn fields_in(&mut self, inside: &str, out: &mut String) {
        let mut rest = inside.split_once(']').map_or("", |(_, r)| r);
        while let Some(i) = rest.find('<') {
            self.code(&rest[..i]);
            let len = tag_end(&rest[i..]);
            let tag = &rest[i..i + len];
            rest = &rest[i + len..];
            match attr(tag, "style").as_deref().and_then(|s| said(s, "mso-element")).map(str::to_ascii_lowercase).as_deref() {
                Some("field-begin") => self.fields.push((String::new(), None)),
                Some("field-separator") => {
                    if let Some((code, result)) = self.fields.last_mut() {
                        let known = field(code);
                        out.extend(known);
                        *result = Some(known.is_some());
                    }
                }
                Some("field-end") => {
                    if let Some((code, None)) = self.fields.pop() {
                        out.extend(field(&code));
                    }
                }
                _ => {}
            }
        }
        self.code(rest);
    }

    fn code(&mut self, text: &str) {
        if let Some((code, None)) = self.fields.last_mut() {
            code.push_str(&html::unescape(text));
        }
    }
}

/// The level of the list a paragraph whose first line hangs out is likely in: Word's lists stand half an
/// inch further in at each.
fn hanging(style: &str) -> Option<usize> {
    if style.to_ascii_lowercase().contains("mso-list") || points(said(style, "text-indent")?)? >= 0.0 {
        return None;
    }
    let left = said(style, "margin-left").and_then(points).unwrap_or(36.0);
    Some(((left / 36.0).round() as usize).clamp(1, 9))
}

/// The page its first section is on, for the reader to fit the tables to.
pub fn first_page(found: &Found) -> SectionProps {
    found.sections.first().and_then(|(p, _)| *p).and_then(|p| found.pages.get(p)).map(|(_, p)| p.props.clone()).unwrap_or_default()
}

/// How a list stands at one paragraph: which list of the document it is, how its levels count, and the
/// numbers they are at.
#[derive(Clone, Default)]
struct Counting {
    num: u32,
    levels: [Option<Level>; 9],
    at: [u32; 9],
}

struct Finish {
    lists: Vec<AbstractNum>,
    nums: Vec<Num>,
    next: u32,
    counting: HashMap<String, Counting>,
    /// The part each note is.
    notes: HashMap<String, u32>,
    /// Lists that start at another number.
    starts: Vec<(NumRef, u32)>,
}

/// Puts what the marks stand for in their places. `load` reads a header, footer or note.
pub fn finish(doc: &mut Document, found: &Found, load: &dyn Fn(&str) -> Option<Document>) {
    let mut numbering = (*doc.numbering).clone();
    // Lists of the page's own (`ol`) count as it says, else in numbers at every depth.
    for (level, l) in numbering.abstracts.iter_mut().flat_map(|a| a.levels.iter_mut().enumerate()) {
        if !matches!(l.format, NumFormat::Bullet | NumFormat::None) {
            l.format = found.kinds.get(level).copied().flatten().unwrap_or(NumFormat::Decimal);
        }
    }
    let named = |of: fn(&Page) -> &[Option<String>; 3], name: &str| found.pages.iter().any(|(_, p)| of(p).iter().flatten().any(|n| n == name));
    let mut names: Vec<&String> = found.parts.keys().filter(|k| !k.is_empty()).collect();
    names.sort();
    let mut parts = HashMap::new();
    for (n, name) in names.into_iter().enumerate() {
        let kind = if named(|p| &p.headers, name) {
            PartKind::Header
        } else if named(|p| &p.footers, name) {
            PartKind::Footer
        } else if name.starts_with("edn") {
            PartKind::Endnote
        } else if name.starts_with("ftn") {
            PartKind::Footnote
        } else {
            continue;
        };
        if let Some(part) = load(&found.parts[name]) {
            let blocks = taken(doc, part, n);
            parts.insert(name.clone(), doc.add_part(kind, blocks));
        }
    }
    let next = numbering.abstracts.iter().map(|a| a.id).chain(numbering.nums.iter().map(|n| n.id)).max().unwrap_or(0) + 1;
    let mut f = Finish { lists: Vec::new(), nums: Vec::new(), next, counting: HashMap::new(), notes: parts.clone(), starts: Vec::new() };
    f.blocks(&mut doc.body, 0);
    for part in doc.parts.values_mut() {
        f.blocks(&mut part.blocks, 0);
    }
    numbering.abstracts.append(&mut f.lists);
    numbering.nums.append(&mut f.nums);
    for (of, n) in f.starts {
        if let Some(num) = numbering.nums.iter_mut().find(|x| x.id == of.num) {
            num.start_overrides.retain(|(l, _)| *l != of.level);
            num.start_overrides.push((of.level, n));
        }
    }
    doc.numbering = Arc::new(numbering);
    sections(doc, found, &parts);
}

/// The blocks of a header, footer or note, its pictures now `doc`'s.
fn taken(doc: &mut Document, mut part: Document, n: usize) -> Blocks {
    fn renamed(blocks: &mut Blocks, n: usize) {
        for b in blocks {
            match Arc::make_mut(b) {
                Block::Para(p) => {
                    // Its lists are the text's own, which has no numbers for them.
                    p.props.numbering = None;
                    for o in &mut p.objects {
                        if let InlineObject::Image { media, .. } = o {
                            *media = format!("part{n}-{media}");
                        }
                    }
                }
                Block::Table(t) => t.rows.iter_mut().flat_map(|r| &mut r.cells).for_each(|c| renamed(&mut c.blocks, n)),
            }
        }
    }
    doc.media.extend(std::mem::take(&mut part.media).into_iter().map(|(name, data)| (format!("part{n}-{name}"), data)));
    let mut blocks = std::mem::take(&mut part.body);
    renamed(&mut blocks, n);
    blocks
}

/// The sections: their pages, and their headers and footers.
fn sections(doc: &mut Document, found: &Found, parts: &HashMap<String, u32>) {
    let set = |names: &[Option<String>; 3]| {
        let [default, first, even] = names.each_ref().map(|n| n.as_ref().and_then(|n| parts.get(n).copied()));
        HeaderSet { default, first, even }
    };
    let of = |n: usize| -> Option<SectionProps> {
        let (page, goes_on) = found.sections.get(n)?;
        let page = &found.pages.get((*page)?)?.1;
        let start = if *goes_on { SectionStart::Continuous } else { SectionStart::NextPage };
        Some(SectionProps { start, headers: set(&page.headers), footers: set(&page.footers), ..page.props.clone() })
    };
    let mut n = 0;
    let mut k = 0;
    while k < doc.body.len() {
        let is_mark = matches!(&*doc.body[k], Block::Para(p) if p.text.starts_with(SECTION));
        if !is_mark {
            k += 1;
            continue;
        }
        let section = of(n).map(Box::new);
        n += 1;
        let before = k.checked_sub(1).and_then(|i| doc.body.get_mut(i)).map(Arc::make_mut);
        match before {
            // The last paragraph of a section says what the section is like.
            Some(Block::Para(p)) if p.section.is_none() => {
                p.section = section;
                doc.body.remove(k);
            }
            _ => {
                let mut p = Paragraph::new();
                p.section = section;
                doc.body[k] = Arc::new(Block::Para(p));
                k += 1;
            }
        }
    }
    if let Some(last) = of(n) {
        doc.last_section = last;
    }
    if found.pages.iter().any(|(_, p)| p.headers[2].is_some() || p.footers[2].is_some()) {
        doc.settings.even_odd_headers = true;
    }
}

impl Finish {
    fn blocks(&mut self, blocks: &mut Blocks, depth: usize) {
        for b in blocks {
            match Arc::make_mut(b) {
                Block::Para(p) => {
                    if p.text.contains(|c| ('\u{F8E0}'..='\u{F8EF}').contains(&c)) {
                        self.para(p);
                    }
                }
                Block::Table(t) if depth < DEEPEST => t.rows.iter_mut().flat_map(|r| &mut r.cells).for_each(|c| self.blocks(&mut c.blocks, depth + 1)),
                Block::Table(_) => {}
            }
        }
    }

    fn para(&mut self, p: &mut Paragraph) {
        // From the end, so that what is changed moves nothing still to be looked at.
        while let Some((at, c)) = p.text.char_indices().rev().find(|(_, c)| ('\u{F8E0}'..='\u{F8EF}').contains(c) && *c != SECTION) {
            let len = c.len_utf8();
            let props = p.props_of_char(at).clone();
            let mark = |other: char| p.text[..at].rfind(other).map(|from| (from, p.text[from + other.len_utf8()..at].to_string()));
            if let Some((_, name)) = FIELDS.iter().find(|(f, _)| *f == c) {
                let field = InlineObject::Field { instr: (*name).into(), result: "1".into(), locked: false, dirty: false, code: false, form: String::new() };
                if p.delete(at, at + len).is_err() || p.insert_object(at, field, &props).is_err() {
                    return;
                }
            } else if c == TAB {
                if p.delete(at, at + len).is_err() || p.insert_text(at, "\t", &props).is_err() {
                    return;
                }
            } else {
                let found = mark(if c == LABEL_END { LABEL } else { c });
                let (from, inside) = found.unwrap_or((at, String::new()));
                if p.delete(from, at + len).is_err() {
                    return;
                }
                match c {
                    LABEL_END => {
                        let spaces = p.text[from..].len() - p.text[from..].trim_start_matches([' ', '\u{A0}']).len();
                        if spaces > 0 && p.delete(from, from + spaces).is_err() {
                            return;
                        }
                        self.item(p, &inside, props);
                    }
                    START => {
                        if let (Some(of), Ok(n)) = (p.props.numbering, inside.parse()) {
                            self.starts.push((of, n));
                        }
                    }
                    NOTE => {
                        let (name, own) = inside.split_once('|').unwrap_or((&inside, ""));
                        let kind = if name.starts_with("edn") { NoteKind::Endnote } else { NoteKind::Footnote };
                        if let Some(id) = self.notes.get(name) {
                            let note = InlineObject::NoteRef { kind, id: *id, custom: own.to_string() };
                            if p.insert_object(from, note, &props).is_err() {
                                return;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        p.touch();
    }

    /// Makes `p` an item of the list its label says: `list` as `mso-list` names it, a font and the label.
    fn item(&mut self, p: &mut Paragraph, label: &str, look: CharProps) {
        let mut parts = label.splitn(3, '|');
        let (Some(list), Some(font), Some(label)) = (parts.next(), parts.next(), parts.next()) else { return };
        let mut words = list.split_whitespace();
        let (name, mut level) = (words.next().unwrap_or("l0"), 0);
        for w in words {
            if let Some(n) = w.to_ascii_lowercase().strip_prefix("level").and_then(|n| n.parse::<usize>().ok()) {
                level = n.clamp(1, 9) - 1;
            }
        }
        let mut now = self.counting.get(name).cloned().unwrap_or_default();
        let (format, text, value, look) = match numbered(label, &now, level) {
            Some((format, text, value)) => (format, text, value, CharProps { font: look.font.clone(), size: look.size, color: look.color, bold: look.bold, italic: look.italic, ..CharProps::default() }),
            None => {
                // The bullets of Word's symbol fonts are kept as the readers of its other files give them.
                let symbol = ["symbol", "wingdings", "wingdings 2", "wingdings 3", "webdings"].contains(&font.to_ascii_lowercase().as_str());
                let text = label.chars().map(|c| if symbol && u32::from(c) < 0x100 { char::from_u32(0xF000 + u32::from(c)).unwrap_or(c) } else { c }).collect();
                (NumFormat::Bullet, text, 0, CharProps { font: (!font.is_empty()).then(|| font.to_string()), size: look.size, color: look.color, ..CharProps::default() })
            }
        };
        let left = p.props.indent_left.unwrap_or(0.0);
        let hanging = -p.props.indent_first.unwrap_or(0.0);
        let same = now.levels[level].as_ref().is_some_and(|l| l.format == format && l.text == text);
        let goes_on = format == NumFormat::Bullet || value == if now.at[level] == 0 { now.levels[level].as_ref().map_or(value, |l| l.start) } else { now.at[level] + 1 };
        if now.num == 0 || now.levels[level].is_some() && !same || !goes_on {
            now.num = self.next;
            self.next += 1;
            // The levels above go on from the numbers they are at.
            for (l, at) in now.levels.iter_mut().zip(now.at) {
                if let Some(l) = l {
                    l.start = at.max(1);
                }
            }
            now.levels[level] = None;
            self.nums.push(Num { id: now.num, abstract_id: now.num, ..Num::default() });
            self.lists.push(AbstractNum { id: now.num, multi_level_type: Some("multilevel".into()), ..AbstractNum::default() });
        }
        now.levels[level].get_or_insert_with(|| Level { start: value.max(1), format, text, indent: left, hanging, chr: look, ..Level::default() });
        now.at[level] = value.max(1);
        now.at[level + 1..].fill(0);
        if let Some(l) = self.lists.iter_mut().find(|l| l.id == now.num) {
            l.levels = now.levels.iter().enumerate().map(|(i, l)| l.clone().unwrap_or_else(|| Level { text: format!("%{}.", i + 1), ..Level::default() })).collect();
        }
        p.props.numbering = Some(NumRef { num: now.num, level: level as u8 });
        self.counting.insert(name.to_string(), now);
    }
}

/// How a label counts: its kind of number, what stands round it (`%1.%2)`) and its number. `None`: a bullet.
fn numbered(label: &str, now: &Counting, level: usize) -> Option<(NumFormat, String, u32)> {
    let is_part = |c: char| c.is_ascii_alphanumeric();
    let end = label.rfind(is_part)? + 1;
    let from = label[..end].rfind(|c| !is_part(c)).map_or(0, |i| i + label[i..].chars().next().map_or(1, char::len_utf8));
    let own = &label[from..end];
    let known = now.levels[level].as_ref().map(|l| l.format);
    let (format, value) = if own.bytes().all(|b| b.is_ascii_digit()) {
        (if own.len() > 1 && own.starts_with('0') { NumFormat::DecimalZero } else { NumFormat::Decimal }, own.parse().ok()?)
    } else {
        let upper = own.bytes().all(|b| b.is_ascii_uppercase());
        if !upper && !own.bytes().all(|b| b.is_ascii_lowercase()) {
            return None;
        }
        let (letters, romans) = if upper { (NumFormat::UpperLetter, NumFormat::UpperRoman) } else { (NumFormat::LowerLetter, NumFormat::LowerRoman) };
        let roman = roman(own).map(|n| (romans, n));
        let first = own.bytes().next()?.to_ascii_lowercase();
        let letter = own.bytes().all(|b| b.to_ascii_lowercase() == first).then(|| (letters, (own.len() as u32 - 1) * 26 + u32::from(first - b'a') + 1));
        let next = now.at[level] + 1;
        match (roman, letter) {
            // "i" is a letter where letters come to it, and the first Roman number elsewhere.
            (Some(r), Some(l)) if known == Some(l.0) || (known.is_none() && r.1 != 1 && l.1 == next) => l,
            (Some(r), _) => r,
            (None, Some(l)) => l,
            (None, None) => return None,
        }
    };
    // Word's round bullet is the letter o, alone.
    if label == "o" {
        return None;
    }
    // The numbers of the levels above, before it.
    let mut before = String::new();
    let mut rest = &label[..from];
    let mut above = Vec::new();
    while let Some(i) = rest.find(|c: char| c.is_ascii_digit()) {
        let len = rest[i..].find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len() - i);
        above.push((rest[..i].to_string(), rest[i..i + len].to_string()));
        rest = &rest[i + len..];
    }
    let count = above.len();
    for (n, (text, number)) in above.into_iter().enumerate() {
        before.push_str(&text);
        match (level + n).checked_sub(count) {
            Some(l) if now.levels[l].is_some() && number.parse() == Ok(now.at[l]) => before.push_str(&format!("%{}", l + 1)),
            _ => before.push_str(&number),
        }
    }
    before.push_str(rest);
    Some((format, format!("{before}%{}{}", level + 1, &label[end..]), value))
}

fn roman(s: &str) -> Option<u32> {
    let mut sum = 0;
    let mut last = 0;
    for b in s.bytes().rev() {
        let v = match b.to_ascii_lowercase() {
            b'i' => 1,
            b'v' => 5,
            b'x' => 10,
            b'l' => 50,
            b'c' => 100,
            b'd' => 500,
            b'm' => 1000,
            _ => return None,
        };
        if v < last { sum -= v } else { sum += v }
        last = last.max(v);
    }
    Some(sum)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_say_how_their_list_counts() {
        let mut now = Counting::default();
        assert_eq!(numbered("1.", &now, 0), Some((NumFormat::Decimal, "%1.".into(), 1)));
        assert_eq!(numbered("(iv)", &now, 0), Some((NumFormat::LowerRoman, "(%1)".into(), 4)));
        assert_eq!(numbered("bb)", &now, 0), Some((NumFormat::LowerLetter, "%1)".into(), 28)));
        assert_eq!(numbered("o", &now, 0), None);
        assert_eq!(numbered("\u{B7}", &now, 0), None);
        now.levels[0] = Some(Level::default());
        now.at[0] = 3;
        assert_eq!(numbered("3.2.", &now, 1), Some((NumFormat::Decimal, "%1.%2.".into(), 2)));
        // Letters that have come to i, c and d are not Roman numbers.
        now.levels[1] = Some(Level { format: NumFormat::LowerLetter, ..Level::default() });
        now.at[1] = 8;
        assert_eq!(numbered("i.", &now, 1), Some((NumFormat::LowerLetter, "%2.".into(), 9)));
    }

    #[test]
    fn broken_pages_are_read_to_their_end() {
        for text in ["<", "<p style='", "<!--[if supportFields]><span style='mso-element:field-separator'>", "<![if !supportFootnotes]>x", "<style>@page {", "</td></ol></thead>", "<div style='mso-element:header'>", "<span style='mso-list:Ignore'>1."] {
            prepare(text);
        }
        assert_eq!(attr("<p a = 'x' style=\"b:c\">", "style").as_deref(), Some("b:c"));
        assert_eq!(attr("<p align=left>", "style"), None);
    }
}
