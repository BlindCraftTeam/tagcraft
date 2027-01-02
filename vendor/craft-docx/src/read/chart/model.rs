use std::collections::BTreeMap;

use craft_drawingml::chart::{ErrorBars, Trendline};

use super::Rgb;
use super::canvas::{Ground, Key};
use super::ink::{Face, Ink, Paint, TextFmt};

/// A data label to draw once the chart is: the value at (`x`, `y`), centred there (`inside`, in
/// white on the fill) or just beside it (above, or right of a horizontal bar's end).
#[derive(Clone)]
pub(super) struct DataLabel {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) text: String,
    pub(super) inside: bool,
    /// Where a label that is not `inside` sits relative to (`x`, `y`).
    pub(super) pos: LabelPos,
    /// Distance from (`x`, `y`) to the label for `pos` other than `Center`, points (half the marker).
    pub(super) off: f32,
    /// TagCraft: the label's own letters, box and legend key.
    pub(super) look: LabelLook,
}

/// TagCraft: how one data label looks where the file says so.
#[derive(Clone, Debug, Default)]
pub(super) struct LabelLook {
    pub(super) text: TextFmt,
    pub(super) fill: Option<Rgb>,
    pub(super) paint: Option<Paint>,
    pub(super) line: Option<Ink>,
    /// The legend key shown beside the text (`c:showLegendKey`).
    pub(super) key: Option<Key>,
    /// How far the file moves the label from its place (`c:layout`), as shares of the chart.
    pub(super) moved: Option<(f32, f32)>,
    /// Its width where the file gives one (`c15:layout`), as a share of the chart's, and whether
    /// its text stays on one line (`wrap="none"`).
    pub(super) wide: Option<f32>,
    pub(super) one_line: Option<bool>,
    /// A line leads to the moved label in a chart without slices (`c15:showLeaderLines`).
    pub(super) lead: Option<bool>,
    /// That line, or the one from a slice, where the file says how it looks.
    pub(super) lead_ink: Option<Ink>,
}

/// TagCraft: what a `c:dLbls` or `c:dLbl` shows; each `None` that it doesn't say.
#[derive(Clone, Debug, Default)]
pub(super) struct LabelOpts {
    /// `c:delete`: no label.
    pub(super) off: bool,
    pub(super) val: Option<bool>,
    pub(super) cat: Option<bool>,
    pub(super) ser: Option<bool>,
    pub(super) pct: Option<bool>,
    pub(super) size: Option<bool>,
    pub(super) key: Option<bool>,
    /// Texts from cells (`c15:showDataLabelsRange`).
    pub(super) cells: Option<bool>,
    pub(super) leader: Option<bool>,
    pub(super) sep: Option<String>,
    pub(super) fmt: Option<Option<String>>,
    pub(super) pos: Option<LabelPos>,
    /// Text written in place of the values, with `[VALUE]`-like fields to fill in.
    pub(super) written: Option<String>,
    pub(super) look: LabelLook,
}

/// TagCraft: a trendline to draw over a series.
#[derive(Clone, Debug)]
pub(super) struct Trend {
    pub(super) line: Trendline,
    pub(super) ink: Option<Ink>,
    /// The text of its label where the file has one written.
    pub(super) written: Option<String>,
}

/// TagCraft: a series' error bars, along its values or (scatter) its x values.
#[derive(Clone, Debug)]
pub(super) struct Errors {
    pub(super) along_x: bool,
    pub(super) bars: ErrorBars,
    pub(super) ink: Option<Ink>,
}

/// Where a data label sits beside its point (`c:dLblPos`: `t`, `b`, `l`, `r`, `ctr`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LabelPos {
    Above,
    Below,
    Left,
    Right,
    Center,
    /// TagCraft: beyond a bar's or slice's end, just inside it, at a bar's base, wherever it fits.
    OutEnd,
    InEnd,
    InBase,
    BestFit,
}

