//! What a SmartArt diagram is made of: the points of its data (`dgm:dataModel`) and the tree of boxes
//! its layout (`dgm:layoutDef`, ECMA-376 Part 1 §21.4) makes of them.

use std::collections::HashMap;

use crate::xml::El;

/// Most boxes one diagram is laid out with, and how deep.
const MOST: usize = 6000;
const DEEPEST: usize = 90;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Kind {
    Doc,
    Node,
    /// An assistant in an organization chart.
    Assistant,
    /// The step from a point to the one it is under.
    Parent,
    /// The step from a point to the next beside it.
    Sibling,
}

pub(super) struct Point<'a> {
    pub id: &'a str,
    pub kind: Kind,
    pub el: &'a El,
    pub parent: Option<usize>,
    /// The points under it, each between its two steps.
    pub kids: Vec<usize>,
    pub depth: usize,
}

pub(super) struct Data<'a> {
    pub points: Vec<Point<'a>>,
    /// What was set by hand on the box of a name that stands for a point.
    custom: HashMap<(&'a str, &'a str), (&'a El, Option<&'a El>)>,
}

/// The points in a list of them; one written in two ways, as with an equation in it, in its plain one.
fn listed(list: &El) -> impl Iterator<Item = &El> {
    list.els().filter_map(|e| match e.name.as_str() {
        "mc:AlternateContent" => e.child("mc:Fallback").or_else(|| e.child("mc:Choice"))?.child("dgm:pt"),
        "dgm:pt" => Some(e),
        _ => None,
    })
}

