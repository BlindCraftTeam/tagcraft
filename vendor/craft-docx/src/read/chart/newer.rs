//! TagCraft: the chart types of Office 2016 (`cx:chartSpace`, [MS-ODRAWXML] §2.24.3): waterfall,
//! funnel, treemap, sunburst, box and whisker, histogram, Pareto and map. Those with axes are drawn
//! on the ones every chart has (`stage`).

use craft_drawingml::chart::{Chart as Sums, Series as SumSeries, TreeNode, box_stats_by};

use super::canvas::{Entry, Ground, Key, LegendLook, Rect, clip_text, fill, legend, rect_segs, seg, widest, wrap_all};
use super::ink::{Face, Ink, Paint, TextFmt, fill_with, mix};
use super::labels::draw_data_labels;
use super::model::{Axis, Blanks, Cross, DataLabel, Form, Grouping, Joins, Kind, LabelLook, LabelOpts, LabelPos, PointFmt, Pos, Series};
use super::parse::{category_text, truthy};
use super::plot::label;
use super::polar::{polar, slice};
use super::solid::plain;
use super::stage::{Frame, cartesian_with};
use super::style::Look;
use super::{geo, world};
use super::{
    AXIS, Chart, El, FONT, GAP, GraphicItem, LINE, MAX_CELLS, MAX_POINTS, PAD, Rgb, ShapeKind, TAU, TITLE_SIZE, TextAlign, fill_colour, heading,
    int, slot,
};

/// Most series read from one chart.
const MAX_SERIES: usize = 64;
/// Most levels of categories read.
const MAX_LEVELS: usize = 8;
/// Most bins of a histogram.
const MAX_BINS: usize = 500;
/// Most rectangles or ring pieces drawn.
const MAX_NODES: usize = 5000;
/// Most single points and outliers drawn on a box and whisker chart.
const MAX_DOTS: usize = 20_000;

/// One `cx:data`: its categories, the innermost level first, and its numbers.
#[derive(Default)]
struct Data {
    levels: Vec<Vec<String>>,
    values: Vec<Option<f64>>,
    fmt: Option<String>,
    /// The regions of a map as the file's outlines know them, and the names its colours stand for.
    ids: Vec<String>,
    groups: Vec<String>,
}

/// The texts of a `cx:lvl` by index.
fn points(lvl: &El) -> Vec<Option<String>> {
    let cap = MAX_POINTS;
    let n = lvl.attr("ptCount").and_then(int).unwrap_or(0).clamp(0, cap as i64) as usize;
    let mut out = vec![None; n];
    for p in lvl.children("cx:pt") {
        let Some(i) = p.attr("idx").and_then(int).and_then(|i| usize::try_from(i).ok()).filter(|i| *i < cap) else { continue };
        if out.len() <= i {
            out.resize(i + 1, None);
        }
        out[i] = Some(p.text());
    }
    out
}

impl Data {
    fn of(space: &El, id: &str) -> Option<Data> {
        let d = space.child("cx:chartData")?.children("cx:data").find(|d| d.attr("id").unwrap_or("0") == id)?;
        let mut out = Data::default();
        for dim in d.els() {
            let kind = dim.attr("type").unwrap_or("");
            if dim.name == "cx:strDim" && kind == "cat" && out.levels.is_empty() {
                let level = |l: &El| points(l).into_iter().map(|p| label(p.unwrap_or_default().trim())).collect();
                out.levels = dim.children("cx:lvl").take(MAX_LEVELS).map(level).collect();
            } else if dim.name == "cx:strDim" && matches!(kind, "entityId" | "colorStr") {
                let all = dim.child("cx:lvl").map(points).unwrap_or_default().into_iter().map(|p| label(p.unwrap_or_default().trim())).collect();
                *(if kind == "entityId" { &mut out.ids } else { &mut out.groups }) = all;
            } else if dim.name == "cx:numDim" && out.values.is_empty() {
                let Some(l) = dim.child("cx:lvl") else { continue };
                if kind == "cat" {
                    out.levels = vec![points(l).into_iter().map(|p| label(p.unwrap_or_default().trim())).collect()];
                    continue;
                }
                out.fmt = l.attr("formatCode").filter(|f| !f.is_empty() && f.len() <= 255).map(str::to_string);
                let number = |p: Option<String>| p.and_then(|t| t.trim().parse::<f64>().ok()).filter(|v| v.is_finite());
                out.values = points(l).into_iter().map(number).collect();
            }
        }
        Some(out)
    }

    fn cats(&self) -> Vec<String> {
        self.levels.first().cloned().unwrap_or_default()
    }
}

/// One `cx:series` with its data and what it says of its looks.
struct Ser<'a> {
    el: &'a El,
    layout: &'a str,
    name: String,
    data: Data,
    s: Series,
}

/// The attribute `name` of `e` as a yes or no.
fn yes(e: Option<&El>, name: &str) -> Option<bool> {
    e.and_then(|e| e.attr(name)).map(truthy)
}

fn number(e: Option<&El>, name: &str) -> Option<f64> {
    e?.attr(name)?.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

impl<'a> Ser<'a> {
    fn of(space: &El, el: &'a El, theme: &[Rgb], budget: usize) -> Ser<'a> {
        let id = el.child("cx:dataId").and_then(|d| d.attr("val")).unwrap_or("0");
        let mut data = Data::of(space, id).unwrap_or_default();
        data.values.truncate(budget);
        let name = el.child("cx:tx").map(|t| t.find("cx:v").map_or_else(|| t.deep_text(), |v| v.text())).unwrap_or_default();
        let name = label(name.trim());
        let sp = el.child("cx:spPr");
        let mut points: Vec<PointFmt> = Vec::new();
        for p in el.children("cx:dataPt").take(MAX_POINTS) {
            let (Some(i), Some(sp)) = (p.attr("idx").and_then(int).and_then(|i| usize::try_from(i).ok()).filter(|i| *i < MAX_POINTS), p.child("cx:spPr")) else {
                continue;
            };
            if points.len() <= i {
                points.resize(i + 1, PointFmt::default());
            }
            points[i] = PointFmt {
                fill: fill_colour(sp, theme),
                no_fill: sp.child("a:noFill").is_some(),
                paint: Paint::of(Some(sp), theme),
                edge: sp.child("a:ln").map(|_| Ink::given(Some(sp), theme)),
                ..PointFmt::default()
            };
        }
        let mut s = Series {
            name: name.clone(),
            fill: sp.and_then(|p| fill_colour(p, theme)),
            no_fill: sp.is_some_and(|p| p.child("a:noFill").is_some()),
            paint: Paint::of(sp, theme),
            edge: Ink::given(sp, theme).map(|i| i.lit(sp, theme)),
            line: true,
            values: data.values.clone(),
            raw: data.values.clone(),
            fmt: data.fmt.clone(),
            points,
            ..Series::default()
        };
        s.color = s.fill;
        if let Some(d) = el.child("cx:dataLabels") {
            let v = d.child("cx:visibility");
            let sp = d.child("cx:spPr");
            s.opts = LabelOpts {
                val: Some(yes(v, "value").unwrap_or(v.is_none())),
                cat: yes(v, "categoryName"),
                ser: yes(v, "seriesName"),
                sep: d.child("cx:separator").map(|s| s.text().chars().take(8).collect()),
                fmt: d.child("cx:numFmt").filter(|f| !yes(Some(f), "sourceLinked").unwrap_or(false)).and_then(|f| f.attr("formatCode")).map(|f| Some(f.to_string())),
                pos: d.attr("pos").and_then(LabelPos::parse),
                look: LabelLook {
                    text: TextFmt::of(d.child("cx:txPr"), theme),
                    fill: sp.and_then(|p| fill_colour(p, theme)),
                    paint: Paint::of(sp, theme),
                    line: Ink::given(sp, theme),
                    ..LabelLook::default()
                },
                ..LabelOpts::default()
            };
            for h in d.children("cx:dataLabelHidden").take(MAX_POINTS) {
                if let Some(i) = h.attr("idx").and_then(int).and_then(|i| usize::try_from(i).ok()) {
                    s.own_labels.insert(i, LabelOpts { off: true, ..LabelOpts::default() });
                }
            }
        }
        Ser { el, layout: el.attr("layoutId").unwrap_or(""), name, data, s }
    }

    fn layout_pr(&self) -> Option<&'a El> {
        self.el.child("cx:layoutPr")
    }

    /// What the series shows of itself (`cx:visibility`).
    fn shows(&self, name: &str, usual: bool) -> bool {
        yes(self.layout_pr().and_then(|l| l.child("cx:visibility")), name).unwrap_or(usual)
    }
}

/// The words of a `cx:tx` or a title.
fn words(t: &El) -> Option<String> {
    // Rich text keeps its runs together ("Sales " + "funnel"); a text-data title is one value.
    let s = t.find("cx:rich").or_else(|| t.find("cx:v")).map(|e| e.deep_text()).unwrap_or_default();
    let s = label(s.trim());
    (!s.is_empty()).then_some(s)
}

/// The title of an Office 2016 chart, when it has one.
pub(super) fn title(chart: &El) -> Option<String> {
    chart.child("cx:title").and_then(words)
}

/// A `cx:axis` as an axis of the older charts.
fn axis(a: Option<&El>, theme: &[Rgb]) -> Axis {
    let Some(a) = a else { return Axis { deleted: true, ..Axis::default() } };
    let v = a.child("cx:valScaling");
    let grid = |name: &str| a.child(name).map(|g| Ink::given(g.child("cx:spPr"), theme).unwrap_or(Ink::new(super::GRID, 0.75)));
    let marks = |name: &str| match a.child(name).and_then(|m| m.attr("type")) {
        Some("cross") => super::model::TickMarks { inside: true, outside: true },
        Some("in") => super::model::TickMarks { inside: true, outside: false },
        Some("out") => super::model::TickMarks { inside: false, outside: true },
        _ => super::model::TickMarks::default(),
    };
    let sp = a.child("cx:spPr");
    let title = a.child("cx:title");
    let units = match a.child("cx:units").and_then(|u| u.attr("unit")) {
        Some("hundreds") => Some((1e2, "Hundreds")),
        Some("thousands") => Some((1e3, "Thousands")),
        Some("millions") => Some((1e6, "Millions")),
        Some("billions") => Some((1e9, "Billions")),
        Some("trillions") => Some((1e12, "Trillions")),
        _ => None,
    };
    Axis {
        deleted: yes(Some(a), "hidden").unwrap_or(false),
        grid: a.child("cx:majorGridlines").is_some(),
        grid_ink: grid("cx:majorGridlines"),
        minor_grid: a.child("cx:minorGridlines").is_some(),
        minor_ink: grid("cx:minorGridlines"),
        line: sp.and_then(|p| p.child("a:ln")).is_none_or(|l| l.child("a:noFill").is_none()),
        line_ink: Ink::given(sp, theme),
        min: number(v, "min"),
        max: number(v, "max"),
        major: number(v, "majorUnit").filter(|v| *v > 0.0),
        minor: number(v, "minorUnit").filter(|v| *v > 0.0),
        fmt: a.child("cx:numFmt").filter(|f| !yes(Some(f), "sourceLinked").unwrap_or(false)).and_then(|f| f.attr("formatCode")).map(str::to_string),
        title: title.and_then(words),
        title_text: TextFmt::of(title, theme),
        title_box: Ground::of(title.and_then(|t| t.child("cx:spPr")), theme),
        labels: a.child("cx:tickLabels").is_some(),
        ticks: marks("cx:majorTickMarks"),
        minor_ticks: marks("cx:minorTickMarks"),
        text: TextFmt::of(a.child("cx:txPr"), theme),
        units: units.map(|(by, name)| (by, a.child("cx:units").and_then(|u| u.child("cx:unitsLabel")).map(|l| words(l).unwrap_or(name.to_string())))),
        ..Axis::default()
    }
}

/// What every kind of chart here is drawn with.
struct Page<'a> {
    theme: &'a [Rgb],
    face: Face,
    size: (f32, f32),
    plot: Option<&'a El>,
    /// The legend's place, its look, and where it is drawn.
    legend: Option<(Pos, LegendLook)>,
}

