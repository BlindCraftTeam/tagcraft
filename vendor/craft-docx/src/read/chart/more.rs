//! TagCraft: the parts of a chart upstream left unread: depth and view, stock, surface and pie of
//! pie settings, axes by their ids and the rest of what an axis says, data tables, trendlines,
//! error bars, and what data labels show besides the value.

use std::collections::BTreeMap;

use craft_drawingml::chart::{ErrorBars, Trendline, TrendlineType};

use super::canvas::{Ground, LegendLook};
use super::format::excel_stamp;
use super::parse::category_text;
use super::ink::{Face, Ink, Paint, Pile, TextFmt};
use super::style::Look;
use super::model::{
    Axis, Blanks, Cross, DataTable, DateUnits, Errors, Form, Joins, Kind, LabelLook, LabelOpts, MarkFmt, OfPie, Series, Solid, Split, Surface, TickLabels,
    TickMarks, TimeUnit, Trend, UpDown, View, Wall,
};
use super::parse::{axis, axis_els, label_format, label_position, numbers, pts, rich_into, title_text, truthy};
use super::plot::label;
use super::{El, MAX_POINTS, Rgb, TEXT, fill_colour, int, text_size};

/// Most chart types read from one plot area.
pub(super) const MAX_TYPES: usize = 16;
/// Most trendlines and error bars read from one series.
const MAX_TRENDS: usize = 8;
/// Most labels of their own read from one series.
const MAX_OWN_LABELS: usize = 2000;
/// Most levels of categories drawn under a chart.
const MAX_LEVELS: usize = 5;

/// Which chart types are drawn over which.
pub(super) fn layer(kind: Kind) -> u8 {
    match kind {
        Kind::Area => 0,
        Kind::Bar => 1,
        Kind::Line => 2,
        Kind::Scatter | Kind::Bubble => 3,
        Kind::Doughnut => 4,
        Kind::Pie => 5,
        Kind::Radar => 6,
    }
}

/// Where a `c:layout` puts something by hand: its corner and its size as shares of the chart, each
/// `None` that is left to the program.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Place {
    pub(super) x: Option<f32>,
    pub(super) y: Option<f32>,
    pub(super) w: Option<f32>,
    pub(super) h: Option<f32>,
    /// The plot itself, without its labels (`c:layoutTarget`).
    pub(super) inner: bool,
}

/// The `c:layout` of `e`. A corner given as a shift from its usual place (`factor`) is left out.
pub(super) fn place(e: &El) -> Option<Place> {
    let m = e.child("c:layout")?.child("c:manualLayout")?;
    let share = |name: &str| number(m, name).filter(|v| (-1.0..=2.0).contains(v)).map(|v| v as f32);
    let corner = |mode: &str, name: &str| share(name).filter(|_| val(m, mode) == Some("edge"));
    let (x, y) = (corner("c:xMode", "c:x"), corner("c:yMode", "c:y"));
    // The far side in place of the size.
    let size = |mode: &str, name: &str, from: Option<f32>| {
        let v = share(name)?;
        let v = if val(m, mode) == Some("edge") { v - from.unwrap_or(0.0) } else { v };
        (v > 0.0).then_some(v)
    };
    let (w, h) = (size("c:wMode", "c:w", x), size("c:hMode", "c:h", y));
    Some(Place { x, y, w, h, inner: val(m, "c:layoutTarget") == Some("inner") }).filter(|p| p.x.is_some() || p.y.is_some())
}

/// A child's `val`.
fn val<'a>(e: &'a El, name: &str) -> Option<&'a str> {
    e.child(name)?.attr("val").map(str::trim)
}

fn number(e: &El, name: &str) -> Option<f64> {
    val(e, name)?.trim_end_matches('%').parse::<f64>().ok().filter(|v| v.is_finite())
}

/// A `CT_Boolean` child: an element without `val` is true; `None` without the element.
fn flag(e: &El, name: &str) -> Option<bool> {
    e.child(name).map(|c| c.attr("val").is_none_or(truthy))
}

/// The axis elements of a chart type.
pub(super) struct AxisEls<'a> {
    pub(super) cat: Option<&'a El>,
    pub(super) val: Option<&'a El>,
    pub(super) depth: Option<&'a El>,
}

pub(super) fn axis_id(a: &El) -> Option<String> {
    val(a, "c:axId").map(str::to_string)
}