impl<'a> Data<'a> {
    /// The points under the document's own, in their order; `None` without one.
    pub fn read(model: &'a El) -> Option<Data<'a>> {
        let all: HashMap<&str, &El> = listed(model.child("dgm:ptLst")?).take(20_000).filter_map(|p| Some((p.attr("modelId")?, p))).collect();
        let root = listed(model.child("dgm:ptLst")?).find(|p| p.attr("type") == Some("doc"))?;
        let mut under: HashMap<&str, Vec<(i64, &El)>> = HashMap::new();
        for c in model.child("dgm:cxnLst").into_iter().flat_map(|l| l.children("dgm:cxn")).take(20_000) {
            if let (None | Some("parOf"), Some(from)) = (c.attr("type"), c.attr("srcId")) {
                under.entry(from).or_default().push((c.attr("srcOrd").and_then(|o| o.parse().ok()).unwrap_or(0), c));
            }
        }
        for links in under.values_mut() {
            links.sort_by_key(|(at, _)| *at);
        }
        let mut data =
            Data { points: vec![Point { id: root.attr("modelId")?, kind: Kind::Doc, el: root, parent: None, kids: Vec::new(), depth: 0 }], custom: HashMap::new() };
        let mut at = 0;
        let mut seen = std::collections::HashSet::from([data.points[0].id]);
        while at < data.points.len() && data.points.len() < MOST {
            let links = if matches!(data.points[at].kind, Kind::Doc | Kind::Node | Kind::Assistant) { under.remove(data.points[at].id) } else { None };
            for (_, c) in links.unwrap_or_default() {
                let Some(p) = c.attr("destId").and_then(|id| all.get(id)).filter(|p| seen.insert(p.attr("modelId").unwrap_or(""))) else { continue };
                let kind = if p.attr("type") == Some("asst") { Kind::Assistant } else { Kind::Node };
                for (id, kind) in [(c.attr("parTransId"), Kind::Parent), (c.attr("destId"), kind), (c.attr("sibTransId"), Kind::Sibling)] {
                    // a step the file says nothing of is still one
                    let el = id.and_then(|id| all.get(id)).copied().unwrap_or(c);
                    let (new, depth) = (data.points.len(), data.points[at].depth + 1);
                    data.points[at].kids.push(new);
                    data.points.push(Point { id: id.unwrap_or(""), kind, el, parent: Some(at), kids: Vec::new(), depth });
                }
            }
            at += 1;
        }
        for p in all.values().filter(|p| p.attr("type") == Some("pres")) {
            let Some(set) = p.child("dgm:prSet") else { continue };
            if let (Some(of), Some(name)) = (set.attr("presAssocID"), set.attr("presName")) {
                data.custom.insert((of, name), (set, p.child("dgm:spPr")));
            }
        }
        Some(data)
    }

    pub fn custom(&self, point: usize, name: &str) -> Option<(&'a El, Option<&'a El>)> {
        self.custom.get(&(self.points[point].id, name)).copied()
    }

    fn all_under(&self, p: usize, out: &mut Vec<usize>) {
        for k in &self.points[p].kids {
            out.push(*k);
            self.all_under(*k, out);
        }
    }

    /// The points along one axis from `p`.
    fn along(&self, p: usize, axis: &str) -> Vec<usize> {
        let up = || std::iter::successors(self.points[p].parent, |q| self.points[*q].parent);
        let beside = || self.points[p].parent.map(|q| &self.points[q].kids[..]).unwrap_or_default();
        let here = beside().iter().position(|k| *k == p).unwrap_or(0);
        let under = || {
            let mut out = Vec::new();
            self.all_under(p, &mut out);
            out
        };
        match axis {
            "self" => vec![p],
            "ch" => self.points[p].kids.clone(),
            "des" => under(),
            "desOrSelf" => [vec![p], under()].concat(),
            "par" => self.points[p].parent.into_iter().collect(),
            "ancst" => up().collect(),
            "ancstOrSelf" => std::iter::once(p).chain(up()).collect(),
            "followSib" => beside().iter().skip(here + 1).copied().collect(),
            "precedSib" => beside().iter().take(here).copied().collect(),
            "root" => vec![0],
            "follow" | "preced" => {
                let mut all = vec![0];
                self.all_under(0, &mut all);
                let here = all.iter().position(|k| *k == p).unwrap_or(0);
                if axis == "follow" {
                    all.split_off((here + 1).min(all.len()))
                } else {
                    all.truncate(here);
                    all
                }
            }
            _ => Vec::new(),
        }
    }

    fn last_step(&self, p: usize) -> bool {
        self.points[p].kind == Kind::Sibling && self.points[p].parent.is_some_and(|q| self.points[q].kids.last() == Some(&p))
    }

    /// The points the `axis`, `ptType`, `st`, `cnt`, `step` and `hideLastTrans` of `e` choose, from
    /// `p`; and the point the last of its axes starts from.
    pub fn choose(&self, e: &El, p: usize) -> (Vec<usize>, usize) {
        let list = |name: &str| -> Vec<&str> { e.attr(name).unwrap_or("").split_whitespace().collect() };
        let (axes, kinds, starts, counts, steps, hides) = (list("axis"), list("ptType"), list("st"), list("cnt"), list("step"), list("hideLastTrans"));
        let (mut now, mut base) = (vec![p], p);
        for (i, axis) in axes.iter().enumerate() {
            base = now.first().copied().unwrap_or(p);
            let kind = kinds.get(i).copied().unwrap_or("all");
            let number = |l: &[&str], usual: i64| l.get(i).and_then(|v| v.parse::<i64>().ok()).unwrap_or(usual);
            let hide = !matches!(hides.get(i), Some(&"0" | &"false"));
            let mut next = Vec::new();
            for q in now {
                let found: Vec<usize> =
                    self.along(q, axis).into_iter().filter(|k| is(self.points[*k].kind, kind) && !(hide && *axis != "self" && self.last_step(*k))).collect();
                let (start, count, step) = (number(&starts, 1), number(&counts, 0), number(&steps, 1));
                let first = if start < 0 { found.len() as i64 + start } else { (start - 1).max(0) };
                let mut at = first;
                while let Some(k) = usize::try_from(at).ok().and_then(|at| found.get(at)) {
                    next.push(*k);
                    at += if step == 0 { 1 } else { step };
                    if count > 0 && next.len() as i64 >= count {
                        break;
                    }
                }
            }
            now = next;
            now.truncate(MOST);
        }
        (if axes.is_empty() { Vec::new() } else { now }, base)
    }

    /// Where `p` stands among the points of its kind beside it, from 1, and how many there are.
    fn place(&self, p: usize) -> (usize, usize) {
        let same = |k: usize| {
            matches!(self.points[k].kind, Kind::Node | Kind::Assistant) == matches!(self.points[p].kind, Kind::Node | Kind::Assistant)
                && (matches!(self.points[p].kind, Kind::Node | Kind::Assistant) || self.points[k].kind == self.points[p].kind)
        };
        let beside: Vec<usize> = self.points[p].parent.map(|q| self.points[q].kids.iter().copied().filter(|k| same(*k)).collect()).unwrap_or_default();
        (beside.iter().position(|k| *k == p).map_or(1, |i| i + 1), beside.len().max(1))
    }
}

fn is(kind: Kind, name: &str) -> bool {
    match name {
        "doc" => kind == Kind::Doc,
        "node" => matches!(kind, Kind::Node | Kind::Assistant),
        "norm" | "nonAsst" => kind == Kind::Node,
        "nonNorm" => kind != Kind::Node,
        "asst" => kind == Kind::Assistant,
        "parTrans" => kind == Kind::Parent,
        "sibTrans" => kind == Kind::Sibling,
        "pres" => false,
        _ => true,
    }
}

/// A box of the diagram: a `dgm:layoutNode` for one point.
pub(super) struct Cell<'a> {
    pub name: &'a str,
    pub label: &'a str,
    pub point: usize,
    pub parent: Option<usize>,
    pub kids: Vec<usize>,
    pub alg: &'a str,
    pub params: HashMap<&'a str, &'a str>,
    pub shape: Option<&'a El>,
    pub constraints: Vec<&'a El>,
    pub rules: Vec<&'a El>,
    pub vars: Vec<&'a El>,
    /// The points whose words it shows.
    pub text: Vec<usize>,
    /// What was set by hand on it, and its own looks.
    pub custom: Option<&'a El>,
    pub look: Option<&'a El>,
    /// Its boxes are drawn from the last to the first.
    pub backwards: bool,
    /// The box beside it that it is moved with by hand.
    pub move_with: Option<&'a str>,
}

