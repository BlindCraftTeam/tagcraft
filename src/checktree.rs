//! The checker's results arranged as a tree: PDF/UA (basic
//! requirements, logical structure, metadata and settings), WCAG by principle, guideline and
//! success criterion, and Quality, with a count on every row and each finding listed under the
//! check it belongs to. The outline is check_tree.txt; which check a finding belongs to comes
//! from check_captions.rs. WCAG rows list the PDF/UA checks that decide each success criterion,
//! so they count the same findings.

use crate::checks::{CheckSet, Report};

const OUTLINE: &str = include_str!("check_tree.txt");

#[derive(Clone, Debug)]
pub struct Row {
    pub depth: usize,
    pub caption: String,
    pub count: usize,
    /// Findings listed under this check (leaf rows only), with the tag and page they point at.
    pub findings: Vec<Finding>,
    pub leaf: bool,
}

#[derive(Clone, Debug)]
pub struct Finding {
    pub msg: String,
    /// The finding's index in Report::issues.
    #[allow(dead_code)]
    pub issue: usize,
}

/// Does `msg` (perhaps with a " (detail)" TagCraft adds) match the message `pat`
/// (where {0}, {1}... stand for any text)?
fn matches(pat: &str, msg: &str) -> bool {
    fn m(pat: &str, msg: &str) -> bool {
        let parts: Vec<&str> = split_placeholders(pat);
        if parts.len() == 1 {
            return pat == msg;
        }
        let mut rest = msg;
        for (i, p) in parts.iter().enumerate() {
            if i == 0 {
                match rest.strip_prefix(p) {
                    Some(r) => rest = r,
                    None => return false,
                }
            } else if i == parts.len() - 1 {
                return rest.ends_with(p);
            } else {
                match rest.find(p) {
                    Some(k) => rest = &rest[k + p.len()..],
                    None => return false,
                }
            }
        }
        true
    }
    if m(pat, msg) {
        return true;
    }
    // TagCraft adds a detail in brackets at the end (a font name, a count): try without it
    let mut s = msg.trim_end();
    while s.ends_with(')') {
        match s.rfind(" (") {
            Some(k) => {
                s = s[..k].trim_end();
                if m(pat, s) {
                    return true;
                }
            }
            None => break,
        }
    }
    false
}

fn split_placeholders(pat: &str) -> Vec<&str> {
    let mut parts = vec![];
    let mut rest = pat;
    while let Some(a) = rest.find('{') {
        match rest[a..].find('}') {
            Some(b) if rest[a + 1..a + b].chars().all(|c| c.is_ascii_digit()) && b > 1 => {
                parts.push(&rest[..a]);
                rest = &rest[a + b + 1..];
            }
            _ => break,
        }
    }
    parts.push(rest);
    parts
}

/// A finding's message without TagCraft's added detail.
pub fn original_text(msg: &str) -> String {
    for (pat, _) in crate::check_captions::MESSAGE_CAPTIONS {
        if split_placeholders(pat).len() == 1 && matches(pat, msg) {
            return pat.to_string();
        }
    }
    msg.to_string()
}

/// The captions a finding message belongs to.
pub fn captions_of(msg: &str) -> Vec<&'static str> {
    crate::check_captions::MESSAGE_CAPTIONS.iter().filter(|(p, _)| matches(p, msg)).map(|(_, c)| *c).collect()
}

