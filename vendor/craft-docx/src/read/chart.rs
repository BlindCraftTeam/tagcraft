//! Charts (ECMA-376 Part 1 §21.2): the cached data of a `c:chartSpace` drawn as items in points.
//!
//! Bar and column (clustered, stacked or 100% stacked), line, area, pie, doughnut, scatter and
//! bubble charts are drawn with their data labels. Radar charts (standard, with markers or
//! filled) draw as spokes, concentric grid polygons and one polygon per series. A chart of only types the
//! standard doesn't have draws a placeholder: its frame, its title and the type it is. A chart read without its document's
//! font (see `film`) has text widths estimated ([`CHAR_W`] em a character).
//!
//! TagCraft: upstream drew the first chart type of the plot area, flat, on one pair of axes. All of
//! them are drawn now (`stage`), charts with depth and surfaces (`solid`), stock charts (`plot`),
//! pie of pie (`ofpie`) and the charts of Office 2016 (`newer`), with what a chart says besides:
//! trendlines and error bars (`extras`), labels (`labels`), gradients and dashes (`ink`), the 48
//! styles (`style`), see-through colours, pictures, shadows and slanted letters (`film`), and the
//! shapes laid over it (`overlay`).

use std::f64::consts::{FRAC_PI_2, TAU};

use craft_wordmodel::graphic::{GraphicItem, PathSeg, TextAlign};
use craft_wordmodel::para::ShapeKind;
use craft_wordmodel::props::Rgb;

use super::drawing_color::{fill_colour, slot};
use crate::units::{int, measure};
use crate::xml::El;

mod canvas;
mod emf;
mod extras;
mod film;
mod format;
mod geo;
mod ink;
mod labels;
mod model;
mod more;
mod newer;
mod ofpie;
mod overlay;
mod parse;
mod plot;
mod polar;
mod solid;
mod space;
mod stage;
mod style;
mod surface;
mod world;

pub(crate) use film::{Pictures, Stock, name as film_name, shoot, width as words_width};
pub(crate) use overlay::{frames_over, moved};
pub(super) use canvas::text_w;
use canvas::{Entry, Ground, Key, Rect, clip_text, legend, rect_segs, text, wrap_all};
#[cfg(test)]
use format::{civil, excel_stamp, format_value};
pub(crate) use model::Axis;
use ink::{Face, Ink, Paint};
use style::Look;
use model::{Blanks, BubbleOpts, DataTable, Form, Grouping, Joins, Kind, Pos, Series};
pub(crate) use parse::chart_axes;
#[cfg(test)]
use parse::{axis, category_text, labels, numbers};
use parse::{read_series, text_size, title_of};
#[cfg(test)]
use plot::{BUBBLE_COVER, Scale, narrow, nice_scale};
use plot::backdrop;
use polar::{pie, radar};
use stage::{Placed, cartesian};

/// Most series read from one chart.
const MAX_SERIES: usize = 256;
/// Most points read from one series.
const MAX_POINTS: usize = 10_000;
/// Most points read from one chart, all series together.
const MAX_CELLS: usize = 100_000;
/// Longest series name or category label kept.
const MAX_LABEL: usize = 200;
/// Most categories (spokes) of a radar chart.
const MAX_SPOKES: usize = 100;
/// Most series of a radar chart.
const MAX_RADAR_SERIES: usize = 50;
/// Most axis ticks drawn.
const MAX_TICKS: usize = 20;
/// Default text size, points: of Office 2016's own kinds of charts, and of all others.
const FONT: f32 = 9.0;
const CLASSIC_FONT: f32 = 10.0;
/// Average character width estimate, em (charts and diagrams measure text before shaping).
pub(super) const CHAR_W: f32 = 0.55;
/// Widest share of the chart a legend entry's text takes.
const LEGEND_SHARE: f32 = 1.0 / 3.0;
/// Most rows of a legend above or below the plot.
const MAX_LEGEND_ROWS: usize = 3;
const TITLE_SIZE: f32 = 14.0;
const CLASSIC_TITLE: f32 = 18.0;
/// Space between the frame and the content, points.
const PAD: f32 = 6.0;
/// Line height as a multiple of the font size.
const LINE: f32 = 1.22;
/// TagCraft: the room Word leaves at the edges of a chart (left, top, right, bottom), points, measured in
/// PDFs made by Word.
const EDGES: [f32; 4] = [6.5, 5.0, 11.0, 6.0];
/// Gap between a label and its axis, points.
const GAP: f32 = 4.0;
/// Default width of a line series, points (Word's 2.25 pt).
const LINE_W: f32 = 2.25;
const TEXT: Rgb = Rgb(0x59, 0x59, 0x59);
const GRID: Rgb = Rgb(0xD9, 0xD9, 0xD9);
const AXIS: Rgb = Rgb(0xBF, 0xBF, 0xBF);

