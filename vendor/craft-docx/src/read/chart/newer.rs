//! TagCraft: the chart types of Office 2016 (`cx:chartSpace`, [MS-ODRAWXML] §2.24.3): waterfall,
//! funnel, treemap, sunburst, box and whisker, histogram, Pareto and map. Those with axes are drawn
//! on the ones every chart has (`stage`).

use craft_drawingml::chart::{Chart as Sums, Series as SumSeries, TreeNode, box_stats_by};

use super::canvas::{Entry, Ground, Key, LegendLook, Rect, clip_text, fill, legend, rect_segs, seg, widest};
use super::ink::{Face, Ink, Paint, TextFmt, fill_with, mix};
use super::labels::draw_data_labels;
use super::model::{Axis, Blanks, Cross, DataLabel, Form, Grouping, Joins, Kind, LabelLook, LabelOpts, LabelPos, PointFmt, Pos, Series};
use super::parse::{category_text, truthy};
use super::plot::label;
use super::polar::{polar, slice};
use super::solid::plain;
use super::stage::{Frame, cartesian_with};
use super::style::Look;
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
        let left = heading(&mut out, &t, area, &own.on(&Face { size: TITLE_SIZE, bold: true, ..face.clone() }), None, Ground::of(el.and_then(|e| e.child("cx:spPr")), theme).as_ref());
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
        (pos, LegendLook { over: yes(Some(l), "overlay").unwrap_or(false), fill: sp.and_then(|p| fill_colour(p, theme)), paint: Paint::of(sp, theme), line: Ink::given(sp, theme), ..look })
    });
    let page = Page { theme, face, size: (w, h), plot: Some(plot), legend: key };
    match kind {
        "waterfall" => waterfall(&mut out, &page, all.swap_remove(0), area),
        "funnel" => funnel(&mut out, &page, all.swap_remove(0), area),
        "treemap" => treemap(&mut out, &page, &all[0], area),
        "sunburst" => sunburst(&mut out, &page, &all[0], area),
        "boxWhisker" => boxes(&mut out, &page, all, area),
        "clusteredColumn" => histogram(&mut out, &page, all, area),
        _ => map(&mut out, &page, &all[0], area),
    }
    Some(out)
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
            if let Some(t) = c.tag(0, i, None) {
                let (pos, inside) = match t.pos {
                    Some(LabelPos::Center | LabelPos::InEnd | LabelPos::InBase) => (LabelPos::Above, true),
                    _ if to >= from => (LabelPos::Above, false),
                    _ => (LabelPos::Below, false),
                };
                let y = if inside { (y0 + y1) / 2.0 } else { y1 };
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

/// A map's regions with their values, each beside the colour it has on the map. The outlines of
/// the regions are not in the file as anything that can be read, and are not made up: a line under
/// the list says that it is one.
fn map(out: &mut Vec<GraphicItem>, page: &Page, ser: &Ser, area: Rect) {
    let names = ser.data.cats();
    let n = names.len().max(ser.data.values.len());
    let values = &ser.data.values;
    let (lo, hi) = values.iter().flatten().fold((f64::INFINITY, f64::NEG_INFINITY), |b, v| (b.0.min(*v), b.1.max(*v)));
    let scale = ser.el.child("cx:valueColors");
    let end = |name: &str| scale.and_then(|s| s.child(name)).and_then(|c| fill_colour_of(c, page.theme));
    let full = ser.s.fill.unwrap_or(page.accent(0));
    let (low, mid, high) = (end("cx:minColor").unwrap_or(mix(Rgb::WHITE, full, 0.2)), end("cx:midColor"), end("cx:maxColor").unwrap_or(full));
    let shade = |v: f64| {
        let t = if hi > lo { ((v - lo) / (hi - lo)) as f32 } else { 1.0 };
        match mid {
            Some(m) if t < 0.5 => mix(low, m, t * 2.0),
            Some(m) => mix(m, high, t * 2.0 - 1.0),
            None => mix(low, high, t),
        }
    };
    let face = &page.face;
    let lh = face.line();
    let note = "Map shown as a list of its regions";
    let list = Rect { h: (area.h - lh - GAP).max(1.0), ..area };
    let rows = ((list.h / (lh * 1.15)).floor().max(1.0) as usize).min(n.max(1));
    let cols = n.div_ceil(rows).clamp(1, 6);
    let step = list.h / rows as f32;
    let step = step.min(lh * LINE * 1.2);
    let wide = list.w / cols as f32;
    let fmt = ser.data.fmt.clone().filter(|f| !f.eq_ignore_ascii_case("General"));
    for i in 0..n.min(rows * cols) {
        let r = Rect { x: list.x + (i / rows) as f32 * wide, y: list.y + (i % rows) as f32 * step, w: wide - GAP * 2.0, h: lh };
        let v = values.get(i).copied().flatten();
        let color = ser.s.points.get(i).and_then(|p| p.fill).or(v.map(shade)).unwrap_or(page.accent(i));
        let k = lh * 0.8;
        fill(out, rect_segs(r.x, r.y + (lh - k) / 2.0, r.x + k, r.y + (lh + k) / 2.0), color);
        let say = v.map(|v| fmt.as_ref().map_or_else(|| super::labels::general_value(v), |f| category_text(v, f, 1.0, false))).unwrap_or_default();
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
