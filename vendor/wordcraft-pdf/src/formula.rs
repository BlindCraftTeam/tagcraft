//! TagCraft: an equation in one line of text, for its `Formula` tag's alternative text. It uses the
//! signs of mathematics and no words, so it is right in a document of any language.

use wordcraft_doc::math::{FracKind, MNode, Math};

/// Parts inside parts past this depth are left out.
const MAX_DEPTH: usize = 40;

/// `math` as text; `linear` (the text the document keeps for it) when it has no parts to read.
pub(crate) fn as_text(math: &Math, linear: &str) -> String {
    let text = join(&math.nodes, 0);
    let text = if text.trim().is_empty() { linear } else { &text };
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn join(nodes: &[MNode], depth: usize) -> String {
    if depth > MAX_DEPTH {
        return String::new();
    }
    nodes.iter().map(|n| node(n, depth + 1)).collect()
}

/// `nodes` as one operand: in brackets unless it is a single number, word or bracketed part.
fn one(nodes: &[MNode], depth: usize) -> String {
    let text = join(nodes, depth);
    let text = text.trim();
    let single = matches!(nodes, [MNode::Delim { beg: Some(_), end: Some(_), .. }]);
    let number = !text.is_empty() && text.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ',');
    if single || number || text.chars().count() < 2 || (nodes.len() == 1 && text.chars().all(char::is_alphabetic)) { text.into() } else { format!("({text})") }
}

/// What is raised or lowered: `²` and `³` as the characters every screen reader has a word for.
fn raised(nodes: &[MNode], depth: usize) -> String {
    match join(nodes, depth).trim() {
        "" => String::new(),
        "2" => "²".into(),
        "3" => "³".into(),
        primes if primes.chars().all(|c| matches!(c, '′' | '″' | '‴' | '\'')) => primes.into(),
        _ => format!("^{}", one(nodes, depth)),
    }
}

fn lowered(nodes: &[MNode], depth: usize) -> String {
    let text = one(nodes, depth);
    if text.is_empty() { text } else { format!("_{text}") }
}

/// A mark over or under `nodes`: on the letter when there is one, else after the brackets.
fn marked(nodes: &[MNode], mark: char, depth: usize) -> String {
    format!("{}{mark}", one(nodes, depth))
}