/// Items for a chart part, sized `w` x `h` points: a placeholder when only unsupported chart
/// types are in it, empty when there's nothing to draw.
pub(crate) fn chart_items(space: &El, theme: &[Rgb], w: f32, h: f32) -> Vec<GraphicItem> {
    let mut out = Vec::new();
    if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
        return out;
    }
    let mut charts = Chart::all(space, theme);
    let (Some(chart), false) = (space.child("c:chart"), charts.is_empty()) else {
        placeholder(&mut out, space, theme, w, h);
        return out;
    };
    for c in &mut charts {
        c.page = (w, h);
    }
    backdrop(&mut out, space, theme, &charts[0].look, w, h);
    let on_page = |x: f32, y: f32, pw: f32, ph: f32| Rect { x: x * w, y: y * h, w: pw * w, h: ph * h };
    let placed = chart.child("c:plotArea").and_then(more::place).and_then(|p| {
        let r = on_page(p.x?, p.y?, p.w?, p.h?);
        Some(if p.inner { Placed::Plot(r) } else { Placed::Around(r) })
    });
    let whole = matches!(placed, Some(Placed::Plot(_)));
    let round = |area: Rect| match &placed {
        Some(Placed::Plot(r) | Placed::Around(r)) if r.w >= 1.0 && r.h >= 1.0 => *r,
        _ => area,
    };
    // A surface's bands are as high as the steps of its axis, which depend on the room it has; the legend
    // lists them.
    if let [c] = &mut charts[..]
        && matches!(&c.form, Form::Surface(_, s) if !s.flat)
        && let Some(s) = film::trial(|| solid::longer_steps(c, round(around(space, theme, chart, std::slice::from_ref(c), (w, h)).0)))
    {
        (c.val.min, c.val.max, c.val.major) = (Some(s.lo), Some(s.hi), Some(s.step));
    }
    let (area, mut over) = around(space, theme, chart, &charts, (w, h));
    let (first, round) = (&charts[0], round(area));
    if !matches!(first.form, Form::Flat) || !charts.iter().any(|c| matches!(c.kind, Kind::Bar | Kind::Line | Kind::Area | Kind::Scatter | Kind::Bubble)) {
        plot_ground(&mut out, first, round);
    }
    // Charts with depth share one room, and the flat ones with categories beside them stand in it.
    let (room, flat): (Vec<Chart>, Vec<Chart>) = if charts.iter().any(|c| c.view().is_some() && c.kind != Kind::Pie) {
        charts.into_iter().partition(|c| matches!(c.kind, Kind::Bar | Kind::Line | Kind::Area))
    } else {
        (Vec::new(), charts)
    };
    if let [c] = &room[..]
        && let Form::Surface(_, s) = &c.form
        && s.flat
    {
        surface::contour(&mut out, c, s, round);
    } else if !room.is_empty() {
        solid::charts(&mut out, &room, round);
    }
    cartesian(&mut out, &flat, area, placed);
    for c in &flat {
        match (&c.form, c.kind) {
            (Form::Solid(v), Kind::Pie) => solid::pie(&mut out, c, v, round, whole),
            (Form::OfPie(o), _) => ofpie::draw(&mut out, c, o, round),
            (_, Kind::Pie | Kind::Doughnut) => pie(&mut out, c, round, whole),
            (_, Kind::Radar) => radar(&mut out, c, round),
            _ => {}
        }
    }
    out.append(&mut over);
    overlay::draw(&mut out, theme, w, h);
    out
}