impl<'a> AxisEls<'a> {
    /// The axes of chart type `ty`: those whose ids it names when the plot area has several types,
    /// else the plot area's first ones.
    pub(super) fn of(plot: &'a El, ty: &El, scatter: bool, several: bool) -> AxisEls<'a> {
        let depth = plot.child("c:serAx");
        let (mut cat, mut value) = axis_els(plot, scatter);
        if several {
            let ids: Vec<&str> = ty.children("c:axId").filter_map(|a| a.attr("val")).map(str::trim).collect();
            let named: Vec<&El> = plot
                .els()
                .filter(|e| matches!(e.name.as_str(), "c:valAx" | "c:catAx" | "c:dateAx") && val(e, "c:axId").is_some_and(|i| ids.contains(&i)))
                .collect();
            let flat = |e: &&&El| matches!(val(e, "c:axPos"), Some("b" | "t"));
            let is_val = |e: &&&El| e.name == "c:valAx";
            if scatter && named.iter().filter(is_val).count() >= 2 {
                cat = named.iter().filter(is_val).find(flat).or(named.first()).copied();
                value = named.iter().filter(is_val).find(|e| cat.is_none_or(|c| !std::ptr::eq(c, **e))).copied();
            } else if !named.is_empty() {
                cat = named.iter().find(|e| e.name != "c:valAx").copied();
                value = named.iter().find(is_val).copied();
            }
        }
        AxisEls { cat, val: value, depth }
    }
}

/// An axis with everything its element says.
pub(super) fn dressed(a: Option<&El>, theme: &[Rgb], look: &Look) -> Axis {
    let mut x = axis(a);
    let Some(a) = a else { return x };
    let scaling = a.child("c:scaling");
    x.log = scaling.and_then(|s| number(s, "c:logBase")).filter(|b| (2.0..=1000.0).contains(b));
    x.reversed = scaling.and_then(|s| val(s, "c:orientation")) == Some("maxMin");
    x.major = number(a, "c:majorUnit").filter(|v| *v > 0.0);
    x.minor = number(a, "c:minorUnit").filter(|v| *v > 0.0);
    x.minor_grid = a.child("c:minorGridlines").is_some();
    x.grid_ink = a.child("c:majorGridlines").and_then(|g| Ink::of(g.child("c:spPr"), theme, look.grid(), look.thin(0.75)));
    if x.grid && x.grid_ink.is_none() {
        x.grid = false;
    }
    x.minor_ink = a.child("c:minorGridlines").and_then(|g| Ink::of(g.child("c:spPr"), theme, look.minor_grid(), look.thin(0.5)));
    let own = a.child("c:spPr");
    x.line_ink = Ink::given(own, theme).or_else(|| look.axis().and_then(|i| Ink::of(own, theme, i.color, i.w)));
    x.crosses = match (number(a, "c:crossesAt"), val(a, "c:crosses")) {
        (Some(v), _) => Cross::At(v),
        (_, Some("max")) => Cross::Max,
        (_, Some("min")) => Cross::Min,
        (_, Some("autoZero")) => Cross::Zero,
        _ => Cross::Unsaid,
    };
    x.place = match val(a, "c:tickLblPos") {
        Some("low") => TickLabels::Low,
        Some("high") => TickLabels::High,
        _ => TickLabels::Next,
    };
    x.right = val(a, "c:axPos") == Some("r");
    let marks = |name: &str| match val(a, name) {
        Some("cross") => TickMarks { inside: true, outside: true },
        Some("in") => TickMarks { inside: true, outside: false },
        Some("out") => TickMarks { inside: false, outside: true },
        _ => TickMarks::default(),
    };
    (x.ticks, x.minor_ticks) = (marks("c:majorTickMark"), marks("c:minorTickMark"));
    // Word has them outside where the file says nothing.
    x.ticks.outside |= a.child("c:majorTickMark").is_none();
    let skip = |name: &str| val(a, name).and_then(int).filter(|v| (1..=1_000_000).contains(v)).map(|v| v as usize);
    (x.label_skip, x.mark_skip) = (skip("c:tickLblSkip"), skip("c:tickMarkSkip"));
    // Office writes -60000000 for "turn them as they need".
    let body = a.child("c:txPr").and_then(|t| t.child("a:bodyPr"));
    let turned = body.and_then(|b| b.attr("rot")).and_then(int).map(|v| v as f32 / 60_000.0).filter(|r| r.abs() >= 1.0 && r.abs() <= 90.0);
    x.turn = turned.or(match body.and_then(|b| b.attr("vert")) {
        Some("vert" | "eaVert") => Some(90.0),
        Some("vert270") => Some(-90.0),
        _ => None,
    });
    x.flat = body.is_some_and(|b| b.attr("rot").and_then(int) == Some(0));
    x.units = a.child("c:dispUnits").and_then(display_units);
    x.text = TextFmt::of(a.child("c:txPr"), theme);
    x.title_at = a.child("c:title").and_then(place).and_then(|p| Some((p.x?, p.y?)));
    x.title_box = a.child("c:title").and_then(|t| Ground::of(t.child("c:spPr"), theme));
    x.title_text = a.child("c:title").map(|t| title_letters(t, theme)).unwrap_or_default();
    x.dates = (a.name == "c:dateAx").then(|| {
        let unit = |name: &str| match val(a, name) {
            Some("days") => Some(TimeUnit::Days),
            Some("months") => Some(TimeUnit::Months),
            Some("years") => Some(TimeUnit::Years),
            _ => None,
        };
        DateUnits { base: unit("c:baseTimeUnit"), major: x.major.map(|v| (v, unit("c:majorTimeUnit").unwrap_or_default())) }
    });
    x
}

/// The letters of a `c:title`.
pub(super) fn title_letters(t: &El, theme: &[Rgb]) -> TextFmt {
    TextFmt::of(t.child("c:tx").and_then(|x| x.child("c:rich")), theme).over(&TextFmt::of(t.child("c:txPr"), theme))
}

/// What `c:dispUnits` divides by, and its label.
fn display_units(u: &El) -> Option<(f64, Option<String>)> {
    let (by, word) = match (number(u, "c:custUnit"), val(u, "c:builtInUnit")) {
        (Some(v), _) if v > 0.0 => (v, format!("x {v}")),
        (_, Some("hundreds")) => (1e2, "Hundreds".into()),
        (_, Some("thousands")) => (1e3, "Thousands".into()),
        (_, Some("tenThousands")) => (1e4, "x 10000".into()),
        (_, Some("hundredThousands")) => (1e5, "x 100000".into()),
        (_, Some("millions")) => (1e6, "Millions".into()),
        (_, Some("tenMillions")) => (1e7, "x 10000000".into()),
        (_, Some("hundredMillions")) => (1e8, "x 100000000".into()),
        (_, Some("billions")) => (1e9, "Billions".into()),
        (_, Some("trillions")) => (1e12, "Trillions".into()),
        _ => return None,
    };
    let shown = u.child("c:dispUnitsLbl").map(|l| title_text(l).unwrap_or(word));
    Some((by, shown))
}

pub(super) fn blanks(chart: &El) -> Blanks {
    match val(chart, "c:dispBlanksAs") {
        Some("zero") => Blanks::Zero,
        Some("span") => Blanks::Span,
        _ => Blanks::Gap,
    }
}

/// The letters of a chart where a part of it has none of its own.
pub(super) fn usual_face(space: &El, theme: &[Rgb], look: &Look) -> Face {
    TextFmt { size: None, ..TextFmt::of(space.child("c:txPr"), theme) }.on(&Face { color: look.text(), ..Face::new(text_size(space)) })
}

/// Whether a `c:spPr` says how its part is filled, if only that it isn't.
pub(super) fn filled(sp: Option<&El>) -> bool {
    sp.is_some_and(|p| p.els().any(|e| matches!(e.name.as_str(), "a:noFill" | "a:solidFill" | "a:gradFill" | "a:pattFill" | "a:blipFill")))
}

/// How pictures fill the bars of a series or a point (`c:pictureOptions`).
pub(super) fn pile(e: &El) -> Option<Pile> {
    let o = e.child("c:pictureOptions")?;
    Some(match val(o, "c:pictureFormat") {
        Some("stack") => Pile::Up,
        Some("stackScale") => number(o, "c:pictureStackUnit").filter(|v| *v > 0.0).map_or(Pile::Up, Pile::Each),
        _ => Pile::No,
    })
}

impl MarkFmt {
    /// What the `c:spPr` of a `c:marker` says.
    pub(super) fn of(sp: Option<&El>, theme: &[Rgb], look: &Look) -> MarkFmt {
        let has = |name: &str| sp.is_some_and(|p| p.child(name).is_some());
        MarkFmt { paint: Paint::of(look.lit(sp).as_ref().or(sp), theme), edge: Ink::given(sp, theme), hollow: has("a:noFill"), lined: has("a:ln") }
    }
}

pub(super) fn data_table(plot: &El, space: &El, theme: &[Rgb], look: &Look) -> Option<DataTable> {
    let t = plot.child("c:dTable")?;
    let base = usual_face(space, theme, look);
    let on = |name: &str| flag(t, name).unwrap_or(false);
    Some(DataTable {
        across: on("c:showHorzBorder"),
        down: on("c:showVertBorder"),
        outline: on("c:showOutline"),
        keys: on("c:showKeys"),
        line: Ink::of(t.child("c:spPr"), theme, look.grid(), look.thin(0.75)).unwrap_or(Ink::new(look.grid(), 0.0)),
        face: TextFmt::of(t.child("c:txPr"), theme).on(&base),
    })
}

/// The lines and bars that join a chart type's series.
pub(super) fn joins(ty: &El, theme: &[Rgb], look: &Look) -> Joins {
    let line = |name: &str| ty.child(name).and_then(|l| Ink::of(l.child("c:spPr"), theme, look.line(TEXT), look.thin(0.75)).map(|i| i.lit(l.child("c:spPr"), theme)));
    Joins {
        drop: line("c:dropLines"),
        high_low: line("c:hiLowLines"),
        series: if ty.name == "c:barChart" { line("c:serLines") } else { None },
        up_down: ty.child("c:upDownBars").map(|u| {
            // Bars without colours of their own: white for up and dark for down, as in a stock chart
            // printed in black.
            let bar = |name: &str| {
                let Some(b) = u.child(name) else { return (None, None, None) };
                let sp = b.child("c:spPr");
                let (own, edge) = look.updown(name == "c:upBars");
                let bare = sp.is_some_and(|p| p.child("a:noFill").is_some());
                let fill = sp.and_then(|p| fill_colour(p, theme)).or((!bare).then_some(own));
                let paint = look.paint(Paint::of(look.lit(sp).as_ref().or(sp), theme).filter(|_| !bare), filled(sp), own, false);
                let edge = match edge {
                    Some(e) => Ink::of(sp, theme, e.color, e.w),
                    None => Ink::given(sp, theme),
                };
                (fill, paint, edge)
            };
            UpDown {
                gap: number(u, "c:gapWidth").unwrap_or(150.0).clamp(0.0, 500.0) as f32 / 100.0,
                up: bar("c:upBars"),
                down: bar("c:downBars"),
            }
        }),
    }
}

/// What a chart type is besides its kind.
pub(super) fn form(chart: &El, ty: &El, series: &[Series], theme: &[Rgb], look: &Look) -> Form {
    match ty.name.as_str() {
        "c:bar3DChart" | "c:line3DChart" | "c:area3DChart" | "c:pie3DChart" => Form::Solid(view(chart, ty, theme, look)),
        "c:surfaceChart" | "c:surface3DChart" => {
            let v = view(chart, ty, theme, look);
            let fmts: Vec<&El> = ty.child("c:bandFmts").into_iter().flat_map(|b| b.children("c:bandFmt")).take(1000).collect();
            let number_of = |b: &El| val(b, "c:idx").and_then(int).and_then(|i| usize::try_from(i).ok());
            let paints = fmts.iter().filter_map(|b| Some((number_of(b)?, Paint::of(b.child("c:spPr"), theme)?))).collect();
            // Bands with an outline of nothing have no lines between their cells.
            let mesh = fmts.is_empty() || fmts.iter().any(|b| b.child("c:spPr").and_then(|s| s.child("a:ln")).is_none_or(|l| fill_colour(l, theme).is_some()));
            let bands = fmts.iter().filter_map(|b| {
                let i = number_of(b)?;
                let sp = b.child("c:spPr")?;
                let solid = Paint::of(Some(sp), theme).map_or(1.0, |p| p.solid());
                // A fade lies over the whole sheet; most of it is the colour it ends in.
                if let Some(c) = Paint::of(Some(sp), theme).and_then(|p| p.end()) {
                    return Some((i, (c, solid)));
                }
                Some((i, (fill_colour(sp, theme).or_else(|| sp.child("a:ln").and_then(|l| fill_colour(l, theme)))?, solid)))
            });
            let s = Surface { wire: flag(ty, "c:wireframe").unwrap_or(false), flat: ty.name == "c:surfaceChart", bands: bands.collect(), paints, mesh };
            Form::Surface(v, s)
        }
        "c:ofPieChart" => {
            let n = series.first().map_or(0, |s| s.values.len());
            let pos = number(ty, "c:splitPos");
            let split = match val(ty, "c:splitType") {
                Some("percent") => Split::Percent(pos.unwrap_or(10.0)),
                Some("val") => Split::Value(pos.unwrap_or(0.0)),
                Some("cust") => Split::Points(
                    ty.child("c:custSplit")
                        .into_iter()
                        .flat_map(|c| c.children("c:secondPiePt"))
                        .filter_map(|p| p.attr("val").and_then(int).and_then(|i| usize::try_from(i).ok()))
                        .take(MAX_POINTS)
                        .collect(),
                ),
                Some("pos") => Split::Last(pos.map(|p| p.clamp(0.0, n as f64) as usize)),
                _ => Split::Last(None),
            };
            Form::OfPie(OfPie {
                bar: val(ty, "c:ofPieType") == Some("bar"),
                split,
                size: number(ty, "c:secondPieSize").unwrap_or(75.0).clamp(5.0, 200.0) / 100.0,
                gap: number(ty, "c:gapWidth").unwrap_or(150.0).clamp(0.0, 500.0) / 100.0,
                lines: ty.child("c:serLines").and_then(|l| Ink::of(l.child("c:spPr"), theme, super::AXIS, 0.75)),
            })
        }
        _ => Form::Flat,
    }
}

fn solid(e: &El) -> Option<Solid> {
    Some(match e.child("c:shape")?.attr("val").unwrap_or("box") {
        "cylinder" => Solid::Cylinder,
        "cone" => Solid::Cone,
        "coneToMax" => Solid::ConeToMax,
        "pyramid" => Solid::Pyramid,
        "pyramidToMax" => Solid::PyramidToMax,
        _ => Solid::Box,
    })
}

/// How a chart with depth is seen. What `c:view3D` leaves out is as Word makes such a chart: tilted
/// 15°, turned 20°, axes at right angles; a pie tilted 30°.
fn view(chart: &El, ty: &El, theme: &[Rgb], look: &Look) -> View {
    let v = chart.child("c:view3D");
    let num = |name: &str| v.and_then(|v| number(v, name));
    let pie = ty.name == "c:pie3DChart";
    let wall = |name: &str| {
        let sp = chart.child(name).and_then(|w| w.child("c:spPr"));
        let own = look.plot().filter(|_| !filled(sp));
        let line = Ink::given(sp, theme).or_else(|| look.wall_line().and_then(|i| Ink::of(sp, theme, i.color, i.w)));
        Wall { fill: sp.and_then(|p| fill_colour(p, theme)).or(own), paint: Paint::of(sp, theme), line }
    };
    let grouping = val(ty, "c:grouping");
    View {
        rot_x: num("c:rotX").unwrap_or(if pie { 30.0 } else { 15.0 }).clamp(-90.0, 90.0),
        rot_y: num("c:rotY").unwrap_or(if pie { 0.0 } else { 20.0 }).rem_euclid(360.0),
        right_angles: v.map_or(true, |v| flag(v, "c:rAngAx").unwrap_or(false)),
        // The element is twice the angle, and 0 is 0.1 degrees ([MS-OI29500] §2.1.1516).
        field: (num("c:perspective").unwrap_or(30.0).clamp(0.0, 240.0) / 2.0).max(0.1),
        depth: num("c:depthPercent").unwrap_or(100.0).clamp(20.0, 2000.0) / 100.0,
        height: num("c:hPercent").map(|h| h.clamp(5.0, 500.0) / 100.0),
        gap_depth: number(ty, "c:gapDepth").unwrap_or(150.0).clamp(0.0, 500.0) / 100.0,
        deep: match ty.name.as_str() {
            "c:bar3DChart" => grouping == Some("standard"),
            "c:area3DChart" => !matches!(grouping, Some("stacked" | "percentStacked")),
            _ => true,
        },
        shape: solid(ty).unwrap_or_default(),
        shapes: ty.children("c:ser").take(super::MAX_SERIES).map(solid).collect(),
        floor: wall("c:floor"),
        side: wall("c:sideWall"),
        back: wall("c:backWall"),
    }
}

/// Categories that are dates, on an axis that keeps the time between them.
#[derive(Clone, Debug)]
pub(super) struct Dated {
    unit: TimeUnit,
    /// Each category's place, in units from the first date.
    pub(super) at: Vec<i64>,
    /// How many places there are.
    pub(super) slots: usize,
    /// The first date: a serial day, or its month or year counted from year 0.
    first: i64,
    code: String,
    major: Option<(f64, TimeUnit)>,
}

/// The serial day of a date (`date1904`: in that system).
fn serial(y: i64, m: i64, d: u32, date1904: bool) -> f64 {
    let (y, m) = (y + m.div_euclid(12), m.rem_euclid(12) as u32 + 1);
    let date = i32::try_from(y).ok().and_then(|y| chrono::NaiveDate::from_ymd_opt(y, m, d)).unwrap_or_default();
    let days = chrono::Datelike::num_days_from_ce(&date) - 719_163 + 25_569;
    f64::from(days) - if date1904 { 1462.0 } else { 0.0 }
}

impl Dated {
    /// The serial day place `k` is.
    fn day(&self, k: usize, date1904: bool) -> f64 {
        let at = self.first.saturating_add(k as i64);
        match self.unit {
            TimeUnit::Days => at as f64,
            TimeUnit::Months => serial(0, at, 1, date1904),
            TimeUnit::Years => serial(at, 0, 1, date1904),
        }
    }

