//! TagCraft: a table among the shapes laid over a chart (`a:tbl`, ECMA-376 Part 1 §21.1.3).

use craft_wordmodel::graphic::GraphicItem;

use super::*;
use crate::xml::Node;

/// The look PowerPoint and Word give a table that names it ("Medium Style 2", in accents 1 to 6),
/// and the one with a line round each cell ("Table Grid"). A file names these and does not hold them.
const MEDIUM: [&str; 6] = [
    "{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}",
    "{21E4AEA4-8DFA-4A89-87EB-49C32662AFE0}",
    "{F5AB1C69-6EDB-4FF4-983F-18BD219EF322}",
    "{00A15C55-8517-42AA-B614-E9B94910E393}",
    "{7DF18680-E054-41AD-8BC1-D1AEF772440D}",
    "{93296810-A885-4BE3-A3E7-6D5BEEA58F35}",
];
const GRID: &str = "{5940675A-B579-460E-94D1-54222C63F5DA}";

fn el(name: &str, attrs: &[(&str, &str)], kids: Vec<El>) -> El {
    El { name: name.into(), attrs: attrs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), kids: kids.into_iter().map(Node::El).collect() }
}

/// A plain fill in the theme's colour `name`, as light as `tint` (thousandths of a percent) says.
fn plain(name: &str, tint: Option<&str>) -> El {
    el("a:solidFill", &[], vec![el("a:schemeClr", &[("val", name)], tint.map(|t| el("a:tint", &[("val", t)], vec![])).into_iter().collect())])
}

fn on(e: Option<&El>, name: &str) -> bool {
    e.and_then(|e| e.attr(name)).is_some_and(|v| matches!(v, "1" | "true"))
}

struct Cell<'a> {
    e: &'a El,
    at: (usize, usize),
    wide: usize,
    tall: usize,
    body: El,
    /// What a style gives it: its fill, and its lines.
    fill: Option<El>,
    line: Option<El>,
}