/// The title and the legend of a chart `w` x `h` points large, and the area they leave for the plot.
fn around(space: &El, theme: &[Rgb], chart: &El, charts: &[Chart], (w, h): (f32, f32)) -> (Rect, Vec<GraphicItem>) {
    let first = &charts[0];
    // The title and the legend are centred on the whole chart, and go over the plot.
    let [left, top, right, bottom] = EDGES;
    let mut area = Rect { x: right, y: top, w: (w - 2.0 * right).max(1.0), h: (h - top - bottom).max(1.0) };
    let mut over = Vec::new();
    let on_page = |x: f32, y: f32, pw: f32, ph: f32| Rect { x: x * w, y: y * h, w: pw * w, h: ph * h };
    if let Some(t) = &first.title {
        let el = chart.child("c:title");
        // A fifth larger than the chart's letters where the file gives those a size.
        let size = if parse::own_text_size(space).is_some() { first.face.size * 1.2 } else { CLASSIC_TITLE };
        let base = Face { size, bold: true, ..first.face.clone() };
        let face = el.map(|e| more::title_letters(e, theme)).unwrap_or_default().on(&base);
        let at = el.and_then(more::place).and_then(|p| Some((p.x? * w, p.y? * h)));
        let ground = Ground::of(el.and_then(|e| e.child("c:spPr")), theme);
        let left = heading(&mut over, t, area, &face, at, ground.as_ref());
        if !el.is_some_and(|e| e.child("c:overlay").is_some_and(more::on)) {
            area = left;
        }
    }
    if let Some(pos) = first.legend {
        let look = more::legend_look(chart, theme, &first.face);
        let mut entries = legend_entries(charts, pos, look.place.as_ref().is_some_and(|p| p.w.is_some()));
        for (i, face) in &look.own {
            if let Some(e) = entries.get_mut(*i) {
                e.1.text = Some(face.clone());
            }
        }
        if !look.gone.is_empty() {
            let mut i = 0;
            entries.retain(|_| {
                i += 1;
                !look.gone.contains(&(i - 1))
            });
        }
        let at = look.place.and_then(|p| Some(on_page(p.x?, p.y?, p.w.unwrap_or(0.0), p.h.unwrap_or(0.0))));
        let left = legend(&mut over, &entries, pos, area, &look, at);
        if !look.over {
            area = left;
        }
    }
    if area.x == right {
        // Nothing stands left of the plot.
        area = Rect { x: left, w: area.w + right - left, ..area };
    }
    (area, over)
}

impl Chart {
    /// How a chart with depth is seen.
    fn view(&self) -> Option<&model::View> {
        match &self.form {
            Form::Solid(v) | Form::Surface(v, _) => Some(v),
            Form::Flat | Form::OfPie(_) => None,
        }
    }
}

/// The fill and outline of a plot area that has no axes to stand on.
fn plot_ground(out: &mut Vec<GraphicItem>, c: &Chart, r: Rect) {
    let segs = rect_segs(r.x, r.y, r.right(), r.bottom());
    if c.plot_fill.is_some() || c.plot_paint.is_some() {
        ink::fill_with(out, segs.clone(), c.plot_fill.unwrap_or(Rgb::WHITE), c.plot_paint.as_ref(), 1);
    }
    if let Some(color) = c.plot_border.filter(|_| !matches!(c.form, Form::Flat) || matches!(c.kind, Kind::Pie | Kind::Doughnut)) {
        Ink::new(color, 0.75).draw(out, segs);
    }
}

/// What the legend lists, in Word's order: bar series in the order they are drawn, reversed for
/// clustered horizontal bars (unless their axis runs down) and for stacked columns with a vertical
/// legend (a legend of categories keeps their order, and so does one `sized` by hand); then the
/// trendlines.
fn legend_entries(charts: &[Chart], pos: Pos, sized: bool) -> Vec<Entry> {
    let vertical = matches!(pos, Pos::Left | Pos::Right) && !sized;
    let mut out: Vec<Entry> = Vec::new();
    for c in charts {
        if let Form::Surface(_, s) = &c.form {
            let mut bands = surface::legend_bands(c, s);
            if vertical {
                bands.reverse();
            }
            out.extend(bands);
            continue;
        }
        let reverse = c.kind == Kind::Bar && !c.point_legend && if c.horizontal { !c.stacked() && !c.cat.reversed } else { c.stacked() && vertical };
        let mut entries = c.legend_entries();
        if reverse {
            entries.reverse();
        }
        out.extend(entries);
    }
    for c in charts.iter().filter(|c| !c.stacked() && matches!(c.form, Form::Flat)) {
        for (j, (s, name)) in c.series.iter().zip(more::series_names(&c.series)).enumerate() {
            out.extend(s.trends.iter().filter_map(|t| Some((extras::trend_name(t, &name), Key::from(extras::trend_ink(c, j, t)?)))));
        }
    }
    out
}

