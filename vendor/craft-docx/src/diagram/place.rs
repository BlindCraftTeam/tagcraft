//! Where the boxes of a diagram stand: the algorithms of DrawingML's layouts (`dgm:alg`).

use super::tree::Tree;
use super::values::Values;
use crate::xml::El;

/// Left, top, width and height, points.
pub(super) type Box4 = [f64; 4];

/// How close two lengths are the same.
const SAME: f64 = 0.01;

fn hundredths(e: Option<&El>, name: &str) -> Option<f64> {
    e?.attr(name)?.parse::<f64>().ok().filter(|v| v.is_finite()).map(|v| v / 100_000.0)
}

pub(super) struct Placer<'a, 't, 'v> {
    pub v: &'v mut Values<'a, 't>,
    pub at: Vec<Box4>,
    /// How far each box has too little room for what is in it, as the part of it there is room for.
    pub room: Vec<f64>,
    /// The same for a line, of its length only, before it is made to fit.
    pub length: Vec<f64>,
    /// The box round what stands in a line.
    pub used: Vec<Option<Box4>>,
}

impl<'a, 't> Placer<'a, 't, '_> {
    fn tree(&self) -> &'t Tree<'a> {
        self.v.tree
    }

    fn param(&self, n: usize, name: &str) -> &'a str {
        self.tree().cells[n].params.get(name).copied().unwrap_or("")
    }

    /// The width or height of a box, as scaled by hand.
    fn size(&self, n: usize, wide: bool) -> f64 {
        let t = if wide { "w" } else { "h" };
        let custom = hundredths(self.tree().cells[n].custom, if wide { "custScaleX" } else { "custScaleY" });
        let v = self.v.get(n, t);
        // only a space may be less than nothing: what follows it stands over what comes before
        (if self.tree().cells[n].alg == "sp" { v } else { v.max(0.0) }) * custom.unwrap_or(1.0)
    }

    pub fn all(&mut self, w: f64, h: f64) {
        self.place(0, [0.0, 0.0, w, h], 0);
        // what was moved by hand
        for n in 1..self.at.len() {
            let c = &self.tree().cells[n];
            if c.custom.is_none() || c.alg == "conn" {
                continue;
            }
            let by = |names: [&str; 2], size: f64| names.iter().filter_map(|a| hundredths(c.custom, a)).sum::<f64>() * size;
            let scale = |name: &str| hundredths(c.custom, name).filter(|s| *s > 0.0).unwrap_or(1.0);
            // a part of its own size, or where that would put it on the next box, of the way there
            let span = |wide: bool, size: f64| {
                let part = by([if wide { "custLinFactNeighborX" } else { "custLinFactNeighborY" }, ""], 1.0);
                self.to_neighbour(n, wide, part > 0.0).filter(|gap| part.abs() * size > *gap).unwrap_or(size)
            };
            let (sx, sy) = (self.at[n][2] / scale("custScaleX"), self.at[n][3] / scale("custScaleY"));
            let (dx, dy) = (
                by(["custLinFactX", ""], sx) + by(["custLinFactNeighborX", ""], span(true, sx)),
                by(["custLinFactY", ""], sy) + by(["custLinFactNeighborY", ""], span(false, sy)),
            );
            if dx == 0.0 && dy == 0.0 {
                continue;
            }
            let held = |from: f64, size: f64, by: f64, room: f64| if size > room { from + by } else { (from + by).clamp(0.0, room - size) };
            let b = self.at[n];
            let (x, y) = (held(b[0], b[2], dx, w), held(b[1], b[3], dy, h));
            let moved = (x - b[0], y - b[1]);
            let inside = self.v.under(n);
            // and what goes with it
            let with: Vec<usize> =
                c.parent.map(|p| self.tree().cells[p].kids.clone()).unwrap_or_default().into_iter().filter(|k| self.move_with(*k) == Some(c.name)).collect();
            for k in inside.into_iter().chain(with).chain([n]) {
                self.at[k][0] += moved.0;
                self.at[k][1] += moved.1;
            }
        }
    }

    /// How far it is to the next box that way in the line a box stands in, or in one round that.
    fn to_neighbour(&self, n: usize, wide: bool, after: bool) -> Option<f64> {
        let (i, size) = if wide { (0, 2) } else { (1, 3) };
        let own = self.at[n];
        let mut here = n;
        loop {
            let p = self.tree().cells[here].parent.filter(|p| self.tree().cells[*p].alg == "lin")?;
            if wide != matches!(self.param(p, "linDir"), "fromT" | "fromB") {
                let others = self.tree().cells[p].kids.iter().filter(|k| **k != here && self.tree().cells[**k].alg != "sp");
                let solid = others
                    .filter_map(|k| if self.has_shape(*k) || !self.holds_line(*k) { Some(self.at[*k]) } else { self.drawn_in(*k) })
                    .filter(|b| b[2] > 0.0 && b[3] > 0.0);
                let gaps = solid.map(|b| if after { b[i] - own[i] - own[size] } else { own[i] - b[i] - b[size] });
                if let Some(gap) = gaps.filter(|g| *g >= -SAME).min_by(f64::total_cmp) {
                    return Some(gap.max(0.0));
                }
            }
            here = p;
        }
    }

    fn move_with(&self, n: usize) -> Option<&'a str> {
        self.tree().cells[n].move_with
    }

    fn place(&mut self, n: usize, b: Box4, depth: usize) {
        self.at[n] = b;
        if depth > 90 || self.tree().cells[n].kids.is_empty() {
            return;
        }
        let set = |v: &mut Values, t: &'static str, now: f64| {
            if (v.get(n, t) - now).abs() > SAME {
                v.put(n, t, now);
            }
        };
        // scaled by hand, a box gives what is in it its new size
        set(self.v, "w", b[2]);
        set(self.v, "h", b[3]);
        match self.tree().cells[n].alg {
            "lin" => self.line(n, b, depth),
            "snake" => self.snake(n, b, depth),
            "cycle" => self.cycle(n, b, depth),
            "hierChild" | "hierRoot" => self.family(n, b, depth),
            "pyra" => self.pyramid(n, b, depth),
            _ => self.composite(n, b, depth),
        }
    }

    fn composite(&mut self, n: usize, b: Box4, depth: usize) {
        let b = match self.param(n, "ar").parse::<f64>() {
            Ok(ar) if ar > 0.0 && b[3] > 0.0 => {
                let (w, h) = if b[2] / b[3] > ar { (b[3] * ar, b[3]) } else { (b[2], b[2] / ar) };
                [b[0] + (b[2] - w) / 2.0, b[1] + (b[3] - h) / 2.0, w, h]
            }
            _ => b,
        };
        if (self.v.get(n, "w") - b[2]).abs() > SAME || (self.v.get(n, "h") - b[3]).abs() > SAME {
            self.v.put(n, "w", b[2]);
            self.v.put(n, "h", b[3]);
        }
        let boxes = self.composed(n);
        for (k, r) in &boxes {
            self.place(*k, [b[0] + r[0], b[1] + r[1], r[2], r[3]], depth + 1);
        }
        // arrows round its boxes keep them where they are
        if n != 0 || self.tree().cells[n].kids.iter().any(|k| self.tree().cells[*k].alg == "conn") {
            return;
        }
        let Some(round) = self.drawn_in(n) else { return };
        // more than there is room for is made smaller
        let s = (b[2] / round[2].max(SAME)).min(b[3] / round[3].max(SAME));
        if n == 0 && s < 0.999 && self.room[n] == 1.0 {
            self.room[n] = s;
            let mut scaled = Vec::new();
            for (k, _) in &boxes {
                // the sizes that follow from these are worked out again
                for t in ["w", "h"] {
                    if self.v.of_parent(*k, t) {
                        let now = self.v.get(*k, t);
                        scaled.push(((*k, t), now * s));
                    }
                }
            }
            if scaled.is_empty() {
                // nothing but each other holds them: all are made smaller, to what they take up
                let held = boxes.iter().map(|(_, r)| (b[2] / r[2].max(SAME)).min(b[3] / r[3].max(SAME))).fold(s, f64::min);
                for (k, _) in &boxes {
                    scaled.extend(["w", "h"].map(|t| ((*k, t), self.v.get(*k, t) * held)));
                }
            }
            self.v.set.extend(scaled);
            self.v.changed();
            return self.composite(n, b, depth);
        }
        // what is in it stands in its middle, whatever room it leaves
        let free = |i: usize, name: &str| match self.param(n, name) {
            "none" => 0.0,
            "l" | "t" => b[i] - round[i],
            "r" | "b" => b[i] + b[i + 2] - round[i] - round[i + 2],
            _ => b[i] + (b[i + 2] - round[i + 2]) / 2.0 - round[i],
        };
        let (dx, dy) = (free(0, "horzAlign"), free(1, "vertAlign"));
        for k in self.v.under(n) {
            self.at[k][0] += dx;
            self.at[k][1] += dy;
        }
    }

    /// Whether anything is drawn for a box itself.
    fn has_shape(&self, n: usize) -> bool {
        let c = &self.tree().cells[n];
        c.alg != "conn" && c.shape.and_then(|s| s.attr("type")).is_some_and(|t| !t.is_empty())
    }

    /// The box round all that is drawn in a box, as placed.
    fn drawn_in(&self, n: usize) -> Option<Box4> {
        self.v.under(n).into_iter().filter(|k| self.has_shape(*k)).map(|k| self.at[k]).filter(|r| r[2] > 0.0 || r[3] > 0.0).reduce(joined)
    }

    /// The boxes in a composite, from its corner.
    fn composed(&self, n: usize) -> Vec<(usize, Box4)> {
        let off = |k: usize, t: &'static str| if self.v.has(k, t) { self.v.get(k, t) } else { 0.0 };
        let of = |k: usize| {
            let (w0, h0) = (self.v.get(k, "w"), self.v.get(k, "h"));
            let (w, h) = (self.size(k, true), self.size(k, false));
            // placed by its right or lower side, it goes with that
            let far = |a: &'static str, mid: &'static str, b: &'static str, by: &'static str, size: &'static str| {
                if !self.v.has(k, a) && !self.v.valued(k, mid) && self.v.valued(k, b) {
                    off(k, by) - off(k, size)
                } else if !self.v.has(k, a) && self.v.valued(k, mid) {
                    -off(k, size) / 2.0
                } else {
                    0.0
                }
            };
            let (x, y) = (
                self.v.get(k, "l") + off(k, "lOff") + off(k, "ctrXOff") + far("l", "ctrX", "r", "rOff", "wOff"),
                self.v.get(k, "t") + off(k, "tOff") + off(k, "ctrYOff") + far("t", "ctrY", "b", "bOff", "hOff"),
            );
            // scaled by hand about its middle
            (k, [x - (w - w0) / 2.0, y - (h - h0) / 2.0, w + off(k, "wOff"), h + off(k, "hOff")])
        };
        let of = |k: usize| {
            let (k, r) = of(k);
            // what goes with a box scaled by hand is scaled with it
            let cells = &self.tree().cells;
            let lead = self.move_with(k).and_then(|name| cells[n].kids.iter().copied().find(|c| cells[*c].name == name)).filter(|l| *l != k);
            let Some(lead) = lead else { return (k, r) };
            let scale = |name: &str| hundredths(cells[lead].custom, name).filter(|s| *s > 0.0).unwrap_or(1.0);
            let (sx, sy) = (scale("custScaleX"), scale("custScaleY"));
            if sx == 1.0 && sy == 1.0 {
                return (k, r);
            }
            let (w, h, x, y) = (self.v.get(lead, "w"), self.v.get(lead, "h"), self.v.get(lead, "l"), self.v.get(lead, "t"));
            let (cx, cy) = (x + w / 2.0, y + h / 2.0);
            (k, [cx + (r[0] - cx) * sx, cy + (r[1] - cy) * sy, r[2] * sx, r[3] * sy])
        };
        self.tree().cells[n].kids.iter().filter(|k| self.tree().cells[**k].alg != "conn").map(|k| of(*k)).collect()
    }

    fn line(&mut self, n: usize, b: Box4, depth: usize) {
        // twice where what is drawn in its boxes is larger than they are
        self.in_form(n);
        self.nested(n, b);
        let _ = (0..6).any(|i| self.lined(n, b, depth, i == 5));
    }

    /// Makes the boxes in a box no larger than their form lets them be.
    fn in_form(&mut self, n: usize) {
        for k in self.tree().cells[n].kids.clone() {
            if let Some(ar) = self.tree().cells[k].params.get("ar").and_then(|a| a.parse::<f64>().ok()).filter(|a| *a > 0.0) {
                let (w, h) = (self.v.get(k, "w"), self.v.get(k, "h"));
                self.v.set.insert((k, "w"), w.min(h * ar));
                self.v.set.insert((k, "h"), h.min(w / ar));
                self.v.changed();
            }
        }
    }

    /// Whether a box only holds others in a line.
    fn holds_line(&self, n: usize) -> bool {
        self.tree().cells[n].alg == "lin" && !self.has_shape(n) && !self.tree().cells[n].kids.is_empty()
    }

    /// Whether a box is a space of which nothing says how broad it is.
    fn airy(&self, n: usize, wide: bool) -> bool {
        self.tree().cells[n].alg == "sp" && !self.has_shape(n) && !self.v.has(n, if wide { "w" } else { "h" })
    }

    /// Makes the lines in a box as large as what is in them, from the innermost out: whether any
    /// is larger than it was to be.
    fn grow(&mut self, n: usize, depth: usize) -> bool {
        let c = &self.tree().cells[n];
        if c.alg == "lin" && c.kids.is_empty() && !self.has_shape(n) {
            // there is nothing in it
            self.v.put(n, "w", 0.0);
            self.v.put(n, "h", 0.0);
            return false;
        }
        if !self.holds_line(n) || depth > 90 {
            return false;
        }
        let kids = self.tree().cells[n].kids.clone();
        let mut grown = false;
        for k in &kids {
            grown |= self.grow(*k, depth + 1);
        }
        let wide = !matches!(self.param(n, "linDir"), "fromT" | "fromB");
        let (mut long, mut broad): (f64, f64) = (0.0, 0.0);
        for k in &kids {
            long += self.size(*k, wide);
            if !self.airy(*k, !wide) {
                broad = broad.max(self.size(*k, !wide));
            }
        }
        for (t, need) in if wide { [("w", long), ("h", broad)] } else { [("h", long), ("w", broad)] } {
            let now = self.v.get(n, t);
            if (need - now).abs() > SAME {
                if need < now && (t == "w") == wide {
                    // no smaller than what is in it, which stays as it is
                    for k in &kids {
                        let size = self.v.get(*k, t);
                        self.v.set.insert((*k, t), size);
                    }
                }
                self.v.put(n, t, need);
                grown |= need > now;
            }
        }
        grown
    }

    /// Lines in lines are made smaller all together, so that boxes that were alike stay so.
    fn nested(&mut self, n: usize, b: Box4) {
        let kids = self.tree().cells[n].kids.clone();
        let deep = |k: &usize| {
            self.holds_line(*k) && self.tree().cells[*k].kids.iter().any(|c| self.holds_line(*c) && self.tree().cells[*c].kids.iter().any(|d| self.holds_line(*d)))
        };
        // or lines that are not as high (in a column) as they were given room to be
        let loose = |k: &usize| {
            let across = if matches!(self.param(n, "linDir"), "fromT" | "fromB") { "h" } else { "w" };
            self.holds_line(*k) && matches!(self.param(*k, "linDir"), "fromT" | "fromB") != (across == "h") && {
                let most = self.tree().cells[*k].kids.iter().filter(|c| !self.airy(**c, across == "w")).map(|c| self.size(*c, across == "w")).fold(0.0, f64::max);
                most > SAME && most < self.v.get(*k, across) * 0.98
            }
        };
        if !kids.iter().any(|k| deep(k) || loose(k)) {
            return;
        }
        // what nothing is said of does not grow with the box round it
        let lines: Vec<usize> = kids.iter().flat_map(|k| self.v.under(*k)).filter(|k| self.tree().cells[*k].alg == "lin").collect();
        let now: Vec<(f64, f64)> = lines.iter().map(|k| (self.v.get(*k, "w"), self.v.get(*k, "h"))).collect();
        for (k, (w, h)) in lines.into_iter().zip(now) {
            self.v.set.insert((k, "w"), w);
            self.v.set.insert((k, "h"), h);
        }
        self.v.changed();
        let mut grown = false;
        for k in &kids {
            grown |= self.grow(*k, 0);
        }
        if !grown {
            return;
        }
        let wide = !matches!(self.param(n, "linDir"), "fromT" | "fromB");
        let long: f64 = kids.iter().map(|k| self.size(*k, wide)).sum();
        let broad = kids.iter().map(|k| self.size(*k, !wide)).fold(0.0, f64::max);
        let (w, h) = if wide { (long, broad) } else { (broad, long) };
        let (sx, sy) = ((b[2] / w.max(SAME)).min(1.0), (b[3] / h.max(SAME)).min(1.0));
        let all: Vec<usize> = kids.iter().flat_map(|k| self.v.under(*k).into_iter().chain([*k])).collect();
        let now: Vec<(f64, f64)> = all.iter().map(|k| (self.v.get(*k, "w"), self.v.get(*k, "h"))).collect();
        for (k, (w, h)) in all.into_iter().zip(now) {
            self.v.set.insert((k, "w"), w * sx);
            self.v.set.insert((k, "h"), h * sy);
        }
        self.v.changed();
        self.room[n] = self.room[n].min(sx).min(sy);
    }

    /// Stands boxes in a line: whether that is done with.
    fn lined(&mut self, n: usize, b: Box4, depth: usize, last: bool) -> bool {
        let dir = self.param(n, "linDir");
        let wide = !matches!(dir, "fromT" | "fromB");
        let (main, cross) = if wide { ("w", 2) } else { ("h", 3) };
        let kids: Vec<usize> = self.tree().cells[n].kids.clone();
        let (room, across) = (b[cross], b[5 - cross]);
        let total: f64 = kids.iter().map(|k| self.size(*k, wide)).sum();
        self.room[n] = self.room[n].min(if total > room + SAME { room / total } else { 1.0 });
        self.length[n] = self.length[n].max(total / room.max(SAME));
        if total > room + SAME {
            let now: Vec<f64> = kids.iter().map(|k| self.v.get(*k, main) * room / total).collect();
            for (k, v) in kids.iter().zip(now) {
                self.v.put(*k, main, v);
            }
        }
        // one scaled by hand may stand out at the sides
        let widest = kids.iter().map(|k| self.v.get(*k, if wide { "h" } else { "w" }).min(self.size(*k, !wide))).fold(0.0, f64::max);
        if widest > across + SAME {
            self.room[n] = self.room[n].min(across / widest);
            let now: Vec<(f64, f64)> = kids.iter().map(|k| (self.v.get(*k, "w"), self.v.get(*k, "h"))).collect();
            for (k, (w, h)) in kids.iter().zip(now) {
                let s = across / widest;
                // only what follows from the length shrinks with it
                let bound = self.follows(*k, wide);
                if bound || !wide {
                    self.v.put(*k, "w", w * s);
                }
                if bound || wide {
                    self.v.put(*k, "h", h * s);
                }
            }
        }
        let back = matches!(dir, "fromR" | "fromB");
        // each goes to the corner first: a composite is as large as what is drawn in it
        let mut wrapped = false;
        let mut sizes: Vec<(f64, f64)> = Vec::new();
        for k in &kids {
            let (w, h) = (self.size(*k, true), self.size(*k, false));
            self.place(*k, [b[0], b[1], w, h], depth + 1);
            let c = &self.tree().cells[*k];
            let wraps = c.alg == "composite" && !self.has_shape(*k) && !c.params.contains_key("ar");
            let r = if wraps {
                self.v.under(*k).into_iter().filter(|k| self.tree().cells[*k].alg != "conn").map(|k| self.at[k]).filter(|r| r[2] > 0.0 && r[3] > 0.0).reduce(joined)
            } else if c.alg == "lin" && !self.has_shape(*k) {
                self.used[*k]
            } else {
                None
            }
            .unwrap_or([b[0], b[1], w, h]);
            wrapped |= wraps;
            self.shift(*k, b[0] - r[0], b[1] - r[1]);
            sizes.push(if wide { (r[2], r[3]) } else { (r[3], r[2]) });
        }
        let total: f64 = sizes.iter().map(|s| s.0).sum();
        if !last && total > room * 1.001 + SAME {
            for k in &kids {
                let now = self.v.get(*k, main) * room / total;
                self.v.set.insert((*k, main), now);
            }
            self.v.changed();
            self.room[n] = self.room[n].min(room / total);
            return false;
        }
        // what is drawn leaves room over that was taken from it
        let more = (room / total.max(SAME)).min(1.0 / self.room[n]);
        if !last && wrapped && more > 1.002 && total > SAME {
            for k in &kids {
                let now = self.v.get(*k, main) * more;
                self.v.set.insert((*k, main), now);
            }
            self.v.changed();
            self.room[n] *= more;
            return false;
        }
        let side = |p: &str, free: f64| match p {
            "l" | "t" => 0.0,
            "r" | "b" => free,
            _ => free / 2.0,
        };
        let mut at = side(self.param(n, if wide { "horzAlign" } else { "vertAlign" }), room - total);
        // a space nothing is said of is as broad as the line, and counts for nothing
        let whole = kids.iter().zip(&sizes).filter(|(k, _)| !self.airy(**k, !wide)).map(|(_, s)| s.1).fold(0.0, f64::max);
        let edge = side(self.param(n, if wide { "vertAlign" } else { "horzAlign" }), across - whole);
        if whole > across * 1.001 + SAME {
            self.room[n] = self.room[n].min(across / whole);
        }
        let line = (b[0] + if wide { at } else { edge }, b[1] + if wide { edge } else { at });
        self.used[n] = Some(if wide { [line.0, line.1, total, whole] } else { [line.0, line.1, whole, total] });
        let align = self.param(n, if wide { "nodeVertAlign" } else { "nodeHorzAlign" });
        for (k, (long, broad)) in kids.iter().zip(sizes) {
            let along = if back { room - at - long } else { at };
            let over = edge + side(align, whole - broad);
            let (dx, dy) = if wide { (along, over) } else { (over, along) };
            self.shift(*k, dx, dy);
            at += long;
        }
        true
    }

    /// Moves a box with all that is in it.
    fn shift(&mut self, n: usize, dx: f64, dy: f64) {
        for k in self.v.under(n).into_iter().chain([n]) {
            self.at[k][0] += dx;
            self.at[k][1] += dy;
        }
    }

    /// Whether the height of a box follows from its width (or, in a column, the other way round).
    fn follows(&mut self, k: usize, wide: bool) -> bool {
        let (main, other) = if wide { ("w", "h") } else { ("h", "w") };
        let (now, before) = (self.v.get(k, main), self.v.get(k, other));
        let was = self.v.set.insert((k, main), now * 0.5);
        self.v.changed();
        let after = self.v.get(k, other);
        match was {
            Some(w) => self.v.set.insert((k, main), w),
            None => self.v.set.remove(&(k, main)),
        };
        self.v.changed();
        (after - before).abs() > SAME
    }

    fn snake(&mut self, n: usize, b: Box4, depth: usize) {
        self.in_form(n);
        let cells = &self.tree().cells;
        let by_row = self.param(n, "flowDir") != "col";
        let (nodes, steps): (Vec<usize>, Vec<usize>) =
            cells[n].kids.iter().partition(|k| !matches!(self.tree().data.points[cells[**k].point].kind, super::tree::Kind::Sibling));
        if nodes.is_empty() {
            return;
        }
        if self.param(n, "off") == "off" && self.param(n, "bkPtFixedVal") == "1" && nodes.len() > 1 {
            return self.stairs(n, &nodes, b, depth);
        }
        // the width of a step lies between two in a row
        let step = steps.iter().map(|k| self.size(*k, by_row)).fold(0.0, f64::max);
        let sp = self.v.get(n, "sp");
        let (along, over) = if by_row { (b[2], b[3]) } else { (b[3], b[2]) };
        let sizes: Vec<(f64, f64)> = nodes.iter().map(|k| (self.size(*k, by_row), self.size(*k, !by_row))).collect();
        let (long, broad) = sizes.iter().fold((0.0, 0.0), |(a, c), s| (f64::max(a, s.0), f64::max(c, s.1)));
        let fixed = if self.param(n, "bkpt") == "fixed" { self.param(n, "bkPtFixedVal").parse::<usize>().ok().filter(|v| *v > 0) } else { None };
        let fit = |c: usize| {
            let rows = nodes.len().div_ceil(c) as f64;
            let c = c as f64;
            (along / (c * long + (c - 1.0) * step).max(SAME)).min(over / (rows * broad + (rows - 1.0) * sp).max(SAME))
        };
        let columns = fixed.map_or_else(|| (1..=nodes.len()).fold(1, |best, c| if fit(c) >= fit(best) - 1.0e-9 { c } else { best }), |c| c.min(nodes.len()));
        let s = fit(columns).min(1.0);
        self.room[n] = s;
        for k in cells[n].kids.clone() {
            let (w, h) = (self.v.get(k, "w"), self.v.get(k, "h"));
            self.v.set.insert((k, "w"), w * s);
            self.v.set.insert((k, "h"), h * s);
        }
        self.v.changed();
        let (long, broad, step, sp) = (long * s, broad * s, step * s, sp * s);
        let rows = nodes.len().div_ceil(columns);
        let high = rows as f64 * broad + (rows as f64 - 1.0) * sp;
        let whole = columns as f64 * long + (columns as f64 - 1.0) * step;
        let corner = self.param(n, "grDir");
        let (from_right, from_bottom) = (matches!(corner, "tR" | "bR"), matches!(corner, "bL" | "bR"));
        let turning = self.param(n, "contDir") == "revDir";
        for (i, k) in nodes.iter().enumerate() {
            let (row, mut column) = (i / columns, i % columns);
            let here = (nodes.len() - row * columns).min(columns);
            if turning && row % 2 == 1 {
                column = columns - 1 - column;
            }
            let free = if self.param(n, "off") == "ctr" && !turning { (columns - here) as f64 * (long + step) / 2.0 } else { 0.0 };
            let (w, h) = (self.size(*k, true), self.size(*k, false));
            let (size, width) = if by_row { (w, h) } else { (h, w) };
            let a = (along - whole) / 2.0 + free + column as f64 * (long + step) + (long - size) / 2.0;
            let o = (over - high) / 2.0 + row as f64 * (broad + sp) + (broad - width) / 2.0;
            let (mut x, mut y) = if by_row { (a, o) } else { (o, a) };
            if from_right {
                x = b[2] - x - w;
            }
            if from_bottom {
                y = b[3] - y - h;
            }
            self.place(*k, [b[0] + x, b[1] + y, w, h], depth + 1);
        }
    }

    /// Rows of one box, each further in than the last by a part of how broad what is drawn in them is.
    fn stairs(&mut self, n: usize, nodes: &[usize], b: Box4, depth: usize) {
        let drawn = |p: &Self, k: usize| {
            let own = [0.0, 0.0, p.size(k, true), p.size(k, false)];
            if p.tree().cells[k].alg != "composite" || p.has_shape(k) {
                return own;
            }
            p.composed(k).into_iter().filter(|(c, _)| p.has_shape(*c)).map(|(_, r)| r).reduce(joined).unwrap_or(own)
        };
        let boxes: Vec<Box4> = nodes.iter().map(|k| drawn(self, *k)).collect();
        let sp = self.v.get(n, "sp");
        let over = self.v.get(n, "alignOff") * boxes.iter().map(|r| r[2]).fold(0.0, f64::max);
        let mut stands = Vec::new();
        let mut y = 0.0;
        for (i, r) in boxes.iter().enumerate() {
            stands.push([i as f64 * over, y, r[2], r[3]]);
            y += r[3] + sp;
        }
        let Some(round) = stands.iter().copied().reduce(joined) else { return };
        let s = (b[2] / round[2].max(SAME)).min(b[3] / round[3].max(SAME)).min(1.0);
        self.room[n] = s;
        for k in self.tree().cells[n].kids.clone() {
            let (w, h) = (self.v.get(k, "w"), self.v.get(k, "h"));
            self.v.set.insert((k, "w"), w * s);
            self.v.set.insert((k, "h"), h * s);
        }
        self.v.changed();
        let (x0, y0) = (b[0] + (b[2] - round[2] * s) / 2.0, b[1] + (b[3] - round[3] * s) / 2.0);
        let (right, bottom) = (matches!(self.param(n, "grDir"), "tR" | "bR"), matches!(self.param(n, "grDir"), "bL" | "bR"));
        for ((k, r), at) in nodes.iter().zip(boxes).zip(stands) {
            let x = if right { round[2] - at[0] - at[2] } else { at[0] };
            let y = if bottom { round[3] - at[1] - at[3] } else { at[1] };
            let (w, h) = (self.size(*k, true), self.size(*k, false));
            self.place(*k, [x0 + (x - r[0]) * s, y0 + (y - r[1]) * s, w, h], depth + 1);
        }
    }

    fn cycle(&mut self, n: usize, b: Box4, depth: usize) {
        let cells = &self.tree().cells;
        let mut ring: Vec<usize> = cells[n]
            .kids
            .iter()
            .copied()
            .filter(|k| {
                cells[*k].alg != "conn"
                    && (cells[*k].alg != "sp" || self.has_shape(*k))
                    && !matches!(self.tree().data.points[cells[*k].point].kind, super::tree::Kind::Sibling)
            })
            .collect();
        let middle = if self.param(n, "ctrShpMap") == "fNode" && ring.len() > 1 { Some(ring.remove(0)) } else { None };
        if ring.is_empty() {
            return;
        }
        let number = |name: &str, usual: f64| self.param(n, name).parse::<f64>().unwrap_or(usual);
        let (start, span) = (number("stAng", 0.0), number("spanAng", 360.0));
        let count = ring.len() as f64;
        let each = if span.abs() >= 360.0 {
            span / count
        } else if ring.len() > 1 {
            span / (count - 1.0)
        } else {
            0.0
        };
        let angle = |i: usize| (start + each * i as f64).to_radians();
        let sizes: Vec<(f64, f64)> = ring.iter().map(|k| (self.size(*k, true), self.size(*k, false))).collect();
        let core = middle.map_or((0.0, 0.0), |k| (self.size(k, true), self.size(k, false)));
        let (sib, sp) = (self.v.get(n, "sibSp"), self.v.get(n, "sp"));
        let round = |k: usize| self.tree().cells[k].shape.and_then(|s| s.attr("type")) == Some("ellipse");
        // how far a box reaches from its middle that way
        let reach = |k: Option<usize>, (w, h): (f64, f64), (x, y): (f64, f64)| {
            let (x, y) = (x.abs().max(1.0e-9), y.abs().max(1.0e-9));
            if k.is_some_and(round) { 0.5 / ((x / w.max(SAME)).powi(2) + (y / h.max(SAME)).powi(2)).sqrt() } else { (w / 2.0 / x).min(h / 2.0 / y) }
        };
        let mut radius: f64 = 0.0;
        for i in 0..ring.len() {
            let (a, j) = (angle(i), (i + 1) % ring.len());
            let way = (a.sin(), -a.cos());
            if let Some(m) = middle {
                radius = radius.max(reach(Some(m), core, way) + sp + reach(Some(ring[i]), sizes[i], way));
            }
            if ring.len() > 1 && (j > 0 || span.abs() >= 360.0) {
                let c = angle(if j == 0 { ring.len() } else { j });
                let chord = (c.sin() - a.sin(), a.cos() - c.cos());
                let long = chord.0.hypot(chord.1);
                if long > 1.0e-6 {
                    let way = (chord.0 / long, chord.1 / long);
                    radius = radius.max((reach(Some(ring[i]), sizes[i], way) + reach(Some(ring[j]), sizes[j], way) + sib) / long);
                }
            }
        }
        // a ring as large as the layout has it
        if self.v.has(n, "diam") && self.v.get(n, "diam") != 0.0 {
            radius = self.v.get(n, "diam").abs() / 2.0;
        }
        let mut boxes: Vec<Box4> = (0..ring.len())
            .map(|i| {
                let (w, h) = sizes[i];
                let far = radius * hundredths(cells[ring[i]].custom, "custRadScaleRad").unwrap_or(1.0);
                let a = angle(i) + hundredths(cells[ring[i]].custom, "custRadScaleInc").unwrap_or(0.0) * each.to_radians() / 2.0;
                [far * a.sin() - w / 2.0, -far * a.cos() - h / 2.0, w, h]
            })
            .collect();
        boxes.extend(middle.map(|_| [-core.0 / 2.0, -core.1 / 2.0, core.0, core.1]));
        ring.extend(middle);
        self.fitted(n, b, &ring, boxes, depth);
    }

    /// Boxes worked out beside one another, made small enough for the room and put in its middle.
    fn fitted(&mut self, n: usize, b: Box4, kids: &[usize], boxes: Vec<Box4>, depth: usize) -> (f64, f64, f64) {
        let (x0, y0) = boxes.iter().fold((f64::MAX, f64::MAX), |(x, y), r| (x.min(r[0]), y.min(r[1])));
        let (x1, y1) = boxes.iter().fold((f64::MIN, f64::MIN), |(x, y), r| (x.max(r[0] + r[2]), y.max(r[1] + r[3])));
        let s = (b[2] / (x1 - x0).max(SAME)).min(b[3] / (y1 - y0).max(SAME)).min(1.0);
        self.room[n] = s;
        for k in self.tree().cells[n].kids.clone() {
            let (w, h) = (self.v.get(k, "w"), self.v.get(k, "h"));
            self.v.set.insert((k, "w"), w * s);
            self.v.set.insert((k, "h"), h * s);
        }
        self.v.changed();
        let (x, y) = (b[0] + (b[2] - (x1 - x0) * s) / 2.0, b[1] + (b[3] - (y1 - y0) * s) / 2.0);
        for (k, r) in kids.iter().zip(boxes) {
            self.place(*k, [x + (r[0] - x0) * s, y + (r[1] - y0) * s, r[2] * s, r[3] * s], depth + 1);
        }
        (s, x - x0 * s, y - y0 * s)
    }

    fn pyramid(&mut self, n: usize, b: Box4, depth: usize) {
        let kids: Vec<usize> = self.tree().cells[n].kids.iter().copied().filter(|k| self.tree().cells[*k].alg != "conn").collect();
        let down = matches!(self.param(n, "linDir"), "fromT");
        let heights: Vec<f64> = kids.iter().map(|k| self.size(*k, false).max(0.0)).collect();
        let total: f64 = heights.iter().sum();
        if total <= 0.0 {
            return;
        }
        let ratio = self.v.get(n, "pyraAcctRatio").clamp(0.0, 0.9);
        let whole = b[2] * (1.0 - ratio);
        // text beside it stands after it, or before
        let before = self.param(n, "pyraAcctPos") == "bef";
        let from = if before { b[2] - whole } else { 0.0 };
        let stacked = self.param(n, "pyraAcctTxMar") == "stack";
        // how broad it is at a height: the apex is at the top, or at the bottom of one that stands on it
        let broad = |y: f64| whole * if down { b[3] - y } else { y } / b[3];
        let mut y = 0.0;
        for (k, h) in kids.iter().zip(heights) {
            let h = h * b[3] / total;
            let (least, most) = (broad(y).min(broad(y + h)), broad(y).max(broad(y + h)));
            let r = [b[0] + from + (whole - most) / 2.0, b[1] + y, most, h];
            // the layout names the boxes in it that are a level of the pyramid, and those beside it
            for c in self.v.under(*k) {
                let Some(part) = pyramid_part(self.tree(), c).map(|p| p.1) else { continue };
                let (left, wide) = match part {
                    Part::Level => (0.0, most),
                    beside => {
                        let reach = if beside == Part::Beside {
                            least
                        } else if stacked {
                            whole
                        } else {
                            most
                        };
                        let wide = b[2] - (whole + reach) / 2.0;
                        (if before { b[0] - r[0] } else { b[0] + b[2] - wide - r[0] }, wide)
                    }
                };
                for (t, v) in [("w", wide), ("h", h), ("ctrX", left + wide / 2.0), ("ctrY", h / 2.0)] {
                    self.v.set.insert((c, t), v);
                }
            }
            self.v.changed();
            self.place(*k, r, depth + 1);
            y += h;
        }
    }

    // ---- families: organization charts and trees ----

    fn family(&mut self, n: usize, b: Box4, depth: usize) {
        let mut boxes = Vec::new();
        let whole = self.grown(n, &mut boxes, 0);
        let whole = boxes.iter().fold(whole, |w, (k, b)| joined(w, self.reached(*k, b)));
        let (w, h) = (whole[2].max(SAME), whole[3].max(SAME));
        let s = (b[2] / w).min(b[3] / h).min(1.0);
        self.room[n] = s;
        let (x, y) = (b[0] + (b[2] - w * s) / 2.0 - whole[0] * s, b[1] + (b[3] - h * s) / 2.0 - whole[1] * s);
        for (k, r) in boxes {
            self.place(k, [x + r[0] * s, y + r[1] * s, r[2] * s, r[3] * s], depth + 1);
        }
    }

    /// The box round a composite and what stands out of it, scaled by hand.
    fn reached(&self, n: usize, b: &Box4) -> Box4 {
        if self.tree().cells[n].alg != "composite" {
            return *b;
        }
        self.composed(n).into_iter().map(|(_, r)| [b[0] + r[0], b[1] + r[1], r[2], r[3]]).fold(*b, joined)
    }

    /// The boxes of a part of a family, each from one corner, and the box round them all.
    fn grown(&self, n: usize, out: &mut Vec<(usize, Box4)>, depth: usize) -> Box4 {
        let cells = &self.tree().cells;
        if depth > 90 {
            return [0.0; 4];
        }
        match cells[n].alg {
            "hierChild" => self.children(n, out, depth),
            "hierRoot" => self.with_root(n, out, depth),
            _ => {
                let own = [0.0, 0.0, self.size(n, true), self.size(n, false)];
                out.push((n, own));
                self.reached(n, &own)
            }
        }
    }

    fn children(&self, n: usize, out: &mut Vec<(usize, Box4)>, depth: usize) -> Box4 {
        let cells = &self.tree().cells;
        let kids: Vec<usize> = cells[n].kids.iter().copied().filter(|k| cells[*k].alg != "conn").collect();
        let dir = match self.param(n, "linDir") {
            "" => "fromL",
            d => d,
        };
        let second = self.param(n, "secLinDir");
        let (gap, gap2) = (self.v.get(n, "sibSp"), self.v.get(n, "secSibSp"));
        let align = self.param(n, "chAlign");
        let mut round: Option<Box4> = None;
        if !second.is_empty() {
            // hung on both sides of a line, two by two
            let upright = !matches!(dir, "fromT" | "fromB");
            let (side, along) = if upright { (0, 1) } else { (1, 0) };
            let mut at = 0.0;
            let pairs = kids.chunks(2).count();
            for (j, pair) in kids.chunks(2).enumerate() {
                let mut high: f64 = 0.0;
                let mut placed = Vec::new();
                for (i, k) in pair.iter().enumerate() {
                    let from = out.len();
                    let r = self.grown(*k, out, depth + 1);
                    let before = (i == 0) == !matches!(dir, "fromR" | "fromB");
                    let over = if before { -gap / 2.0 - r[side] - r[side + 2] } else { gap / 2.0 - r[side] };
                    high = high.max(r[along + 2]);
                    placed.push((from, out.len(), r, over));
                }
                let back = matches!(second, "fromR" | "fromB");
                if back {
                    at -= high + if j > 0 { gap2 } else { 0.0 };
                }
                for (from, to, r, over) in placed {
                    let by = if back { at + high - r[along] - r[along + 2] } else { at - r[along] };
                    let (dx, dy) = if upright { (over, by) } else { (by, over) };
                    shift(&mut out[from..to], dx, dy);
                    let r = [r[0] + dx, r[1] + dy, r[2], r[3]];
                    round = Some(round.map_or(r, |b| joined(b, r)));
                }
                if !back && j + 1 < pairs {
                    at += high + gap2;
                }
            }
            return round.map_or([0.0; 4], |r| joined(r, if upright { [0.0, r[1], 0.0, 0.0] } else { [r[0], 0.0, 0.0, 0.0] }));
        }
        let wide = !matches!(dir, "fromT" | "fromB");
        let mut at = 0.0;
        let order: Vec<usize> = if matches!(dir, "fromR" | "fromB") { kids.iter().rev().copied().collect() } else { kids };
        for k in order {
            let from = out.len();
            let r = self.grown(k, out, depth + 1);
            // from a line the first stand on: 0
            let (dx, dy) = if wide {
                (at - r[0], if align == "b" { -r[1] - r[3] } else { -r[1] })
            } else {
                (
                    match align {
                        "r" => -r[0] - r[2],
                        _ => -r[0],
                    },
                    at - r[1],
                )
            };
            shift(&mut out[from..], dx, dy);
            let r = [r[0] + dx, r[1] + dy, r[2], r[3]];
            at += if wide { r[2] } else { r[3] } + gap;
            round = Some(round.map_or(r, |b| joined(b, r)));
        }
        round.unwrap_or([0.0; 4])
    }

    fn with_root(&self, n: usize, out: &mut Vec<(usize, Box4)>, depth: usize) -> Box4 {
        let cells = &self.tree().cells;
        let mut kids = cells[n].kids.iter().copied().filter(|k| cells[*k].alg != "conn");
        let Some(root) = kids.next() else { return [0.0; 4] };
        let align = match self.param(n, "hierAlign") {
            "" => "tCtrCh",
            a => a,
        };
        let gap = self.v.get(n, "sp");
        let r = self.grown(root, out, depth + 1);
        let own = [0.0, 0.0, self.size(root, true), self.size(root, false)];
        let mut round = r;
        // assistants stand between a box and those under it
        let helpers = |k: usize| cells[k].kids.iter().any(|c| self.tree().data.points[cells[*c].point].kind == super::tree::Kind::Assistant);
        let (first, then): (Vec<usize>, Vec<usize>) = kids.partition(|k| helpers(*k));
        let off = self.v.get(n, "alignOff");
        for k in first.into_iter().chain(then) {
            let from = out.len();
            let c = self.grown(k, out, depth + 1);
            if out.len() == from {
                continue;
            }
            // the line through the middles of the first and the last of them
            let middles: Vec<Box4> = cells[k]
                .kids
                .iter()
                .filter(|c| cells[**c].alg != "conn")
                .filter_map(|c| {
                    let stands = self.first_box(*c);
                    out[from..].iter().find(|(k, _)| *k == stands).map(|(_, r)| *r)
                })
                .collect();
            let hung = !self.param(k, "secLinDir").is_empty();
            let middle = |i: usize| match (middles.first(), middles.last()) {
                (Some(a), Some(b)) => (a[i] + a[i + 2] / 2.0 + b[i] + b[i + 2] / 2.0) / 2.0,
                _ => c[i] + c[i + 2] / 2.0,
            };
            let down = !align.starts_with('b');
            let (dx, dy) = match align.as_bytes().first() {
                Some(b'l' | b'r') => {
                    let x = if align.starts_with('l') { round[0] + round[2] + gap - c[0] } else { round[0] - gap - c[0] - c[2] };
                    let y = if hung {
                        own[3] / 2.0
                    } else if align.ends_with("CtrCh") {
                        own[3] / 2.0 - middle(1)
                    } else if align.ends_with("CtrDes") {
                        own[3] / 2.0 - c[1] - c[3] / 2.0
                    } else if align.ends_with('B') {
                        own[3] * (1.0 - off) - c[1] - c[3]
                    } else {
                        own[3] * off - c[1]
                    };
                    (x, y)
                }
                _ => {
                    let y = if down { round[1] + round[3] + gap - c[1] } else { round[1] - gap - c[1] - c[3] };
                    let x = if hung && align.ends_with("CtrCh") {
                        own[2] / 2.0
                    } else if align.ends_with("CtrCh") {
                        own[2] / 2.0 - middle(0)
                    } else if align.ends_with("CtrDes") {
                        own[2] / 2.0 - c[0] - c[2] / 2.0
                    } else if align.ends_with('R') {
                        own[2] * (1.0 - off) - c[0] - c[2]
                    } else {
                        own[2] * off - c[0]
                    };
                    (x, y)
                }
            };
            shift(&mut out[from..], dx, dy);
            let mut c = [c[0] + dx, c[1] + dy, c[2], c[3]];
            // what hangs at a side and was made wider by hand takes no more room for that it stands in
            if !hung && matches!(align, "tL" | "tR" | "bL" | "bR") {
                c[2] -= (own[2] * off).min((c[2] - own[2]).max(0.0));
                if align.ends_with('R') {
                    c[0] += (own[2] * off).min((out_width(&out[from..]) - own[2]).max(0.0));
                }
            }
            round = joined(round, c);
        }
        round
    }

    /// The box that stands for a part of a family.
    fn first_box(&self, n: usize) -> usize {
        let cells = &self.tree().cells;
        let mut n = n;
        while matches!(cells[n].alg, "hierRoot" | "hierChild") {
            match cells[n].kids.iter().find(|k| cells[**k].alg != "conn") {
                Some(k) => n = *k,
                None => break,
            }
        }
        n
    }
}