impl Draw<'_> {
    /// The table `t`, as wide and at least as tall as `(w, h)`.
    pub(super) fn table(&mut self, out: &mut Vec<GraphicItem>, t: &El, way: Way, (w, h): (f32, f32), turn: f32) {
        let long = |e: &El, n: &str| e.attr(n).and_then(|v| measure(v, 12_700.0)).filter(|v| v.is_finite()).unwrap_or(0.0).clamp(0.0, 30_000.0);
        let mut across: Vec<f32> = t.child("a:tblGrid").into_iter().flat_map(|g| g.children("a:gridCol")).map(|c| long(c, "w")).take(MAX_SHAPES).collect();
        let rows: Vec<&El> = t.children("a:tr").take(self.left).collect();
        let mut down: Vec<f32> = rows.iter().map(|r| long(r, "h")).collect();
        for (list, size) in [(&mut across, w), (&mut down, h)] {
            let (all, many) = (list.iter().sum::<f32>(), list.len().max(1) as f32);
            list.iter_mut().for_each(|v| *v = if all > 0.0 { *v * size / all } else { size / many });
        }
        if across.is_empty() || rows.is_empty() {
            return;
        }
        let look = t.child("a:tblPr");
        let named = look.and_then(|p| p.child("a:tableStyleId")).map(|s| s.text().trim().to_uppercase()).unwrap_or_default();
        let accent = MEDIUM.iter().position(|m| *m == named).map(|k| format!("accent{}", k + 1));
        let mut cells: Vec<Cell> = Vec::new();
        for (r, row) in rows.iter().enumerate() {
            for (c, e) in row.children("a:tc").enumerate().take(across.len()) {
                if on(Some(e), "hMerge") || on(Some(e), "vMerge") || self.left == 0 {
                    continue;
                }
                self.left -= 1;
                let span = |n: &str, most: usize| e.attr(n).and_then(int).and_then(|v| usize::try_from(v).ok()).unwrap_or(1).clamp(1, most);
                let (wide, tall) = (span("gridSpan", across.len() - c), span("rowSpan", rows.len() - r));
                let (top, low) = (on(look, "firstRow") && r == 0, on(look, "lastRow") && r + 1 == rows.len());
                let side = on(look, "firstCol") && c == 0 || on(look, "lastCol") && c + wide == across.len();
                let strong = accent.is_some() && (top || low || side);
                let fill = accent.as_ref().map(|a| {
                    let banded = on(look, "bandRow") && (r - usize::from(on(look, "firstRow") && r > 0)).is_multiple_of(2);
                    plain(a, if strong { None } else if banded { Some("40000") } else { Some("20000") })
                });
                let line = match &accent {
                    Some(_) => Some(el("a:ln", &[("w", "12700")], vec![plain("lt1", None)])),
                    None => (named == GRID).then(|| el("a:ln", &[("w", "12700")], vec![plain("tx1", None)])),
                };
                cells.push(Cell { e, at: (r, c), wide, tall, body: words(e, strong), fill, line });
            }
        }
        // A row is as tall as its words need.
        let (mut none, width) = (Vec::new(), |c: &Cell, across: &[f32]| across[c.at.1..c.at.1 + c.wide].iter().sum::<f32>());
        let mut tall: Vec<(usize, usize, f32)> = cells.iter().map(|c| (c.at.0, c.tall, self.words(&mut none, c.e, None, &c.body, (0.0, 0.0), (width(c, &across), 0.0), 0.0))).collect();
        tall.sort_by_key(|t| t.1);
        for (r, many, need) in tall {
            let more = need - down[r..r + many].iter().sum::<f32>();
            if more > 0.0 {
                down[r + many - 1] += more;
            }
        }
        let edges = |list: &[f32]| list.iter().fold(vec![0.0], |mut l: Vec<f32>, v| { l.push(l[l.len() - 1] + v); l });
        let (xs, ys) = (edges(&across), edges(&down));
        let whole = [(0.0, 0.0), (xs[across.len()], 0.0), (xs[across.len()], ys[down.len()]), (0.0, ys[down.len()])];
        let ring = |pts: &[(f32, f32)]| ring_segs(&pts.iter().map(|p| go(&way, *p)).collect::<Vec<_>>());
        self.fill(out, look, ring(&whole));
        let corners = |c: &Cell| (xs[c.at.1], ys[c.at.0], xs[c.at.1 + c.wide], ys[c.at.0 + c.tall]);
        for c in &cells {
            let (x0, y0, x1, y1) = corners(c);
            let own = c.e.child("a:tcPr");
            let styled = c.fill.as_ref().map(|f| el("a:tcPr", &[], vec![f.clone()]));
            let pr = if super::super::more::filled(own) { own } else { styled.as_ref().or(own) };
            self.fill(out, pr, ring(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)]));
        }
        // Lines over every fill, words over every line.
        for c in &cells {
            let (x0, y0, x1, y1) = corners(c);
            let pr = c.e.child("a:tcPr");
            let sides = [("a:lnL", (x0, y0), (x0, y1)), ("a:lnR", (x1, y0), (x1, y1)), ("a:lnT", (x0, y0), (x1, y0)), ("a:lnB", (x0, y1), (x1, y1)), ("a:lnTlToBr", (x0, y0), (x1, y1)), ("a:lnBlToTr", (x0, y1), (x1, y0))];
            for (name, a, b) in sides {
                let own = pr.and_then(|p| p.child(name)).map(|l| El { name: "a:ln".into(), ..l.clone() });
                let Some(ln) = own.or_else(|| c.line.clone().filter(|_| name.len() == 5)) else { continue };
                let sp = el("a:spPr", &[], vec![ln]);
                if let Some(ink) = Ink::given(Some(&sp), self.theme) {
                    ink.draw(out, path(&[vec![go(&way, a), go(&way, b)]]));
                }
            }
        }
        for c in &cells {
            let (x0, y0, x1, y1) = corners(c);
            self.words(out, c.e, None, &c.body, go(&way, ((x0 + x1) / 2.0, (y0 + y1) / 2.0)), (x1 - x0, y1 - y0), turn);
        }
    }

    /// Fills `segs` as `pr` says.
    fn fill(&self, out: &mut Vec<GraphicItem>, pr: Option<&El>, segs: Vec<PathSeg>) {
        let (paint, color) = (Paint::of(pr, self.theme), pr.and_then(|p| fill_colour(p, self.theme)));
        if paint.is_some() || color.is_some() {
            fill_with(out, segs, color.unwrap_or(Rgb::WHITE), paint.as_ref(), 1);
        }
    }
}

/// A cell's words as a shape's are written: its margins and where they stand, in the words' own
/// properties; `strong` ones are bold and in the theme's first light colour.
fn words(cell: &El, strong: bool) -> El {
    let pr = cell.child("a:tcPr");
    let names = [("marL", "lIns"), ("marR", "rIns"), ("marT", "tIns"), ("marB", "bIns"), ("anchor", "anchor"), ("anchorCtr", "anchorCtr"), ("vert", "vert")];
    let attrs: Vec<(&str, &str)> = names.iter().filter_map(|(from, to)| Some((*to, pr?.attr(from)?))).collect();
    let mut kids = vec![el("a:bodyPr", &attrs, vec![])];
    if strong {
        let level = |n: usize| el(&format!("a:lvl{n}pPr"), &[], vec![el("a:defRPr", &[("b", "1")], vec![plain("lt1", None)])]);
        kids.push(el("a:lstStyle", &[], (1..10).map(level).collect()));
    }
    let own = cell.child("a:txBody");
    kids.extend(own.into_iter().flat_map(El::els).filter(|k| k.name != "a:bodyPr" && !(strong && k.name == "a:lstStyle")).cloned());
    el("a:txBody", &[], kids)
}
