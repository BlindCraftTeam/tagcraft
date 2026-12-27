//! Lists, found among a page's lines of text: lines that start with a bullet, or with numbers or
//! letters that follow each other, with the lines set in under them. Used by Tag Text
//! Automatically.

/// The bullet or number an item starts with.
#[derive(Clone, Debug, PartialEq)]
pub struct Marker {
    /// How many bytes of the text it takes.
    pub len: usize,
    kind: Kind,
}

#[derive(Clone, Debug, PartialEq)]
enum Kind {
    Bullet(char),
    /// What stands before and after the number, and what it can be: "i" is a letter or a roman
    /// numeral.
    Number { open: Option<char>, close: char, values: Vec<(Style, u32)> },
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Style {
    Decimal,
    LowerAlpha,
    UpperAlpha,
    LowerRoman,
    UpperRoman,
}

/// Characters used only as bullets, which make a list of one item too.
const BULLETS: &str = "•◦▪▫‣⁃●○■□➢►✓✔";
/// Characters that are often something else at the start of a line.
const MAYBE: &str = "-–*·";

fn roman(t: &str) -> Option<u32> {
    let digit = |c: char| Some(match c { 'i' => 1, 'v' => 5, 'x' => 10, 'l' => 50, 'c' => 100, _ => return None });
    let v: Vec<u32> = t.chars().map(digit).collect::<Option<_>>()?;
    let n = v.iter().enumerate().map(|(k, d)| if v.get(k + 1).is_some_and(|n| n > d) { -(*d as i64) } else { *d as i64 }).sum::<i64>();
    // written the usual way only ("iv", not "iiii")
    let mut left = n.max(0) as u32;
    let mut usual = String::new();
    for (w, s) in [(100, "c"), (90, "xc"), (50, "l"), (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")] {
        while left >= w {
            left -= w;
            usual.push_str(s);
        }
    }
    (usual == t).then_some(n as u32)
}

/// The bullet or number `text` starts with, when a space or nothing comes after it: "•", "1.",
/// "2)", "(iv)", "[3]", "b.".
pub fn marker(text: &str) -> Option<Marker> {
    let first = text.chars().next()?;
    let ends = |len: usize| text[len..].chars().next().is_none_or(char::is_whitespace);
    if BULLETS.contains(first) || MAYBE.contains(first) {
        // a bullet can stand right against its text
        let len = first.len_utf8();
        return (BULLETS.contains(first) || ends(len)).then_some(Marker { len, kind: Kind::Bullet(first) });
    }
    let open = matches!(first, '(' | '[').then_some(first);
    let from = open.map_or(0, char::len_utf8);
    let to = from + text[from..].find(|c: char| !c.is_ascii_alphanumeric())?;
    let (inner, close) = (&text[from..to], text[to..].chars().next()?);
    let paired = match open {
        Some('(') => close == ')',
        Some(_) => close == ']',
        None => matches!(close, '.' | ')'),
    };
    if !paired || !ends(to + 1) || inner.is_empty() || inner.len() > 5 {
        return None;
    }
    let mut values = vec![];
    if inner.chars().all(|c| c.is_ascii_digit()) && inner.len() <= 3 {
        values.push((Style::Decimal, inner.parse().ok()?));
    } else if inner.chars().all(|c| c.is_ascii_alphabetic()) {
        let low = inner.to_ascii_lowercase();
        let (alpha, rom) = if inner == low { (Style::LowerAlpha, Style::LowerRoman) } else if inner == inner.to_ascii_uppercase() { (Style::UpperAlpha, Style::UpperRoman) } else { return None };
        if low.len() == 1 {
            values.push((alpha, low.as_bytes()[0] as u32 - 96));
        }
        if let Some(n) = roman(&low) {
            values.push((rom, n));
        }
    }
    (!values.is_empty()).then_some(Marker { len: to + 1, kind: Kind::Number { open, close, values } })
}

impl Marker {
    /// Whether an item marked `next` can come right after one marked like this.
    pub fn then(&self, next: &Marker) -> bool {
        match (&self.kind, &next.kind) {
            (Kind::Bullet(a), Kind::Bullet(b)) => a == b,
            (Kind::Number { open: o1, close: c1, values: a }, Kind::Number { open: o2, close: c2, values: b }) => o1 == o2 && c1 == c2 && a.iter().any(|(s, n)| b.contains(&(*s, n + 1))),
            _ => false,
        }
    }

    /// A real bullet, not a number, a dash or a star.
    pub fn bullet(&self) -> bool {
        matches!(self.kind, Kind::Bullet(c) if BULLETS.contains(c))
    }

    /// PDF's name for the numbering of a list that starts with it (`next`: its second marker,
    /// which tells the letter i from the numeral).
    pub fn numbering(&self, next: Option<&Marker>) -> &'static str {
        match &self.kind {
            Kind::Bullet('◦' | '○') => "Circle",
            Kind::Bullet('▪' | '▫' | '■' | '□') => "Square",
            Kind::Bullet(_) => "Disc",
            Kind::Number { values, .. } => {
                let goes_on = |(s, n): &&(Style, u32)| next.is_none_or(|m| matches!(&m.kind, Kind::Number { values, .. } if values.contains(&(*s, n + 1))));
                // "i" alone starts roman numerals more often than it is the ninth letter
                let style = values.iter().filter(goes_on).min_by_key(|v| v.1).or(values.first()).map(|v| v.0);
                match style {
                    Some(Style::LowerAlpha) => "LowerAlpha",
                    Some(Style::UpperAlpha) => "UpperAlpha",
                    Some(Style::LowerRoman) => "LowerRoman",
                    Some(Style::UpperRoman) => "UpperRoman",
                    _ => "Decimal",
                }
            }
        }
    }
}

/// What finding lists needs to know of a line of text.
#[derive(Clone, Debug, Default)]
pub struct Line {
    /// The page's column it is in.
    pub column: u16,
    pub top: f64,
    pub bottom: f64,
    pub x0: f64,
    pub x1: f64,
    /// Its marker, where the marker ends, and where the text after it starts.
    pub label: Option<(Marker, f64, f64)>,
    /// It can't be part of a list: a heading, a table's cell, a form's line.
    pub never: bool,
    /// All of it is bold.
    pub bold: bool,
    pub lower_start: bool,
    pub ends_sentence: bool,
    /// A star stands before a word inside it.
    pub starred: bool,
}

/// A list: the list and item it is in, its items' first lines, and whether it goes on with a
/// list on the page before (its place in `carried`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct List {
    pub inside: Option<(usize, usize)>,
    pub items: Vec<usize>,
    pub goes_on: Option<usize>,
}

