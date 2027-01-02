//! TagCraft: charts with depth (`c:bar3DChart`, `c:line3DChart`, `c:area3DChart`,
//! `c:pie3DChart`): boxes, cylinders, cones and pyramids, ribbons and slabs in the box `c:view3D`
//! describes, with its walls, gridlines and labels.

use super::canvas::{Rect, beneath, beside, clip_text, seg, turn_to_fit, turned_size, widest, wrap};
use super::ink::{Ink, Paint, fill_with, mix, ring_segs};
use super::labels::draw_data_labels;
use super::model::{DataLabel, Kind, LabelLook, LabelPos, Solid, View};
use super::more::series_names;
use super::plot::{Scale, has_values};
use super::polar::{Wedge, pulled, slice_labels, with_room};
use super::space::{P3, Post, Space};
use super::stage::{Axes, Map, TICK, base, draw_table, table_size};
use super::{AXIS, Chart, Form, GAP, GRID, GraphicItem, Rgb, TAU, TextAlign, film, surface};

/// Sides a round bar is drawn with, fewer when a chart has many.
const ROUND: usize = 28;
/// Most sides all the round bars of a chart have together.
const MAX_SIDES: usize = 120_000;
/// Most pieces of ribbons and slabs in one chart.
const MAX_PIECES: usize = 60_000;

/// The box of a chart with depth and what its three axes measure.
pub(super) struct Room<'a> {
    pub(super) c: &'a Chart,
    pub(super) s: Space,
    pub(super) vs: Map,
    /// Places along the category axis, and rows one behind the other.
    slots: usize,
    rows: usize,
    /// The rows of this chart: the first of them, and how many.
    from: usize,
    pub(super) own: usize,
    /// Points stand at the ends of the category axis too, not in the middle of bands.
    pub(super) ends: bool,
}

impl Room<'_> {
    /// Where a value is along its axis, 0 to 1.
    pub(super) fn val(&self, v: f64) -> f64 {
        self.vs.t(v).clamp(0.0, 1.0)
    }

    /// Where place `k` is along the category axis, 0 to 1.
    pub(super) fn cat(&self, k: f64) -> f64 {
        let t = if self.ends { k / (self.slots.max(2) - 1) as f64 } else { (k + 0.5) / self.slots.max(1) as f64 };
        if self.c.cat.reversed { 1.0 - t } else { t }
    }

    /// Where row `r` of the chart is along the depth, 0 (at the front) to 1. A surface reaches from
    /// the front of its rows to their back.
    pub(super) fn row(&self, r: f64) -> f64 {
        let r = if matches!(self.c.form, Form::Surface(..)) { r / (self.own.max(2) - 1) as f64 * self.own as f64 } else { r + 0.5 };
        let t = (self.from as f64 + r) / self.rows.max(1) as f64;
        if self.c.depth.reversed { 1.0 - t } else { t }
    }

    /// The point `cat` along the categories, `val` up the values and `row` into the depth.
    pub(super) fn at(&self, cat: f64, val: f64, row: f64) -> P3 {
        let [w, h, d] = self.s.size;
        if self.c.horizontal { [val * w, cat * h, row * d] } else { [cat * w, val * h, row * d] }
    }
}

/// The steps of the value axis of `c` in `area`, when its labels need longer ones than usual.
pub(super) fn longer_steps(c: &Chart, area: Rect) -> Option<Scale> {
    let usual = Axes::of(c).vs.s;
    let mut own = None;
    let v = c.view()?.clone();
    room(&mut Vec::new(), std::slice::from_ref(c), &[v], area, true, |_, r, _| own = Some(r.vs.s));
    own.filter(|s| (s.step - usual.step).abs() > 1e-9 * usual.step)
}

/// How many rows a chart has one behind the other.
fn rows_of(c: &Chart, v: &View) -> usize {
    if v.deep { c.series.len().max(1) } else { 1 }
}