/// The full tree, in order. With `ai` false the AI-assisted group (which
/// TagCraft doesn't have) is left out.
pub fn rows(report: &Report, ai: bool) -> (Vec<Row>, Vec<usize>) {
    // outline: (depth, caption)
    let outline: Vec<(usize, &str)> = OUTLINE.lines().filter(|l| !l.trim().is_empty()).map(|l| ((l.len() - l.trim_start().len()) / 2, l.trim())).collect();
    let mut rows: Vec<Row> = vec![];
    let mut used = vec![false; report.issues.len()];
    // captions of the PDF/UA part: WCAG takes their findings from PDF/UA, not from TagCraft's
    // own WCAG copies
    let mut pdfua_caps = std::collections::HashSet::new();
    let mut sec = "";
    for (d, c) in &outline {
        if *d == 0 {
            sec = c;
        } else if sec == "PDF/UA" {
            pdfua_caps.insert(*c);
        }
    }
    // each finding's checks and wording, looked up once
    let caps: Vec<Vec<&str>> = report.issues.iter().map(|i| captions_of(&i.msg)).collect();
    let texts: Vec<String> = report.issues.iter().map(|i| original_text(&i.msg)).collect();
    let mut section = "";
    for (i, (depth, cap)) in outline.iter().enumerate() {
        if *depth == 0 {
            section = cap;
        }
        if !ai && section == "AI-assisted check" {
            continue;
        }
        let leaf = outline.get(i + 1).map(|(d, _)| d <= depth).unwrap_or(true);
        let mut findings = vec![];
        if leaf && *depth > 0 {
            for (k, iss) in report.issues.iter().enumerate() {
                let fits_set = match section {
                    "PDF/UA" => iss.set == CheckSet::PdfUa,
                    "Quality" => iss.set == CheckSet::Quality,
                    // WCAG: the PDF/UA findings of the checks under each criterion, plus
                    // WCAG's own checks (contrast)
                    "WCAG" => iss.set == CheckSet::PdfUa || (iss.set == CheckSet::Wcag && !caps[k].iter().any(|c| pdfua_caps.contains(c))),
                    _ => false,
                };
                if fits_set && caps[k].contains(cap) {
                    findings.push(Finding { msg: texts[k].clone(), issue: k });
                    used[k] = true;
                }
            }
        }
        rows.push(Row { depth: *depth, caption: cap.to_string(), count: findings.len(), findings, leaf });
    }
    // group counts: the sum of their leaves
    for i in (0..rows.len()).rev() {
        if !rows[i].leaf {
            let d = rows[i].depth;
            let mut sum = 0;
            for r in rows.iter().skip(i + 1) {
                if r.depth <= d {
                    break;
                }
                if r.leaf {
                    sum += r.count;
                }
            }
            rows[i].count = sum;
        }
    }
    let unmapped: Vec<usize> = (0..report.issues.len()).filter(|k| !used[*k] && report.issues[*k].set != CheckSet::Wcag).collect();
    (rows, unmapped)
}

/// The tree as text (caption | count, findings below).
pub fn text(report: &Report) -> String {
    let (rows, unmapped) = rows(report, false);
    let mut s = String::new();
    for r in &rows {
        s.push_str(&format!("{}{} | {}\n", "  ".repeat(r.depth), r.caption, r.count));
        for f in &r.findings {
            s.push_str(&format!("{}{}\n", "  ".repeat(r.depth + 1), f.msg));
        }
    }
    for k in unmapped {
        let i = &report.issues[k];
        s.push_str(&format!("(not in the tree) [{}] {} / {}: {}\n", i.set.label(), i.group, i.check, i.msg));
    }
    s
}

#[cfg(test)]
mod tests {
    /// Matching each finding with the known messages is the slow part, so it is done once for each
    /// finding, not once for each check (which took minutes on a long report).
    #[test]
    fn a_long_report_is_listed_quickly() {
        let doc = crate::model::PdfDoc::load(crate::sample::sample_pdf(), None).unwrap();
        let mut report = crate::checks::run(&doc, Default::default());
        let one = super::rows(&report, false).0[0].count;
        assert!(one > 0);
        let some = report.issues.clone();
        while report.issues.len() < 2000 {
            report.issues.extend(some.iter().cloned());
        }
        let start = std::time::Instant::now();
        let rows = super::rows(&report, false).0;
        let took = start.elapsed();
        assert_eq!(rows[0].count, one * report.issues.len() / some.len());
        assert!(took.as_secs() < 3, "{} findings took {took:?}", report.issues.len());
    }
}