/// The title at the top of `area`, or with its corner `at` where the file puts it; returns the
/// room left under it. `ground` is behind its lines.
fn heading(out: &mut Vec<GraphicItem>, t: &str, area: Rect, face: &Face, at: Option<(f32, f32)>, ground: Option<&Ground>) -> Rect {
    let lh = face.line();
    // Larger letters stand a little further from the edge (measured at 14 and 18 points).
    let area = { let lift = (face.size * 0.3 - 1.0).max(0.0); Rect { y: area.y + lift, h: (area.h - lift).max(1.0), ..area } };
    // TagCraft: Word breaks a title longer than four fifths of the chart.
    let long = area.w * 0.8;
    let lines = if face.w(t) > long { wrap_all(t, long, face) } else { vec![t.to_string()] };
    let wide = lines.iter().map(|l| face.w(l)).fold(0.0, f32::max) + 4.0;
    if let Some(g) = ground {
        let (mid, y) = at.map_or((area.x + area.w / 2.0, area.y), |(x, y)| (x + wide / 2.0, y));
        let half = wide / 2.0 - 2.0 + GAP;
        g.draw(out, Rect { x: mid - half, y, w: half * 2.0, h: lh * lines.len() as f32 });
    }
    for (k, l) in lines.iter().enumerate() {
        let r = match at {
            Some((x, y)) => Rect { x, y, w: wide, h: lh },
            None => Rect { x: area.x, y: area.y, w: area.w, h: lh },
        };
        face.put(out, Rect { y: r.y + k as f32 * lh, ..r }, l, TextAlign::Center, 0.0);
    }
    let used = lh * lines.len() as f32 + 5.0;
    Rect { y: area.y + used, h: (area.h - used).max(1.0), ..area }
}

/// The title at the top of `area`; returns the room left under it.
fn title_block(out: &mut Vec<GraphicItem>, t: &str, area: Rect) -> Rect {
    heading(out, t, area, &Face { bold: true, ..Face::new(TITLE_SIZE) }, None, None)
}

/// A chart whose plot area holds only chart types the reader doesn't know: its
/// frame with a light border, its title and a line saying which type it is, so it isn't blank
/// space. Nothing when the plot area has no chart type at all, or a supported one with nothing
/// to draw.
fn placeholder(out: &mut Vec<GraphicItem>, space: &El, theme: &[Rgb], w: f32, h: f32) {
    let Some(chart) = space.child("c:chart") else { return };
    let Some(plot) = chart.child("c:plotArea") else { return };
    if plot.els().any(|e| Kind::of(&e.name).is_some()) {
        return;
    }
    let Some(ty) = plot.els().find(|e| e.name.ends_with("Chart")) else { return };
    backdrop(out, space, theme, &Look::of(space, theme), w, h);
    out.push(GraphicItem::Shape {
        rect: [0.0, 0.0, w, h],
        kind: ShapeKind::Rectangle,
        fill: None,
        stroke: Some(AXIS),
        stroke_width: 0.75,
        alpha: 1.0,
    });
    let mut area = Rect { x: PAD, y: PAD, w: (w - 2.0 * PAD).max(1.0), h: (h - 2.0 * PAD).max(1.0) };
    if let Some(t) = title_of(chart, &read_series(ty, false, theme)) {
        area = title_block(out, &t, area);
    }
    let size = text_size(space);
    let lh = size * LINE;
    let msg = "Chart (not supported yet)";
    let line = Rect { x: area.x, y: area.y + ((area.h - lh) / 2.0).max(0.0), w: area.w, h: lh };
    text(out, line, &clip_text(msg, area.w, &Face::new(size)), size, TextAlign::Center, false);
}

/// TagCraft: an Office 2016 chart as a drawing; `None` when there is nothing in it to draw.
pub(crate) fn chartex_drawn(space: Option<&El>, theme: &[Rgb], w: f32, h: f32) -> Option<Vec<GraphicItem>> {
    if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
        return None;
    }
    newer::items(space?, theme, w, h)
}