fn node(n: &MNode, depth: usize) -> String {
    let d = depth;
    match n {
        // invisible signs (a function applied, a multiplication) and alignment marks have no sound
        MNode::Run(r) => r.text.chars().filter(|c| !matches!(c, '\u{2061}'..='\u{2064}' | '\u{200B}') && (*c != '&' || r.nor)).collect(),
        MNode::Frac { kind: FracKind::NoBar, num, den } => format!("{}, {}", join(num, d), join(den, d)),
        MNode::Frac { num, den, .. } => format!("{}/{}", one(num, d), one(den, d)),
        MNode::Script { kind: wordcraft_doc::math::ScriptKind::Pre, base, sub, sup } => format!("{}{}{}", lowered(sub, d), raised(sup, d), join(base, d)),
        MNode::Script { base, sub, sup, .. } => format!("{}{}{}", one(base, d), lowered(sub, d), raised(sup, d)),
        MNode::Rad { deg, deg_hide, e } => match join(deg, d).trim() {
            "" | "2" => format!("√{}", one(e, d)),
            _ if *deg_hide => format!("√{}", one(e, d)),
            "3" => format!("∛{}", one(e, d)),
            "4" => format!("∜{}", one(e, d)),
            deg => format!("√[{deg}]{}", one(e, d)),
        },
        MNode::Nary { chr, sub_hide, sup_hide, sub, sup, e, .. } => {
            let low = if *sub_hide { String::new() } else { lowered(sub, d) };
            let high = if *sup_hide { String::new() } else { raised(sup, d) };
            format!(" {chr}{low}{high} {}", join(e, d))
        }
        MNode::Delim { beg, end, sep, elems, .. } => {
            let sep = sep.map_or_else(|| "|".to_string(), String::from);
            let inside = elems.iter().map(|e| join(e, d)).collect::<Vec<_>>().join(&sep);
            format!("{}{inside}{}", beg.map(String::from).unwrap_or_default(), end.map(String::from).unwrap_or_default())
        }
        MNode::Func { name, e } => format!(" {} {}", join(name, d), join(e, d)),
        MNode::Lim { upper, e, lim } => format!("{}{}", join(e, d), if *upper { raised(lim, d) } else { lowered(lim, d) }),
        MNode::Acc { chr, e } => marked(e, *chr, d),
        MNode::Bar { top, e } => marked(e, if *top { '\u{0305}' } else { '\u{0332}' }, d),
        MNode::BorderBox { e, .. } | MNode::Boxed { e } => join(e, d),
        // room in the line (the layout's own sign for it) says nothing
        MNode::GroupChr { chr: '\u{3}', .. } => String::new(),
        // a brace only holds together what it is over; an arrow says something
        MNode::GroupChr { chr, e, .. } if matches!(chr, '\u{2190}'..='\u{21FF}' | '\u{27F0}'..='\u{27FF}') => match join(e, d).trim() {
            "" => format!(" {chr} "),
            text => format!(" {chr}^({text}) "),
        },
        MNode::GroupChr { e, .. } => join(e, d),
        MNode::EqArr { rows } => rows.iter().map(|r| join(r, d)).collect::<Vec<_>>().join("; "),
        MNode::Matrix { rows, .. } => {
            let rows: Vec<String> = rows.iter().map(|r| r.iter().map(|c| join(c, d)).collect::<Vec<_>>().join(", ")).collect();
            format!("[{}]", rows.join("; "))
        }
        MNode::Phant { show, e, .. } => if *show { join(e, d) } else { String::new() },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wordcraft_doc::math::{MRun, ScriptKind};

    fn run(text: &str) -> MNode {
        MNode::Run(MRun { text: text.into(), ..MRun::default() })
    }

    fn said(nodes: Vec<MNode>) -> String {
        as_text(&Math { nodes, ..Math::default() }, "kept")
    }

    fn sup(base: &str, sup: &str) -> MNode {
        MNode::Script { kind: ScriptKind::Sup, base: vec![run(base)], sub: vec![], sup: vec![run(sup)] }
    }

    #[test]
    fn an_equation_reads_in_one_line() {
        let root = MNode::Rad { deg: vec![], deg_hide: true, e: vec![sup("b", "2"), run("-4ac")] };
        let roots = MNode::Frac { kind: FracKind::Bar, num: vec![run("-b±"), root], den: vec![run("2a")] };
        assert_eq!(said(vec![run("x="), roots]), "x=(-b±√(b²-4ac))/(2a)");
        let sum = MNode::Nary { chr: '∑', lim_loc: None, grow: false, sub_hide: false, sup_hide: false, sub: vec![run("i=1")], sup: vec![run("n")], e: vec![sup("i", "k+1")] };
        assert_eq!(said(vec![run("s="), sum]), "s= ∑_(i=1)^n i^(k+1)");
        let table = MNode::Matrix { rows: vec![vec![vec![run("a")], vec![run("b")]], vec![vec![run("c")], vec![run("d")]]], col_jc: vec![] };
        assert_eq!(said(vec![run("A="), table]), "A=[a, b; c, d]");
        assert_eq!(said(vec![MNode::Frac { kind: FracKind::Bar, num: vec![run("1")], den: vec![run("12")] }]), "1/12");
        assert_eq!(said(vec![]), "kept");
    }

    #[test]
    fn parts_past_the_limit_are_left_out() {
        let deep = (0..200).fold(run("x"), |e, _| MNode::Boxed { e: vec![e] });
        assert_eq!(said(vec![deep]), "kept");
    }
}