impl LabelPos {
    pub(super) fn parse(v: &str) -> Option<LabelPos> {
        Some(match v.trim() {
            "t" => LabelPos::Above,
            "b" => LabelPos::Below,
            "l" => LabelPos::Left,
            "r" => LabelPos::Right,
            "ctr" => LabelPos::Center,
            "outEnd" => LabelPos::OutEnd,
            "inEnd" => LabelPos::InEnd,
            "inBase" => LabelPos::InBase,
            "bestFit" => LabelPos::BestFit,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Bar,
    Line,
    Area,
    Pie,
    Doughnut,
    Scatter,
    Radar,
    Bubble,
}

impl Kind {
    /// The kind of a plot-area chart type element (`c:barChart`, `c:bubbleChart`…); `None` for
    /// types WordCraft doesn't draw.
    pub(super) fn of(name: &str) -> Option<Kind> {
        Some(match name {
            "c:barChart" => Kind::Bar,
            "c:lineChart" => Kind::Line,
            "c:areaChart" => Kind::Area,
            "c:pieChart" => Kind::Pie,
            "c:doughnutChart" => Kind::Doughnut,
            "c:scatterChart" => Kind::Scatter,
            "c:radarChart" => Kind::Radar,
            "c:bubbleChart" => Kind::Bubble,
            // TagCraft: the 3-D types, stock, surface and pie of pie charts, read as the flat type
            // they are nearest to; `Form` says what is drawn.
            "c:bar3DChart" => Kind::Bar,
            "c:line3DChart" | "c:stockChart" | "c:surfaceChart" | "c:surface3DChart" => Kind::Line,
            "c:area3DChart" => Kind::Area,
            "c:pie3DChart" | "c:ofPieChart" => Kind::Pie,
            _ => return None,
        })
    }

    /// Whether points sit at their own x values (`c:xVal`) on a horizontal value axis, not in
    /// categories: scatter and bubble charts.
    pub(super) fn xy(self) -> bool {
        matches!(self, Kind::Scatter | Kind::Bubble)
    }
}

/// TagCraft: what a chart type is beyond its [`Kind`].
#[derive(Clone, Debug, Default)]
pub(super) enum Form {
    #[default]
    Flat,
    /// Bars, lines, areas and pies with depth.
    Solid(View),
    /// `c:surface3DChart`, or `c:surfaceChart` (seen from above).
    Surface(View, Surface),
    /// `c:ofPieChart`.
    OfPie(OfPie),
}

/// TagCraft: how a 3-D chart is looked at (`c:view3D`) and what its box is like.
#[derive(Clone, Debug)]
pub(super) struct View {
    /// Tilt and turn, degrees.
    pub(super) rot_x: f64,
    pub(super) rot_y: f64,
    /// Right angle axes: no perspective, depth drawn aslant.
    pub(super) right_angles: bool,
    /// Field of view, degrees (`c:perspective` is twice that).
    pub(super) field: f64,
    pub(super) depth: f64,
    /// Height as a share of the width; `None`: the plot area's own.
    pub(super) height: Option<f64>,
    pub(super) gap_depth: f64,
    /// Series stand one behind the other.
    pub(super) deep: bool,
    /// The bars' shape, and that of series with their own.
    pub(super) shape: Solid,
    pub(super) shapes: Vec<Option<Solid>>,
    pub(super) floor: Wall,
    pub(super) side: Wall,
    pub(super) back: Wall,
}

/// TagCraft: a wall or the floor of a 3-D chart.
#[derive(Clone, Debug, Default)]
pub(super) struct Wall {
    pub(super) fill: Option<Rgb>,
    pub(super) paint: Option<Paint>,
    pub(super) line: Option<Ink>,
}

/// TagCraft: the shape of a 3-D bar (`c:shape`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Solid {
    #[default]
    Box,
    Cylinder,
    Cone,
    ConeToMax,
    Pyramid,
    PyramidToMax,
}

/// TagCraft: a surface chart's own settings.
#[derive(Clone, Debug, Default)]
pub(super) struct Surface {
    pub(super) wire: bool,
    /// Seen from straight above, as a contour chart.
    pub(super) flat: bool,
    /// Colours of bands that have their own (`c:bandFmts`), and how solid they are.
    pub(super) bands: BTreeMap<usize, (Rgb, f32)>,
    /// What bands that are more than one colour are filled with, for the legend.
    pub(super) paints: BTreeMap<usize, Paint>,
    /// Whether the cells have lines round them.
    pub(super) mesh: bool,
}

/// TagCraft: a pie of pie or bar of pie.
#[derive(Clone, Debug)]
pub(super) struct OfPie {
    pub(super) bar: bool,
    pub(super) split: Split,
    /// Size of the second plot as a share of the first.
    pub(super) size: f64,
    pub(super) gap: f64,
    pub(super) lines: Option<Ink>,
}

/// TagCraft: which points go to the second plot.
#[derive(Clone, Debug)]
pub(super) enum Split {
    /// The last so many; `None`: a third of them, rounded up.
    Last(Option<usize>),
    /// Those under this share of the whole, percent.
    Percent(f64),
    /// Those under this value.
    Value(f64),
    Points(Vec<usize>),
}

/// TagCraft: lines and bars that join the series of a line or stock chart, or stacked bars.
#[derive(Clone, Debug, Default)]
pub(super) struct Joins {
    pub(super) drop: Option<Ink>,
    pub(super) high_low: Option<Ink>,
    pub(super) series: Option<Ink>,
    pub(super) up_down: Option<UpDown>,
}

/// TagCraft: `c:upDownBars`.
#[derive(Clone, Debug)]
pub(super) struct UpDown {
    pub(super) gap: f32,
    pub(super) up: (Option<Rgb>, Option<Paint>, Option<Ink>),
    pub(super) down: (Option<Rgb>, Option<Paint>, Option<Ink>),
}

/// TagCraft: `c:dTable`.
#[derive(Clone, Debug)]
pub(super) struct DataTable {
    pub(super) across: bool,
    pub(super) down: bool,
    pub(super) outline: bool,
    pub(super) keys: bool,
    pub(super) line: Ink,
    pub(super) face: Face,
}

/// TagCraft: where missing values go (`c:dispBlanksAs`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Blanks {
    #[default]
    Gap,
    Zero,
    Span,
}

/// TagCraft: where an axis meets the axis it crosses (`c:crosses`, `c:crossesAt`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Cross {
    /// The file doesn't say.
    #[default]
    Unsaid,
    Zero,
    Min,
    Max,
    At(f64),
}