    /// The date at place `k`, in the axis's format.
    pub(super) fn text(&self, k: usize, date1904: bool) -> String {
        label(&category_text(self.day(k, date1904), &self.code, 1.0, date1904))
    }

    /// The places with a label: every major unit the file asks for, else every `skip`, in whole months
    /// when that is more than two weeks of days.
    pub(super) fn marks(&self, skip: usize, date1904: bool) -> Vec<usize> {
        let auto = if self.unit == TimeUnit::Days && skip > 14 { ((skip as f64 / 31.0).ceil(), TimeUnit::Months) } else { (skip as f64, self.unit) };
        let (v, unit) = self.major.unwrap_or(auto);
        let v = v.max(1.0);
        let years = if unit == TimeUnit::Years { 12.0 } else { 1.0 };
        let first = excel_stamp(self.first as f64, date1904).filter(|_| self.unit == TimeUnit::Days && unit != TimeUnit::Days);
        let place = |k: u32| match first {
            // The same day of a later month, or its last.
            Some(t) => {
                let m = i64::from(t.m) - 1 + (f64::from(k) * v * years).round() as i64;
                let (start, next) = (serial(t.y, m, 1, date1904), serial(t.y, m + 1, 1, date1904));
                (start + f64::from(t.d - 1).min(next - start - 1.0) - self.first as f64).max(0.0) as usize
            }
            None => (f64::from(k) * v * if self.unit == TimeUnit::Months { years } else { 1.0 }).round() as usize,
        };
        let mut out: Vec<usize> = (0..MAX_POINTS as u32).map(place).take_while(|p| *p < self.slots).collect();
        out.dedup();
        out
    }
}

/// The places of categories along a date axis, when the dates leave gaps or aren't in order, or
/// the file says how far apart its labels are. `None`: they stand side by side, as names do.
pub(super) fn dated(cat: Option<&El>, axis: &Axis, ty: &El, n: usize, date1904: bool) -> Option<Dated> {
    let units = axis.dates.filter(|_| cat.is_some())?;
    let (days, code) = numbers(ty.children("c:ser").find_map(|s| s.child("c:cat")), n);
    if days.len() != n || n < 2 {
        return None;
    }
    let days: Vec<i64> = days.into_iter().map(|d| d.filter(|d| (0.0..2_956_000.0).contains(d)).map(|d| d.floor() as i64)).collect::<Option<_>>()?;
    let place = |unit: TimeUnit| -> Vec<i64> {
        let at = |d: i64| match (unit, excel_stamp(d as f64, date1904)) {
            (TimeUnit::Months, Some(t)) => t.y * 12 + i64::from(t.m) - 1,
            (TimeUnit::Years, Some(t)) => t.y,
            _ => d,
        };
        days.iter().map(|d| at(*d)).collect()
    };
    // The largest unit that keeps every date apart, where the file names none.
    let apart = |u: &TimeUnit| {
        let mut p = place(*u);
        p.sort_unstable();
        p.windows(2).all(|w| w[0] != w[1])
    };
    let unit = units.base.or_else(|| [TimeUnit::Years, TimeUnit::Months].into_iter().find(apart)).unwrap_or_default();
    let at = place(unit);
    let first = at.iter().copied().min()?;
    let at: Vec<i64> = at.into_iter().map(|p| p - first).collect();
    let even = at.iter().enumerate().all(|(i, p)| *p == i as i64);
    let slots = usize::try_from(at.iter().copied().max()?).ok()? + 1;
    let code = axis.fmt.clone().or(code).filter(|c| !c.eq_ignore_ascii_case("General")).unwrap_or_else(|| "m/d/yyyy".to_string());
    // Side by side they are like names, but for so many days that only each month has a label.
    (!even || units.major.is_some() || (unit == TimeUnit::Days && slots > 31)).then_some(Dated { unit, at, slots, first, code, major: units.major })
}

/// The outer levels of categories in levels, the nearest first.
pub(super) fn outer_levels(ty: &El, n: usize) -> Vec<Vec<String>> {
    let Some(m) = ty.children("c:ser").find_map(|s| s.child("c:cat")).and_then(|c| c.find("c:multiLvlStrCache")) else { return Vec::new() };
    m.children("c:lvl").skip(1).take(MAX_LEVELS).map(|l| pts(l, n).into_iter().map(|p| label(p.unwrap_or_default().trim())).collect()).collect()
}

/// The colour negative bars take: the one the file names (Office 2010's `c14:invertSolidFillFmt`),
/// else white. `None` when `c:invertIfNegative` doesn't ask for one.
pub(super) fn inverted(ser: &El, theme: &[Rgb]) -> Option<Rgb> {
    if flag(ser, "c:invertIfNegative") != Some(true) {
        return None;
    }
    let ext = ser.child("c:extLst").into_iter().flat_map(|l| l.els()).flat_map(|e| e.els()).find(|e| e.local() == "invertSolidFillFmt");
    Some(ext.and_then(|e| e.els().find(|p| p.local() == "spPr")).and_then(|p| fill_colour(p, theme)).unwrap_or(Rgb::WHITE))
}

impl LabelOpts {
    /// What a `c:dLbls` or `c:dLbl` says.
    pub(super) fn of(d: Option<&El>, theme: &[Rgb]) -> LabelOpts {
        let Some(d) = d else { return LabelOpts::default() };
        let sp = d.child("c:spPr");
        let place = d.child("c:layout").and_then(|l| l.child("c:manualLayout"));
        let moved = place.map(|m| (number(m, "c:x").unwrap_or(0.0).clamp(-1.0, 1.0) as f32, number(m, "c:y").unwrap_or(0.0).clamp(-1.0, 1.0) as f32));
        let newer = |name: &str| d.child("c:extLst").into_iter().flat_map(|l| l.els()).flat_map(|e| e.els()).find(|e| e.local() == name);
        let cells = newer("showDataLabelsRange");
        let size = newer("layout").and_then(|l| l.els().find(|e| e.local() == "manualLayout"));
        let wide = size.and_then(|m| number(m, "c:w")).map(|w| w as f32).filter(|w| *w > 0.0 && *w <= 1.0);
        let body = d.child("c:tx").and_then(|t| t.child("c:rich")).or_else(|| d.child("c:txPr")).and_then(|t| t.child("a:bodyPr"));
        LabelOpts {
            off: flag(d, "c:delete") == Some(true),
            val: flag(d, "c:showVal"),
            cat: flag(d, "c:showCatName"),
            ser: flag(d, "c:showSerName"),
            pct: flag(d, "c:showPercent"),
            size: flag(d, "c:showBubbleSize"),
            key: flag(d, "c:showLegendKey"),
            cells: cells.map(|c| c.attr("val").is_none_or(truthy)),
            leader: flag(d, "c:showLeaderLines"),
            sep: d.child("c:separator").map(|s| s.text().chars().take(8).collect()),
            fmt: label_format(Some(d)),
            pos: label_position(Some(d)),
            written: d.child("c:tx").and_then(|t| t.child("c:rich")).map(written),
            look: LabelLook {
                text: TextFmt::of(d.child("c:tx").and_then(|t| t.child("c:rich")), theme).over(&TextFmt::of(d.child("c:txPr"), theme)),
                fill: sp.and_then(|p| fill_colour(p, theme)),
                paint: Paint::of(sp, theme),
                line: Ink::given(sp, theme),
                key: None,
                moved: moved.filter(|m| *m != (0.0, 0.0)),
                wide,
                one_line: body.and_then(|b| b.attr("wrap")).map(|w| w == "none"),
                lead: newer("showLeaderLines").map(|e| e.attr("val").is_none_or(truthy)),
                lead_ink: d.child("c:leaderLines").or_else(|| newer("leaderLines")).and_then(|e| Ink::given(e.child("c:spPr"), theme)),
            },
        }
    }

