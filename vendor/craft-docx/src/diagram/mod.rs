//! SmartArt laid out from its parts (ECMA-376 Part 1 §21.4), for a file that keeps no drawing of it, as
//! those of Word 2007: the boxes its layout makes of its data, as large as its constraints and rules
//! have them, with the looks of its style and colours. What comes out is the drawing later versions of
//! Word keep beside a diagram (`dsp:drawing`), and goes the same way from there.

mod drawn;
mod links;
mod place;
mod tree;
mod values;
mod words;

#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};

use place::Placer;
use tree::Tree;
use values::{Key, Values, is_font, name_of, number};
pub(crate) use words::Measure;

use crate::xml::El;

/// The parts of a diagram.
pub(crate) struct Parts<'a> {
    pub data: &'a El,
    pub layout: &'a El,
    pub style: Option<&'a El>,
    pub colors: Option<&'a El>,
}

/// Most changes the rules of a diagram make before it is drawn as it is.
const MOST_STEPS: usize = 4000;
/// The largest letters a box starts with, points.
const LARGEST: f64 = 65.0;

/// How large the letters of a box are: those of its first level, and the others.
fn letters(tree: &Tree, v: &Values, n: usize) -> (f64, f64) {
    let first = v.get(n, "primFontSz").max(1.0);
    if !v.has(n, "secFontSz") {
        return (first, (first * 0.78).round());
    }
    let then = v.get(n, "secFontSz").max(1.0);
    // a list from its first level on has the letters of one
    (if tree.cells[n].params.get("stBulletLvl") == Some(&"1") { then } else { first }, then)
}

/// A number as the constraints have it, whatever was made of it since.
fn said(v: &mut Values, key: Key) -> f64 {
    let was = std::mem::take(&mut v.set);
    v.changed();
    let own = v.get(key.0, key.1);
    v.set = was;
    v.changed();
    own
}

/// The drawing of a diagram `w` by `h` points large. `None` when its layout makes no boxes.
pub(crate) fn drawing(parts: &Parts, w: f32, h: f32, m: &dyn Measure, look: &dyn Fn(&El) -> Option<[f64; 4]>) -> Option<El> {
    let tree = Tree::read(parts.data, parts.layout)?;
    let (w, h) = (f64::from(w).max(1.0), f64::from(h).max(1.0));
    let mut v = Values::new(&tree, (w, h));
    let solver = Solver::new(&tree, (w, h), m);
    for (n, paras) in solver.words.iter().enumerate() {
        // the largest letters of words that were all sized by hand
        let sizes: Option<Vec<f64>> = paras.iter().flat_map(|p| &p.runs).map(|r| r.size).collect();
        if let Some(most) = sizes.and_then(|s| s.into_iter().reduce(f64::max)) {
            v.by_hand.insert((n, "primFontSz"), most);
            if tree.cells[n].params.get("stBulletLvl") == Some(&"1") {
                v.by_hand.insert((n, "secFontSz"), most);
            }
        }
    }
    let laid = solver.solve(&mut v);
    Some(drawn::drawing(&tree, &v, &laid, parts, look))
}

/// Where the boxes ended up.
pub(super) struct Laid {
    pub at: Vec<place::Box4>,
    pub room: Vec<f64>,
    pub length: Vec<f64>,
}

struct Solver<'a, 't, 'm> {
    tree: &'t Tree<'a>,
    size: (f64, f64),
    m: &'m dyn Measure,
    words: Vec<Vec<words::Para<'a>>>,
    /// The boxes with rules, and which of them each has come to.
    rules: Vec<(usize, usize)>,
    /// Sizes that stretch for words, and how far.
    loose: HashMap<Key, f64>,
    /// Those that have room enough.
    settled: HashSet<Key>,
}