/// Draws the walls, axes and labels of the charts `all`, seen as `views` say, in `area`, and between
/// them each chart by `body`, the farthest first. Several stand one behind the other.
fn room(out: &mut Vec<GraphicItem>, all: &[Chart], views: &[View], area: Rect, ends: bool, mut body: impl FnMut(&mut Vec<GraphicItem>, &Room, &View)) {
    let (Some(c), Some(v)) = (all.first(), all.iter().position(|c| c.view().is_some()).and_then(|k| views.get(k))) else { return };
    let slots = all.iter().map(|c| c.n).max().unwrap_or(0);
    if slots == 0 {
        return;
    }
    let mut ax = Axes::shared(all);
    let rows: usize = all.iter().zip(views).map(|(c, v)| rows_of(c, v)).sum();
    let names: Vec<String> =
        all.iter().zip(views).flat_map(|(c, v)| if v.deep { series_names(&c.series) } else { vec![String::new()] }).collect();
    let none = Vec::new();
    let cats = all.iter().find(|c| c.n == slots).map_or(&none, |c| &c.cats);
    let (cat, val) = (c.cat.text.on(&c.face), c.val.text.on(&c.face));
    let deep = c.depth.text.on(&c.face);
    let (cat_on, val_on) = (!c.cat.deleted && c.cat.labels, !c.val.deleted && c.val.labels);
    let deep_on = views.iter().any(|v| v.deep) && !c.depth.deleted && c.depth.labels;
    let title = |a: &super::Axis| if a.deleted || a.title.is_none() { 0.0 } else { a.title_text.on(&c.face).line() };
    // How wide words beside the upright axis are, as they are turned.
    let across = |a: &super::Axis, face: &super::Face, s: &str| a.turn.map_or(face.w(s), |t| turned_size(t, face.w(s) + 2.0, face.line()).0);
    let ticks_w = ax.vticks.iter().map(|(_, s)| across(&c.val, &val, s)).fold(0.0, f32::max) + GAP;
    let (up_title, level_title) = if c.horizontal { (title(&c.cat), title(&c.val)) } else { (title(&c.val), title(&c.cat)) };
    let units = |a: &super::Axis, face: &super::Face| if a.deleted { 0.0 } else { a.units.as_ref().and_then(|u| u.1.as_ref()).map_or(0.0, |_| face.line()) };
    let units = units(&c.val, &val);
    // The table under a chart takes the place of its categories.
    let table = c.table.as_ref().filter(|_| !c.horizontal);
    let (names_w, tall) = table.map_or((0.0, 0.0), |t| table_size(t, all, area));
    let cat_on = cat_on && table.is_none();
    let beside_up = up_title
        + if c.horizontal { 0.0 } else { units }
        + match c.horizontal {
            true if cat_on => cats.iter().map(|s| across(&c.cat, &cat, s)).fold(0.0, f32::max).min(area.w * 0.35) + GAP,
            false if val_on => ticks_w,
            _ => 0.0,
        };
    // The upright axis may be on the right; the names of the rows stand where the near edge of the floor
    // shows on the page.
    let (sin, cos) = v.rot_y.to_radians().sin_cos();
    let up_right = if c.horizontal { c.cat.right } else { c.val.right };
    let deep_left = !v.right_angles && (sin > 0.0) != (cos > 0.0) && sin.abs() > 1e-6;
    let deep_w = if deep_on { widest(&names, &deep).min(area.w * 0.25) + GAP } else { 0.0 };
    let (mut left, mut right) = if up_right { (names_w, beside_up) } else { (beside_up.max(names_w), 0.0) };
    if deep_left {
        left = left.max(deep_w);
    } else {
        right = right.max(deep_w);
    }
    // About how wide a category's band is on the page.
    let band = (area.w - left - right).max(1.0) * 0.85 / slots as f32;
    let mut cat_axis = c.cat.clone();
    if !c.horizontal && !cat_axis.flat && cat_axis.turn.is_none() {
        let every = cat_axis.label_skip.unwrap_or(1).max(1);
        let shown: Vec<String> = cats.iter().step_by(every).cloned().collect();
        cat_axis.turn = turn_to_fit(&shown, band * every as f32 - GAP, &cat);
    }
    let lines = |s: &String| if cat_axis.turn.is_some() { vec![clip_text(s, 200.0, &cat)] } else { wrap(s, band, &cat) };
    let words: Vec<Vec<String>> = if cat_on && !c.horizontal { cats.iter().map(lines).collect() } else { Vec::new() };
    // How deep words under the level axis are when they are turned.
    let down = |a: &super::Axis, face: &super::Face, words: &mut dyn Iterator<Item = &String>| {
        a.turn.map(|t| words.map(|s| turned_size(t, face.w(s) + 4.0, face.line()).1).fold(0.0, f32::max).min(area.h * 0.4))
    };
    let bottom = level_title
        + tall
        + if c.horizontal { units } else { 0.0 }
        + match c.horizontal {
            true if val_on => down(&c.val, &val, &mut ax.vticks.iter().map(|t| &t.1)).unwrap_or(val.line()) + GAP,
            false if cat_on => {
                down(&cat_axis, &cat, &mut words.iter().flatten()).unwrap_or(words.iter().map(Vec::len).max().unwrap_or(1) as f32 * cat.line()) + GAP
            }
            _ => 0.0,
        };
    let plot = Rect { x: area.x + left, y: area.y + c.face.line() / 2.0, w: area.w - left - right, h: area.h - bottom - c.face.line() / 2.0 };
    if !(plot.w >= 4.0 && plot.h >= 4.0) {
        return;
    }
    // Each row is as deep as a category is wide, at a depth of 100%.
    let per = if matches!((all, &c.form), ([_], Form::Surface(..))) { (rows.max(2) - 1) as f64 / (slots.max(2) - 1) as f64 } else { rows as f64 / slots as f64 };
    let depth = (per * v.depth).clamp(0.02, 4.0) * if c.horizontal { f64::from(plot.h / plot.w).clamp(0.2, 2.0) } else { 1.0 };
    let s = Space::fitting(v, 1.0, depth, plot);
    // An axis too short for its labels takes longer steps.
    let (a, b) = (s.on([0.0; 3]), s.on(if c.horizontal { [s.size[0], 0.0, 0.0] } else { [0.0, s.size[1], 0.0] }));
    ax.widen(c, (b.0 - a.0).hypot(b.1 - a.1));
    let r = Room { c, s, vs: ax.vs, slots, rows, from: 0, own: rows, ends };
    let ticks = ax.vticks;
    let [w, h, d] = r.s.size;
    // The walls behind what the reader sees.
    let far_x = if r.s.high(0) { 0.0 } else { w };
    let (far_z, near_z) = if r.s.high(2) { (0.0, d) } else { (d, 0.0) };
    let back = [[0.0, 0.0, far_z], [w, 0.0, far_z], [w, h, far_z], [0.0, h, far_z]];
    let side = [[far_x, 0.0, 0.0], [far_x, 0.0, d], [far_x, h, d], [far_x, h, 0.0]];
    let floor = [[0.0, 0.0, 0.0], [w, 0.0, 0.0], [w, 0.0, d], [0.0, 0.0, d]];
    for (wall, ring) in [(&v.floor, floor), (&v.side, side), (&v.back, back)] {
        let (color, paint) = if wall.fill.is_some() || wall.paint.is_some() { (wall.fill, &wall.paint) } else { (c.plot_fill, &c.plot_paint) };
        if color.is_some() || paint.is_some() {
            r.s.painted(out, &ring, color.unwrap_or(Rgb::WHITE), paint.as_ref());
        }
        if let Some(ink) = &wall.line {
            ink.draw(out, ring_segs(&ring.map(|p| r.s.on(p))));
        }
    }
    let line = |out: &mut Vec<GraphicItem>, a: P3, b: P3, ink: &Ink| {
        let (a, b) = (r.s.on(a), r.s.on(b));
        ink.draw(out, seg(a.0, a.1, b.0, b.1));
    };
    if c.val.grid {
        let ink = c.val.grid_ink.clone().unwrap_or(Ink::new(GRID, 0.75));
        for (t, _) in &ticks {
            let t = r.val(*t);
            if c.horizontal {
                line(out, [t * w, 0.0, far_z], [t * w, h, far_z], &ink);
                line(out, [t * w, 0.0, 0.0], [t * w, 0.0, d], &ink);
            } else {
                line(out, [0.0, t * h, far_z], [w, t * h, far_z], &ink);
                line(out, [far_x, t * h, 0.0], [far_x, t * h, d], &ink);
            }
        }
    }
    if c.cat.grid {
        let ink = c.cat.grid_ink.clone().unwrap_or(Ink::new(GRID, 0.75));
        for i in 0..slots {
            let t = r.cat(i as f64);
            let (a, b) = if c.horizontal { ([0.0, t * h, far_z], [w, t * h, far_z]) } else { ([t * w, 0.0, far_z], [t * w, h, far_z]) };
            line(out, a, b, &ink);
        }
    }
    let mut from = 0;
    let rooms: Vec<(Room, &View)> = all
        .iter()
        .zip(views)
        .map(|(c, v)| {
            let own = rows_of(c, v);
            from += own;
            (Room { c, own, from: from - own, ..r }, v)
        })
        .collect();
    let mids: Vec<f64> = rooms.iter().map(|(r, _)| {
        let t = (r.from as f64 + r.own as f64 / 2.0) / r.rows as f64;
        if c.depth.reversed { 1.0 - t } else { t }
    } * d).collect();
    for k in r.s.far_first(2, &mids) {
        body(out, &rooms[k].0, rooms[k].1);
    }
    // The upright axis stands at the box's leftmost edge that has a wall, or its rightmost one.
    let away = if up_right { -1.0 } else { 1.0 };
    let corners = [(0.0, 0.0), (0.0, d), (w, 0.0), (w, d)].into_iter().filter(|(x, z)| *x == far_x || *z == far_z);
    let (ux, uz) = corners.min_by(|a, b| (r.s.on([a.0, 0.0, a.1]).0 * away).total_cmp(&(r.s.on([b.0, 0.0, b.1]).0 * away))).unwrap_or((0.0, 0.0));
    let (up, level) = if c.horizontal { (&cat_axis, &c.val) } else { (&c.val, &cat_axis) };
    let own = |a: &super::Axis| a.line_ink.clone().unwrap_or(Ink::new(AXIS, 0.75));
    if !up.deleted && up.line {
        line(out, [ux, 0.0, uz], [ux, h, uz], &own(up));
    }
    if !level.deleted && level.line {
        line(out, [0.0, 0.0, near_z], [w, 0.0, near_z], &own(level));
    }
    let left_of = |out: &mut Vec<GraphicItem>, t: f64, face: &super::Face, words: &[String]| {
        let (x, y) = r.s.on([ux, t * h, uz]);
        if let (Some(turn), [l, ..]) = (up.turn, words) {
            return beside(out, face, l, turn, (x - GAP * away, y), up_right);
        }
        let top = y - words.len() as f32 * face.line() / 2.0;
        for (k, l) in words.iter().enumerate() {
            if up_right {
                face.put(out, Rect { x: x + GAP, y: top + k as f32 * face.line(), w: face.w(l) + 2.0, h: face.line() }, l, TextAlign::Left, 0.0);
                continue;
            }
            let w = (x - GAP - area.x - up_title).max(face.w(l));
            face.put(out, Rect { x: x - GAP - w, y: top + k as f32 * face.line(), w, h: face.line() }, l, TextAlign::Right, 0.0);
        }
    };
    let under = |out: &mut Vec<GraphicItem>, t: f64, face: &super::Face, words: &[String]| {
        let (x, y) = r.s.on([t * w, 0.0, near_z]);
        if let (Some(turn), [l, ..]) = (level.turn, words) {
            return beneath(out, face, l, turn, (x, y + GAP / 2.0), false);
        }
        for (k, l) in words.iter().enumerate() {
            let wide = face.w(l) + 4.0;
            face.put(out, Rect { x: x - wide / 2.0, y: y + GAP / 2.0 + k as f32 * face.line(), w: wide, h: face.line() }, l, TextAlign::Center, 0.0);
        }
    };
    if val_on {
        for (t, s) in &ticks {
            if c.horizontal { under(out, r.val(*t), &val, std::slice::from_ref(s)) } else { left_of(out, r.val(*t), &val, std::slice::from_ref(s)) }
        }
    }
    if cat_on && c.horizontal {
        let tall = cats.iter().map(|s| cat_axis.turn.map_or(cat.line(), |t| turned_size(t, cat.w(s), cat.line()).1)).fold(0.0, f32::max);
        let every = ((slots as f32 * tall / plot.h).ceil() as usize).max(1);
        for (i, s) in cats.iter().enumerate().step_by(c.cat.label_skip.unwrap_or(every)) {
            left_of(out, r.cat(i as f64), &cat, &[clip_text(s, if cat_axis.turn.is_some() { 200.0 } else { beside_up - up_title - GAP + 0.01 }, &cat)]);
        }
    } else if cat_on {
        let widest_line = if cat_axis.turn.is_some() { cat.line() } else { words.iter().flatten().map(|s| cat.w(s)).fold(0.0, f32::max) };
        let every = ((widest_line / band).ceil() as usize).max(1);
        for (i, l) in words.iter().enumerate().step_by(c.cat.label_skip.unwrap_or(every)) {
            under(out, r.cat(i as f64), &cat, l);
        }
    }
    if deep_on {
        // Along the bottom edge on the side nearer the reader.
        let near_x = w - far_x;
        let on_left = r.s.on([near_x, 0.0, near_z]).0 < r.s.on([far_x, 0.0, near_z]).0;
        let out_by = |x: f32, by: f32| if on_left { x - by } else { x + by };
        if c.depth.line && !c.depth.deleted {
            let ink = own(&c.depth);
            line(out, [near_x, 0.0, 0.0], [near_x, 0.0, d], &ink);
            if c.depth.ticks.outside {
                let n = if ends { rows.saturating_sub(1).max(1) } else { rows };
                for k in 0..=n {
                    let (x, y) = r.s.on([near_x, 0.0, k as f64 / n as f64 * d]);
                    ink.draw(out, seg(x, y, out_by(x, TICK), y));
                }
            }
        }
        let every = ((rows as f32 * deep.line() / (plot.h * 0.8)).ceil() as usize).max(1);
        for (j, name) in names.iter().enumerate().step_by(c.depth.label_skip.unwrap_or(every)) {
            if name.is_empty() {
                continue;
            }
            // The row's own chart knows where it is.
            let at = rooms.iter().rev().find(|(r, _)| r.from <= j).map_or(0.0, |(r, _)| r.row((j - r.from) as f64));
            let (x, y) = r.s.on([near_x, 0.0, at * d]);
            let name = clip_text(name, (deep_w - GAP).max(1.0) + 0.01, &deep);
            let wide = deep.w(&name) + 2.0;
            let x = if on_left { x - GAP - wide } else { x + GAP };
            deep.put(out, Rect { x, y: y - deep.line() / 2.0, w: wide, h: deep.line() }, &name, TextAlign::Left, 0.0);
        }
        if let Some(t) = &c.depth.title {
            let face = c.depth.title_text.on(&c.face);
            let (x, y) = r.s.on([near_x, 0.0, d / 2.0]);
            let wide = face.w(t) + 2.0;
            let x = (x + GAP).min(area.right() - wide);
            face.put(out, Rect { x, y: (y + deep.line()).min(area.bottom() - face.line()), w: wide, h: face.line() }, t, TextAlign::Left, 0.0);
        }
    }
    if let Some(t) = table {
        let (a, b) = (r.s.on([0.0, 0.0, near_z]), r.s.on([w, 0.0, near_z]));
        let (l, right) = (a.0.min(b.0), a.0.max(b.0));
        draw_table(out, t, all, Rect { x: l, y: plot.y, w: right - l, h: a.1.max(b.1) + GAP / 2.0 - plot.y }, area);
    }
    if let Some(words) = c.val.units.as_ref().and_then(|u| u.1.as_ref()).filter(|_| !c.val.deleted) {
        // At the high end of the axis, outside its labels.
        let wide = val.w(words) + 4.0;
        let (x, y) = if c.horizontal { r.s.on([w, 0.0, near_z]) } else { r.s.on([ux, h, uz]) };
        if c.horizontal {
            let under = if val_on { val.line() + GAP } else { 0.0 };
            val.put(out, Rect { x: x - wide, y: y + under, w: wide, h: val.line() }, words, TextAlign::Right, 0.0);
        } else {
            let mid = x - away * (if val_on { ticks_w + GAP / 2.0 } else { 0.0 } + val.line() / 2.0);
            val.put(out, Rect { x: mid - wide / 2.0, y: y + (wide - val.line()) / 2.0, w: wide, h: val.line() }, words, TextAlign::Center, -90.0);
        }
    }
    // Titles the file puts somewhere of its own.
    let mut placed = |a: &super::Axis, upright: bool| {
        let (Some(t), Some((x, y)), false) = (&a.title, a.title_at, a.deleted) else { return false };
        let face = a.title_text.on(&c.face);
        let (x, y, wide, lh) = (x * c.page.0, y * c.page.1, face.w(t) + 4.0, face.line());
        let turned = upright && !a.title_rot.is_some_and(|r| r.abs() < 1.0);
        let (x, y) = if turned { (x + (lh - wide) / 2.0, y + (wide - lh) / 2.0) } else { (x, y) };
        let r = Rect { x, y, w: wide, h: lh };
        if let Some(g) = &a.title_box {
            let (cx, cy) = (x + wide / 2.0, y + lh / 2.0);
            g.draw(out, if turned { Rect { x: cx - lh / 2.0, y: cy - wide / 2.0, w: lh, h: wide } } else { r });
        }
        face.put(out, r, t, TextAlign::Center, if turned { -90.0 } else { 0.0 });
        true
    };
    let (up_placed, level_placed) = (placed(up, true), placed(level, false));
    if let (Some(t), false) = (&up.title, up.deleted || up_placed) {
        let face = up.title_text.on(&c.face);
        let t = clip_text(t, plot.h, &face);
        let turn = if up.title_rot.is_some_and(|r| r.abs() < 1.0) { 0.0 } else { -90.0 };
        let up_x = if up_right { area.right() - face.line() } else { area.x };
        if let Some(g) = &up.title_box {
            let (w, h) = if turn == 0.0 { (face.w(&t), face.line()) } else { (face.line(), face.w(&t) + 4.0) };
            g.draw(out, Rect { x: up_x + (face.line() - w) / 2.0, y: plot.y + (plot.h - h) / 2.0, w, h });
        }
        face.put(out, Rect { x: up_x, y: plot.y, w: face.line(), h: plot.h }, &t, TextAlign::Center, turn);
    }
    if let (Some(t), false) = (&level.title, level.deleted || level_placed) {
        let face = level.title_text.on(&c.face);
        let t = clip_text(t, plot.w, &face);
        let r = Rect { x: plot.x, y: area.bottom() - face.line(), w: plot.w, h: face.line() };
        if let Some(g) = &level.title_box {
            let w = face.w(&t) + 4.0;
            g.draw(out, Rect { x: r.x + (r.w - w) / 2.0, w, ..r });
        }
        face.put(out, r, &t, TextAlign::Center, 0.0);
    }
}