impl Page<'_> {
    fn accent(&self, i: usize) -> Rgb {
        slot(self.theme, 4 + i % 6)
    }

    /// The first category axis, and the first value axis or the one that counts in percent.
    fn axes(&self) -> (Axis, Axis, f32) {
        let axes = || self.plot.into_iter().flat_map(|p| p.children("cx:axis"));
        let cat = axes().find(|a| a.child("cx:catScaling").is_some());
        let val = axes().find(|a| a.child("cx:valScaling").is_some());
        let gap = number(cat.and_then(|c| c.child("cx:catScaling")), "gapWidth").map(|g| g.clamp(0.0, 5.0) as f32);
        (axis(cat, self.theme), axis(val, self.theme), gap.unwrap_or(-1.0))
    }

    /// A chart of the older kind with these categories and series, to be drawn on its axes.
    fn chart(&self, kind: Kind, cats: Vec<String>, series: Vec<Series>, (cat, val): (Axis, Axis), gap: f32) -> Chart {
        let n = series.iter().map(|s| s.values.len()).max().unwrap_or(0).max(cats.len());
        let mut cats = cats;
        cats.resize(n, String::new());
        let ground = self.plot.and_then(|p| p.child("cx:plotAreaRegion")).and_then(|r| r.child("cx:plotSurface")).and_then(|s| s.child("cx:spPr"));
        let val_fmt = val.fmt.clone().or_else(|| series.iter().find_map(|s| s.fmt.clone())).unwrap_or_else(|| "General".into());
        Chart {
            kind,
            horizontal: false,
            grouping: Grouping::Clustered,
            gap,
            overlap: 0.0,
            hole: 0.0,
            first_angle: 0.0,
            radar_fill: false,
            radar_marks: false,
            vary: false,
            point_legend: false,
            n,
            series_n: series.len(),
            cats,
            series,
            accents: (0..6).map(|i| self.accent(i)).collect(),
            title: None,
            legend: None,
            cat,
            val,
            text_size: self.face.size,
            val_fmt,
            date1904: false,
            list_sep: ", ",
            plot_border: ground.and_then(|p| p.child("a:ln")).and_then(|l| fill_colour(l, self.theme)),
            bubble: None,
            form: Form::Flat,
            joins: Joins::default(),
            second: false,
            val_id: None,
            depth: Axis { deleted: true, ..Axis::default() },
            face: self.face.clone(),
            plot_fill: ground.and_then(|p| fill_colour(p, self.theme)),
            plot_paint: Paint::of(ground, self.theme),
            blanks: Blanks::Gap,
            table: None,
            dated: None,
            levels: Vec::new(),
            page: self.size,
            stock: false,
            look: Look::default(),
        }
    }

    /// Draws the legend, when there is one; returns the room left.
    fn key(&self, out: &mut Vec<GraphicItem>, entries: &[Entry], area: Rect) -> Rect {
        match &self.legend {
            Some((pos, look)) => {
                let left = legend(out, entries, *pos, area, look, None);
                if look.over { area } else { left }
            }
            None => area,
        }
    }
}

/// The items of an Office 2016 chart; `None` when it has no data, or is of a type unknown here.
pub(super) fn items(space: &El, theme: &[Rgb], w: f32, h: f32) -> Option<Vec<GraphicItem>> {
    let chart = space.child("cx:chart")?;
    let plot = chart.child("cx:plotArea")?;
    let region = plot.child("cx:plotAreaRegion")?;
    let mut budget = MAX_CELLS;
    let mut all: Vec<Ser> = Vec::new();
    for el in region.children("cx:series").take(MAX_SERIES).filter(|s| !yes(Some(s), "hidden").unwrap_or(false)) {
        let s = Ser::of(space, el, theme, budget);
        budget = budget.saturating_sub(s.data.values.len());
        all.push(s);
    }
    let kind = all.iter().find(|s| s.layout != "paretoLine").map(|s| s.layout)?;
    let known = matches!(kind, "waterfall" | "funnel" | "treemap" | "sunburst" | "boxWhisker" | "clusteredColumn" | "regionMap");
    // A map may hold names alone.
    let has = |s: &Ser| s.data.values.iter().any(Option::is_some) || (kind == "regionMap" && !s.data.levels.is_empty());
    if !known || !all.iter().any(has) {
        return None;
    }
    let mut out = Vec::new();
    ground(&mut out, space, theme, w, h);
    let text = TextFmt::of(space.child("cx:txPr"), theme);
    let face = text.on(&Face::new(FONT));
    let mut area = Rect { x: PAD, y: PAD, w: (w - 2.0 * PAD).max(1.0), h: (h - 2.0 * PAD).max(1.0) };
    if let Some(t) = title(chart) {
        let el = chart.child("cx:title");
        let own = TextFmt::of(el.and_then(|e| e.find("cx:rich")), theme).over(&TextFmt::of(el.and_then(|e| e.child("cx:txPr")), theme));
        let own = own.on(&Face { size: TITLE_SIZE, bold: true, ..face.clone() });
        let left = place_title(&mut out, &t, area, &own, el, Ground::of(el.and_then(|e| e.child("cx:spPr")), theme).as_ref());
        if !yes(el, "overlay").unwrap_or(false) {
            area = left;
        }
    }
    let key = chart.child("cx:legend").map(|l| {
        let pos = match l.attr("pos") {
            Some("l") => Pos::Left,
            Some("t") => Pos::Top,
            Some("b") => Pos::Bottom,
            _ => Pos::Right,
        };
        let sp = l.child("cx:spPr");
        let look = LegendLook::plain(TextFmt::of(l.child("cx:txPr"), theme).on(&face));
        (pos, LegendLook { over: yes(Some(l), "overlay").unwrap_or(false), lean: lean(l), fill: sp.and_then(|p| fill_colour(p, theme)), paint: Paint::of(sp, theme), line: Ink::given(sp, theme), ..look })
    });
    let page = Page { theme, face, size: (w, h), plot: Some(plot), legend: key };
    match kind {
        "waterfall" => waterfall(&mut out, &page, all.swap_remove(0), area),
        "funnel" => funnel(&mut out, &page, all.swap_remove(0), area),
        "treemap" => treemap(&mut out, &page, &all[0], area),
        "sunburst" => sunburst(&mut out, &page, &all[0], area),
        "boxWhisker" => boxes(&mut out, &page, all, area),
        "clusteredColumn" => histogram(&mut out, &page, all, area),
        _ => map(&mut out, &page, all.swap_remove(0), area),
    }
    Some(out)
}

/// Where a title or a legend stands along its side (`align`): 0 at the start, 1 at the end.
fn lean(e: &El) -> f32 {
    match e.attr("align") {
        Some("min") => 0.0,
        Some("max") => 1.0,
        _ => 0.5,
    }
}

/// The title on the side of `area` its `pos` says, standing along it as its `align` does; returns
/// the room it leaves.
fn place_title(out: &mut Vec<GraphicItem>, t: &str, area: Rect, face: &Face, el: Option<&El>, ground: Option<&Ground>) -> Rect {
    let (pos, lean) = (el.and_then(|e| e.attr("pos")).unwrap_or("t"), el.map_or(0.5, lean));
    if pos == "t" && lean == 0.5 {
        return heading(out, t, area, face, None, ground);
    }
    // At a side it is a column of a quarter of the chart at most.
    let side = matches!(pos, "l" | "r");
    let room = if side { Rect { w: area.w * 0.25, ..area } } else { area };
    let left = heading(&mut Vec::new(), t, room, face, None, None);
    let (tall, long) = (left.y - room.y, room.w * 0.8);
    let lines = if face.w(t) > long { super::canvas::wrap_all(t, long, face) } else { vec![t.to_string()] };
    let wide = lines.iter().map(|l| face.w(l)).fold(0.0, f32::max) + 4.0;
    let along = |from: f32, all: f32, own: f32| from + ((all - own) * lean).max(0.0);
    let at = match pos {
        "l" => (area.x, along(area.y, area.h, tall)),
        "r" => (area.right() - wide, along(area.y, area.h, tall)),
        "b" => (along(area.x, area.w, wide), area.bottom() - tall + PAD),
        _ => (along(area.x, area.w, wide), area.y),
    };
    heading(out, t, room, face, Some(at), ground);
    let used = (wide + PAD).min(area.w - 1.0);
    match pos {
        "l" => Rect { x: area.x + used, w: area.w - used, ..area },
        "r" => Rect { w: area.w - used, ..area },
        "b" => Rect { h: left.h, ..area },
        _ => left,
    }
}