impl<'a, 't, 'm> Solver<'a, 't, 'm> {
    fn new(tree: &'t Tree<'a>, size: (f64, f64), m: &'m dyn Measure) -> Solver<'a, 't, 'm> {
        let words = (0..tree.cells.len()).map(|n| if tree.cells[n].alg == "tx" { words::paragraphs(tree, n) } else { Vec::new() }).collect();
        let rules = (0..tree.cells.len()).filter(|n| !tree.cells[*n].rules.is_empty()).map(|n| (n, 0)).collect();
        Solver { tree, size, m, words, rules, loose: HashMap::new(), settled: HashSet::new() }
    }

    fn lay(&self, v: &mut Values<'a, 't>, kept: &HashMap<Key, f64>) -> Laid {
        v.set = kept.clone();
        v.changed();
        let n = self.tree.cells.len();
        let mut p = Placer { v, at: vec![[0.0; 4]; n], room: vec![1.0; n], length: vec![0.0; n], used: vec![None; n] };
        p.all(self.size.0, self.size.1);
        Laid { at: p.at, room: p.room, length: p.length }
    }

    /// The room for words in a box: its width and height.
    fn room_for(&self, v: &Values<'a, 't>, laid: &Laid, n: usize) -> (f64, f64) {
        let b = laid.at[n];
        // the words of an arrow stand in the arrow
        let arrow = self.tree.cells[n].parent.filter(|p| self.tree.cells[*p].alg == "conn");
        let arrow = arrow.and_then(|p| links::Links { tree: self.tree, v, laid }.link(p)).as_ref().and_then(links::arrow_words);
        let (w, h) = match arrow {
            Some((r, _)) => (r[2], r[3]),
            None => {
                let [l, t, r, d] = links::text_room(self.tree, n, b[2], b[3]);
                let (w, h) = (b[2] - l - r, b[3] - t - d);
                if links::words_turned(self.tree, n) != 0 { (h, w) } else { (w, h) }
            }
        };
        (w - v.get(n, "lMarg") - v.get(n, "rMarg"), h - v.get(n, "tMarg") - v.get(n, "bMarg"))
    }

    fn fits(&self, v: &Values<'a, 't>, laid: &Laid, n: usize, letters_only: bool) -> bool {
        if self.words[n].iter().all(|p| p.runs.is_empty()) {
            return true;
        }
        // letters sized by hand stay as they are, whether they fit or not
        if letters_only && self.words[n].iter().all(|p| p.runs.is_empty() || p.by_hand && p.runs.iter().all(|r| r.size.is_some())) {
            return true;
        }
        let (w, h) = self.room_for(v, laid, n);
        let (widest, high) = words::extent(&self.words[n], letters(self.tree, v, n), w, false, self.m);
        widest <= w + 0.05 && high <= h + 0.05
    }

    fn solve(mut self, v: &mut Values<'a, 't>) -> Laid {
        let mut kept: HashMap<Key, f64> = Default::default();
        let mut laid = self.lay(v, &kept);
        for _ in 0..MOST_STEPS {
            let mut changed = false;
            for i in 0..self.rules.len() {
                let (n, mut at) = self.rules[i];
                let cell = &self.tree.cells[n];
                while let Some(rule) = cell.rules.get(at) {
                    let font = rule.attr("type").and_then(name_of).is_some_and(is_font);
                    let done = if cell.alg == "tx" {
                        self.fits(v, &laid, n, font)
                    } else {
                        // the letters of boxes in it that have no rules of their own hang on this one too
                        laid.room[n] > 0.9999
                            && !(font
                                && v.chosen(n, rule, "for", "forName", "ptType")
                                    .into_iter()
                                    .any(|k| self.tree.cells[k].rules.is_empty() && !self.fits(v, &laid, k, true)))
                    };
                    if done {
                        break;
                    }
                    if self.step(v, &mut kept, &laid, n, rule) {
                        changed = true;
                        break;
                    }
                    at += 1;
                }
                self.rules[i].1 = at;
            }
            if !changed {
                break;
            }
            let loose: Vec<Key> = self.loose.keys().copied().collect();
            self.restretch(v, &mut kept, &laid, &loose);
            laid = self.lay(v, &kept);
        }
        if self.split(v, &laid) {
            laid = self.lay(v, &kept);
        }
        laid
    }

    /// Where a word takes very small letters to go in its box, words go on in the next
    /// line, in the largest letters that leaves room for: whether there is such a box.
    fn split(&self, v: &mut Values<'a, 't>, laid: &Laid) -> bool {
        let sizes = |n: usize| if self.tree.cells[n].params.get("stBulletLvl") == Some(&"1") && v.has(n, "secFontSz") { "secFontSz" } else { "primFontSz" };
        let mut groups: HashMap<Key, Vec<usize>> = HashMap::new();
        for n in (0..self.tree.cells.len()).filter(|n| !self.words[*n].is_empty() && laid.at[*n][2] > 0.0 && !v.by_hand.contains_key(&(*n, sizes(*n)))) {
            groups.entry(v.group((n, sizes(n)))).or_default().push(n);
        }
        let mut went = false;
        for (group, all) in groups {
            let Some(least) = v.caps.get(&group).copied().filter(|c| *c <= 7.0) else { continue };
            let mut best = least;
            for size in (least as usize + 1)..=(LARGEST as usize) {
                v.caps.insert(group, size as f64);
                v.changed();
                let room = all.iter().all(|n| {
                    let (w, h) = self.room_for(v, laid, *n);
                    w > 0.0 && words::extent(&self.words[*n], letters(self.tree, v, *n), w, true, self.m).1 <= h + 0.05
                });
                if !room {
                    break;
                }
                best = size as f64;
            }
            v.caps.insert(group, best);
            v.changed();
            went |= best > least;
        }
        went
    }

    /// Takes a rule one step further: whether it still could.
    fn step(&mut self, v: &mut Values<'a, 't>, kept: &mut HashMap<Key, f64>, laid: &Laid, n: usize, rule: &El) -> bool {
        let Some(t) = rule.attr("type").and_then(name_of) else { return false };
        let targets = v.chosen(n, rule, "for", "forName", "ptType");
        let (val, fact, most) = (number(rule, "val"), number(rule, "fact"), number(rule, "max"));
        let mut went = false;
        if is_font(t) {
            let least = val.unwrap_or(5.0).max(1.0);
            let mut done = HashSet::new();
            for k in targets.into_iter().filter(|k| !v.by_hand.contains_key(&(*k, t))) {
                let key = v.group((k, t));
                let now = v.get(k, t).ceil();
                if done.insert(key) && now > least {
                    v.caps.insert(key, now - 1.0);
                    went = true;
                }
            }
        } else if matches!(t, "w" | "h") && self.tree.cells[n].alg == "lin" {
            // the boxes in a line may get as short as need be
            let wide = !matches!(self.tree.cells[n].params.get("linDir"), Some(&("fromT" | "fromB")));
            let Some(first) = targets.first().copied().filter(|_| wide == (t == "w") && laid.length[n] > 1.0001 && val.is_some_and(f64::is_finite)) else { return false };
            let floor = val.unwrap_or(0.0) * 72.0 / 25.4;
            v.set = kept.clone();
            v.changed();
            let whole = v.get(first, t).max(floor);
            let (mut low, mut up) = (floor, whole);
            for _ in 0..30 {
                let mid = (low + up) / 2.0;
                v.set = kept.clone();
                for k in &targets {
                    v.set.insert((*k, t), mid);
                }
                v.changed();
                let total: f64 = self.tree.cells[n].kids.iter().map(|k| v.get(*k, t)).sum();
                if total > laid.at[n][if wide { 2 } else { 3 }] { up = mid } else { low = mid }
            }
            if low > floor && low < whole - 0.01 {
                for k in &targets {
                    kept.insert((*k, t), low);
                }
                went = true;
            }
        } else if matches!(t, "w" | "h") {
            for k in targets {
                if self.words[k].is_empty() {
                    continue;
                }
                // as far as the rule lets it go
                let limit = match (val, fact) {
                    (Some(x), _) if x.is_infinite() => f64::INFINITY,
                    (Some(x), _) => x * 72.0 / 25.4,
                    (None, Some(f)) => {
                        let was = v.facts.insert((k, t), f);
                        let far = said(v, (k, t));
                        match was {
                            Some(f) => v.facts.insert((k, t), f),
                            None => v.facts.remove(&(k, t)),
                        };
                        v.changed();
                        far
                    }
                    _ => continue,
                }
                .min(most.unwrap_or(f64::INFINITY));
                went |= self.stretch(v, kept, laid, (k, t), limit);
            }
        }
        went
    }

    /// Makes a box as large as its words need, up to `limit`: whether that changed it.
    fn stretch(&mut self, v: &mut Values<'a, 't>, kept: &mut HashMap<Key, f64>, laid: &Laid, key: Key, limit: f64) -> bool {
        let group = v.group(key);
        let alike: Vec<Key> = (0..self.tree.cells.len()).map(|c| (c, key.1)).filter(|c| *c == key || v.group(*c) == group && v.has(c.0, c.1)).collect();
        for c in &alike {
            let far = self.loose.entry(*c).or_insert(limit);
            *far = far.max(limit);
        }
        self.restretch(v, kept, laid, &alike)
    }

    /// Boxes that stretch for their words, as large as they need to be for letters as they are now.
    fn restretch(&mut self, v: &mut Values<'a, 't>, kept: &mut HashMap<Key, f64>, laid: &Laid, keys: &[Key]) -> bool {
        let mut needs: HashMap<Key, f64> = HashMap::new();
        for key in keys {
            let (Some(limit), false) = (self.loose.get(key), self.words[key.0].is_empty()) else { continue };
            if limit.is_finite() && self.settled.contains(&v.group(*key)) {
                continue;
            }
            let own = if limit.is_infinite() {
                let was = std::mem::take(&mut v.set);
                v.changed();
                let own = v.uncapped(*key);
                v.set = was;
                v.changed();
                own
            } else {
                said(v, *key)
            };
            let need = self.needed(v, key.0, key.1, laid, own, *limit).min(*limit).max(own);
            let whole = needs.entry(v.group(*key)).or_insert(need);
            *whole = whole.max(need);
        }
        let mut went = false;
        for key in keys {
            let Some(need) = needs.get(&v.group(*key)) else { continue };
            if kept.get(key).is_none_or(|was| (was - need).abs() > 0.01) && (kept.contains_key(key) || *need > said(v, *key) + 0.01) {
                kept.insert(*key, *need);
                went = true;
            }
        }
        // once there is room enough, letters made smaller for other reasons leave a size as it is
        for (group, need) in needs {
            let enough = keys.iter().filter(|k| v.group(**k) == group).all(|k| self.loose.get(k).is_some_and(|l| need < *l - 0.01));
            if enough {
                self.settled.insert(group);
            }
        }
        went
    }

    /// The width or height a box needs for its words.
    fn needed(&self, v: &Values<'a, 't>, n: usize, t: &str, laid: &Laid, have: f64, limit: f64) -> f64 {
        let sizes = letters(self.tree, v, n);
        let b = laid.at[n];
        if t == "h" {
            let (w, _) = self.room_for(v, laid, n);
            let high = words::extent(&self.words[n], sizes, w, false, self.m).1;
            let [_, top, _, bottom] = links::text_room(self.tree, n, b[2], b[3]);
            return high + top + bottom + v.get(n, "tMarg") + v.get(n, "bMarg");
        }
        // as narrow as will do
        let margins = v.get(n, "lMarg") + v.get(n, "rMarg");
        let tall = b[3] - v.get(n, "tMarg") - v.get(n, "bMarg");
        let ok = |w: f64| {
            let [l, top, r, d] = links::text_room(self.tree, n, w, b[3]);
            let (widest, high) = words::extent(&self.words[n], sizes, w - margins - l - r, false, self.m);
            widest <= w - margins - l - r + 0.05 && high <= tall - top - d + 0.05
        };
        let far = if limit.is_finite() { limit } else { have * 50.0 };
        if !ok(far) {
            return far;
        }
        let (mut low, mut up) = (have, far);
        for _ in 0..40 {
            let mid = (low + up) / 2.0;
            if ok(mid) { up = mid } else { low = mid }
        }
        up
    }
}