/// Bar, line, area and surface charts with depth in `area`, in one room; a flat one among them has
/// its series drawn as the others are.
pub(super) fn charts(out: &mut Vec<GraphicItem>, all: &[Chart], area: Rect) {
    let Some(usual) = all.iter().find_map(Chart::view) else { return };
    let views: Vec<View> = all
        .iter()
        .map(|c| {
            let deep = c.kind == Kind::Line || (c.kind == Kind::Area && !c.stacked());
            c.view().cloned().unwrap_or_else(|| View { deep, shape: Solid::Box, shapes: Vec::new(), ..usual.clone() })
        })
        .collect();
    let ends = all.iter().all(|c| matches!(c.form, Form::Surface(..)) || (c.kind == Kind::Area && c.val.mid));
    let mut labels = Vec::new();
    room(out, all, &views, area, ends, |out, r, v| {
        let mut own = Vec::new();
        match (&r.c.form, r.c.kind) {
            (Form::Surface(_, s), _) => surface::sheet(out, r, s),
            (_, Kind::Bar) => bars(out, r, v, &mut own),
            (_, Kind::Line) => ribbons(out, r, v, &mut own),
            _ => slabs(out, r, v, &mut own),
        }
        labels.push((own, r.c.face.clone(), r.c.page));
    });
    for (own, face, page) in &labels {
        draw_data_labels(out, own, face, false, *page);
    }
}

