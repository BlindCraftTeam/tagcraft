//! What the constraints of a layout (`dgm:constr`) say of each box: its sizes, places, margins and
//! letters, each worked out when it is asked for. Lengths are in points; letters and margins too.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

use super::tree::{Kind, Tree};
use crate::xml::El;

/// Points in the millimetres constraints give lengths in.
const MM: f64 = 72.0 / 25.4;
/// The letters a box starts with when nothing says how large they are, points.
const LETTERS: f64 = 65.0;
/// Under a text's first level, letters are this much smaller when nothing else is said.
const SECOND: f64 = 0.78;

/// A number of a box: the cell, and the name of what it is.
pub(super) type Key = (usize, &'static str);

const NAMES: [&str; 63] = [
    "w",
    "h",
    "l",
    "t",
    "r",
    "b",
    "ctrX",
    "ctrY",
    "wOff",
    "hOff",
    "lOff",
    "tOff",
    "rOff",
    "bOff",
    "ctrXOff",
    "ctrYOff",
    "sp",
    "sibSp",
    "secSibSp",
    "primFontSz",
    "secFontSz",
    "lMarg",
    "rMarg",
    "tMarg",
    "bMarg",
    "begPad",
    "endPad",
    "connDist",
    "bendDist",
    "diam",
    "stemThick",
    "wArH",
    "hArH",
    "begMarg",
    "endMarg",
    "alignOff",
    "pyraAcctRatio",
    "userA",
    "userB",
    "userC",
    "userD",
    "userE",
    "userF",
    "userG",
    "userH",
    "userI",
    "userJ",
    "userK",
    "userL",
    "userM",
    "userN",
    "userO",
    "userP",
    "userQ",
    "userR",
    "userS",
    "userT",
    "userU",
    "userV",
    "userW",
    "userX",
    "userY",
    "userZ",
];

pub(super) fn name_of(s: &str) -> Option<&'static str> {
    NAMES.iter().copied().find(|n| *n == s)
}

pub(super) fn is_font(t: &str) -> bool {
    matches!(t, "primFontSz" | "secFontSz")
}

fn in_points(t: &str) -> bool {
    is_font(t) || matches!(t, "lMarg" | "rMarg" | "tMarg" | "bMarg")
}

fn plain(t: &str) -> bool {
    matches!(t, "alignOff" | "pyraAcctRatio")
}

/// A number the file may write as `NaN` or `INF`.
pub(super) fn number(e: &El, name: &str) -> Option<f64> {
    match e.attr(name)?.trim() {
        "NaN" => None,
        "INF" => Some(f64::INFINITY),
        v => v.parse::<f64>().ok().filter(|v| v.is_finite()),
    }
}

#[derive(Clone, Copy)]
struct Said<'a> {
    owner: usize,
    how: &'a El,
}

pub(super) struct Values<'a, 't> {
    pub tree: &'t Tree<'a>,
    size: (f64, f64),
    said: HashMap<Key, Said<'a>>,
    /// Numbers a constraint names without saying how much they are.
    named: HashSet<Key>,
    bounds: HashMap<Key, Vec<Said<'a>>>,
    /// Numbers that are the same in several boxes.
    groups: HashMap<Key, Key>,
    /// What an algorithm or a rule made of a number.
    pub set: HashMap<Key, f64>,
    /// The largest letters a rule left.
    pub caps: HashMap<Key, f64>,
    /// Letters sized by hand: no constraint or rule changes them.
    pub by_hand: HashMap<Key, f64>,
    /// The factor a rule put in place of a constraint's own.
    pub facts: HashMap<Key, f64>,
    known: RefCell<HashMap<Key, f64>>,
    /// Numbers being worked out, with what is known of them so far; and whether one was asked for
    /// again before it was done.
    busy: RefCell<HashMap<Key, Option<f64>>>,
    half: Cell<bool>,
}