    /// These settings, and `type_opts` where they don't say.
    pub(super) fn under(&self, t: &LabelOpts) -> LabelOpts {
        LabelOpts {
            off: self.off,
            val: self.val.or(t.val),
            cat: self.cat.or(t.cat),
            ser: self.ser.or(t.ser),
            pct: self.pct.or(t.pct),
            size: self.size.or(t.size),
            key: self.key.or(t.key),
            cells: self.cells.or(t.cells),
            leader: self.leader.or(t.leader),
            sep: self.sep.clone().or_else(|| t.sep.clone()),
            fmt: self.fmt.clone().or_else(|| t.fmt.clone()),
            pos: self.pos.or(t.pos),
            written: self.written.clone(),
            look: LabelLook {
                text: self.look.text.over(&t.look.text),
                fill: self.look.fill.or(t.look.fill),
                paint: self.look.paint.clone().or_else(|| t.look.paint.clone().filter(|_| self.look.fill.is_none())),
                line: self.look.line.clone().or_else(|| t.look.line.clone()),
                key: None,
                moved: self.look.moved,
                wide: self.look.wide,
                one_line: self.look.one_line.or(t.look.one_line),
                lead: self.look.lead.or(t.look.lead),
                lead_ink: self.look.lead_ink.clone().or_else(|| t.look.lead_ink.clone()),
            },
        }
    }