/// The chart's own ground: white where the file gives none, as other charts have.
fn ground(out: &mut Vec<GraphicItem>, space: &El, theme: &[Rgb], w: f32, h: f32) {
    let sp = space.child("cx:spPr");
    let segs = rect_segs(0.0, 0.0, w, h);
    if !sp.is_some_and(|p| p.child("a:noFill").is_some()) {
        let color = sp.and_then(|p| fill_colour(p, theme)).unwrap_or(Rgb::WHITE);
        fill_with(out, segs.clone(), color, Paint::of(sp, theme).as_ref(), 1);
    }
    if let Some(ink) = Ink::given(sp, theme) {
        ink.draw(out, segs);
    }
}

/// The colour of point `i`: its own, the series', else `usual`.
fn colour(s: &Series, i: usize, usual: Rgb) -> Rgb {
    s.points.get(i).and_then(|p| p.fill).or(s.fill).unwrap_or(usual)
}

fn paint(s: &Series, i: usize) -> Option<&Paint> {
    match s.points.get(i) {
        Some(p) if p.paint.is_some() || p.fill.is_some() => p.paint.as_ref(),
        _ => s.paint.as_ref(),
    }
}

/// The legend key of a series drawn in `color`.
fn key(s: &Series, color: Rgb) -> Key {
    Key { paint: s.paint.clone(), edge: s.edge.clone(), ..Key::from(color) }
}

/// The outline of point `i`, when the file gives one.
fn edge(s: &Series, i: usize) -> Option<&Ink> {
    s.points.get(i).and_then(|p| p.edge.as_ref()).map_or(s.edge.as_ref(), Option::as_ref)
}

/// Each value a step from where the last one ended, those marked as totals from zero.
fn waterfall(out: &mut Vec<GraphicItem>, page: &Page, ser: Ser, area: Rect) {
    let marked = ser.layout_pr().and_then(|l| l.child("cx:subtotals"));
    let totals: std::collections::BTreeSet<usize> =
        marked.into_iter().flat_map(|t| t.children("cx:idx")).filter_map(|i| i.attr("val").and_then(int).and_then(|i| usize::try_from(i).ok())).collect();
    let mut run = 0.0;
    let steps: Vec<Option<(f64, f64)>> = ser
        .data
        .values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let v = (*v)?;
            let from = if totals.contains(&i) { 0.0 } else { run };
            run = if totals.contains(&i) { v } else { run + v };
            Some((from, run)).filter(|_| run.is_finite())
        })
        .collect();
    let joined = ser.shows("connectorLines", true);
    let (cat, val, gap) = page.axes();
    let cats = ser.data.cats();
    let levels: Vec<Vec<String>> = ser.data.levels.iter().skip(1).cloned().collect();
    // The axis goes round where the bars go; the labels keep the values themselves.
    let mut s = ser.s;
    s.values = steps.iter().map(|b| b.map(|b| b.1)).collect();
    s.line = false;
    let area = page.key(out, &[("Increase".into(), page.accent(0).into()), ("Decrease".into(), page.accent(1).into()), ("Total".into(), page.accent(2).into())], area);
    let mut c = page.chart(Kind::Bar, cats, vec![s], (cat, val), if gap < 0.0 { 0.5 } else { gap });
    c.levels = levels;
    let body = |out: &mut Vec<GraphicItem>, f: &Frame, labels: &mut Vec<DataLabel>| {
        let Some(s) = c.series.first() else { return };
        let thick = f.band() / (1.0 + c.gap);
        let left = |i: usize| f.band_start(i) + (f.band() - thick) / 2.0;
        for (i, (from, to)) in steps.iter().enumerate().filter_map(|(i, b)| Some((i, (*b)?))) {
            let usual = page.accent(if totals.contains(&i) { 2 } else { usize::from(to < from) });
            let (y0, y1) = (f.val(from), f.val(to));
            let segs = rect_segs(left(i), y0.min(y1), left(i) + thick, y0.max(y1));
            // The series' one colour stands for all its kinds of steps only when a point has its own.
            let color = s.points.get(i).and_then(|p| p.fill).unwrap_or(usual);
            fill_with(out, segs.clone(), color, s.points.get(i).and_then(|p| p.paint.as_ref()), c.n);
            if let Some(ink) = edge(s, i) {
                ink.draw(out, segs);
            }
            if joined && steps.get(i + 1).is_some_and(Option::is_some) {
                Ink::new(AXIS, 0.75).draw(out, seg(left(i) + thick, y1, left(i + 1), y1));
            }
            if let Some(mut t) = c.tag(0, i, None) {
                let (pos, inside) = match t.pos {
                    Some(LabelPos::Center | LabelPos::InEnd | LabelPos::InBase) => (LabelPos::Above, true),
                    _ if to >= from => (LabelPos::Above, false),
                    _ => (LabelPos::Below, false),
                };
                let y = if inside { (y0 + y1) / 2.0 } else { y1 };
                // White on a bar.
                if inside {
                    t.look.text.color = s.opts.look.text.color;
                }
                labels.push(DataLabel { x: left(i) + thick / 2.0, y, text: t.text, inside, pos, off: if inside { 0.0 } else { 1.0 }, look: t.look });
            }
        }
    };
    cartesian_with(out, std::slice::from_ref(&c), area, None, Some(&body));
}

/// Bars one under the other, each as wide as its value, about one middle.
fn funnel(out: &mut Vec<GraphicItem>, page: &Page, ser: Ser, area: Rect) {
    let (cat, val, gap) = page.axes();
    let gap = if gap < 0.0 { 0.06 } else { gap };
    let color = ser.s.fill.unwrap_or(page.accent(0));
    let area = page.key(out, &[(if ser.name.is_empty() { "Series 1".into() } else { ser.name.clone() }, key(&ser.s, color))], area);
    let cats = ser.data.cats();
    let c = page.chart(Kind::Bar, cats, vec![ser.s], (cat, val), gap);
    let Some(s) = c.series.first() else { return };
    let face = c.cat.text.on(&c.face);
    let names = if c.cat.deleted || !c.cat.labels { 0.0 } else { widest(&c.cats, &face).min(area.w * 0.4) + GAP };
    let most = s.values.iter().flatten().fold(0.0f64, |a, v| a.max(v.abs()));
    let (x, w) = (area.x + names, area.w - names);
    let band = area.h / c.n.max(1) as f32;
    let thick = band / (1.0 + gap);
    let mut labels = Vec::new();
    let every = ((face.line() / band).ceil() as usize).max(1);
    for i in 0..c.n {
        let mid = area.y + (i as f32 + 0.5) * band;
        if names > 0.0 && i % every == 0 {
            let name = clip_text(&c.cats[i], names - GAP + 0.01, &face);
            face.put(out, Rect { x: area.x, y: mid - face.line() / 2.0, w: names - GAP, h: face.line() }, &name, TextAlign::Right, 0.0);
        }
        let Some(v) = s.values.get(i).copied().flatten().filter(|_| most > 0.0) else { continue };
        let half = (v.abs() / most) as f32 * w / 2.0;
        let segs = rect_segs(x + w / 2.0 - half, mid - thick / 2.0, x + w / 2.0 + half, mid + thick / 2.0);
        fill_with(out, segs.clone(), colour(s, i, color), paint(s, i), c.n);
        if let Some(ink) = edge(s, i) {
            ink.draw(out, segs);
        }
        if let Some(t) = c.tag(0, i, None) {
            // White on a bar with room for it, else dark over it.
            let inside = t.look.text.on(&c.face).w(&t.text) + 4.0 <= half * 2.0;
            let mut l = plain(x + w / 2.0, mid, t.text, inside);
            (l.look, l.pos) = (t.look, LabelPos::Center);
            if inside {
                l.look.text.color = s.opts.look.text.color;
            }
            labels.push(l);
        }
    }
    draw_data_labels(out, &labels, &c.face, false, c.page);
}

/// The hierarchy of a treemap or sunburst, with a chart that knows its labels.
fn tree(page: &Page, ser: &Ser) -> (Vec<TreeNode>, Vec<Rgb>) {
    let sums = Sums {
        categories: ser.data.cats(),
        category_levels: ser.data.levels.iter().skip(1).cloned().collect(),
        series: vec![SumSeries { values: ser.data.values.clone(), ..Default::default() }],
        ..Default::default()
    };
    let top = sums.category_tree();
    // One colour for each branch: that of the first point in it with its own, else the next one.
    fn first(n: &TreeNode) -> Option<usize> {
        n.leaf.or_else(|| n.children.first().and_then(first))
    }
    let own = |n: &TreeNode| first(n).and_then(|i| ser.s.points.get(i)).and_then(|p| p.fill);
    let colors = top.iter().enumerate().map(|(k, n)| own(n).unwrap_or(page.accent(k))).collect();
    (top, colors)
}

/// The label of a node: its name, with its value where the file shows that.
fn node_label(ser: &Ser, n: &TreeNode) -> String {
    let o = &ser.s.opts;
    if !o.shows() || n.leaf.and_then(|i| ser.s.own_labels.get(&i)).is_some_and(|l| l.off) {
        return String::new();
    }
    let fmt = o.fmt.clone().flatten().or(ser.data.fmt.clone()).unwrap_or_else(|| "General".into());
    let mut parts = Vec::new();
    if o.ser == Some(true) {
        parts.push(ser.name.clone());
    }
    if o.cat == Some(true) {
        parts.push(n.name.clone());
    }
    if o.val == Some(true) {
        parts.push(if fmt.eq_ignore_ascii_case("General") { super::labels::general_value(n.value) } else { category_text(n.value, &fmt, 1.0, false) });
    }
    parts.retain(|p| !p.is_empty());
    parts.join(o.sep.as_deref().unwrap_or(", "))
}

/// The branches of a hierarchy as legend entries.
fn branches(top: &[TreeNode], colors: &[Rgb]) -> Vec<Entry> {
    top.iter().zip(colors).filter(|(n, _)| n.value > 0.0).map(|(n, c)| (n.name.clone(), Key::from(*c))).collect()
}