impl<'a, 't> Values<'a, 't> {
    pub fn new(tree: &'t Tree<'a>, size: (f64, f64)) -> Values<'a, 't> {
        let mut v = Values {
            tree,
            size,
            said: HashMap::new(),
            named: HashSet::new(),
            bounds: HashMap::new(),
            groups: HashMap::new(),
            set: HashMap::new(),
            caps: HashMap::new(),
            by_hand: HashMap::new(),
            facts: HashMap::new(),
            known: RefCell::default(),
            busy: RefCell::default(),
            half: Cell::new(false),
        };
        let mut twins = Vec::new();
        for n in 0..tree.cells.len() {
            for c in &tree.cells[n].constraints {
                let Some(t) = c.attr("type").and_then(name_of) else { continue };
                let targets = v.chosen(n, c, "for", "forName", "ptType");
                let op = c.attr("op").unwrap_or("none");
                let valued = c.attr("refType").is_some_and(|r| r != "none") || number(c, "val").is_some_and(|v| v != 0.0);
                // letters set for several boxes at once are as large in all of them
                // and as large as the letters they are said to equal
                if op == "equ"
                    && is_font(t)
                    && c.attr("refType") == Some(t)
                    && number(c, "fact").is_none_or(|f| f == 1.0)
                    && let (Some(of), Some(first)) = (v.chosen(n, c, "refFor", "refForName", "refPtType").first(), targets.first())
                {
                    let (top, other) = (v.group((*of, t)), v.group((*first, t)));
                    if top != other {
                        v.groups.insert(other, top);
                    }
                }
                if (op == "equ" || is_font(t) && !matches!(op, "gte" | "lte") && targets.len() > 1)
                    && let Some(first) = targets.first()
                {
                    let top = v.group((*first, t));
                    for k in &targets[1..] {
                        let other = v.group((*k, t));
                        if other != top {
                            v.groups.insert(other, top);
                        }
                    }
                }
                let like = c
                    .attr("refType")
                    .and_then(name_of)
                    .filter(|r| matches!((t, *r), ("h", "w") | ("w", "h")) && op == "equ" && number(c, "fact").is_none_or(|f| f == 1.0));
                for k in targets {
                    let key = (k, t);
                    if let Some(r) = like.filter(|_| v.chosen(n, c, "refFor", "refForName", "refPtType").first() == Some(&k)) {
                        twins.push((key, (k, r)));
                    }
                    let said = Said { owner: n, how: c };
                    if matches!(op, "gte" | "lte") {
                        v.bounds.entry(key).or_default().push(said);
                    } else if !valued {
                        // on its own, that numbers are the same says nothing of how much they are
                        if op != "equ" {
                            v.named.insert(key);
                        }
                    } else if v.said.get(&key).is_none_or(|s| s.owner == n) {
                        // what a box outside it says comes before what the box itself does
                        v.said.insert(key, said);
                    }
                }
            }
        }
        // two bounds that hold a number from both sides to parts of the same one are not kept
        let same = |a: &Said, b: &Said| a.how.attr("op") != b.how.attr("op") && ["refType", "refFor", "refForName"].iter().all(|n| a.how.attr(n) == b.how.attr(n));
        for all in v.bounds.values_mut() {
            let held: Vec<bool> = all.iter().map(|a| all.iter().any(|b| same(a, b))).collect();
            let mut held = held.into_iter();
            all.retain(|_| !held.next().unwrap_or(false));
        }
        // a square stays one: what bounds one side of it bounds the other
        for (a, b) in twins {
            for (from, to) in [(a, b), (b, a)] {
                if let Some(more) = v.bounds.get(&from).cloned() {
                    v.bounds.entry(to).or_default().extend(more);
                }
            }
        }
        v
    }

    /// Whether a size is a part of that of the box it stands in, as the layout has it.
    pub fn of_parent(&self, n: usize, t: &'static str) -> bool {
        self.said.get(&(n, t)).is_some_and(|s| matches!(s.how.attr("refFor"), None | Some("self")) && s.how.attr("for") != Some("self") && s.owner != n)
    }

    /// The boxes one end of a constraint or a rule names, seen from `n`.
    pub fn chosen(&self, n: usize, e: &El, whose: &str, name: &str, kind: &str) -> Vec<usize> {
        let cells = &self.tree.cells;
        let mut all = match e.attr(whose) {
            Some("ch") => cells[n].kids.clone(),
            Some("des") => self.under(n),
            _ => vec![n],
        };
        if e.attr(whose).is_some_and(|w| w != "self") {
            if let Some(name) = e.attr(name).filter(|n| !n.is_empty()) {
                all.retain(|k| cells[*k].name == name);
            }
            let kind = e.attr(kind).unwrap_or("all");
            all.retain(|k| {
                // a box that shows the words of a point counts as one of its kind
                let p = self.tree.data.points[cells[*k].text.first().copied().unwrap_or(cells[*k].point)].kind;
                match kind {
                    "node" => matches!(p, Kind::Node | Kind::Assistant),
                    "norm" | "nonAsst" => p == Kind::Node,
                    "asst" => p == Kind::Assistant,
                    "doc" => p == Kind::Doc,
                    "parTrans" => p == Kind::Parent,
                    "sibTrans" => p == Kind::Sibling,
                    _ => true,
                }
            });
        }
        all
    }