/// TagCraft: where tick labels go (`c:tickLblPos`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum TickLabels {
    #[default]
    Next,
    Low,
    High,
}

/// TagCraft: tick marks (`c:majorTickMark`, `c:minorTickMark`); none where the file has no element.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct TickMarks {
    pub(super) inside: bool,
    pub(super) outside: bool,
}

/// A bubble chart's sizing (`c:bubbleChart`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct BubbleOpts {
    /// `c:bubbleScale`, percent of the default size, 0..=300.
    pub(super) scale: f64,
    /// `c:sizeRepresents val="w"`: sizes set the bubbles' widths, not their areas.
    pub(super) by_width: bool,
    /// `c:showNegBubbles`: negative sizes are drawn, at their magnitude.
    pub(super) negative: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Grouping {
    Clustered,
    Stacked,
    Percent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pos {
    Right,
    Left,
    Top,
    Bottom,
}

/// One value axis (or category axis) as the file states it.
#[derive(Clone, Default)]
pub(crate) struct Axis {
    pub(crate) deleted: bool,
    pub(crate) grid: bool,
    pub(crate) line: bool,
    /// TagCraft: on the right (`c:axPos val="r"`).
    pub(super) right: bool,
    /// `c:crossBetween val="midCat"`: categories sit on the tick marks, not between them.
    pub(super) mid: bool,
    pub(crate) min: Option<f64>,
    pub(crate) max: Option<f64>,
    /// Number format of the tick labels, when not linked to the source data.
    pub(crate) fmt: Option<String>,
    /// The axis title, when the file gives it one.
    pub(crate) title: Option<String>,
    /// The title's `a:bodyPr/@rot` in degrees clockwise (`-5400000` is 90° counter-clockwise),
    /// when the file gives one.
    pub(crate) title_rot: Option<f32>,
    /// Tick labels, as `c:tickLblPos` says (`none` hides them; a file that says nothing shows
    /// them, as Word does).
    pub(crate) labels: bool,
    // TagCraft: the rest of an axis.
    /// `c:logBase`.
    pub(super) log: Option<f64>,
    /// `c:orientation val="maxMin"`.
    pub(super) reversed: bool,
    pub(super) major: Option<f64>,
    pub(super) minor: Option<f64>,
    pub(super) minor_grid: bool,
    pub(super) grid_ink: Option<Ink>,
    pub(super) minor_ink: Option<Ink>,
    pub(super) line_ink: Option<Ink>,
    pub(super) crosses: Cross,
    pub(super) place: TickLabels,
    pub(super) ticks: TickMarks,
    pub(super) minor_ticks: TickMarks,
    /// Every so many categories have a label, and a tick mark.
    pub(super) label_skip: Option<usize>,
    pub(super) mark_skip: Option<usize>,
    /// Labels turned by so many degrees.
    pub(super) turn: Option<f32>,
    /// Labels that are never turned, also when they have no room.
    pub(super) flat: bool,
    /// `c:dispUnits`: what values are divided by, and the words that say so.
    pub(super) units: Option<(f64, Option<String>)>,
    pub(super) text: TextFmt,
    pub(super) title_text: TextFmt,
    /// What is behind the title.
    pub(super) title_box: Option<Ground>,
    /// The title's corner, as shares of the chart, when it is moved by hand.
    pub(super) title_at: Option<(f32, f32)>,
    /// A `c:dateAx` and what its units are.
    pub(super) dates: Option<DateUnits>,
}

/// TagCraft: the units of a date axis (`c:baseTimeUnit`, `c:majorUnit` with `c:majorTimeUnit`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct DateUnits {
    pub(super) base: Option<TimeUnit>,
    pub(super) major: Option<(f64, TimeUnit)>,
}