/// Most bars with depth drawn with more than one colour each.
const MAX_DRESSED: usize = 200;

/// How solid something with this paint is.
fn solid(paint: Option<&Paint>) -> f32 {
    paint.map_or(1.0, Paint::solid)
}

/// The two ends of every bar along the value axis: from the axis, or from the top of the bar it is
/// stacked on.
fn spans(c: &Chart, start: f64) -> Vec<Vec<Option<(f64, f64)>>> {
    let (mut pos, mut neg) = (vec![0.0; c.n], vec![0.0; c.n]);
    let bar = |i: usize, v: Option<f64>, pos: &mut Vec<f64>, neg: &mut Vec<f64>| {
        let v = v?;
        if !c.stacked() {
            return Some((start, v));
        }
        let under = if v >= 0.0 { pos.get_mut(i)? } else { neg.get_mut(i)? };
        let from = *under;
        *under += v;
        Some((from, *under))
    };
    c.series.iter().map(|s| (0..c.n).map(|i| bar(i, s.values.get(i).copied().flatten(), &mut pos, &mut neg)).collect()).collect()
}

fn bars(out: &mut Vec<GraphicItem>, r: &Room, v: &View, labels: &mut Vec<DataLabel>) {
    let c = r.c;
    let start = base(c, r.vs.s);
    let spans = spans(c, start);
    // The top of each stack, up and down, and of the whole chart: where cones come to their point.
    let tops: Vec<(f64, f64)> = (0..c.n)
        .map(|i| spans.iter().filter_map(|s| s.get(i).copied().flatten()).fold((0.0f64, 0.0f64), |t, (_, b)| (t.0.max(b), t.1.min(b))))
        .collect();
    let most = tops.iter().fold((0.0f64, 0.0f64), |a, b| (a.0.max(b.0), a.1.min(b.1)));
    let across = if c.stacked() || v.deep { 1 } else { c.series.len().max(1) };
    let [w, h, d] = r.s.size;
    let band = if c.horizontal { h } else { w } / c.n as f64;
    let thick = band / (across as f64 + f64::from(c.gap));
    let deep = d / r.rows as f64 / (1.0 + v.gap_depth);
    let count = c.n.saturating_mul(c.series.len()).max(1);
    let round = (MAX_SIDES / count).clamp(6, ROUND);
    let along = if c.horizontal { 1 } else { 0 };
    let cats: Vec<f64> = (0..c.n).map(|i| r.cat(i as f64) * if c.horizontal { h } else { w }).collect();
    let rows: Vec<f64> = (0..r.own).map(|k| r.row(k as f64) * d).collect();
    film::set_unit(if c.horizontal { -1.0 } else { 1.0 } * f64::from((r.s.on([0.0, 0.0, 0.0]).1 - r.s.on([0.0, h, 0.0]).1).abs()) / (r.vs.s.hi - r.vs.s.lo));
    let up = if c.horizontal { r.s.high(0) } else { r.s.high(1) };
    let turned = c.cat.reversed;
    let few = c.n.saturating_mul(c.series.len()) <= MAX_DRESSED;
    let casts = few && (0..c.series.len()).any(|j| (0..c.n).any(|i| c.point_paint(j, i).is_some_and(|p| p.light().is_some_and(|l| l.casts()))));
    // The shadows and glows of all bars are under all of them.
    for (under, row) in [true, false].into_iter().filter(|u| !u || casts).flat_map(|u| r.s.far_first(2, &rows).into_iter().map(move |row| (u, row))) {
        for i in r.s.far_first(along, &cats) {
            // Where each bar of the group stands across its band.
            let places: Vec<f64> = (0..across)
                .map(|k| {
                    let k = if turned { across - 1 - k } else { k };
                    cats[i] + (k as f64 + 0.5 - across as f64 / 2.0) * thick
                })
                .collect();
            for k in r.s.far_first(along, &places) {
                let mut group: Vec<usize> = if v.deep {
                    vec![row]
                } else if c.stacked() {
                    (0..c.series.len()).collect()
                } else {
                    vec![k]
                };
                if c.stacked() {
                    // The bars of a stack in the order they are along it, the farthest first.
                    let at = |j: &usize| spans.get(*j).and_then(|s| s.get(i).copied().flatten()).map_or(0.0, |s| s.0 + s.1);
                    group.sort_by(|a, b| at(a).total_cmp(&at(b)));
                    if !up {
                        group.reverse();
                    }
                }
                for j in group {
                    let (Some((a, b)), Some(s)) = (spans.get(j).and_then(|s| s.get(i).copied().flatten()), c.series.get(j)) else { continue };
                    let shape = v.shapes.get(j).copied().flatten().unwrap_or(v.shape);
                    let positive = b >= a;
                    let point = match shape {
                        Solid::Box | Solid::Cylinder => None,
                        Solid::Cone | Solid::Pyramid if c.stacked() => Some(if positive { tops[i].0 } else { tops[i].1 }),
                        Solid::Cone | Solid::Pyramid => Some(b),
                        Solid::ConeToMax | Solid::PyramidToMax => Some(if positive { most.0 } else { most.1 }),
                    };
                    let foot = r.val(if c.stacked() { 0.0 } else { start });
                    let (from, to) = (r.val(a), r.val(b));
                    let wide = |at: f64| {
                        point.map_or(1.0, |p| {
                            let p = r.val(p);
                            if (p - foot).abs() < 1e-9 { 1.0 } else { (1.0 - (at - foot) / (p - foot)).clamp(0.0, 1.0) }
                        })
                    };
                    let long = if c.horizontal { w } else { h };
                    let sides = if matches!(shape, Solid::Box | Solid::Pyramid | Solid::PyramidToMax) { 0 } else { round };
                    let post = Post { mid: (places[k], rows[row]), half: (thick / 2.0, deep / 2.0), round: sides, level: c.horizontal };
                    if under {
                        if let Some(p) = c.point_paint(j, i).filter(|_| !s.no_fill)
                            && let Some(light) = p.light().filter(|l| l.casts())
                        {
                            film::cast(out, &[post.outline(&r.s, (from * long, to * long), (wide(from), wide(to)))], light);
                        }
                        continue;
                    }
                    if !s.no_fill {
                        // So many that nobody sees their paint are in one colour.
                        let paint = c.point_paint(j, i).filter(|p| few || p.solid() < 0.999);
                        film::through(solid(paint.as_ref()), || {
                            post.draw(out, &r.s, (from * long, to * long), (wide(from), wide(to)), c.point_colour(j, i), paint.as_ref());
                        });
                    }
                    if let Some(tag) = c.tag(j, i, None) {
                        let at = if c.stacked() { (from + to) / 2.0 } else { to } * long;
                        let z = rows[row] - if c.stacked() { deep / 2.0 } else { 0.0 };
                        let (x, y) = r.s.on(if c.horizontal { [at, places[k], z] } else { [places[k], at, z] });
                        let pos = match (c.horizontal, positive) {
                            (true, true) => LabelPos::Right,
                            (true, false) => LabelPos::Left,
                            (false, true) => LabelPos::Above,
                            (false, false) => LabelPos::Below,
                        };
                        let off = if c.stacked() { 0.0 } else { 3.0 };
                        labels.push(DataLabel { x, y, text: tag.text, inside: c.stacked(), pos, off, look: tag.look });
                    }
                }
            }
        }
    }
}