/// Rectangles in `r` with areas as `sizes` (the largest first), as near square as they come
/// (Bruls, Huizing and van Wijk's squarified treemap).
fn squares(sizes: &[f64], r: Rect) -> Vec<Rect> {
    let total: f64 = sizes.iter().sum();
    let mut out = Vec::with_capacity(sizes.len());
    if !(total > 0.0) || r.w <= 0.0 || r.h <= 0.0 {
        return vec![Rect { w: 0.0, h: 0.0, ..r }; sizes.len()];
    }
    let scale = f64::from(r.w) * f64::from(r.h) / total;
    let (mut left, mut from) = (r, 0);
    while from < sizes.len() {
        let side = f64::from(left.w.min(left.h)).max(1e-6);
        // How far from square the worst of a row is.
        let worst = |sum: f64, big: f64, small: f64| (side * side * big / (sum * sum)).max(sum * sum / (side * side * small.max(1e-12)));
        let (mut to, mut sum) = (from, 0.0);
        while to < sizes.len() {
            let next = sum + sizes[to] * scale;
            let (big, small) = (sizes[from] * scale, sizes[to] * scale);
            if to > from && worst(next, big, small) > worst(sum, big, sizes[to - 1] * scale) {
                break;
            }
            sum = next;
            to += 1;
        }
        let deep = (sum / side) as f32;
        let across = left.w >= left.h;
        let mut at = 0.0;
        for s in &sizes[from..to] {
            let long = if sum > 0.0 { (s * scale / sum * side) as f32 } else { 0.0 };
            out.push(if across { Rect { x: left.x, y: left.y + at, w: deep, h: long } } else { Rect { x: left.x + at, y: left.y, w: long, h: deep } });
            at += long;
        }
        left = if across { Rect { x: left.x + deep, w: (left.w - deep).max(0.0), ..left } } else { Rect { y: left.y + deep, h: (left.h - deep).max(0.0), ..left } };
        from = to;
    }
    out
}

/// The nodes of one level, the largest first.
fn sorted(nodes: &[TreeNode]) -> Vec<(usize, &TreeNode)> {
    let mut v: Vec<(usize, &TreeNode)> = nodes.iter().enumerate().filter(|(_, n)| n.value > 0.0).collect();
    v.sort_by(|a, b| b.1.value.total_cmp(&a.1.value));
    v
}

fn treemap(out: &mut Vec<GraphicItem>, page: &Page, ser: &Ser, area: Rect) {
    let (top, colors) = tree(page, ser);
    let area = page.key(out, &branches(&top, &colors), area);
    let banner = match ser.layout_pr().and_then(|l| l.child("cx:parentLabelLayout")).and_then(|p| p.attr("val")) {
        Some("banner") => Some(true),
        Some("none") => None,
        _ => Some(false),
    };
    let face = ser.s.opts.look.text.on(&Face { color: Rgb::WHITE, ..page.face.clone() });
    struct Draw<'a> {
        ser: &'a Ser<'a>,
        face: Face,
        left: usize,
    }
    fn leaves(d: &mut Draw, out: &mut Vec<GraphicItem>, nodes: &[TreeNode], r: Rect, color: Rgb) {
        let nodes = sorted(nodes);
        for ((_, n), r) in nodes.iter().zip(squares(&nodes.iter().map(|n| n.1.value).collect::<Vec<_>>(), r)) {
            if d.left == 0 || r.w < 0.2 || r.h < 0.2 {
                continue;
            }
            if !n.children.is_empty() {
                leaves(d, out, &n.children, r, color);
                continue;
            }
            d.left -= 1;
            let own = n.leaf.and_then(|i| d.ser.s.points.get(i)).and_then(|p| p.fill).unwrap_or(color);
            let segs = rect_segs(r.x, r.y, r.right(), r.bottom());
            fill_with(out, segs.clone(), own, n.leaf.and_then(|i| d.ser.s.points.get(i)).and_then(|p| p.paint.as_ref()), 1);
            let ink = n.leaf.and_then(|i| edge(&d.ser.s, i)).cloned().unwrap_or(Ink::new(Rgb::WHITE, 0.75));
            ink.draw(out, segs);
            let text = clip_text(&node_label(d.ser, n), r.w - 6.0, &d.face);
            if text.chars().count() > 1 && r.h >= d.face.line() + 2.0 {
                d.face.put(out, Rect { x: r.x + 3.0, y: r.bottom() - d.face.line() - 1.0, w: r.w - 6.0, h: d.face.line() }, &text, TextAlign::Left, 0.0);
            }
        }
    }
    let nodes = sorted(&top);
    let nested = top.iter().any(|n| !n.children.is_empty());
    let mut d = Draw { ser, face, left: MAX_NODES };
    for ((k, n), r) in nodes.iter().zip(squares(&nodes.iter().map(|n| n.1.value).collect::<Vec<_>>(), area)) {
        let color = colors[*k];
        if n.children.is_empty() {
            leaves(&mut d, out, std::slice::from_ref(n), r, color);
            continue;
        }
        let lh = d.face.line();
        let name = clip_text(&n.name, r.w - 6.0, &d.face);
        let strip = Rect { x: r.x, y: r.y, w: r.w, h: lh + 2.0 };
        let banner_fits = banner == Some(true) && nested && r.h > lh * 2.0;
        let inner = if banner_fits { Rect { y: r.y + strip.h, h: r.h - strip.h, ..r } } else { r };
        leaves(&mut d, out, &n.children, inner, color);
        if banner_fits {
            fill(out, rect_segs(strip.x, strip.y, strip.right(), strip.bottom()), mix(Rgb::BLACK, color, 0.8));
        }
        // Over the branch's first rectangle, larger than their own names.
        let over = Face { size: d.face.size * if banner_fits { 1.0 } else { 1.2 }, bold: true, ..d.face.clone() };
        let shown = banner.is_some() && ser.s.opts.shows() && ser.s.opts.cat == Some(true);
        if shown && name.chars().count() > 1 && r.h > lh {
            over.put(out, Rect { x: r.x + 3.0, y: r.y + 1.0, w: r.w - 6.0, h: over.line() }, &clip_text(&n.name, r.w - 6.0, &over), TextAlign::Left, 0.0);
        }
        // Branches stand further apart than their leaves.
        Ink::new(Rgb::WHITE, 2.0).draw(out, rect_segs(r.x, r.y, r.right(), r.bottom()));
    }
}

fn sunburst(out: &mut Vec<GraphicItem>, page: &Page, ser: &Ser, area: Rect) {
    let (top, colors) = tree(page, ser);
    let area = page.key(out, &branches(&top, &colors), area);
    fn deep(n: &TreeNode) -> usize {
        1 + n.children.iter().map(deep).max().unwrap_or(0)
    }
    let rings = top.iter().map(deep).max().unwrap_or(1);
    let total: f64 = top.iter().map(|n| n.value).sum();
    let r = f64::from(area.w.min(area.h)) / 2.0 - 2.0;
    if !(total > 0.0 && r >= 4.0) {
        return;
    }
    struct Draw<'a> {
        ser: &'a Ser<'a>,
        face: Face,
        mid: (f64, f64),
        /// The hole, about half as wide as a ring, and the width of a ring.
        hole: f64,
        ring: f64,
        left: usize,
    }
    fn level(d: &mut Draw, out: &mut Vec<GraphicItem>, nodes: &[TreeNode], depth: usize, (from, to): (f64, f64), colors: &[Rgb]) {
        let whole: f64 = nodes.iter().map(|n| n.value).sum();
        let mut a = from;
        for (k, n) in sorted(nodes) {
            let b = a + n.value / whole * (to - from);
            let color = colors.get(k).or(colors.first()).copied().unwrap_or(Rgb::BLACK);
            let own = n.leaf.and_then(|i| d.ser.s.points.get(i)).and_then(|p| p.fill).unwrap_or(color);
            // A branch that ends before the others leaves the outer rings empty.
            if d.left > 0 && !n.name.is_empty() {
                d.left -= 1;
                let (inner, outer) = (d.hole + d.ring * depth as f64, d.hole + d.ring * (depth + 1) as f64);
                let segs = slice(d.mid.0, d.mid.1, outer, inner, a, b);
                fill_with(out, segs.clone(), own, n.leaf.and_then(|i| d.ser.s.points.get(i)).and_then(|p| p.paint.as_ref()), 1);
                let ink = n.leaf.and_then(|i| edge(&d.ser.s, i)).cloned().unwrap_or(Ink::new(Rgb::WHITE, 0.75));
                ink.draw(out, segs);
                let t = (a + b) / 2.0;
                let (x, y) = polar(d.mid.0, d.mid.1, (inner + outer) / 2.0, t);
                let text = clip_text(&node_label(d.ser, n), d.ring as f32 - 3.0, &d.face);
                let high = (inner + outer) / 2.0 * (b - a).min(3.0);
                if text.chars().count() > 1 && high >= f64::from(d.face.line()) {
                    // Along the radius, never upside down.
                    let turn = (t.to_degrees() - 90.0).rem_euclid(360.0);
                    let turn = if turn > 90.0 && turn < 270.0 { turn - 180.0 } else { turn };
                    let turn = if turn > 180.0 { turn - 360.0 } else { turn };
                    let (w, h) = (d.face.w(&text) + 2.0, d.face.line());
                    d.face.put(out, Rect { x: x as f32 - w / 2.0, y: y as f32 - h / 2.0, w, h }, &text, TextAlign::Center, turn as f32);
                }
                level(d, out, &n.children, depth + 1, (a, b), &[color]);
            }
            a = b;
        }
    }
    let ring = r / (rings as f64 + 0.5);
    let mid = (f64::from(area.x + area.w / 2.0), f64::from(area.y + area.h / 2.0));
    let face = ser.s.opts.look.text.on(&Face { color: Rgb::WHITE, ..page.face.clone() });
    let mut d = Draw { ser, face, mid, hole: ring * 0.5, ring, left: MAX_NODES };
    level(&mut d, out, &top, 0, (0.0, TAU), &colors);
}