    pub fn under(&self, n: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut open: Vec<usize> = self.tree.cells[n].kids.iter().rev().copied().collect();
        while let Some(k) = open.pop() {
            out.push(k);
            open.extend(self.tree.cells[k].kids.iter().rev());
        }
        out
    }

    /// The number that stands for all that are the same as `key`.
    pub fn group(&self, mut key: Key) -> Key {
        while let Some(up) = self.groups.get(&key) {
            key = *up;
        }
        key
    }

    /// Forgets what was worked out, after a change.
    pub fn changed(&mut self) {
        self.known.get_mut().clear();
    }

    pub fn put(&mut self, n: usize, t: &'static str, v: f64) {
        self.set.insert((n, t), v);
        self.changed();
    }

    pub fn has(&self, n: usize, t: &'static str) -> bool {
        self.said.contains_key(&(n, t)) || self.named.contains(&(n, t)) || self.set.contains_key(&(n, t))
    }

    pub fn valued(&self, n: usize, t: &'static str) -> bool {
        self.said.contains_key(&(n, t)) || self.set.contains_key(&(n, t))
    }

    /// Whether the two edges of a box say how large it is.
    fn edges(&self, n: usize, a: &'static str, b: &'static str) -> bool {
        self.has(n, a) && self.has(n, b) && (self.valued(n, a) || self.valued(n, b))
    }

    fn worked(&self, key: Key, s: &Said) -> f64 {
        let t = key.1;
        let Some(from) = s.how.attr("refType").filter(|r| *r != "none") else {
            let v = number(s.how, "val").unwrap_or(0.0);
            return if in_points(t) || plain(t) { v } else { v * MM };
        };
        let fact = self.facts.get(&key).copied().or_else(|| number(s.how, "fact")).unwrap_or(1.0);
        let Some(from) = name_of(from) else { return 0.0 };
        // one with letters sized by hand speaks for the others only where all of them are
        let all = self.chosen(s.owner, s.how, "refFor", "refForName", "refPtType");
        let Some(of) = all.iter().find(|k| !self.by_hand.contains_key(&(**k, from))).or(all.first()).copied() else {
            // there is no such box, but what the layout says of one still holds
            let same = |c: &&&El| {
                c.attr("type") == Some(from)
                    && c.attr("for") == s.how.attr("refFor")
                    && c.attr("forName") == s.how.attr("refForName")
                    && !matches!(c.attr("op"), Some("gte" | "lte"))
            };
            let like = self.tree.cells[s.owner].constraints.iter().take_while(|c| !std::ptr::eq(**c, s.how)).filter(same).last();
            return like.map_or(0.0, |c| self.worked((s.owner, from), &Said { owner: s.owner, how: c }) * fact);
        };
        // a size that only a box further in says is not known yet: Office reads from the outside in
        let later = matches!(from, "w" | "h") && self.said.get(&(of, from)).is_some_and(|o| o.owner != s.owner && self.within(o.owner, s.owner));
        let v = if later && !self.set.contains_key(&(of, from)) {
            self.tree.cells[of].parent.map_or(0.0, |p| self.get(p, from))
        } else if t.ends_with("Marg") && from == "secFontSz" && self.said.get(&(of, from)).is_some_and(|s| s.owner == of) {
            self.uncapped((of, from))
        } else if is_font(t) {
            self.laid_out(of, from)
        } else {
            self.get(of, from) - self.moved(of, from)
        };
        // lengths are counted in millimetres, letters and margins in points
        v * fact
            * if is_font(from) && !in_points(t) {
                MM
            } else if t.ends_with("Marg") && !in_points(from) {
                1.0 / MM
            } else {
                1.0
            }
    }

    /// How far what is added to the size of a box that stands on its lower or right side moves its
    /// other side.
    fn moved(&self, n: usize, side: &'static str) -> f64 {
        let (far, more) = match side {
            "t" => ("b", "hOff"),
            "l" => ("r", "wOff"),
            _ => return 0.0,
        };
        let stands = self.said.contains_key(&(n, far)) && self.said.contains_key(&(n, more)) && !self.said.contains_key(&(n, side));
        if stands { self.get(n, more) } else { 0.0 }
    }

    /// Whether the box `n` is somewhere in the box `top`.
    fn within(&self, n: usize, top: usize) -> bool {
        std::iter::successors(self.tree.cells[n].parent, |p| self.tree.cells[*p].parent).any(|p| p == top)
    }

    /// A number as its constraint has it, without what bounds it. Of letters: whatever the rules made
    /// of them, as Office leaves the margins after them as they were.
    pub fn uncapped(&self, key: Key) -> f64 {
        self.said.get(&key).map_or_else(|| self.get(key.0, key.1), |s| self.worked(key, s))
    }