pub(super) struct Tree<'a> {
    pub data: Data<'a>,
    pub cells: Vec<Cell<'a>>,
    loops: HashMap<&'a str, &'a El>,
}

impl<'a> Tree<'a> {
    pub fn read(model: &'a El, layout: &'a El) -> Option<Tree<'a>> {
        let mut t = Tree { data: Data::read(model)?, cells: Vec::new(), loops: HashMap::new() };
        let top = layout.child("dgm:layoutNode")?;
        t.name_loops(top, 0);
        t.cell(top, 0, None, 0);
        Some(t).filter(|t| !t.cells.is_empty())
    }

    fn name_loops(&mut self, e: &'a El, depth: usize) {
        if depth > DEEPEST {
            return;
        }
        for k in e.els() {
            if k.name == "dgm:forEach"
                && let Some(name) = k.attr("name")
            {
                self.loops.entry(name).or_insert(k);
            }
            self.name_loops(k, depth + 1);
        }
    }

    fn cell(&mut self, e: &'a El, point: usize, parent: Option<usize>, depth: usize) {
        if self.cells.len() >= MOST || depth > DEEPEST {
            return;
        }
        let name = e.attr("name").unwrap_or("");
        let n = self.cells.len();
        self.cells.push(Cell {
            name,
            label: e.attr("styleLbl").unwrap_or(""),
            point,
            parent,
            kids: Vec::new(),
            alg: "",
            params: HashMap::new(),
            shape: None,
            constraints: Vec::new(),
            rules: Vec::new(),
            vars: Vec::new(),
            text: Vec::new(),
            custom: self.data.custom(point, name).map(|c| c.0),
            look: self.data.custom(point, name).and_then(|c| c.1),
            backwards: e.attr("chOrder") == Some("t"),
            move_with: e.attr("moveWith").filter(|m| !m.is_empty()),
        });
        if let Some(p) = parent {
            self.cells[p].kids.push(n);
        }
        self.inside(e, n, point, depth + 1);
    }

    /// What stands inside a `dgm:layoutNode`, or a choice or loop in it, for the box `n`.
    fn inside(&mut self, e: &'a El, n: usize, point: usize, depth: usize) {
        if depth > DEEPEST {
            return;
        }
        for k in e.els() {
            match k.name.as_str() {
                "dgm:varLst" => self.cells[n].vars.extend(k.els()),
                "dgm:alg" => {
                    self.cells[n].alg = k.attr("type").unwrap_or("");
                    self.cells[n].params = k.children("dgm:param").filter_map(|p| Some((p.attr("type")?, p.attr("val")?))).collect();
                }
                "dgm:shape" => self.cells[n].shape = Some(k),
                "dgm:presOf" => self.cells[n].text = self.data.choose(k, point).0,
                "dgm:constrLst" => self.cells[n].constraints.extend(k.children("dgm:constr")),
                "dgm:ruleLst" => self.cells[n].rules.extend(k.children("dgm:rule")),
                "dgm:layoutNode" => self.cell(k, point, Some(n), depth),
                "dgm:choose" => {
                    let branch = k.els().find(|b| b.name == "dgm:else" || b.name == "dgm:if" && self.holds(b, n, point));
                    if let Some(b) = branch {
                        self.inside(b, n, point, depth + 1);
                    }
                }
                "dgm:forEach" => {
                    let body = k.attr("ref").filter(|r| !r.is_empty()).and_then(|r| self.loops.get(r).copied()).unwrap_or(k);
                    for p in self.data.choose(body, point).0 {
                        self.inside(body, n, p, depth + 1);
                    }
                }
                _ => {}
            }
        }
    }

    /// The variable `name` as it holds for the box `n`: set by hand in the file, or by the layout.
    pub fn var(&self, n: usize, name: &str) -> Option<&'a str> {
        let full = format!("dgm:{name}");
        std::iter::successors(Some(n), |c| self.cells[*c].parent).find_map(|c| {
            let c = &self.cells[c];
            let set = c.custom.and_then(|s| s.child("dgm:presLayoutVars"));
            let var = set.and_then(|s| s.child(&full)).or_else(|| c.vars.iter().rev().copied().find(|v| v.name == full))?;
            Some(var.attr("val").unwrap_or(match name {
                "dir" => "norm",
                "hierBranch" => "std",
                _ => "0",
            }))
        })
    }

    fn holds(&self, test: &El, n: usize, point: usize) -> bool {
        let (op, val) = (test.attr("op").unwrap_or("equ"), test.attr("val").unwrap_or(""));
        let func = test.attr("func").unwrap_or("");
        if func == "var" {
            let arg = test.attr("arg").unwrap_or("");
            let usual = if arg == "dir" {
                "norm"
            } else if arg == "hierBranch" {
                "std"
            } else {
                ""
            };
            let now = self.var(n, arg).unwrap_or(usual);
            let as_bool = |v: &'a str| match v {
                "1" | "true" => "1",
                "0" | "false" => "0",
                v => v,
            };
            return match (now.parse::<i64>(), val.parse::<i64>()) {
                (Ok(a), Ok(b)) => compare(a, op, b),
                _ => {
                    (as_bool(now)
                        == match val {
                            "true" => "1",
                            "false" => "0",
                            v => v,
                        })
                        == (op != "neq")
                }
            };
        }
        let (set, base) = if test.attr("axis").is_some_and(|a| !a.trim().is_empty()) { self.data.choose(test, point) } else { (vec![point], point) };
        let first = set.first().copied();
        let value = match func {
            "cnt" => set.len(),
            "pos" => first.map_or(0, |p| self.data.place(p).0),
            "revPos" => first.map_or(0, |p| {
                let (at, of) = self.data.place(p);
                of + 1 - at.min(of)
            }),
            "posEven" => usize::from(first.is_some_and(|p| self.data.place(p).0 % 2 == 0)),
            "posOdd" => usize::from(first.is_some_and(|p| self.data.place(p).0 % 2 == 1)),
            "depth" => first.map_or(0, |p| self.data.points[p].depth),
            "maxDepth" => set.iter().map(|p| self.data.points[*p].depth.saturating_sub(self.data.points[base].depth)).max().unwrap_or(0),
            _ => return false,
        };
        let wanted = match val {
            "true" => 1,
            "false" => 0,
            v => v.parse().unwrap_or(0),
        };
        compare(value as i64, op, wanted)
    }
}

fn compare(a: i64, op: &str, b: i64) -> bool {
    match op {
        "neq" => a != b,
        "gt" => a > b,
        "lt" => a < b,
        "gte" => a >= b,
        "lte" => a <= b,
        _ => a == b,
    }
}