/// A box from the first quartile to the third for each series in each category, whiskers to the
/// furthest points within one and a half times that, and the points beyond.
fn boxes(out: &mut Vec<GraphicItem>, page: &Page, all: Vec<Ser>, area: Rect) {
    // The categories in the order they first come; a series without any has them all in one.
    let mut groups: Vec<String> = Vec::new();
    let mut known = std::collections::HashMap::new();
    for s in &all {
        for name in s.data.levels.first().into_iter().flatten() {
            known.entry(name.clone()).or_insert_with(|| {
                groups.push(name.clone());
                groups.len() - 1
            });
        }
    }
    if groups.is_empty() {
        groups.push(String::new());
    }
    groups.truncate((MAX_CELLS / all.len().max(1)).min(MAX_POINTS));
    let points: Vec<Vec<Vec<f64>>> = all
        .iter()
        .map(|s| {
            let mut by = vec![Vec::new(); groups.len()];
            for (i, v) in s.data.values.iter().enumerate() {
                let k = s.data.levels.first().and_then(|l| l.get(i)).and_then(|n| known.get(n)).copied().unwrap_or(0);
                if let (Some(v), Some(b)) = (v, by.get_mut(k)) {
                    b.push(*v);
                }
            }
            by
        })
        .collect();
    let (cat, val, gap) = page.axes();
    let entries: Vec<Entry> =
        all.iter().enumerate().map(|(j, s)| (if s.name.is_empty() { format!("Series {}", j + 1) } else { s.name.clone() }, key(&s.s, s.s.fill.unwrap_or(page.accent(j))))).collect();
    let area = page.key(out, &entries, area);
    // The lowest and the highest points set the axis.
    let ends = |low: bool| {
        let pick = |k: usize| points.iter().flat_map(|s| &s[k]).copied().reduce(|a, b| if low { a.min(b) } else { a.max(b) });
        Series { values: (0..groups.len()).map(pick).collect(), fmt: all.iter().find_map(|s| s.data.fmt.clone()), ..Series::default() }
    };
    let c = page.chart(Kind::Line, groups.clone(), vec![ends(true), ends(false)], (cat, val), if gap < 0.0 { 1.0 } else { gap });
    let body = |out: &mut Vec<GraphicItem>, f: &Frame, labels: &mut Vec<DataLabel>| {
        let ns = all.len() as f32;
        let thick = f.band() / (ns + c.gap);
        let mut dots = MAX_DOTS;
        for (j, s) in all.iter().enumerate() {
            let color = entries[j].1.color;
            let ink = s.s.edge.clone().unwrap_or(Ink::new(mix(Rgb::BLACK, color, 0.6), 0.75));
            let inclusive = s.layout_pr().and_then(|l| l.child("cx:statistics")).and_then(|t| t.attr("quartileMethod")) == Some("inclusive");
            let mut means: Vec<(f32, f32)> = Vec::new();
            for k in 0..groups.len() {
                let Some(b) = box_stats_by(points[j][k].clone(), inclusive) else { continue };
                let x0 = f.band_start(k) + (f.band() - thick * ns) / 2.0 + thick * j as f32 + thick * 0.08;
                let (x1, mid) = (x0 + thick * 0.84, x0 + thick * 0.42);
                let y = |v: f64| f.val(v);
                for (from, to) in [(b.q1, b.low), (b.q3, b.high)] {
                    ink.draw(out, seg(mid, y(from), mid, y(to)));
                    ink.draw(out, seg(mid - thick * 0.2, y(to), mid + thick * 0.2, y(to)));
                }
                let segs = rect_segs(x0, y(b.q3), x1, y(b.q1));
                fill_with(out, segs.clone(), color, s.s.paint.as_ref(), groups.len());
                ink.draw(out, segs);
                ink.draw(out, seg(x0, y(b.median), x1, y(b.median)));
                let mut dot = |v: f64| {
                    if dots > 0 {
                        dots -= 1;
                        let rect = [mid - 2.0, y(v) - 2.0, 4.0, 4.0];
                        out.push(GraphicItem::Shape { rect, kind: ShapeKind::Ellipse, fill: Some(color), stroke: Some(ink.color), stroke_width: 0.5, alpha: 1.0 });
                    }
                };
                if s.shows("outliers", true) {
                    b.outliers.iter().for_each(|v| dot(*v));
                }
                if s.shows("nonoutliers", false) {
                    points[j][k].iter().filter(|v| **v >= b.low && **v <= b.high).for_each(|v| dot(*v));
                }
                if s.shows("meanMarker", true) {
                    let (m, r) = (y(b.mean), 2.5);
                    ink.draw(out, seg(mid - r, m - r, mid + r, m + r));
                    ink.draw(out, seg(mid - r, m + r, mid + r, m - r));
                }
                means.push((mid, y(b.mean)));
                if s.s.opts.shows() {
                    // Word labels a box with its quartiles, its ends and its mean.
                    let fmt = s.s.opts.fmt.clone().flatten().or(s.data.fmt.clone()).filter(|f| !f.eq_ignore_ascii_case("General"));
                    let say = |v: f64| fmt.as_ref().map_or_else(|| super::labels::general_value((v * 100.0).round() / 100.0), |f| category_text(v, f, 1.0, false));
                    let mut last = f32::NEG_INFINITY;
                    for v in [b.high, b.q3, b.median, b.q1, b.low] {
                        // One number to a line of room.
                        if y(v) - last >= c.face.line() * 0.8 {
                            last = y(v);
                            labels.push(DataLabel { x: x1, y: y(v), text: say(v), inside: false, pos: LabelPos::Right, off: 1.0, look: s.s.opts.look.clone() });
                        }
                    }
                }
            }
            if s.shows("meanLine", false) {
                for p in means.windows(2) {
                    ink.draw(out, seg(p[0].0, p[0].1, p[1].0, p[1].1));
                }
            }
        }
    };
    cartesian_with(out, std::slice::from_ref(&c), area, None, Some(&body));
}

/// Bins of values: what each is called and how many are in it.
fn bins(values: &[f64], b: Option<&El>) -> Vec<(String, f64)> {
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    let (Some(&least), Some(&most)) = (v.first(), v.last()) else { return Vec::new() };
    // The number an element holds, as its text or in `val`: files have both.
    let held = |name: &str| {
        let e = b?.child(name)?;
        e.attr("val").map_or_else(|| e.text(), str::to_string).trim().parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0)
    };
    let (under, over) = (number(b, "underflow"), number(b, "overflow"));
    let lo = under.unwrap_or(least);
    let hi = over.unwrap_or(most).max(lo);
    let inside: Vec<f64> = v.iter().copied().filter(|x| *x >= lo && *x <= hi).collect();
    let n = inside.len().max(1) as f64;
    let mean = inside.iter().sum::<f64>() / n;
    let sd = (inside.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0).max(1.0)).sqrt();
    let span = hi - lo;
    let count = held("cx:binCount").map(|k| k.min(MAX_BINS as f64));
    // Scott's rule where the file leaves it to the program, as Office's own help says.
    let width = held("cx:binSize").or(count.map(|k| span / k)).unwrap_or(3.5 * sd / n.cbrt());
    let width = if width.is_finite() && width > 0.0 { width.max(span / MAX_BINS as f64) } else { span.max(1.0) };
    let count = count.map_or(((span / width) - 1e-9).ceil().clamp(1.0, MAX_BINS as f64) as usize, |k| k as usize).max(1);
    // Closed on the right unless the file says left.
    let right = b.and_then(|b| b.attr("intervalClosed")) != Some("l");
    let mut held = vec![0usize; count];
    let (mut below, mut above) = (0usize, 0usize);
    for x in v {
        if under.is_some_and(|u| if right { x <= u } else { x < u }) {
            below += 1;
        } else if over.is_some_and(|o| if right { x > o } else { x >= o }) {
            above += 1;
        } else {
            let t = (x - lo) / width;
            let k = if right { (t - 1e-9).ceil() as usize } else { ((t + 1e-9).floor() as usize).saturating_add(1) };
            held[k.saturating_sub(1).min(count - 1)] += 1;
        }
    }
    let say = |v: f64| {
        let places = if span > 0.0 { (2.0 - span.log10().floor()).clamp(0.0, 6.0) as i32 } else { 2 };
        super::labels::general_value((v * 10f64.powi(places)).round() / 10f64.powi(places))
    };
    let mut out = Vec::new();
    if let Some(u) = under {
        out.push((format!("{} {}", if right { "≤" } else { "<" }, say(u)), below as f64));
    }
    for (k, held) in held.iter().enumerate() {
        let (a, b) = (lo + width * k as f64, lo + width * (k + 1) as f64);
        let first = k == 0 && under.is_none();
        let last = k + 1 == count && over.is_none();
        let (open, close) = if right { (if first { "[" } else { "(" }, "]") } else { ("[", if last { "]" } else { ")" }) };
        out.push((format!("{open}{}, {}{close}", say(a), say(b)), *held as f64));
    }
    if let Some(o) = over {
        out.push((format!("{} {}", if right { ">" } else { "≥" }, say(o)), above as f64));
    }
    out
}