struct Open {
    list: usize,
    item: usize,
    x0: f64,
    marker_end: f64,
    body: f64,
    marker: Marker,
    /// Its items' next lines go back to the marker's place, so a line set in starts a paragraph.
    hangs: bool,
}

/// The lists among a page's lines (in reading order), and for each line the list and item it
/// belongs to. `carried`: the last markers of the lists the page before ended in, outermost
/// first.
pub fn find(lines: &[Line], carried: &[Marker]) -> (Vec<List>, Vec<Option<(usize, usize)>>) {
    let mut lines = lines.to_vec();
    loop {
        let (lists, of, not) = look(&lines, carried);
        if not.is_empty() {
            return (lists, of);
        }
        // what looked like a number but starts no list ("Y. Bengio" at the start of a line) is
        // text, and may go on with the item above it
        for k in not {
            lines[k].label = None;
        }
    }
}

/// `find`'s one look at the lines: also returns the lines whose markers turned out to start no
/// list.
fn look(lines: &[Line], carried: &[Marker]) -> (Vec<List>, Vec<Option<(usize, usize)>>, Vec<usize>) {
    let mut lists: Vec<List> = vec![];
    let mut of: Vec<Option<(usize, usize)>> = vec![None; lines.len()];
    let mut open: Vec<Open> = vec![];
    let mut moved = 0.0; // how far the lists open now moved across, from one column to the next
    for (k, l) in lines.iter().enumerate() {
        if l.never {
            open.clear();
            continue;
        }
        let height = (l.top - l.bottom).max(1.0);
        let before = k.checked_sub(1).map(|p| &lines[p]);
        let new_column = before.is_some_and(|p| p.column != l.column || l.top > p.top + 0.5 * height);
        let gap = before.map_or(0.0, |p| if new_column { 0.0 } else { p.bottom - l.top });
        if let Some((m, end, body)) = &l.label {
            // the next item of a list that is open, the innermost first
            let next = open.iter().rposition(|o| {
                let near = |a: f64, b: f64| (a + moved - b).abs() < 3.0;
                o.marker.then(m) && (new_column || near(o.x0, l.x0) || near(o.body, *body) || near(o.marker_end, *end)) && gap < 3.0 * height
            });
            if let Some(n) = next {
                if new_column {
                    moved = l.x0 - open[n].x0;
                }
                open.truncate(n + 1);
                let o = &mut open[n];
                lists[o.list].items.push(k);
                o.item += 1;
                (o.marker, o.x0, o.marker_end, o.body) = (m.clone(), l.x0 - moved, end - moved, body - moved);
                of[k] = Some((o.list, o.item));
                continue;
            }
            // a list inside the item above it, or a new one
            while open.last().is_some_and(|o| new_column || l.x0 - moved < o.x0 + 3.0 || gap >= 2.0 * height) {
                open.pop();
            }
            if open.is_empty() {
                moved = 0.0;
            }
            let goes_on = if k == 0 { carried.iter().rposition(|c| c.then(m)) } else { None };
            lists.push(List { inside: open.last().map(|o| (o.list, o.item)), items: vec![k], goes_on });
            of[k] = Some((lists.len() - 1, 0));
            open.push(Open { list: lists.len() - 1, item: 0, x0: l.x0 - moved, marker_end: end - moved, body: body - moved, marker: m.clone(), hangs: false });
            continue;
        }
        let Some(p) = before else { continue };
        let x = l.x0 - moved;
        let at = if new_column {
            // the end of a sentence begun in the column before
            (l.lower_start && !p.ends_sentence).then(|| open.len().wrapping_sub(1))
        } else {
            // set in as an item's text is, or straight under it as the text runs on
            let close = gap < 1.8 * height;
            let runs_on = gap < 0.8 * height;
            // a line that starts nearer the marker's place than the text's is not set in
            let set_in = |o: &Open| x >= o.body - 3.0 && (x - o.body).abs() <= (x - o.x0).abs() && !(o.hangs && p.ends_sentence);
            // an item set in like a paragraph, whose next lines go back to the margin
            let right = lines.iter().filter(|o| o.column == l.column).map(|o| o.x1).fold(f64::MIN, f64::max);
            let from_margin = |o: &Open| x < o.x0 - 3.0 && x > o.x0 - 4.0 * height && p.x1 > right - 6.0 * height && of[k - 1].is_some() && !p.ends_sentence;
            open.iter().rposition(|o| (close && set_in(o)) || (runs_on && x > o.x0 + 3.0 && !(o.hangs && p.ends_sentence)))
                .or_else(|| open.iter().rposition(|o| runs_on && from_margin(o)))
                .or_else(|| open.iter().rposition(|o| runs_on && (x - o.x0).abs() < 3.0 && !p.ends_sentence && p.x1 >= l.x1 - 3.0 * height && of[k - 1].is_some()))
        };
        match at.filter(|n| *n < open.len()) {
            Some(n) => {
                if new_column {
                    moved = l.x0 - open[n].body;
                }
                open.truncate(n + 1);
                open[n].hangs |= !new_column && (x - open[n].x0).abs() < 3.0 && open[n].body > open[n].x0 + 3.0;
                of[k] = Some((open[n].list, open[n].item));
            }
            None => open.clear(),
        }
    }
    // a star before a form's labels says they must be filled in, and an arrow points at a field
    let sign = |k: usize, c: char| lines[k].label.as_ref().is_some_and(|l| l.0.kind == Kind::Bullet(c));
    // a list has two items or a real bullet; a run of numbered titles (bold, over text that
    // isn't) is none
    let real: Vec<bool> = lists.iter().map(|t| {
        let enough = t.items.len() >= 2 || t.goes_on.is_some() || t.items.iter().any(|k| lines[*k].label.as_ref().is_some_and(|l| l.0.bullet()));
        let titles = t.items.iter().all(|k| lines[*k].bold && lines.get(k + 1).is_none_or(|n| !n.bold));
        let alone = t.items.len() == 1 && sign(t.items[0], '►');
        let starred = sign(t.items[0], '*') && (0..lines.len()).any(|k| lines[k].starred && of[k].is_some_and(|(o, _)| lists[o].items == t.items));
        enough && !titles && !alone && !starred
    }).collect();
    let mut number: Vec<usize> = vec![];
    let mut out: Vec<List> = vec![];
    for (t, keep) in lists.iter().zip(&real) {
        number.push(out.len());
        if *keep {
            let mut inside = t.inside;
            while let Some((o, _)) = inside.filter(|(o, _)| !real[*o]) {
                inside = lists[o].inside;
            }
            out.push(List { inside: inside.map(|(o, i)| (number[o], i)), items: t.items.clone(), goes_on: t.goes_on });
        }
    }
    let not = lists.iter().zip(&real).filter(|(_, keep)| !**keep).flat_map(|(t, _)| t.items.clone()).collect();
    let of = of.into_iter().map(|o| o.filter(|(t, _)| real[*t]).map(|(t, i)| (number[t], i))).collect();
    (out, of, not)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(t: &str) -> Marker {
        marker(t).unwrap_or_else(|| panic!("{t} is a marker"))
    }

    /// A line at `x`, `row` lines down, 10 points high; its text 10 points after the marker.
    fn line(x: f64, row: f64, text: &str) -> Line {
        let top = 700.0 - row * 12.0;
        let label = marker(text).map(|m| (m, x + 8.0, x + 18.0));
        Line { top, bottom: top - 10.0, x0: x, x1: 400.0, label, lower_start: text.starts_with(char::is_lowercase), ends_sentence: text.ends_with('.'), ..Default::default() }
    }

    #[test]
    fn markers() {
        assert_eq!((m("• One").len, m("12. One").len, m("(iv) One").len, m("[3] He").len), (3, 3, 4, 3));
        assert!(marker("Apples").is_none() && marker("2026. A year").is_none() && marker("3.5 times").is_none() && marker("-5 degrees").is_none() && marker("e.g. this").is_none());
        assert!(m("1.").then(&m("2.")) && !m("1.").then(&m("3.")) && !m("1.").then(&m("2)")));
        // i follows h as a letter, and ii follows i as a numeral
        assert!(m("h)").then(&m("i)")) && m("i)").then(&m("ii)")) && !m("a)").then(&m("ii)")));
        assert_eq!((m("i.").numbering(Some(&m("ii."))), m("a.").numbering(Some(&m("b."))), m("[1]").numbering(None), m("◦").numbering(None)), ("LowerRoman", "LowerAlpha", "Decimal", "Circle"));
    }

    #[test]
    fn items_with_text_set_in_and_a_list_inside() {
        let l = [
            line(50.0, 0.0, "Before the list:"),
            line(60.0, 1.0, "1. First"),
            line(78.0, 2.0, "goes on"),
            line(80.0, 3.0, "• inner one"),
            line(80.0, 4.0, "• inner two"),
            line(60.0, 5.0, "2. Second"),
            line(50.0, 7.5, "After it."),
        ];
        let (lists, of) = find(&l, &[]);
        assert_eq!(lists, [List { inside: None, items: vec![1, 5], goes_on: None }, List { inside: Some((0, 0)), items: vec![3, 4], goes_on: None }]);
        assert_eq!(of, [None, Some((0, 0)), Some((0, 0)), Some((1, 0)), Some((1, 1)), Some((0, 1)), None]);
    }

    #[test]
    fn no_list_of_one_number_or_of_titles() {
        let (lists, of) = find(&[line(50.0, 0.0, "3. Alone"), line(50.0, 2.0, "Text")], &[]);
        assert!(lists.is_empty() && of.iter().all(Option::is_none));
        let mut l = [line(50.0, 0.0, "1. Scope"), line(50.0, 1.0, "this text"), line(50.0, 2.0, "2. Terms"), line(50.0, 3.0, "that text")];
        l[0].bold = true;
        l[2].bold = true;
        assert!(find(&l, &[]).0.is_empty());
        // one bullet is a list
        assert_eq!(find(&[line(50.0, 0.0, "• Alone")], &[]).0.len(), 1);
    }

    #[test]
    fn an_item_set_in_like_a_paragraph_goes_on_at_the_margin() {
        let mut l = [line(50.0, 0.0, "1. The treaty country, under"), line(42.0, 1.0, "which you claimed exemption."), line(50.0, 2.0, "2. The article."), line(50.0, 3.0, "Use this form only")];
        (l[0].x1, l[1].x1, l[2].x1, l[3].x1) = (300.0, 200.0, 120.0, 300.0);
        assert_eq!(find(&l, &[]).1, [Some((0, 0)), Some((0, 0)), Some((0, 1)), None]);
    }

    #[test]
    fn a_paragraph_set_in_ends_a_list_whose_text_goes_back_to_the_margin() {
        let mut l = [line(50.0, 0.0, "• A form for interest,"), line(50.0, 1.0, "earned or paid."), line(50.0, 2.0, "• A form for a home."), line(58.0, 3.1, "Use this form only if"), line(50.0, 4.1, "you live here.")];
        for k in [0, 2] {
            let (m, ..) = l[k].label.clone().unwrap();
            l[k].label = Some((m, 54.0, 56.0));
        }
        assert_eq!(find(&l, &[]).1, [Some((0, 0)), Some((0, 0)), Some((0, 1)), None, None]);
    }

    #[test]
    fn stars_and_arrows_of_a_form_are_no_bullets() {
        let mut l = [line(50.0, 0.0, "* Family Name *Given Name"), line(50.0, 1.0, "* Date of Birth"), line(50.0, 5.0, "► A-")];
        l[0].starred = true;
        assert_eq!(find(&l, &[]).0, []);
    }

    #[test]
    fn an_initial_at_the_start_of_a_line_is_text() {
        let l = [line(50.0, 0.0, "[1] I. Goodfellow and"), line(68.0, 1.0, "Y. Bengio."), line(50.0, 2.0, "[2] K. He")];
        assert_eq!(find(&l, &[]).1, [Some((0, 0)), Some((0, 0)), Some((0, 1))]);
    }

    #[test]
    fn a_list_goes_on_in_the_next_column_and_page() {
        let mut l = [line(50.0, 40.0, "1. First"), line(300.0, 0.0, "2. Second"), line(318.0, 1.0, "goes on")];
        l[1].column = 2;
        l[2].column = 2;
        let (lists, of) = find(&l, &[]);
        assert_eq!((lists.len(), of[2]), (1, Some((0, 1))));
        let (lists, _) = find(&[line(50.0, 0.0, "3. Third"), line(50.0, 3.0, "Text.")], &[m("2.")]);
        assert_eq!(lists, [List { inside: None, items: vec![0], goes_on: Some(0) }]);
    }
}