/// The front and the back of row `k`'s ribbon or slab.
fn row_span(r: &Room, v: &View, k: usize) -> (f64, f64) {
    let half = 0.5 / r.rows as f64 / (1.0 + v.gap_depth);
    let mid = r.row(k as f64);
    (mid - half, mid + half)
}

/// Line series as ribbons, one behind the other.
fn ribbons(out: &mut Vec<GraphicItem>, r: &Room, v: &View, labels: &mut Vec<DataLabel>) {
    let c = r.c;
    let mut total = vec![0.0; c.n];
    let lines: Vec<Vec<Option<f64>>> = c
        .series
        .iter()
        .map(|s| {
            let one = |(i, sum): (usize, &mut f64)| {
                let v = s.values.get(i).copied().flatten()?;
                *sum = if c.stacked() { *sum + v } else { v };
                Some(*sum)
            };
            total.iter_mut().enumerate().map(one).collect()
        })
        .collect();
    let rows: Vec<f64> = (0..c.series.len()).map(|j| r.row(j as f64) * r.s.size[2]).collect();
    let step = c.n.saturating_mul(c.series.len()) / MAX_PIECES + 1;
    for j in r.s.far_first(2, &rows) {
        let (z0, z1) = row_span(r, v, j);
        let pts: Vec<(usize, f64, f64)> =
            lines[j].iter().enumerate().step_by(step).filter_map(|(i, v)| Some((i, r.cat(i as f64), r.val((*v)?)))).collect();
        let mids: Vec<f64> = pts.windows(2).map(|p| (p[0].1 + p[1].1) / 2.0 * r.s.size[0]).collect();
        if let Some(light) = c.series_ink(j).fx.filter(|l| l.casts() && pts.len() <= MAX_DRESSED) {
            let pieces = pts.windows(2).filter(|p| p[1].0 - p[0].0 == step);
            let rings: Vec<_> = pieces.map(|p| [r.at(p[0].1, p[0].2, z0), r.at(p[1].1, p[1].2, z0), r.at(p[1].1, p[1].2, z1), r.at(p[0].1, p[0].2, z1)].map(|p| r.s.on(p)).to_vec()).collect();
            film::cast(out, &rings, &light);
        }
        for k in r.s.far_first(0, &mids) {
            let (p, q) = (pts[k], pts[k + 1]);
            if q.0 - p.0 != step {
                continue;
            }
            let color = if c.segmented(j) { c.line_colour(j, q.0) } else { c.series_colour(j) };
            let ring = [r.at(p.1, p.2, z0), r.at(q.1, q.2, z0), r.at(q.1, q.2, z1), r.at(p.1, p.2, z1)];
            let clear = c.series_ink(j).alpha;
            film::through(clear, || r.s.ribbon(out, &ring, color));
            // Its edges, so that a ribbon seen from its side still shows.
            let edge = Ink { alpha: clear, ..Ink::new(mix(Rgb::BLACK, color, 0.7), 0.75) };
            for (a, b) in [(ring[0], ring[1]), (ring[3], ring[2])] {
                let (a, b) = (r.s.on(a), r.s.on(b));
                edge.draw(out, seg(a.0, a.1, b.0, b.1));
            }
        }
        for (i, x, y) in pts {
            if let Some(tag) = c.tag(j, i, None) {
                let (x, y) = r.s.on(r.at(x, y, (z0 + z1) / 2.0));
                labels.push(DataLabel { x, y, text: tag.text, inside: false, pos: LabelPos::Above, off: 3.0, look: tag.look });
            }
        }
    }
}