    /// Whether any of it is shown.
    pub(super) fn shows(&self) -> bool {
        !self.off && (self.written.is_some() || [self.val, self.cat, self.ser, self.pct, self.size, self.cells].contains(&Some(true)))
    }
}

/// The text of a label written by hand; what a field stands for as `[VALUE]` and its like, its
/// paragraphs on lines of their own.
fn written(rich: &El) -> String {
    let mut lines = Vec::new();
    for p in rich.children("a:p").take(20) {
        let mut s = String::new();
        for e in p.els() {
            match (e.name.as_str(), e.attr("type")) {
                ("a:fld", Some(t)) => {
                    let name = match t {
                        "CATEGORYNAME" | "XVALUE" => "[CATEGORY]",
                        "SERIESNAME" => "[SERIES]",
                        "VALUE" | "YVALUE" => "[VALUE]",
                        "PERCENTAGE" => "[PERCENT]",
                        "BUBBLESIZE" => "[SIZE]",
                        "CELLRANGE" => "[CELL]",
                        _ => "",
                    };
                    if name.is_empty() { rich_into(e, &mut s) } else { s.push_str(name) }
                }
                ("a:br", _) => s.push('\n'),
                _ => rich_into(e, &mut s),
            }
        }
        lines.push(s);
    }
    label(lines.join("\n").trim())
}

pub(super) fn own_labels(d: Option<&El>, theme: &[Rgb]) -> BTreeMap<usize, LabelOpts> {
    d.into_iter()
        .flat_map(|d| d.children("c:dLbl"))
        .take(MAX_OWN_LABELS)
        .filter_map(|l| Some((val(l, "c:idx").and_then(int).and_then(|i| usize::try_from(i).ok())?, LabelOpts::of(Some(l), theme))))
        .collect()
}

/// The texts of cells a series' labels may show (Office 2013's `c15:datalabelsRange`).
pub(super) fn label_cells(ser: &El, cap: usize) -> Vec<String> {
    let range = ser.child("c:extLst").into_iter().flat_map(|l| l.els()).flat_map(|e| e.els()).find(|e| e.local() == "datalabelsRange");
    let cache = range.and_then(|r| r.els().find(|c| c.local() == "dlblRangeCache"));
    cache.map(|c| pts(c, cap).into_iter().map(|p| label(&p.unwrap_or_default())).collect()).unwrap_or_default()
}

pub(super) fn trends(ser: &El, theme: &[Rgb]) -> Vec<Trend> {
    ser.children("c:trendline")
        .take(MAX_TRENDS)
        .filter_map(|t| {
            let kind = TrendlineType::from_xml(val(t, "c:trendlineType")?)?;
            let whole = |name: &str| val(t, name).and_then(int).map(|v| v.clamp(0, 10_000) as u32);
            Some(Trend {
                line: Trendline {
                    kind,
                    name: t.child("c:name").map(|n| label(n.text().trim())).filter(|n| !n.is_empty()),
                    order: whole("c:order").map(|o| o.clamp(2, 6)),
                    period: whole("c:period").map(|p| p.max(2)),
                    forward: number(t, "c:forward"),
                    backward: number(t, "c:backward"),
                    intercept: number(t, "c:intercept"),
                    disp_eq: flag(t, "c:dispEq").unwrap_or(false),
                    disp_r_sqr: flag(t, "c:dispRSqr").unwrap_or(false),
                },
                ink: match t.child("c:spPr") {
                    Some(sp) if sp.child("a:ln").is_some_and(|l| l.child("a:noFill").is_some()) => None,
                    sp => Some(Ink::given(sp, theme).unwrap_or(Ink::new(Rgb::BLACK, 0.0))),
                },
                written: t.child("c:trendlineLbl").and_then(title_text),
            })
        })
        .collect()
}

pub(super) fn errors(ser: &El, theme: &[Rgb], cap: usize, look: &Look) -> Vec<Errors> {
    ser.children("c:errBars")
        .take(MAX_TRENDS)
        .map(|e| {
            let amounts = |name: &str| e.child(name).map(|a| numbers(Some(a), cap).0).unwrap_or_default();
            Errors {
                along_x: val(e, "c:errDir") == Some("x"),
                bars: ErrorBars {
                    bar_type: val(e, "c:errBarType").unwrap_or("both").to_string(),
                    val_type: val(e, "c:errValType").unwrap_or("fixedVal").to_string(),
                    value: number(e, "c:val").unwrap_or(1.0),
                    plus: amounts("c:plus"),
                    minus: amounts("c:minus"),
                    end_cap: flag(e, "c:noEndCap") != Some(true),
                },
                ink: Ink::of(e.child("c:spPr"), theme, look.line(TEXT), look.thin(0.75)).map(|i| i.lit(e.child("c:spPr"), theme)),
            }
        })
        .collect()
}

/// The names along a chart's depth: its series.
pub(super) fn series_names(series: &[Series]) -> Vec<String> {
    series.iter().enumerate().map(|(j, s)| if s.name.is_empty() { format!("Series {}", j + 1) } else { s.name.clone() }).collect()
}


/// A `CT_Boolean` element: true without a `val`.
pub(super) fn on(e: &El) -> bool {
    e.attr("val").is_none_or(truthy)
}

/// How the file wants the legend.
pub(super) fn legend_look(chart: &El, theme: &[Rgb], face: &Face) -> LegendLook {
    let Some(l) = chart.child("c:legend") else { return LegendLook::plain(face.clone()) };
    let sp = l.child("c:spPr");
    let gone = l.children("c:legendEntry").take(MAX_POINTS).filter(|e| flag(e, "c:delete") == Some(true));
    let number_of = |e: &El| val(e, "c:idx").and_then(int).and_then(|i| usize::try_from(i).ok());
    let all = TextFmt::of(l.child("c:txPr"), theme).on(face);
    // An entry may have letters of its own.
    let own = l.children("c:legendEntry").take(MAX_POINTS).filter_map(|e| Some((number_of(e)?, TextFmt::of(Some(e.child("c:txPr")?), theme).on(&all)))).collect();
    LegendLook {
        face: all,
        over: flag(l, "c:overlay") == Some(true),
        corner: val(l, "c:legendPos") == Some("tr"),
        lean: 0.5,
        gone: gone.filter_map(number_of).collect(),
        own,
        fill: sp.and_then(|p| fill_colour(p, theme)),
        paint: Paint::of(sp, theme),
        line: Ink::given(sp, theme),
        place: place(l),
    }
}