fn out_width(boxes: &[(usize, Box4)]) -> f64 {
    boxes.iter().map(|b| b.1).reduce(joined).map_or(0.0, |r| r[2])
}

fn shift(boxes: &mut [(usize, Box4)], dx: f64, dy: f64) {
    for (_, r) in boxes {
        r[0] += dx;
        r[1] += dy;
    }
}

fn joined(a: Box4, b: Box4) -> Box4 {
    let (x, y) = (a[0].min(b[0]), a[1].min(b[1]));
    [x, y, (a[0] + a[2]).max(b[0] + b[2]) - x, (a[1] + a[3]).max(b[1] + b[3]) - y]
}

/// What a box is of a pyramid.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Part {
    Level,
    /// The ground of the text beside a level, and that text.
    Beside,
    Words,
}

/// The pyramid a box is a part of, and which part.
pub(super) fn pyramid_part(tree: &Tree, n: usize) -> Option<(usize, Part)> {
    let p = std::iter::successors(tree.cells[n].parent, |p| tree.cells[*p].parent).find(|p| tree.cells[*p].alg == "pyra")?;
    let is = |param: &str| !tree.cells[n].name.is_empty() && tree.cells[p].params.get(param) == Some(&tree.cells[n].name);
    let parts = [("pyraLvlNode", Part::Level), ("pyraAcctBkgdNode", Part::Beside), ("pyraAcctTxNode", Part::Words)];
    parts.into_iter().find(|(name, _)| is(name)).map(|(_, part)| (p, part))
}

/// The turn and the adjustments of a part of a pyramid, so that the sides of all its levels are two
/// straight lines.
pub(super) fn pyramid_sides(v: &Values, at: &[Box4], n: usize) -> Option<(f64, Vec<(String, i64)>)> {
    let (p, part) = pyramid_part(v.tree, n)?;
    let (all, b) = (at[p], at[n]);
    let params = &v.tree.cells[p].params;
    let down = params.get("linDir") == Some(&"fromT");
    let over = b[3] * all[2] * (1.0 - v.get(p, "pyraAcctRatio").clamp(0.0, 0.9)) / 2.0 / all[3].max(SAME);
    let adjust = (over / b[2].min(b[3]).max(SAME) * 100_000.0).round() as i64;
    Some(match part {
        Part::Level => (if down { 180.0 } else { 0.0 }, vec![("adj".into(), adjust)]),
        _ => {
            let before = params.get("pyraAcctPos") == Some(&"bef");
            let (one, two) = if before == down { (0, adjust) } else { (adjust, 0) };
            (if down { 0.0 } else { 180.0 }, vec![("adj1".into(), one), ("adj2".into(), two)])
        }
    })
}