/// Area series as slabs: one behind the other, or stacked in one row.
fn slabs(out: &mut Vec<GraphicItem>, r: &Room, v: &View, labels: &mut Vec<DataLabel>) {
    let c = r.c;
    let start = base(c, r.vs.s);
    let mut under = vec![if c.stacked() { 0.0 } else { start }; c.n];
    // Each series' bottom and top at each category.
    let mut walls: Vec<Vec<(f64, f64)>> = Vec::new();
    for s in &c.series {
        let at = |i: usize| s.values.get(i).copied().flatten().unwrap_or(0.0);
        let top: Vec<f64> = (0..c.n).map(|i| if c.stacked() { under[i] + at(i) } else { at(i) }).collect();
        walls.push(under.iter().zip(&top).map(|(a, b)| (r.val(*a), r.val(*b))).collect());
        if c.stacked() {
            under = top;
        }
    }
    let step = c.n.saturating_mul(c.series.len()) / MAX_PIECES + 1;
    let cats: Vec<f64> = (0..c.n).step_by(step).map(|i| r.cat(i as f64)).collect();
    let mids: Vec<f64> = cats.windows(2).map(|p| (p[0] + p[1]) / 2.0 * r.s.size[0]).collect();
    let order = r.s.far_first(0, &mids);
    let rows: Vec<f64> = (0..r.own).map(|k| r.row(k as f64) * r.s.size[2]).collect();
    let clear: Vec<f32> = (0..c.series.len()).map(|j| solid(c.series_paint(j).as_ref())).collect();
    // A paint of several colours reaches over the whole of a slab's front.
    let paints: Vec<Option<(Paint, (f32, f32, f32, f32))>> = (0..c.series.len())
        .map(|j| {
            let paint = c.series_paint(j).filter(|p| !p.pictured() && cats.len() <= MAX_DRESSED)?;
            let (z, _) = row_span(r, v, if v.deep { j } else { 0 });
            let ends: Vec<P3> = walls.get(j)?.iter().enumerate().flat_map(|(i, w)| [r.at(r.cat(i as f64), w.0, z), r.at(r.cat(i as f64), w.1, z)]).collect();
            Some((paint, r.s.about(ends.iter())))
        })
        .collect();
    for row in r.s.far_first(2, &rows) {
        let (z0, z1) = row_span(r, v, row);
        let mut group: Vec<usize> = if v.deep { vec![row] } else { (0..c.series.len()).collect() };
        if !r.s.high(1) {
            group.reverse();
        }
        let whole = |j: usize| c.series_paint(j).filter(|_| cats.len() <= MAX_DRESSED && c.series.get(j).is_some_and(|s| !s.no_fill && has_values(s)));
        for &j in &group {
            if let (Some(paint), Some(wall)) = (whole(j), walls.get(j))
                && let Some(light) = paint.light().filter(|l| l.casts())
            {
                let ends = |k: usize| wall.get(k * step).into_iter().flat_map(move |w| [(k, w.0), (k, w.1)]);
                let rings: Vec<_> = (1..cats.len())
                    .map(|k| {
                        let pts: Vec<P3> = ends(k - 1).chain(ends(k)).flat_map(|(k, y)| [r.at(cats[k], y, z0), r.at(cats[k], y, z1)]).collect();
                        r.s.outline(pts.iter())
                    })
                    .collect();
                film::cast(out, &rings, light);
            }
        }
        for (turn, k) in order.iter().enumerate() {
            for &j in &group {
                let (Some(s), Some(wall)) = (c.series.get(j), walls.get(j)) else { continue };
                if s.no_fill || !has_values(s) {
                    continue;
                }
                let (Some(&(a0, a1)), Some(&(b0, b1))) = (wall.get(k * step), wall.get((k + 1) * step)) else { continue };
                let (x0, x1) = (cats[*k], cats[*k + 1]);
                let color = c.series_paint(j).filter(Paint::pictured).and_then(|p| p.main()).unwrap_or(c.series_colour(j));
                // A slab that goes through its own bottom is two, one on each side of it.
                let mut parts = vec![(x0, a0, a1, x1, b0, b1)];
                if (a1 - a0) * (b1 - b0) < 0.0 {
                    let t = (a1 - a0) / ((a1 - a0) - (b1 - b0));
                    let (x, y) = (x0 + (x1 - x0) * t, a0 + (b0 - a0) * t);
                    parts = vec![(x0, a0, a1, x, y, y), (x, y, y, x1, b0, b1)];
                }
                for (n, (x0, a0, a1, x1, b0, b1)) in parts.iter().copied().enumerate() {
                    let p = |x: f64, y: f64, z: f64| r.at(x, y, z);
                    let within = p((x0 + x1) / 2.0, (a0 + a1 + b0 + b1) / 4.0, (z0 + z1) / 2.0);
                    let dress = paints[j].as_ref().map(|(p, whole)| (p, *whole));
                    film::through(clear[j], || {
                        // The sides between two pieces are inside the slab: only its ends show.
                        if turn + 1 == order.len() && n + 1 == parts.len().max(1) || order.len() == 1 {
                            let (x, lo, hi) = if r.s.high(0) == (x1 > x0) { (x1, b0, b1) } else { (x0, a0, a1) };
                            r.s.dressed(out, &[p(x, lo, z0), p(x, lo, z1), p(x, hi, z1), p(x, hi, z0)], within, color, dress);
                        }
                        for z in [z0, z1] {
                            r.s.dressed(out, &[p(x0, a0, z), p(x1, b0, z), p(x1, b1, z), p(x0, a1, z)], within, color, dress);
                        }
                        r.s.dressed(out, &[p(x0, a1, z0), p(x1, b1, z0), p(x1, b1, z1), p(x0, a1, z1)], within, color, dress);
                        r.s.dressed(out, &[p(x0, a0, z0), p(x1, b0, z0), p(x1, b0, z1), p(x0, a0, z1)], within, color, dress);
                    });
                }
            }
        }
        // The front of a slab is one side, however many pieces it was drawn in.
        for &j in &group {
            let (Some(paint), Some(wall)) = (whole(j), walls.get(j)) else { continue };
            let light = paint.light().cloned();
            let z = if r.s.high(2) == (z1 > z0) { z1 } else { z0 };
            let ends: Vec<(f64, (f64, f64))> = cats.iter().enumerate().filter_map(|(k, x)| Some((*x, *wall.get(k * step)?))).collect();
            let front: Vec<P3> = ends.iter().map(|(x, w)| r.at(*x, w.1, z)).chain(ends.iter().rev().map(|(x, w)| r.at(*x, w.0, z))).collect();
            film::through(clear[j], || {
                if paint.pictured() {
                    r.s.painted(out, &front, c.series_colour(j), paint.clone().flat().as_ref());
                }
                if let Some(light) = light.filter(|l| l.raised.is_some()) {
                    film::raised(out, &ring_segs(&front.iter().map(|p| r.s.on(*p)).collect::<Vec<_>>()), &light);
                }
            });
        }
        for j in group {
            for i in 0..c.n {
                if let (Some(tag), Some((a, b))) = (c.tag(j, i, None), walls.get(j).and_then(|w| w.get(i))) {
                    let (x, y) = r.s.on(r.at(r.cat(i as f64), (a + b) / 2.0, z0));
                    labels.push(DataLabel { x, y, text: tag.text, inside: true, pos: LabelPos::Above, off: 0.0, look: tag.look });
                }
            }
        }
    }
}