/// TagCraft: a unit of time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum TimeUnit {
    #[default]
    Days,
    Months,
    Years,
}

/// The shape of a series' point markers (`ST_MarkerStyle`, ECMA-376 §21.2.3.28).
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) enum Symbol {
    #[default]
    Circle,
    Square,
    Diamond,
    Triangle,
    X,
    Plus,
    Star,
    Dash,
    Dot,
}

impl Symbol {
    /// TagCraft: the symbol Word gives the series numbered `k` when the file names none.
    pub(super) fn automatic(k: usize) -> Symbol {
        use Symbol::*;
        [Diamond, Square, Triangle, X, Star, Circle, Plus, Dot, Dash][k % 9]
    }

    /// The symbol a `c:symbol` value names; anything unknown (`auto`, `picture`) is a circle.
    pub(super) fn parse(name: &str) -> Symbol {
        match name {
            "square" => Symbol::Square,
            "diamond" => Symbol::Diamond,
            "triangle" => Symbol::Triangle,
            "x" => Symbol::X,
            "plus" => Symbol::Plus,
            "star" => Symbol::Star,
            "dash" => Symbol::Dash,
            "dot" => Symbol::Dot,
            _ => Symbol::Circle,
        }
    }
}

/// One point's own colours, from its `c:dPt`: the fill (bars, slices, bubbles), the line into
/// it (line, scatter and radar: `c:spPr/a:ln`) and its marker (`c:marker/c:spPr`). `no_fill`
/// is an explicit `c:spPr/a:noFill` (a hollow bubble), unlike an absent fill.
#[derive(Clone, Debug, Default)]
pub(super) struct PointFmt {
    pub(super) fill: Option<Rgb>,
    pub(super) no_fill: bool,
    pub(super) line: Option<Rgb>,
    pub(super) marker: Option<Rgb>,
    /// TagCraft: a fill that isn't one colour, the outline as the file has it (`Some(None)`: none),
    /// and how far a slice is pulled out, percent (`c:explosion`).
    pub(super) paint: Option<Paint>,
    pub(super) edge: Option<Option<Ink>>,
    pub(super) explosion: Option<f64>,
    pub(super) mark: MarkFmt,
}

/// TagCraft: what a marker has besides its colour.
#[derive(Clone, Debug, Default)]
pub(super) struct MarkFmt {
    pub(super) paint: Option<Paint>,
    pub(super) edge: Option<Ink>,
    /// The file says it has no fill.
    pub(super) hollow: bool,
    /// The file says something of its outline.
    pub(super) lined: bool,
}