/// Columns of how many values fall in each bin, or of what each category comes to; with a Pareto
/// line, the largest first and the running share of the whole over them.
fn histogram(out: &mut Vec<GraphicItem>, page: &Page, mut all: Vec<Ser>, area: Rect) {
    let line = all.iter().position(|s| s.layout == "paretoLine").map(|k| all.remove(k));
    let (cat, val, gap) = page.axes();
    let binned = all.iter().any(|s| s.layout_pr().is_some_and(|l| l.child("cx:binning").is_some()));
    let mut cats: Vec<String> = Vec::new();
    let mut series: Vec<Series> = Vec::new();
    let Some(first) = all.first() else { return };
    let binning = first.layout_pr().and_then(|l| l.child("cx:binning"));
    let gathered = first.layout_pr().is_some_and(|l| l.child("cx:aggregation").is_some());
    if binned || first.data.levels.is_empty() {
        let values: Vec<f64> = first.data.values.iter().flatten().copied().collect();
        let found = bins(&values, binning);
        cats = found.iter().map(|b| b.0.clone()).collect();
        series.push(Series { values: found.iter().map(|b| Some(b.1)).collect(), ..Series::default() });
    } else if gathered || line.is_some() {
        // Every category once, with the sum of its values.
        let mut sums: Vec<Option<f64>> = Vec::new();
        let mut known = std::collections::HashMap::new();
        for (name, v) in first.data.cats().into_iter().zip(&first.data.values) {
            let k = *known.entry(name.clone()).or_insert(cats.len());
            if k == cats.len() {
                cats.push(name);
                sums.push(Some(0.0));
            }
            if let Some(Some(s)) = sums.get_mut(k) {
                *s += v.unwrap_or(0.0);
            }
        }
        series.push(Series { values: sums, fmt: first.data.fmt.clone(), ..Series::default() });
    } else {
        cats = first.data.cats();
        series.extend(all.iter().map(|s| Series { values: s.data.values.clone(), fmt: s.data.fmt.clone(), ..Series::default() }));
    }
    if line.is_some() {
        let mut order: Vec<usize> = (0..series[0].values.len()).collect();
        let at = |i: usize| series[0].values[i].unwrap_or(0.0);
        order.sort_by(|a, b| at(*b).total_cmp(&at(*a)));
        let values = order.iter().map(|i| series[0].values[*i]).collect();
        cats = order.iter().map(|i| cats.get(*i).cloned().unwrap_or_default()).collect();
        series[0].values = values;
    }
    let mut entries: Vec<Entry> = Vec::new();
    for (j, (s, of)) in series.iter_mut().zip(all).enumerate() {
        let name = if of.name.is_empty() { format!("Series {}", j + 1) } else { of.name.clone() };
        entries.push((name, key(&of.s, of.s.fill.unwrap_or(page.accent(j)))));
        let values = std::mem::take(&mut s.values);
        let fmt = s.fmt.take();
        *s = Series { raw: values.clone(), values, fmt, idx: Some(j), ..of.s };
    }
    let mut charts = Vec::new();
    let gap = if gap < 0.0 { 0.0 } else { gap };
    if let Some(l) = line {
        let total: f64 = series[0].values.iter().flatten().sum();
        let mut run = 0.0;
        let share = |v: &Option<f64>| {
            run += v.unwrap_or(0.0);
            Some(if total != 0.0 && total.is_finite() && run.is_finite() { run / total } else { 0.0 })
        };
        let values: Vec<Option<f64>> = series[0].values.iter().map(share).collect();
        let color = l.s.edge.as_ref().map(|e| e.color).unwrap_or(page.accent(1));
        let own = Series { raw: values.clone(), values, fmt: Some("0%".into()), color: Some(color), line_w: l.s.edge.as_ref().map(|e| e.w), idx: Some(1), ..l.s };
        let axes = || page.plot.into_iter().flat_map(|p| p.children("cx:axis")).filter(|a| a.child("cx:valScaling").is_some());
        let percent = axes().find(|a| a.child("cx:units").and_then(|u| u.attr("unit")) == Some("percentage")).or_else(|| axes().nth(1));
        let shares = Axis { min: Some(0.0), max: Some(1.0), major: Some(0.2), fmt: Some("0%".into()), crosses: Cross::Max, units: None, ..axis(percent, page.theme) };
        let mut c = page.chart(Kind::Line, cats.clone(), vec![own], (Axis { deleted: true, ..Axis::default() }, shares), 0.0);
        (c.second, c.val_id) = (true, Some("share".into()));
        charts.push(c);
    }
    charts.insert(0, page.chart(Kind::Bar, cats, series, (cat, val), gap));
    let area = page.key(out, &entries, area);
    // Thin white lines keep columns that touch apart, where the file gives no outline.
    if gap <= 0.0 {
        for s in charts[0].series.iter_mut().filter(|s| s.edge.is_none()) {
            s.edge = Some(Ink::new(Rgb::WHITE, 0.75));
        }
    }
    cartesian_with(out, &charts, area, None, None);
}

/// How light the colour of a map's lowest value is, when the file gives none.
const PALE: f32 = 0.2;
/// What a region without a value is filled with, and the lines between regions.
const NO_VALUE: Rgb = Rgb(217, 217, 217);
/// The cone maps of the United States are drawn on: the south and north whose parallels a sixth in
/// are the usual 29.5 and 45.5 degrees, and the longitude in its middle.
const STATES: (f64, f64, f64) = (25.5, 49.5, -96.0);
/// The steps a map's scale of colours is drawn in.
const SHADES: usize = 48;
/// The letters of the line that says whose map it is.
const CREDIT: f32 = 5.0;

/// The colours of a map's values: from the lowest to the highest, over a middle one if it has one.
struct Scale {
    lo: f64,
    mid: Option<(f64, Rgb)>,
    hi: f64,
    low: Rgb,
    high: Rgb,
}

impl Scale {
    fn of(page: &Page, ser: &Ser) -> Option<Scale> {
        let (least, most) = ser.data.values.iter().flatten().fold((f64::INFINITY, f64::NEG_INFINITY), |b, v| (b.0.min(*v), b.1.max(*v)));
        if least > most {
            return None;
        }
        let colors = ser.el.child("cx:valueColors");
        let end = |name: &str| colors.and_then(|s| s.child(name)).and_then(|c| fill_colour_of(c, page.theme));
        let places = ser.el.child("cx:valueColorPositions");
        // A stop is at a number, at a share of the values' reach, or at its end.
        let stop = |name: &str, usual: f64| {
            let p = places.and_then(|p| p.child(name));
            let share = || number(p?.child("cx:percent"), "val").map(|v| least + (most - least) * v / 100.0);
            p.and_then(|p| number(p.child("cx:number"), "val")).or_else(share).unwrap_or(usual)
        };
        let full = ser.s.fill.unwrap_or(page.accent(0));
        let (lo, hi) = (stop("cx:min", least), stop("cx:max", most));
        let three = number(places, "count").map_or(end("cx:midColor").is_some(), |n| n > 2.5);
        let (low, high) = (end("cx:minColor").unwrap_or(mix(Rgb::WHITE, full, PALE)), end("cx:maxColor").unwrap_or(mix(Rgb(0, 0, 0), full, 0.75)));
        let mid = three.then(|| (stop("cx:mid", lo + (hi - lo) / 2.0), end("cx:midColor").unwrap_or(mix(low, high, 0.5))));
        Some(Scale { lo, mid, hi, low, high })
    }

    fn at(&self, v: f64) -> Rgb {
        let share = |a: f64, b: f64| if b > a { ((v - a) / (b - a)).clamp(0.0, 1.0) as f32 } else { f32::from(u8::from(v >= b)) };
        match self.mid {
            Some((m, c)) if v < m => mix(self.low, c, share(self.lo, m)),
            Some((m, c)) => mix(c, self.high, share(m, self.hi)),
            None => mix(self.low, self.high, share(self.lo, self.hi)),
        }
    }

    /// The legend of the colours: a bar from the highest to the lowest, with the series' name.
    fn legend(&self, out: &mut Vec<GraphicItem>, page: &Page, ser: &Ser, area: Rect) -> Rect {
        let Some((pos, look)) = &page.legend else { return area };
        let (face, say) = (&look.face, |v: f64| ser.say(v));
        let lh = face.line();
        let name = clip_text(&ser.name, area.w * 0.3, face);
        let (top, foot) = (say(self.hi), say(self.lo));
        let (wide, named) = (face.w(&top).max(face.w(&foot)) + 2.0, if name.is_empty() { 0.0 } else { face.w(&name) + 2.0 });
        let shade = |k: usize| self.at(self.lo + (self.hi - self.lo) * (k as f64 + 0.5) / SHADES as f64);
        let back = |out: &mut Vec<GraphicItem>, r: Rect| {
            Ground::like(look).draw(out, Rect { x: r.x - 2.0, w: r.w + 4.0, ..r });
        };
        if matches!(pos, Pos::Left | Pos::Right) {
            let bar = 10.0;
            let w = (bar + GAP + wide).max(named);
            let head = if name.is_empty() { 0.0 } else { lh + 2.0 };
            let h = (area.h * 0.45).clamp(lh * 2.0, 130.0).min((area.h - head).max(1.0));
            let (x, y) = (if *pos == Pos::Left { area.x } else { area.right() - w }, area.y + ((area.h - h - head) * look.lean).max(0.0));
            back(out, Rect { x, y, w, h: h + head });
            if head > 0.0 {
                face.put(out, Rect { x, y, w: named, h: lh }, &name, TextAlign::Left, 0.0);
            }
            let y = y + head;
            // Each step is laid over the rest of the bar, so no line shows between two.
            for k in 0..SHADES {
                fill(out, rect_segs(x, y + h * k as f32 / SHADES as f32, x + bar, y + h), shade(SHADES - 1 - k));
            }
            face.put(out, Rect { x: x + bar + GAP, y, w: wide, h: lh }, &top, TextAlign::Left, 0.0);
            face.put(out, Rect { x: x + bar + GAP, y: y + h - lh, w: wide, h: lh }, &foot, TextAlign::Left, 0.0);
            if look.over {
                return area;
            }
            let used = w + PAD;
            return Rect { x: if *pos == Pos::Left { area.x + used } else { area.x }, w: (area.w - used).max(1.0), ..area };
        }
        let bar = (area.w * 0.35).clamp(20.0, 150.0);
        let (fw, tw) = (face.w(&foot) + 2.0, face.w(&top) + 2.0);
        let gap = if named > 0.0 { GAP } else { 0.0 };
        let w = named + gap + fw + GAP + bar + GAP + tw;
        let (mut x, y) = (area.x + ((area.w - w) * look.lean).max(0.0), if *pos == Pos::Top { area.y } else { area.bottom() - lh });
        back(out, Rect { x, y, w, h: lh });
        if named > 0.0 {
            face.put(out, Rect { x, y, w: named, h: lh }, &name, TextAlign::Left, 0.0);
            x += named + gap;
        }
        face.put(out, Rect { x, y, w: fw, h: lh }, &foot, TextAlign::Right, 0.0);
        x += fw + GAP;
        for k in 0..SHADES {
            fill(out, rect_segs(x + bar * k as f32 / SHADES as f32, y + lh * 0.15, x + bar, y + lh * 0.85), shade(k));
        }
        face.put(out, Rect { x: x + bar + GAP, y, w: tw, h: lh }, &top, TextAlign::Left, 0.0);
        if look.over {
            return area;
        }
        let used = lh + PAD;
        Rect { y: if *pos == Pos::Top { area.y + used } else { area.y }, h: (area.h - used).max(1.0), ..area }
    }
}

impl Ser<'_> {
    /// A value as the chart's data writes it.
    fn say(&self, v: f64) -> String {
        let fmt = self.data.fmt.as_ref().filter(|f| !f.eq_ignore_ascii_case("General"));
        fmt.map_or_else(|| super::labels::general_value(v), |f| category_text(v, f, 1.0, false))
    }

    /// How many names a map has.
    fn names_len(&self) -> usize {
        self.data.levels.iter().map(Vec::len).max().unwrap_or(0)
    }

    /// What point `i` of a map is called, with the places it is in.
    fn names(&self, i: usize) -> Vec<&str> {
        self.data.levels.iter().filter_map(|l| l.get(i)).map(String::as_str).collect()
    }

    /// The colour of every point of a map, and its legend when its colours stand for names.
    fn map_colours(&self, page: &Page, scale: Option<&Scale>) -> (Vec<Option<Rgb>>, Vec<Entry>) {
        let n = self.names_len().max(self.data.values.len());
        let own = |i: usize| self.s.points.get(i).and_then(|p| p.fill);
        if let Some(s) = scale {
            return ((0..n).map(|i| own(i).or(self.data.values.get(i).copied().flatten().map(|v| s.at(v)))).collect(), Vec::new());
        }
        // Names instead of values: each its own colour; names of places alone, all one.
        let mut groups: Vec<(&str, Rgb)> = Vec::new();
        let mut of = Vec::with_capacity(n);
        for i in 0..n {
            let group = self.data.groups.get(i).map(|g| g.trim());
            of.push(match group {
                _ if self.data.groups.is_empty() => own(i).or(self.s.fill).or(Some(page.accent(0))),
                None | Some("") => own(i),
                Some(g) => Some(match groups.iter().find(|k| k.0 == g) {
                    Some(k) => own(i).unwrap_or(k.1),
                    None => {
                        let c = own(i).unwrap_or(page.accent(groups.len()));
                        groups.push((g, c));
                        c
                    }
                }),
            });
        }
        (of, groups.into_iter().take(MAX_NODES).map(|(g, c)| (g.to_string(), c.into())).collect())
    }
}