    pub fn get(&self, n: usize, t: &'static str) -> f64 {
        self.by_hand.get(&(n, t)).copied().unwrap_or_else(|| self.laid_out(n, t))
    }

    /// A number as the layout has it, whatever size its letters were given by hand.
    fn laid_out(&self, n: usize, t: &'static str) -> f64 {
        let key = (n, t);
        if let Some(v) = self.known.borrow().get(&key) {
            return *v;
        }
        if let Some(so_far) = self.busy.borrow().get(&key) {
            self.half.set(true);
            return so_far.unwrap_or(if t == "w" {
                self.size.0
            } else if t == "h" {
                self.size.1
            } else {
                0.0
            });
        }
        self.busy.borrow_mut().insert(key, None);
        let endless = |s: &Said| matches!(t, "w" | "h") && number(s.how, "val") == Some(f64::INFINITY) && s.how.attr("refType").is_none_or(|r| r == "none");
        let mut v = match (self.set.get(&key), self.said.get(&key)) {
            (Some(v), _) => *v,
            // as large as what is in it
            (None, Some(s)) if endless(s) => self.content(n, t),
            (None, Some(s)) => self.worked(key, s),
            (None, None) => self.usual(n, t),
        };
        if !self.set.contains_key(&key) {
            for s in self.bounds.get(&key).into_iter().flatten() {
                self.busy.borrow_mut().insert(key, Some(v));
                let bound = self.worked(key, s);
                v = if s.how.attr("op") == Some("lte") { v.min(bound) } else { v.max(bound) };
            }
        }
        if is_font(t)
            && let Some(cap) = self.caps.get(&self.group(key))
        {
            v = v.min(*cap);
        }
        let v = if v.is_finite() { v.clamp(-1.0e6, 1.0e6) } else { 0.0 };
        self.busy.borrow_mut().remove(&key);
        // what hangs on a number not yet done is worked out again when it is asked for
        if self.busy.borrow().is_empty() {
            self.half.set(false);
        }
        if !self.half.get() {
            self.known.borrow_mut().insert(key, v);
        }
        v
    }

    fn off(&self, n: usize, t: &'static str) -> f64 {
        if self.has(n, t) { self.get(n, t) } else { 0.0 }
    }

    /// The width or height of what stands in a line in a box.
    fn content(&self, n: usize, t: &'static str) -> f64 {
        let c = &self.tree.cells[n];
        let wide = !matches!(c.params.get("linDir"), Some(&("fromT" | "fromB")));
        let sizes = c.kids.iter().map(|k| self.get(*k, t));
        if c.alg == "lin" && wide == (t == "w") { sizes.sum() } else { sizes.fold(0.0, f64::max) }
    }

    /// A number nothing is said of.
    fn usual(&self, n: usize, t: &'static str) -> f64 {
        let parent = self.tree.cells[n].parent;
        let side = |a: &'static str, b: &'static str, mid: &'static str, size: &'static str| -> f64 {
            // where a side is follows from another and the size
            if t == a {
                if self.valued(n, mid) {
                    self.get(n, mid) - self.get(n, size) / 2.0
                } else if self.valued(n, b) {
                    self.get(n, b) - self.get(n, size)
                } else {
                    0.0
                }
            } else if t == b {
                self.get(n, a) + self.get(n, size)
            } else {
                self.get(n, a) + self.get(n, size) / 2.0
            }
        };
        match t {
            "w" if self.edges(n, "l", "r") => self.get(n, "r") - self.get(n, "l") + self.off(n, "rOff") - self.off(n, "lOff"),
            "h" if self.edges(n, "t", "b") => self.get(n, "b") - self.get(n, "t") + self.off(n, "bOff") - self.off(n, "tOff"),
            _ if self.named.contains(&(n, t)) => 0.0,
            "w" => parent.map_or(self.size.0, |p| self.get(p, "w")),
            "h" => parent.map_or(self.size.1, |p| self.get(p, "h")),
            "l" | "r" | "ctrX" => side("l", "r", "ctrX", "w"),
            "t" | "b" | "ctrY" => side("t", "b", "ctrY", "h"),
            "primFontSz" => LETTERS,
            "secFontSz" => self.get(n, "primFontSz") * SECOND,
            "lMarg" | "rMarg" => self.get(n, "primFontSz") * 0.56,
            "tMarg" | "bMarg" => self.get(n, "primFontSz") * 0.56,
            _ => 0.0,
        }
    }
}