impl PointFmt {
    /// Whether the point has a colour of its own (fill, line or marker).
    pub(super) fn coloured(&self) -> bool {
        self.fill.is_some() || self.line.is_some() || self.marker.is_some()
    }
}

#[derive(Default)]
pub(super) struct Series {
    pub(super) name: String,
    /// The series' `c:idx` (an `xsd:unsignedInt`), which picks its automatic colour; `None`
    /// when missing or not a valid number.
    pub(super) idx: Option<usize>,
    pub(super) color: Option<Rgb>,
    /// The series' own fill (`c:spPr` fill, not its outline or marker): what keeps a bar, slice
    /// or bubble from varying by point.
    pub(super) fill: Option<Rgb>,
    /// Fixed line width in points, `None`: the chart's default.
    pub(super) line_w: Option<f32>,
    /// Whether the series is drawn as a line (scatter series without one get markers).
    pub(super) line: bool,
    /// The series' own fill: `Some` colour, `None` colour with `no_fill` set, else the chart's
    /// accent for the series.
    pub(super) no_fill: bool,
    /// Markers on the series' points, when the file says.
    pub(super) markers: Option<bool>,
    /// TagCraft: the file names no symbol.
    pub(super) auto_mark: bool,
    /// The marker shape (`c:marker/c:symbol`; a circle when missing or unknown) and its size in
    /// points (`c:marker/c:size`), when the file gives one.
    pub(super) symbol: Symbol,
    pub(super) marker_size: Option<f32>,
    /// Draw the series' line as a smooth curve (`c:smooth`).
    pub(super) smooth: bool,
    pub(super) values: Vec<Option<f64>>,
    /// Scatter x values (index + 1 when the file has none).
    pub(super) xs: Vec<Option<f64>>,
    /// Bubble sizes (`c:bubbleSize`): `None` for other chart types or when the series has no
    /// `c:bubbleSize`, empty when it has one with no cached values.
    pub(super) sizes: Option<Vec<Option<f64>>>,
    /// Per-point colours from `c:dPt`.
    pub(super) points: Vec<PointFmt>,
    /// Outline colour of each point (bubbles): its `c:dPt`'s `a:ln` when it has one, else the
    /// series'; `None` for no line (`a:noFill`, or no colour).
    pub(super) outlines: Vec<Option<Rgb>>,
    pub(super) fmt: Option<String>,
    /// Format code of the scatter x values' cache.
    pub(super) x_fmt: Option<String>,
    /// Data labels on or off for this series (`c:dLbls` of its own), when it says.
    pub(super) labels: Option<bool>,
    /// The labels' number format (`c:dLbls/c:numFmt`): `None` when not given (the chart type's
    /// applies), `Some(None)` when linked to the source, else `Some(Some(code))`.
    pub(super) label_fmt: Option<Option<String>>,
    /// The data labels' `c:dLblPos`, when the file gives a known one.
    pub(super) label_pos: Option<LabelPos>,
    /// The marker's own fill (`c:marker/c:spPr`); without it markers take the automatic colour.
    pub(super) marker_color: Option<Rgb>,
    /// The values as the file has them, for data labels (`values` become shares in a 100%
    /// stacked chart); empty when the series shows no labels.
    pub(super) raw: Vec<Option<f64>>,
    // TagCraft: the rest of a series.
    /// A fill that isn't one colour.
    pub(super) paint: Option<Paint>,
    /// The dashes of its line, points on and off in turn.
    pub(super) dash: Vec<f32>,
    /// The outline or line the file gives (`None`: it gives none, or no line at all).
    pub(super) edge: Option<Ink>,
    /// How far its slices are pulled out, percent.
    pub(super) explosion: f64,
    /// `c:invertIfNegative`: negative bars are drawn in this colour.
    pub(super) invert: Option<Rgb>,
    pub(super) opts: LabelOpts,
    pub(super) own_labels: BTreeMap<usize, LabelOpts>,
    /// Texts of cells for the labels (`c15:datalabelsRange`).
    pub(super) cells: Vec<String>,
    pub(super) trends: Vec<Trend>,
    pub(super) errors: Vec<Errors>,
    pub(super) mark: MarkFmt,
    /// The file says something of its outline.
    pub(super) lined: bool,
}