/// A region on the map: its outlines there, and the point of the data it stands for.
struct Patch {
    rings: Vec<Vec<geo::Place>>,
    point: Option<usize>,
    region: usize,
}

/// The longitude to have in a map's middle: opposite the widest stretch without any region, when
/// that is a good part of the earth (the United States reach over the line where the days change).
fn middle(spans: &[(f64, f64)]) -> f64 {
    let mut spans: Vec<(f64, f64)> = spans.iter().map(|s| (s.0.clamp(-180.0, 180.0), s.1.clamp(-180.0, 180.0))).collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let Some(first) = spans.first().copied() else { return 0.0 };
    let (mut end, mut widest) = (first.1, (0.0, 0.0));
    for s in spans.iter().skip(1).copied().chain([(first.0 + 360.0, first.1 + 360.0)]) {
        if s.0 - end > widest.0 {
            widest = (s.0 - end, f64::midpoint(s.0, end));
        }
        end = end.max(s.1);
    }
    if widest.0 < 60.0 {
        return 0.0;
    }
    (widest.1 + 360.0).rem_euclid(360.0) - 180.0
}

/// A map: every region the file has the outline of, those with a value in its colour. A file without
/// outlines gets those TagCraft has of its own, and only one of places without any is a list.
fn map(out: &mut Vec<GraphicItem>, page: &Page, ser: Ser, area: Rect) {
    let geography = ser.layout_pr().and_then(|l| l.child("cx:geography"));
    let scale = Scale::of(page, &ser);
    let (colours, entries) = ser.map_colours(page, scale.as_ref());
    let mut area = area;
    let saved = geography.and_then(geo::Atlas::of);
    let (atlas, ours) = if let Some(atlas) = saved {
        credit(out, page, geography, &atlas, &mut area);
        (atlas, None)
    } else {
        let names: Vec<Vec<&str>> = (0..colours.len()).map(|i| ser.names(i)).collect();
        let asked = |a: &str| geography.and_then(|g| g.attr(a));
        let Some((regions_of, places)) = world::regions(&names, asked("viewedRegionType"), asked("cultureRegion")) else {
            return regions(out, page, &ser, scale.as_ref(), area);
        };
        let atlas = geo::Atlas::with(regions_of, vec!["Made with Natural Earth".to_string()]);
        credit(out, page, None, &atlas, &mut area);
        unplaced(out, page, &ser, &places, &mut area);
        (atlas, Some(places))
    };
    let area = match &scale {
        Some(s) => s.legend(out, page, &ser, area),
        None => page.key(out, &entries, area),
    };
    let mut point_of: Vec<Option<usize>> = vec![None; atlas.regions.len()];
    for i in (0..colours.len()).rev() {
        let region = match &ours {
            Some(places) => places[i],
            None => atlas.region_of(ser.data.ids.get(i).map_or("", String::as_str), &ser.names(i)),
        };
        if let Some(r) = region {
            point_of[r] = Some(i);
        }
    }
    let view = geography.and_then(|g| g.attr("viewedRegionType"));
    let only = view == Some("dataOnly") && point_of.iter().any(Option::is_some);
    // The land at the south pole would take half the map: it is there when it has a value.
    let pole = |k: usize| atlas.regions[k].rings.iter().flatten().all(|p| p.1 < -59.0) && atlas.regions.len() > 1;
    let shown = |k: &usize| point_of[*k].is_some() || !(only || pole(*k));
    // The regions stand from the largest kind to the smallest, so a continent or a country that the
    // file has as well lies under its parts; those with a value lie over the others.
    let mut patches: Vec<Patch> =
        (0..atlas.regions.len()).filter(shown).map(|k| Patch { rings: atlas.regions[k].rings.clone(), point: point_of[k], region: k }).collect();
    patches.sort_by_key(|p| p.point.is_some());
    let reach = |r: &[geo::Place], f: fn(&geo::Place) -> f64| r.iter().map(f).fold((f64::INFINITY, f64::NEG_INFINITY), |b, v| (b.0.min(v), b.1.max(v)));
    let spans: Vec<(f64, f64)> = patches.iter().flat_map(|p| &p.rings).map(|r| reach(r, |p| p.0)).collect();
    let centre = middle(&spans);
    for ring in patches.iter_mut().flat_map(|p| &mut p.rings) {
        let (w, e) = reach(ring, |p| p.0);
        let turn = ((f64::midpoint(w, e) - centre) / 360.0).round() * 360.0 + centre;
        ring.iter_mut().for_each(|p| p.0 -= turn);
    }
    // The cone stands on the middle of what is shown.
    let (west, east) = patches.iter().flat_map(|p| &p.rings).map(|r| reach(r, |p| p.0)).fold((f64::INFINITY, f64::NEG_INFINITY), |b, v| (b.0.min(v.0), b.1.max(v.1)));
    let (south, north) = patches.iter().flat_map(|p| &p.rings).map(|r| reach(r, |p| p.1)).fold((f64::INFINITY, f64::NEG_INFINITY), |b, v| (b.0.min(v.0), b.1.max(v.1)));
    // The United States have a cone of their own, which leaves them upright beside Alaska.
    let states = south > 15.0 && north < 75.0 && west + centre > -195.0 && east + centre < -60.0;
    let cone = || if states { geo::Flat::albers(STATES.0, STATES.1) } else { geo::Flat::albers(south, north) };
    let flat = match geography.and_then(|g| g.attr("projectionType")) {
        Some("miller") => geo::Flat::Miller,
        Some("robinson") => geo::Flat::Robinson,
        Some("albers") => cone(),
        Some("mercator") => geo::Flat::Mercator,
        // Left to Office: states and counties of the United States on a cone, all else on Mercator's.
        _ if patches.iter().filter(|p| p.point.is_some()).all(|p| atlas.regions[p.region].rank > 1) && states => cone(),
        _ => geo::Flat::Mercator,
    };
    let aside = match flat {
        geo::Flat::Albers { .. } if states => STATES.2 - centre,
        geo::Flat::Albers { .. } => f64::midpoint(west, east),
        _ => 0.0,
    };
    for p in patches.iter_mut().flat_map(|p| &mut p.rings).flatten() {
        *p = flat.at((p.0 - aside, p.1));
    }
    let all = || patches.iter().flat_map(|p| &p.rings);
    let wide = all().map(|r| reach(r, |p| p.0)).fold((f64::INFINITY, f64::NEG_INFINITY), |b, v| (b.0.min(v.0), b.1.max(v.1)));
    let high = all().map(|r| reach(r, |p| p.1)).fold((f64::INFINITY, f64::NEG_INFINITY), |b, v| (b.0.min(v.0), b.1.max(v.1)));
    let (across, down) = ((wide.1 - wide.0).max(1e-9), (high.1 - high.0).max(1e-9));
    let k = (f64::from(area.w) / across).min(f64::from(area.h) / down);
    let (left, top) = (f64::from(area.x) + (f64::from(area.w) - across * k) / 2.0, f64::from(area.y) + (f64::from(area.h) - down * k) / 2.0);
    for p in patches.iter_mut().flat_map(|p| &mut p.rings).flatten() {
        *p = ((p.0 - wide.0) * k + left, (p.1 - high.0) * k + top);
    }
    let line = Ink::new(Rgb::WHITE, 0.5);
    for p in &patches {
        let segs = patch_segs(&p.rings);
        let color = p.point.and_then(|i| colours[i]).unwrap_or(NO_VALUE);
        fill_with(out, segs.clone(), color, p.point.and_then(|i| ser.s.points.get(i)).and_then(|f| f.paint.as_ref()), patches.len());
        p.point.and_then(|i| edge(&ser.s, i)).or(ser.s.edge.as_ref()).unwrap_or(&line).draw(out, segs);
    }
    name_patches(out, page, ser, &atlas, &patches, &colours);
}

/// The outlines of a region, each hole turned the other way than what it is in. Points nearer to
/// each other than can be seen are left out.
fn patch_segs(rings: &[Vec<geo::Place>]) -> Vec<super::PathSeg> {
    let mut segs = Vec::new();
    for (k, ring) in rings.iter().enumerate() {
        let Some(at) = ring.first().copied() else { continue };
        let hole = rings.len() <= 2000 && rings.iter().enumerate().filter(|(j, r)| *j != k && geo::inside(r, at)).count() % 2 == 1;
        let mut pts: Vec<(f32, f32)> = Vec::with_capacity(ring.len());
        for p in ring {
            let p = (p.0 as f32, p.1 as f32);
            if pts.last().is_none_or(|l| (l.0 - p.0).abs() + (l.1 - p.1).abs() >= 0.08) {
                pts.push(p);
            }
        }
        if pts.len() < 3 {
            continue;
        }
        if (geo::area(ring) < 0.0) != hole {
            pts.reverse();
        }
        segs.extend(super::ink::ring_segs(&pts));
    }
    segs
}