/// How thick a 3-D pie is for its radius, at a height of 100%.
const PIE_THICK: f64 = 0.25;

/// A pie with depth in `area` (all of it when `whole`: the file says where the pie is, and its
/// labels go outside that): seen from above at the view's tilt, turned by its turn.
pub(super) fn pie(out: &mut Vec<GraphicItem>, c: &Chart, v: &View, area: Rect, whole: bool) {
    let Some(s) = c.series.first() else { return };
    let vals: Vec<f64> = s.values.iter().map(|v| v.unwrap_or(0.0).max(0.0)).collect();
    let total: f64 = vals.iter().sum();
    if !(total > 0.0 && total.is_finite()) {
        return;
    }
    let (sin, cos) = v.rot_x.abs().clamp(5.0, 90.0).to_radians().sin_cos();
    let thick = (PIE_THICK * v.height.unwrap_or(1.0)).clamp(0.02, 1.0);
    let most = (0..vals.len()).filter(|i| vals[*i] > 0.0).map(|i| pulled(c, 0, i)).fold(0.0, f64::max);
    let wide = (f64::from(area.w) / 2.0 - 2.0) / (1.0 + most);
    let tall = (f64::from(area.h) - 4.0) / (2.0 * sin * (1.0 + most) + thick * cos);
    let full = wide.min(tall);
    // The middle of the pie at a radius.
    let centre = |r: f64| (f64::from(area.x + area.w / 2.0), f64::from(area.y + area.h / 2.0) - r * thick * cos / 2.0);
    let wedges = |r: f64| {
        let (cx, cy) = centre(r);
        let mut a = v.rot_y.to_radians();
        let of = |(i, x): (usize, &f64)| {
            let (from, to) = (a, a + x / total * TAU);
            a = to;
            let (far, t) = (pulled(c, 0, i) * r, (from + to) / 2.0);
            (i, Wedge { mid: (cx + far * t.sin(), cy - far * t.cos() * sin), r, a: from, b: to, flat: sin, drop: r * thick * cos })
        };
        vals.iter().enumerate().filter(|(_, x)| **x > 0.0).map(of).collect()
    };
    let r = if whole { full } else { with_room(c, &vals, total, full, area, wedges) };
    if !(r >= 1.0) {
        return;
    }
    let drop = r * thick * cos;
    let (cx, cy) = centre(r);
    // A point on the top, `far` radii out at the angle `t`, from the middle a slice is moved to.
    let on = |mid: (f64, f64), far: f64, t: f64| (mid.0 + far * r * t.sin(), mid.1 - far * r * t.cos() * sin);
    struct Cut {
        i: usize,
        a: f64,
        b: f64,
        mid: (f64, f64),
    }
    let mut cuts = Vec::new();
    let mut a = v.rot_y.to_radians();
    for (i, x) in vals.iter().enumerate().filter(|(_, x)| **x > 0.0) {
        let b = a + x / total * TAU;
        cuts.push(Cut { i, a, b, mid: on((cx, cy), pulled(c, 0, i), (a + b) / 2.0) });
        a = b;
    }
    let ring_of = |cut: &Cut| {
        let steps = (((cut.b - cut.a) / 0.05).ceil() as usize).clamp(2, 128);
        let mut ring: Vec<(f64, f64)> = (0..=steps).map(|k| on(cut.mid, 1.0, cut.a + (cut.b - cut.a) * k as f64 / steps as f64)).collect();
        if vals.iter().filter(|v| **v > 0.0).count() > 1 {
            ring.push(cut.mid);
        }
        ring
    };
    // The shadows and glows of all slices are under all of them.
    for cut in cuts.iter().filter(|_| vals.len() <= MAX_DRESSED) {
        if let Some(light) = c.point_paint(0, cut.i).and_then(|p| p.light().cloned()).filter(|l| l.casts()) {
            let ring = ring_of(cut);
            let down = |p: &(f64, f64), by: f64| (p.0 as f32, (p.1 + by) as f32);
            let mut rings: Vec<Vec<_>> = [0.0, drop].iter().map(|by| ring.iter().map(|p| down(p, *by)).collect()).collect();
            rings.extend(ring.iter().zip(ring.iter().cycle().skip(1)).map(|(p, q)| vec![down(p, 0.0), down(q, 0.0), down(q, drop), down(p, drop)]));
            film::cast(out, &rings, &light);
        }
    }
    // The sides first, the farthest first: a slice behind may show its side only where no slice in
    // front of it stands. The tops are all level, so none covers another.
    let mut sides: Vec<(f64, Vec<(f64, f64)>, Rgb, f32)> = Vec::new();
    for cut in &cuts {
        let clear = solid(c.point_paint(0, cut.i).as_ref());
        let color = c.point_colour(0, cut.i);
        let steps = (((cut.b - cut.a) / 0.1).ceil() as usize).clamp(1, 64);
        let mut wall = |p: (f64, f64), q: (f64, f64), light: f64| {
            let shade = mix(Rgb::BLACK, color, light as f32);
            sides.push(((p.1 + q.1) / 2.0, vec![p, q, (q.0, q.1 + drop), (p.0, p.1 + drop)], shade, clear));
        };
        for k in 0..steps {
            let (t0, t1) = (k as f64 / steps as f64, (k + 1) as f64 / steps as f64);
            let (t0, t1) = (cut.a + (cut.b - cut.a) * t0, cut.a + (cut.b - cut.a) * t1);
            // The rim shows where it looks towards the reader: the lower half.
            let mid = (t0 + t1) / 2.0;
            // A little under the next piece, so that no line shows between them.
            let t1 = if clear < 0.999 { t1 } else { (t1 + (t1 - t0) * 0.5).min(cut.b) };
            if mid.cos() < 0.05 {
                wall(on(cut.mid, 1.0, t0), on(cut.mid, 1.0, t1), 0.62 + 0.18 * mid.cos().abs());
            }
        }
        if cuts.len() > 1 {
            // The cut faces look back the way the slice begins, and on the way it ends.
            for (t, ahead) in [(cut.a, false), (cut.b, true)] {
                let looks_down = if ahead { t.sin() } else { -t.sin() } > 0.0;
                if looks_down {
                    wall(cut.mid, on(cut.mid, 1.0, t), 0.6);
                }
            }
        }
    }
    sides.sort_by(|a, b| a.0.total_cmp(&b.0));
    let flat = |ring: &[(f64, f64)]| ring_segs(&ring.iter().map(|p| (p.0 as f32, p.1 as f32)).collect::<Vec<_>>());
    for (_, ring, color, clear) in &sides {
        film::through(*clear, || super::canvas::fill(out, flat(ring), *color));
        if *clear > 0.998 {
            super::canvas::stroke(out, flat(ring), *color, 0.35);
        }
    }
    let mut labels = Vec::new();
    for cut in &cuts {
        let ring = ring_of(cut);
        fill_with(out, flat(&ring), c.point_colour(0, cut.i), c.point_paint(0, cut.i).and_then(|p| p.unlit().0).as_ref(), vals.len());
        if let Some(ink) = c.point_edge(0, cut.i) {
            ink.draw(out, flat(&ring));
        }
        let share = vals[cut.i] / total;
        if let Some(tag) = c.tag(0, cut.i, Some(share)) {
            let line = tag.leader;
            let wedge = Wedge { mid: cut.mid, r, a: cut.a, b: cut.b, flat: sin, drop };
            labels.push((wedge.label(tag, &c.face), line, wedge));
        }
    }
    slice_labels(out, c, labels, area);
}

/// A label with no look of its own.
pub(super) fn plain(x: f32, y: f32, text: String, inside: bool) -> DataLabel {
    DataLabel { x, y, text, inside, pos: LabelPos::Above, off: 0.0, look: LabelLook::default() }
}