/// Items for an Office 2016 chart (`cx:chartSpace`: waterfall, funnel, treemap…), sized `w` x `h`
/// points, in the colours of `theme`. One with no data to draw, or of a type that came later, gets
/// the same placeholder an unsupported classic chart gets (frame, title, the type it is), at the
/// size the chart takes in Word.
/// `space` is `None` when the part can't be read: the frame and "Chart" are still drawn.
pub(crate) fn chartex_items(space: Option<&El>, theme: &[Rgb], w: f32, h: f32) -> Vec<GraphicItem> {
    if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
        return Vec::new();
    }
    if let Some(items) = chartex_drawn(space, theme, w, h) {
        return items;
    }
    let mut out = Vec::new();
    out.push(GraphicItem::Shape {
        rect: [0.0, 0.0, w, h],
        kind: ShapeKind::Rectangle,
        fill: None,
        stroke: Some(AXIS),
        stroke_width: 0.75,
        alpha: 1.0,
    });
    let mut area = Rect { x: PAD, y: PAD, w: (w - 2.0 * PAD).max(1.0), h: (h - 2.0 * PAD).max(1.0) };
    let chart = space.and_then(|s| s.child("cx:chart"));
    if let Some(t) = chart.and_then(newer::title) {
        area = title_block(&mut out, &t, area);
    }
    let kind = chart.and_then(|c| c.find("cx:series")).and_then(|s| s.attr("layoutId")).unwrap_or("");
    let size = FONT;
    let lh = size * LINE;
    let msg = format!("{} (not supported yet)", chartex_name(kind));
    let line = Rect { x: area.x, y: area.y + ((area.h - lh) / 2.0).max(0.0), w: area.w, h: lh };
    text(&mut out, line, &clip_text(&msg, area.w, &Face::new(size)), size, TextAlign::Center, false);
    out
}

/// What a placeholder calls an Office 2016 chart type (`cx:series` `layoutId`).
fn chartex_name(layout: &str) -> &'static str {
    match layout {
        "waterfall" => "Waterfall chart",
        "funnel" => "Funnel chart",
        "treemap" => "Treemap chart",
        "sunburst" => "Sunburst chart",
        "boxWhisker" => "Box and whisker chart",
        "clusteredColumn" => "Histogram chart",
        "paretoLine" => "Pareto chart",
        "regionMap" => "Map chart",
        _ => "Chart",
    }
}

struct Chart {
    kind: Kind,
    horizontal: bool,
    grouping: Grouping,
    /// Gap between groups as a fraction of a bar's width.
    gap: f32,
    /// Overlap of clustered bars, -1..1 (1 = all on top of each other).
    overlap: f32,
    /// Doughnut hole, fraction of the outer radius.
    hole: f32,
    first_angle: f64,
    /// Radar: series polygons are filled (`c:radarStyle` = `filled`).
    radar_fill: bool,
    /// Radar: points carry markers (`c:radarStyle` = `marker`).
    radar_marks: bool,
    vary: bool,
    /// The legend lists the categories, not the series: pie and doughnut charts, a chart that
    /// varies colours by point, and one that could (one series, not area or filled radar) with a
    /// point coloured on its own, as Word does (#5978).
    point_legend: bool,
    /// Number of categories (scatter: points per series at most).
    n: usize,
    /// How many automatic series colours Word counts: the highest series `c:idx` (else place in
    /// the file) + 1.
    series_n: usize,
    cats: Vec<String>,
    series: Vec<Series>,
    accents: Vec<Rgb>,
    title: Option<String>,
    legend: Option<Pos>,
    /// Category axis (scatter: the x axis).
    cat: Axis,
    val: Axis,
    text_size: f32,
    val_fmt: String,
    /// Serial days count from 1904 (`c:date1904`), not 1900.
    date1904: bool,
    /// What stands between the parts of a label where the file doesn't say.
    list_sep: &'static str,
    /// Outline of the plot area, when the file draws one.
    plot_border: Option<Rgb>,
    /// Bubble sizing; `None` for other chart types.
    bubble: Option<BubbleOpts>,
    // TagCraft: the rest of a chart.
    form: Form,
    joins: Joins,
    /// It stands on the plot area's second pair of axes.
    second: bool,
    /// The id of its value axis.
    val_id: Option<String>,
    /// The axis along a 3-D chart's depth, with the names of the series.
    depth: Axis,
    /// The letters of its labels.
    face: Face,
    plot_fill: Option<Rgb>,
    plot_paint: Option<Paint>,
    blanks: Blanks,
    table: Option<DataTable>,
    /// Where its categories stand on a date axis, when not side by side.
    dated: Option<more::Dated>,
    /// The outer levels of its categories, the nearest first.
    levels: Vec<Vec<String>>,
    /// The size of the whole chart, points.
    page: (f32, f32),
    /// It came from a `c:stockChart`.
    stock: bool,
    /// The style its parts have where the file gives them no look.
    look: Look,
}

#[cfg(test)]
mod more_tests;