/// The words on a map's regions: their names, and the labels of its data.
fn name_patches(out: &mut Vec<GraphicItem>, page: &Page, mut ser: Ser, atlas: &geo::Atlas, patches: &[Patch], colours: &[Option<Rgb>]) {
    let layout = ser.layout_pr().and_then(|l| l.child("cx:regionLabelLayout")).and_then(|l| l.attr("val")).unwrap_or("none");
    let mut s = std::mem::take(&mut ser.s);
    // A region without a value may still have its name.
    s.raw = (0..s.raw.len().max(ser.names_len())).map(|i| s.raw.get(i).copied().flatten().or(Some(0.0).filter(|_| ser.data.values.is_empty()))).collect();
    s.values.clone_from(&s.raw);
    let none = || Axis { deleted: true, ..Axis::default() };
    let c = page.chart(Kind::Bar, ser.data.cats(), vec![s], (none(), none()), 0.0);
    let mut labels = Vec::new();
    for p in patches {
        let Some(main) = p.rings.iter().max_by(|a, b| geo::area(a).abs().total_cmp(&geo::area(b).abs())) else { continue };
        let Some((x, y, room)) = heart(main, &p.rings, page.face.line()) else { continue };
        let region = &atlas.regions[p.region];
        let name = p.point.and_then(|i| ser.names(i).first().map(ToString::to_string)).filter(|n| !n.is_empty()).unwrap_or_else(|| label(&region.name));
        let fits = |w: f32, h: f32| w <= room && geo::inside(main, (f64::from(x), f64::from(y - h / 2.0))) && geo::inside(main, (f64::from(x), f64::from(y + h / 2.0)));
        let tag = p.point.and_then(|i| c.tag(0, i, None));
        let named = match layout {
            "showAll" => p.point.is_some(),
            "bestFitOnly" => p.point.is_some() && fits(page.face.w(&name), page.face.line()),
            _ => false,
        };
        let mut words = if named { name.clone() } else { String::new() };
        let look = tag.as_ref().map(|t| t.look.clone()).unwrap_or_default();
        if let Some(t) = tag {
            words = if named && !t.text.contains(&name) { format!("{words}\n{}", t.text) } else { t.text };
        }
        if !words.is_empty() {
            // White where that is easier to read on the region; black where neither it nor the
            // chart's own colour is easy to read.
            let under = p.point.and_then(|i| colours[i]).unwrap_or(NO_VALUE);
            let (own, white) = (contrast(page.face.color, under), contrast(Rgb::WHITE, under));
            let dark = white > own;
            let mut l = plain(x, y, words, dark);
            (l.look, l.pos) = (look, LabelPos::Center);
            if own.max(white) < 4.5 && l.look.text.color.is_none() && contrast(Rgb::BLACK, under) > own.max(white) {
                (l.look.text.color, l.look.text.alpha) = (Some(Rgb::BLACK), 1.0);
            }
            // Words wider than their region go on lines; any that still reach past it stand on
            // its colour, so that they can be read there too.
            let face = l.look.text.on(&page.face);
            if l.text.lines().any(|t| face.w(t) > room) {
                l.text = l.text.lines().flat_map(|t| wrap_all(t, room, &face)).collect::<Vec<_>>().join("\n");
                if l.text.lines().any(|t| face.w(t) > room) && l.look.fill.is_none() && l.look.paint.is_none() {
                    l.look.fill = Some(under);
                }
            }
            labels.push(l);
        }
    }
    draw_data_labels(out, &labels, &page.face, false, page.size);
}

/// How well `a` shows on `b`, from 1 to 21 (WCAG's contrast ratio).
fn contrast(a: Rgb, b: Rgb) -> f32 {
    let light = |Rgb(r, g, b): Rgb| {
        let part = |v: u8| {
            let v = f32::from(v) / 255.0;
            if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * part(r) + 0.7152 * part(g) + 0.0722 * part(b)
    };
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The stretches of the line at `y` that are inside `rings`, holes left out.
fn stretches(rings: &[Vec<geo::Place>], y: f64) -> Vec<(f64, f64)> {
    let mut cross: Vec<f64> = Vec::new();
    for ring in rings {
        let Some(mut a) = ring.last().copied() else { continue };
        for &b in ring {
            if (a.1 > y) != (b.1 > y) {
                cross.push(a.0 + (b.0 - a.0) * (y - a.1) / (b.1 - a.1));
            }
            a = b;
        }
    }
    cross.sort_by(f64::total_cmp);
    cross.chunks_exact(2).map(|w| (w[0], w[1])).collect()
}

/// A good place for a line of words `tall` points high in the region of `rings`, near the middle
/// of its largest part `main`, with how wide it is there: the widest stretch that is inside from
/// the top of the words to their foot, or at their middle when the region is too small for that.
fn heart(main: &[geo::Place], rings: &[Vec<geo::Place>], tall: f32) -> Option<(f32, f32, f32)> {
    let (top, foot) = main.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |b, p| (b.0.min(p.1), b.1.max(p.1)));
    let (left, right) = main.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |b, p| (b.0.min(p.0), b.1.max(p.0)));
    for half in [f64::from(tall) / 2.0, 0.0] {
        let mut best: Option<(f64, f64, f64, f64)> = None;
        for step in 1..16 {
            let t = f64::from(step) / 16.0;
            let y = top + (foot - top) * t;
            let mut free = vec![(left, right)];
            for at in [y - half, y, y + half] {
                let here = stretches(rings, at);
                free = free.iter().flat_map(|f| here.iter().map(|h| (f.0.max(h.0), f.1.min(h.1)))).filter(|f| f.1 > f.0).collect();
            }
            for (a, b) in free {
                let worth = (b - a) * (1.0 - (t - 0.5).abs());
                if best.is_none_or(|b| worth > b.3) {
                    best = Some((f64::midpoint(a, b), y, b - a, worth));
                }
            }
        }
        if let Some((x, y, wide, _)) = best {
            return Some((x as f32, y as f32, wide as f32));
        }
    }
    None
}

/// The line under a map that says whose it is, as Office has it.
fn credit(out: &mut Vec<GraphicItem>, page: &Page, geography: Option<&El>, atlas: &geo::Atlas, area: &mut Rect) {
    let by = geography.and_then(|g| g.attr("attribution")).map(str::trim).filter(|s| !s.is_empty());
    let whose: Vec<&str> = atlas.copyrights.iter().map(String::as_str).collect();
    let whose = whose.join(", ");
    let face = Face { size: CREDIT, ..page.face.clone() };
    let lh = face.line();
    for line in [Some(whose.as_str()).filter(|s| !s.is_empty()), by].into_iter().flatten() {
        if area.h < lh * 4.0 {
            return;
        }
        let r = Rect { x: area.x, y: area.bottom() - lh, w: area.w, h: lh };
        face.put(out, r, &clip_text(&label(line), area.w, &face), TextAlign::Right, 0.0);
        area.h -= lh;
    }
}

/// Under a map the places that have no outline on it, with their values.
fn unplaced(out: &mut Vec<GraphicItem>, page: &Page, ser: &Ser, places: &[Option<usize>], area: &mut Rect) {
    let say = |i: usize| {
        let name = ser.names(i).first().map(|n| label(n)).filter(|n| !n.trim().is_empty())?;
        let value = ser.data.values.get(i).copied().flatten().map(|v| ser.say(v)).or(ser.data.groups.get(i).cloned()).unwrap_or_default();
        Some(format!("{name} {value}").trim().to_string())
    };
    let missing: Vec<String> = places.iter().enumerate().filter(|p| p.1.is_none()).filter_map(|p| say(p.0)).collect();
    let face = Face { size: CREDIT, ..page.face.clone() };
    let lh = face.line();
    if missing.is_empty() || area.h < lh * 4.0 {
        return;
    }
    let text = |n: usize| {
        let more = missing.len() - n;
        format!("Not on the map: {}{}", missing[..n].join("; "), if more > 0 { format!("; {more} more") } else { String::new() })
    };
    let n = (1..=missing.len().min(100)).rev().find(|n| face.w(&text(*n)) <= area.w).unwrap_or(1);
    face.put(out, Rect { x: area.x, y: area.bottom() - lh, w: area.w, h: lh }, &clip_text(&text(n), area.w, &face), TextAlign::Left, 0.0);
    area.h -= lh;
}

/// A map of places that neither the file nor TagCraft has outlines of (Office asks its map service
/// for them each time it opens one): its regions with their values, each beside its colour. A line under the list says
/// that it is one.
fn regions(out: &mut Vec<GraphicItem>, page: &Page, ser: &Ser, scale: Option<&Scale>, area: Rect) {
    let names = ser.data.cats();
    let values = &ser.data.values;
    let n = names.len().max(values.len());
    let (colours, _) = ser.map_colours(page, scale);
    let face = &page.face;
    let lh = face.line();
    let note = "Map shown as a list of its regions";
    let list = Rect { h: (area.h - lh - GAP).max(1.0), ..area };
    let rows = ((list.h / (lh * 1.15)).floor().max(1.0) as usize).min(n.max(1));
    let cols = n.div_ceil(rows).clamp(1, 6);
    let step = list.h / rows as f32;
    let step = step.min(lh * LINE * 1.2);
    let wide = list.w / cols as f32;
    for i in 0..n.min(rows * cols) {
        let r = Rect { x: list.x + (i / rows) as f32 * wide, y: list.y + (i % rows) as f32 * step, w: wide - GAP * 2.0, h: lh };
        let v = values.get(i).copied().flatten();
        let color = colours.get(i).copied().flatten().unwrap_or(NO_VALUE);
        let k = lh * 0.8;
        fill(out, rect_segs(r.x, r.y + (lh - k) / 2.0, r.x + k, r.y + (lh + k) / 2.0), color);
        let say = v.map(|v| ser.say(v)).or(ser.data.groups.get(i).cloned()).unwrap_or_default();
        let vw = if say.is_empty() { 0.0 } else { face.w(&say) + 4.0 };
        let x = r.x + k + GAP;
        let name = clip_text(names.get(i).map_or("", String::as_str), (r.right() - x - vw).max(1.0), face);
        face.put(out, Rect { x, w: (r.right() - x - vw).max(1.0), ..r }, &name, TextAlign::Left, 0.0);
        if vw > 0.0 {
            face.put(out, Rect { x: r.right() - vw, w: vw, ..r }, &say, TextAlign::Right, 0.0);
        }
    }
    let left_out = n.saturating_sub(rows * cols);
    let note = if left_out > 0 { format!("{note}; {left_out} more regions") } else { note.to_string() };
    face.put(out, Rect { x: area.x, y: area.bottom() - lh, w: area.w, h: lh }, &clip_text(&note, area.w, face), TextAlign::Left, 0.0);
}

/// The colour an element holds, on its own or in a fill.
fn fill_colour_of(e: &El, theme: &[Rgb]) -> Option<Rgb> {
    fill_colour(e, theme).or_else(|| crate::read::drawing_color::color(e, theme))
}
