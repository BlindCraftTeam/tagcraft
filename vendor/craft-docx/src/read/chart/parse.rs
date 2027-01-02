use super::format::{date_text, excel_stamp, format_value, is_date_code};
use super::ink::{Ink, Paint, dashes};
use super::canvas::Key;
use super::model::{Axis, BubbleOpts, Form, Grouping, Kind, LabelOpts, LabelPos, MarkFmt, PointFmt, Pos, Series, Symbol};
use super::plot::label;
use super::style::Look;
use super::{CLASSIC_FONT, Chart, El, MAX_CELLS, MAX_POINTS, MAX_RADAR_SERIES, MAX_SERIES, MAX_SPOKES, Rgb, fill_colour, int, measure, more, slot};

impl Chart {
    /// The charts of a `c:chartSpace`, one for each chart type of its plot area that has series, in
    /// the order they are drawn (TagCraft: upstream read the first type alone): what stands on the
    /// first value axis, then what has another, areas under bars under lines under points. Empty
    /// when there is nothing to draw.
    pub(super) fn all(space: &El, theme: &[Rgb]) -> Vec<Chart> {
        let Some(chart) = space.child("c:chart") else { return Vec::new() };
        let Some(plot) = chart.child("c:plotArea") else { return Vec::new() };
        let types: Vec<&El> = plot.els().filter(|e| Kind::of(&e.name).is_some()).take(more::MAX_TYPES).collect();
        let mut all: Vec<Chart> = types.iter().filter_map(|ty| Chart::of_type(space, chart, plot, ty, types.len() > 1, theme)).collect();
        if all.len() > 1 {
            // Colours are counted over the series of every type, and only a lone series varies.
            let series_n = all.iter().map(|c| c.series_n).max().unwrap_or(0);
            let first = all.first().and_then(|c| c.val_id.clone());
            for c in &mut all {
                c.series_n = series_n;
                c.second = c.val_id != first && !matches!(c.kind, Kind::Pie | Kind::Doughnut | Kind::Radar) && c.view().is_none();
                if !matches!(c.kind, Kind::Pie | Kind::Doughnut) {
                    c.vary = false;
                    c.point_legend = false;
                }
            }
            all.sort_by_key(|c| (c.second, more::layer(c.kind)));
        }
        all
    }

    /// The first chart of a `c:chartSpace` (for upstream's tests).
    #[cfg(test)]
    pub(super) fn parse(space: &El, theme: &[Rgb]) -> Option<Chart> {
        Chart::all(space, theme).into_iter().next()
    }

    /// The chart of one chart type element. `None` when it has no series. `several`: it shares its
    /// plot area with others, so its axes are the ones it names.
    fn of_type(space: &El, chart: &El, plot: &El, ty: &El, several: bool, theme: &[Rgb]) -> Option<Chart> {
        let kind = Kind::of(&ty.name)?;
        let scatter = kind.xy();
        let date1904 = space.child("c:date1904").is_some_and(|d| d.attr("val").is_none_or(truthy));
        let look = Look::of(space, theme);
        let mut series = read_styled(ty, scatter, theme, &look);
        if series.is_empty() {
            return None;
        }
        let cats = ty.children("c:ser").find_map(|s| s.child("c:cat")).map(|c| labels(Some(c), MAX_POINTS, date1904)).unwrap_or_default();
        let n = if kind == Kind::Radar {
            series.iter().map(|s| s.values.len()).max().unwrap_or(0).max(cats.len()).min(MAX_SPOKES)
        } else if matches!(kind, Kind::Pie | Kind::Doughnut) {
            series.first().map_or(0, |s| s.values.len()).max(cats.len())
        } else {
            series.iter().map(|s| s.values.len()).max().unwrap_or(0).max(cats.len())
        };
        // TagCraft: a whole column of cells on a date axis ends at the last one with something in it.
        let n = if plot.child("c:dateAx").is_some() {
            let last = series.iter().filter_map(|s| s.values.iter().rposition(Option::is_some)).max();
            last.max(cats.iter().rposition(|c| !c.is_empty())).map_or(n, |k| n.min(k + 1))
        } else {
            n
        };
        // TagCraft: markers the file leaves to Word go through its symbols, and grow with the line.
        let marked = ty.child("c:marker").is_some_and(|m| m.attr("val").is_none_or(truthy));
        for (j, s) in series.iter_mut().enumerate().filter(|(_, s)| s.auto_mark) {
            if kind == Kind::Line && marked {
                s.markers = Some(true);
            }
            s.symbol = Symbol::automatic(s.idx.unwrap_or(j));
            s.marker_size = s.marker_size.or(Some((s.line_w.unwrap_or(look.line_w()) * 2.1 + 2.1).clamp(2.0, 72.0)));
        }
        // Counted before the cell budget drops any series: Word counts them all.
        let series_n = series.iter().enumerate().map(|(j, s)| s.idx.unwrap_or(j).saturating_add(1)).max().unwrap_or(0);
        // Every series is padded to `n` points, so keep only as many as the cell budget holds.
        if let Some(keep) = MAX_CELLS.checked_div(n) {
            series.truncate(keep.max(1));
        }
        if kind == Kind::Radar {
            series.truncate(MAX_RADAR_SERIES);
        }
        let grouping = match ty.child("c:grouping").and_then(|g| g.attr("val")) {
            Some("stacked") if matches!(kind, Kind::Bar | Kind::Area | Kind::Line) => Grouping::Stacked,
            Some("percentStacked") if matches!(kind, Kind::Bar | Kind::Area | Kind::Line) => Grouping::Percent,
            _ => Grouping::Clustered,
        };
        let mut cats = cats;
        cats.resize(n, String::new());
        // TagCraft: categories the file names nowhere are counted.
        if !scatter && ty.children("c:ser").all(|s| s.child("c:cat").is_none()) {
            cats.iter_mut().enumerate().for_each(|(i, c)| *c = (i + 1).to_string());
        }
        let radar_style = ty.child("c:radarStyle").and_then(|r| r.attr("val"));
        let type_labels = show_values(ty.child("c:dLbls"));
        let type_fmt = label_format(ty.child("c:dLbls"));
        let type_pos = label_position(ty.child("c:dLbls"));
        // TagCraft: names, shares and the rest that labels may show, the type's under the series'.
        let type_opts = LabelOpts::of(ty.child("c:dLbls"), theme);
        for s in &mut series {
            s.values.resize(n, None);
            s.xs.resize(n, None);
            s.opts = s.opts.under(&type_opts);
            s.labels = Some(s.labels.or(type_labels).unwrap_or(false));
            // Absent (`None`) inherits the chart type's; explicitly source-linked (`Some(None)`) does not.
            if s.label_fmt.is_none() {
                s.label_fmt.clone_from(&type_fmt);
            }
            // The series' own position first, else the chart type's.
            s.label_pos = s.label_pos.or(type_pos);
            if s.labels == Some(true) || s.opts.shows() || !s.own_labels.is_empty() {
                s.raw = s.values.clone();
            }
        }
        if grouping == Grouping::Percent {
            to_percent(&mut series, n);
        }
        let ids = more::AxisEls::of(plot, ty, scatter, several);
        let (cat, val) = (more::dressed(ids.cat, theme, &look), more::dressed(ids.val, theme, &look));
        let val_fmt = if grouping == Grouping::Percent {
            "0%".to_string()
        } else {
            val.fmt.clone().or_else(|| series.iter().find_map(|s| s.fmt.clone())).unwrap_or_else(|| "General".to_string())
        };
        let dated = if scatter { None } else { more::dated(ids.cat, &cat, ty, n, date1904) };
        if let Some(code) = cat.fmt.as_deref().filter(|f| !scatter && !f.eq_ignore_ascii_case("General")) {
            // The axis's own format goes before that of the cells.
            let (days, _) = numbers(ty.children("c:ser").find_map(|s| s.child("c:cat")), n);
            for (name, v) in cats.iter_mut().zip(days) {
                if let Some(v) = v {
                    *name = label(&category_text(v, code, 1.0, date1904));
                }
            }
        }
        let num = |n: &str| ty.child(n).and_then(|g| g.attr("val")).and_then(int);
        let form = more::form(chart, ty, &series, theme, &look);
        let ground = plot.child("c:spPr");
        // A style paints the plot of a flat chart with axes, and the walls of one with depth.
        let styled = look.plot().filter(|_| matches!(form, Form::Flat) && !matches!(kind, Kind::Pie | Kind::Doughnut | Kind::Radar) && !more::filled(ground));
        let can_vary = varies(kind, radar_style, series.len()) && !matches!(form, Form::Surface(..));
        let vary = can_vary && ty.child("c:varyColors").and_then(|v| v.attr("val")).is_none_or(truthy);
        Some(Chart {
            kind,
            horizontal: kind == Kind::Bar && ty.child("c:barDir").and_then(|d| d.attr("val")) == Some("bar"),
            grouping,
            gap: num("c:gapWidth").unwrap_or(150).clamp(0, 500) as f32 / 100.0,
            overlap: num("c:overlap").unwrap_or(0).clamp(-100, 100) as f32 / 100.0,
            hole: num("c:holeSize").unwrap_or(50).clamp(10, 90) as f32 / 100.0,
            first_angle: num("c:firstSliceAng").unwrap_or(0).clamp(0, 360) as f64,
            radar_fill: radar_style == Some("filled"),
            radar_marks: radar_style == Some("marker"),
            vary,
            point_legend: matches!(kind, Kind::Pie | Kind::Doughnut)
                || vary
                || (can_vary && series.iter().any(|s| s.points.iter().any(PointFmt::coloured))),
            n,
            series_n,
            cats,
            title: if several { title_of(chart, &[]) } else { title_of(chart, &series) },
            series,
            accents: (4..10).map(|i| slot(theme, i)).collect(),
            legend: legend_pos(chart),
            cat,
            val,
            text_size: text_size(space),
            val_fmt,
            date1904,
            list_sep: list_separator(space),
            plot_border: plot.child("c:spPr").and_then(|p| p.child("a:ln")).and_then(|l| fill_colour(l, theme)),
            bubble: (kind == Kind::Bubble).then(|| bubble_opts(ty)),
            form,
            joins: more::joins(ty, theme, &look),
            second: false,
            val_id: ids.val.and_then(more::axis_id),
            depth: more::dressed(ids.depth, theme, &look),
            face: more::usual_face(space, theme, &look),
            plot_fill: ground.and_then(|p| fill_colour(p, theme)).or(styled),
            plot_paint: Paint::of(ground, theme),
            blanks: more::blanks(chart),
            table: more::data_table(plot, space, theme, &look),
            dated,
            page: (0.0, 0.0),
            stock: ty.name == "c:stockChart",
            levels: more::outer_levels(ty, n),
            look,
        })
    }

    pub(super) fn stacked(&self) -> bool {
        self.grouping != Grouping::Clustered
    }

    /// Automatic colour `i` of `n`, as Word picks it: accent `i % 6`, with the `n` colours in
    /// `n / 6 + 1` groups of six (so six colours already make two), the early groups shaded and
    /// the late ones tinted, the further from the middle the more (measured in Word, #5961).
    pub(super) fn auto_colour(&self, i: usize, n: usize) -> Rgb {
        // TagCraft: a style of one colour or of greys.
        if let Some(c) = self.look.colour(i, n) {
            return c;
        }
        let accent = self.accents.get(i % 6).copied().unwrap_or(Rgb::BLACK);
        let groups = (n / 6 + 1) as f64;
        // From the middle group: < 0 for the early groups, > 0 for the late ones.
        let d = 2.0 * (i / 6) as f64 - (groups - 1.0);
        let f = 1.0 - 0.7 * d.abs() / (groups + 1.0);
        if d < 0.0 {
            shade_linear(accent, f)
        } else if d > 0.0 {
            tint_linear(accent, f)
        } else {
            accent
        }
    }

    /// Colour of series `j`: its own, else the automatic colour its `c:idx` picks (as Word does;
    /// `c:order` doesn't matter), else the one its place in the file picks.
    pub(super) fn series_colour(&self, j: usize) -> Rgb {
        let s = self.series.get(j);
        s.and_then(|s| s.color).unwrap_or_else(|| self.auto_colour(s.and_then(|s| s.idx).unwrap_or(j), self.series_n))
    }

    /// Colour of point `i` of series `j`: its `c:dPt` fill, else the varied automatic colour when
    /// the chart varies and the series has no colour of its own (Word lets a series' `c:spPr`
    /// colour win over `c:varyColors`), else the series colour.
    pub(super) fn point_colour(&self, j: usize, i: usize) -> Rgb {
        // TagCraft: a negative bar whose series asks for it has its colour turned over.
        if let Some(c) = self.series.get(j).and_then(|s| s.invert.filter(|_| s.values.get(i).copied().flatten().is_some_and(|v| v < 0.0))) {
            return c;
        }
        self.point(j, i).and_then(|p| p.fill).unwrap_or_else(|| self.auto_point_colour(j, i))
    }

    /// TagCraft: the gradient, pattern or picture of point `i` of series `j`: its own, else the
    /// series' unless the point has a plain fill, else the chart style's.
    pub(super) fn point_paint(&self, j: usize, i: usize) -> Option<Paint> {
        let s = self.series.get(j)?;
        if s.invert.is_some() && s.values.get(i).copied().flatten().is_some_and(|v| v < 0.0) {
            return None;
        }
        match s.points.get(i) {
            Some(p) if p.paint.is_some() && (p.fill.is_some() || p.no_fill) => p.paint.clone(),
            // With effects alone it is filled as the series is.
            Some(PointFmt { paint: Some(own), .. }) => Some(own.clone().filled_by(|| self.styled_paint(s, self.point_colour(j, i)).and_then(Paint::flat))),
            Some(p) if p.fill.is_some() || p.no_fill => None,
            _ => self.styled_paint(s, self.point_colour(j, i)),
        }
    }

    /// TagCraft: what fills the whole of series `j` when it isn't its colour alone.
    pub(super) fn series_paint(&self, j: usize) -> Option<Paint> {
        self.series.get(j).and_then(|s| self.styled_paint(s, self.series_colour(j)))
    }

    fn styled_paint(&self, s: &Series, color: Rgb) -> Option<Paint> {
        self.look.paint(s.paint.clone(), s.fill.is_some() || s.no_fill, color, matches!(self.form, Form::Solid(_)))
    }

    /// TagCraft: the outline of point `i` of series `j`, as the file or the chart's style gives it.
    pub(super) fn point_edge(&self, j: usize, i: usize) -> Option<Ink> {
        let s = self.series.get(j)?;
        if let Some(own) = s.points.get(i).and_then(|p| p.edge.as_ref()) {
            return own.clone();
        }
        let k = if self.vary { i } else { s.idx.unwrap_or(j) };
        // What fills the shape has thrown the shadow already.
        let own = s.edge.clone().map(|e| Ink { fx: e.fx.filter(|_| s.no_fill), ..e });
        own.or_else(|| self.look.edge(k).filter(|_| !s.lined && !s.no_fill))
    }

    /// TagCraft: the colour of series `j`'s line: its own, or its automatic colour in the theme's line style.
    fn line_colour_of(&self, j: usize) -> Rgb {
        let color = self.series_colour(j);
        if self.series.get(j).is_some_and(|s| s.color.is_some()) { color } else { self.look.drawn(color) }
    }

    /// TagCraft: the line of series `j`.
    pub(super) fn series_ink(&self, j: usize) -> Ink {
        let Some(s) = self.series.get(j) else { return Ink::new(Rgb::BLACK, super::LINE_W) };
        let own = s.edge.clone().unwrap_or(Ink::new(Rgb::BLACK, 0.0));
        Ink { color: self.line_colour_of(j), w: s.line_w.unwrap_or(self.look.line_w()), dash: s.dash.clone(), ..own }
    }

    /// TagCraft: the piece of series `j`'s line into point `i`.
    pub(super) fn line_ink(&self, j: usize, i: usize) -> Ink {
        let ink = self.series_ink(j);
        let own = self.point(j, i).and_then(|p| p.edge.clone().flatten());
        Ink { color: self.line_colour(j, i), alpha: own.as_ref().map_or(ink.alpha, |o| o.alpha), dash: Vec::new(), run: own.and_then(|o| o.run.clone()), ..ink }
    }

    /// TagCraft: whether series `j` has its line drawn. In a stock chart the lines between the days
    /// are drawn only when the file gives them a colour.
    pub(super) fn lined(&self, j: usize) -> bool {
        self.series.get(j).is_some_and(|s| s.line && (!self.stock || s.edge.is_some()))
    }

    /// TagCraft: the legend key of series `j`, or of its point `i` when that has its own.
    pub(super) fn key(&self, j: usize, i: Option<usize>) -> Key {
        let color = i.map_or_else(|| self.series_colour(j), |i| self.key_colour(j, i));
        let Some(s) = self.series.get(j) else { return Key::from(color) };
        let flat = matches!(self.form, Form::Flat);
        match self.kind {
            Kind::Line | Kind::Scatter | Kind::Radar if flat && !self.radar_fill => {
                let ink = i.map_or_else(|| self.series_ink(j), |i| self.line_ink(j, i));
                let line = self.lined(j).then_some(ink);
                let mark = self.draws_markers(j).then(|| (s.symbol, s.marker_size.unwrap_or(6.0), self.marker_colour(j, i.unwrap_or(0)), self.mark_look(j, i)));
                Key { line, mark, ..Key::from(color) }
            }
            Kind::Line | Kind::Scatter => Key::from(color),
            _ if flat || matches!(self.form, Form::OfPie(_)) => {
                let (paint, edge) = i.map_or_else(|| (self.series_paint(j), self.point_edge(j, usize::MAX)), |i| (self.point_paint(j, i), self.point_edge(j, i)));
                let hollow = s.no_fill && paint.is_none();
                // Without a fill the key is the outline alone.
                let paint = if hollow { Some(Paint::Clear(color, 0.0)) } else { paint };
                Key { paint, edge, ..Key::from(color) }
            }
            // With depth: its fill, without raised edges and shadows.
            _ => {
                let paint = i.map_or_else(|| self.series_paint(j), |i| self.point_paint(j, i));
                Key { paint: paint.and_then(|p| p.unlit().0), ..Key::from(color) }
            }
        }
    }

    /// TagCraft: how the markers of series `j`, or that of its point `i`, are filled and outlined: as
    /// the point says, else the series, else the chart's style.
    pub(super) fn mark_look(&self, j: usize, i: Option<usize>) -> MarkFmt {
        let Some(s) = self.series.get(j) else { return MarkFmt::default() };
        let own = i.and_then(|i| self.point(j, i)).filter(|p| p.marker.is_some() || p.mark.paint.is_some() || p.mark.edge.is_some() || p.mark.hollow);
        let (m, plain) = own.map_or((&s.mark, s.marker_color.is_some()), |p| (&p.mark, p.marker.is_some()));
        let paint = self.look.paint(m.paint.clone(), plain || m.hollow, self.marker_colour(j, i.unwrap_or(0)), false);
        // Those made of lines have no outline but themselves.
        let lines = matches!(s.symbol, Symbol::X | Symbol::Plus | Symbol::Star);
        let k = i.filter(|_| self.vary).unwrap_or(s.idx.unwrap_or(j));
        let edge = m.edge.clone().or_else(|| self.look.edge(k).filter(|_| !m.lined && !m.hollow && !lines));
        MarkFmt { paint, edge, ..*m }
    }

    /// Colour of the line segment into point `i` of series `j` (line, scatter, radar): its
    /// `c:dPt` line colour, else the varied accent or the series colour. A point's fill doesn't
    /// colour a line.
    pub(super) fn line_colour(&self, j: usize, i: usize) -> Rgb {
        self.point(j, i).and_then(|p| p.line).unwrap_or_else(|| self.auto_point_colour(j, i))
    }

    /// Colour of the marker of point `i` of series `j`: its `c:dPt` marker colour, else the
    /// series' marker fill, else the varied accent when the chart varies and the series has no
    /// colour of its own, else the automatic colour of the series index (not the series'
    /// explicit line colour, as Word draws them). A point's fill doesn't colour a marker (Word).
    pub(super) fn marker_colour(&self, j: usize, i: usize) -> Rgb {
        if let Some(c) = self.point(j, i).and_then(|p| p.marker) {
            return c;
        }
        let s = self.series.get(j);
        if let Some(c) = s.and_then(|s| s.marker_color) {
            return c;
        }
        if self.vary && s.is_some_and(|s| !self.keeps_colour(s)) {
            self.auto_colour(i, self.n)
        } else {
            self.auto_colour(s.and_then(|s| s.idx).unwrap_or(j), self.series_n)
        }
    }

    /// Whether series `j`'s line is drawn a segment at a time, each in its point's line colour:
    /// the chart varies colours by point and the series has no colour of its own to keep them
    /// one, or a point has a line colour of its own. Never for a filled radar, whose points'
    /// colours Word ignores.
    pub(super) fn segmented(&self, j: usize) -> bool {
        let Some(s) = self.series.get(j) else { return false };
        !self.radar_fill && ((self.vary && !self.keeps_colour(s)) || s.points.iter().any(|p| p.line.is_some()))
    }

    /// Colour of point `i`'s legend key: the colour of what the point is drawn with, else the
    /// varied accent or the series colour. For a bar or slice that's its fill (Word outlines
    /// the key in a point's line colour but fills it as the bar); for a line, scatter or radar
    /// point, its marker or else its line colour (Word draws the key's marker and line in them,
    /// and ignores a fill). A line or scatter series drawn as markers alone keys in its markers'
    /// colour, as they're drawn, since its line doesn't show.
    fn key_colour(&self, j: usize, i: usize) -> Rgb {
        let marks_only = matches!(self.kind, Kind::Line | Kind::Scatter) && self.draws_markers(j) && self.series.get(j).is_some_and(|s| !s.line);
        if marks_only {
            return self.marker_colour(j, i);
        }
        let own = self.point(j, i).and_then(|p| match self.kind {
            Kind::Line | Kind::Scatter | Kind::Radar => {
                if self.draws_markers(j) {
                    p.marker.or(p.line)
                } else {
                    p.line
                }
            }
            Kind::Bar | Kind::Area | Kind::Pie | Kind::Doughnut | Kind::Bubble => p.fill,
        });
        own.unwrap_or_else(|| self.auto_point_colour(j, i))
    }

    /// The `c:dPt` colours read for point `i` of series `j` (each `None` that the file doesn't
    /// set); `None` for a series or point that doesn't exist.
    pub(super) fn point(&self, j: usize, i: usize) -> Option<&PointFmt> {
        self.series.get(j).and_then(|s| s.points.get(i))
    }

    /// A point's colour when it has none of its own: the varied accent, or the series colour.
    pub(super) fn auto_point_colour(&self, j: usize, i: usize) -> Rgb {
        if self.vary && self.series.get(j).is_some_and(|s| !self.keeps_colour(s)) { self.auto_colour(i, self.n) } else { self.series_colour(j) }
    }

    /// Whether series `s` has a colour of its own that keeps its points one colour when the chart
    /// varies (Word lets it win over `c:varyColors`): its fill for bars, areas, slices and
    /// bubbles, where an outline alone leaves the points varied; any colour it sets for lines,
    /// scatters and radars.
    fn keeps_colour(&self, s: &Series) -> bool {
        match self.kind {
            Kind::Bar | Kind::Area | Kind::Pie | Kind::Doughnut | Kind::Bubble => s.fill.is_some(),
            Kind::Line | Kind::Scatter | Kind::Radar => s.color.is_some(),
        }
    }

    /// Whether series `j` draws markers: a line series only with a marker symbol, a scatter
    /// series unless its symbol is `none`, a radar chart only in its marker style.
    pub(super) fn draws_markers(&self, j: usize) -> bool {
        let Some(s) = self.series.get(j) else { return false };
        match self.kind {
            Kind::Line => s.markers == Some(true),
            Kind::Scatter => s.markers != Some(false),
            // TagCraft: Office writes the marker style for a radar without any, and says so by the
            // symbol `none`.
            Kind::Radar => self.radar_marks && s.markers != Some(false),
            Kind::Bar | Kind::Area | Kind::Pie | Kind::Doughnut | Kind::Bubble => false,
        }
    }

    /// The legend: one entry per category, in its point's colour, for pie and doughnut charts,
    /// for any chart that varies colours by point (even when a series colour keeps the points one
    /// colour, as Word does), and for a one-series chart that could vary with a point coloured on
    /// its own (#5978); else one entry per series. Points without a category name (scatter) are
    /// numbered.
    pub(super) fn legend_entries(&self) -> Vec<(String, Key)> {
        if self.point_legend {
            let n = if self.cats.is_empty() { self.n } else { self.cats.len() };
            return (0..n)
                .map(|i| {
                    let name = self.cats.get(i).filter(|c| !c.is_empty()).cloned().unwrap_or_else(|| (i + 1).to_string());
                    (name, self.key(0, Some(i)))
                })
                .collect();
        }
        self.series
            .iter()
            .enumerate()
            .map(|(j, s)| (if s.name.is_empty() { format!("Series {}", j + 1) } else { s.name.clone() }, self.key(j, None)))
            .collect()
    }
}

/// The series of a chart type element, within the chart's cell budget.
pub(super) fn read_series(ty: &El, scatter: bool, theme: &[Rgb]) -> Vec<Series> {
    read_styled(ty, scatter, theme, &Look::default())
}

/// TagCraft: [`read_series`] in a chart with a style.
fn read_styled(ty: &El, scatter: bool, theme: &[Rgb], look: &Look) -> Vec<Series> {
    let mut budget = MAX_CELLS;
    let mut series = Vec::new();
    for ser in ty.children("c:ser").take(MAX_SERIES) {
        let s = Series::parse(ser, scatter, theme, budget.min(MAX_POINTS), look);
        budget = budget.saturating_sub(s.values.len().max(s.xs.len()).max(s.sizes.as_ref().map_or(0, Vec::len)));
        series.push(s);
    }
    series
}

/// A `c:bubbleChart`'s `c:bubbleScale`, `c:sizeRepresents` and `c:showNegBubbles`.
fn bubble_opts(ty: &El) -> BubbleOpts {
    // ISO/IEC 29500-4:2016 also allows the scale as a percent ("150%"); ECMA-376 a bare number.
    let scale = ty
        .child("c:bubbleScale")
        .and_then(|b| b.attr("val"))
        .and_then(|v| int(v.trim().trim_end_matches('%')))
        .map_or(100.0, |v| v.clamp(0, 300) as f64);
    BubbleOpts {
        scale,
        by_width: ty.child("c:sizeRepresents").and_then(|s| s.attr("val")).map(str::trim) == Some("w"),
        // CT_Boolean: an element without `val` is true.
        negative: ty.child("c:showNegBubbles").is_some_and(|n| n.attr("val").is_none_or(truthy)),
    }
}

/// Values as their share of each category's total (100% stacked charts).
fn to_percent(series: &mut [Series], n: usize) {
    for i in 0..n {
        let total: f64 = series.iter().map(|s| s.values.get(i).copied().flatten().map_or(0.0, f64::abs)).sum();
        for s in series.iter_mut() {
            if let Some(Some(v)) = s.values.get_mut(i) {
                *v = if total > 0.0 { *v / total } else { 0.0 };
            }
        }
    }
}

/// The category axis (scatter: the horizontal value axis) and the value axis of a plot area.
pub(crate) fn chart_axes(plot: &El, scatter: bool) -> (Axis, Axis) {
    let (cat, val) = axis_els(plot, scatter);
    (axis(cat), axis(val))
}

/// TagCraft: the elements [`chart_axes`] reads, for the parts of an axis it leaves out.
pub(super) fn axis_els(plot: &El, scatter: bool) -> (Option<&El>, Option<&El>) {
    let vals_ax: Vec<&El> = plot.children("c:valAx").collect();
    let horiz_pos = |a: &&El| matches!(a.child("c:axPos").and_then(|p| p.attr("val")), Some("b" | "t"));
    let (val_el, x_el) = if scatter {
        let x = vals_ax.iter().copied().find(horiz_pos).or_else(|| vals_ax.first().copied());
        let y = vals_ax.iter().copied().find(|a| !horiz_pos(a)).or_else(|| vals_ax.iter().copied().find(|a| Some(*a) != x));
        (y, x)
    } else {
        (vals_ax.first().copied(), None)
    };
    let cat_el = plot.els().find(|e| matches!(e.name.as_str(), "c:catAx" | "c:dateAx"));
    (if scatter { x_el } else { cat_el }, val_el)
}

/// The chart's title. An empty `c:title` shows the series name (Word's automatic title of a
/// one-series chart) unless the automatic title is deleted.
pub(super) fn title_of(chart: &El, series: &[Series]) -> Option<String> {
    let auto_deleted = chart.child("c:autoTitleDeleted").and_then(|a| a.attr("val")).is_some_and(truthy);
    let auto = if !auto_deleted && series.len() == 1 { series.first().map(|s| s.name.clone()).filter(|s| !s.is_empty()) } else { None };
    // TagCraft: a title without text of its own shows Word's stand-in.
    let stand_in = || (!auto_deleted).then(|| "Chart Title".to_string());
    chart.child("c:title").and_then(|t| title_text(t).or(auto).or_else(|| if t.child("c:tx").is_none() { stand_in() } else { None }))
}

/// Whether a `c:dLbls` shows the values (`None` when there's none, or it doesn't say).
pub(super) fn show_values(d: Option<&El>) -> Option<bool> {
    let d = d?;
    if d.child("c:delete").and_then(|e| e.attr("val")).is_some_and(truthy) {
        return Some(false);
    }
    d.child("c:showVal").map(|v| v.attr("val").is_none_or(truthy))
}

/// A `c:dLbls`' `c:dLblPos`, when it gives a known one.
pub(super) fn label_position(d: Option<&El>) -> Option<LabelPos> {
    d?.child("c:dLblPos")?.attr("val").and_then(LabelPos::parse)
}

/// The number format of data labels (`c:dLbls/c:numFmt`): `None` when the labels say nothing,
/// `Some(None)` when they are linked to the source (so a chart-level format does not apply),
/// `Some(Some(code))` for their own format code.
pub(super) fn label_format(d: Option<&El>) -> Option<Option<String>> {
    let f = d?.child("c:numFmt")?;
    if f.attr("sourceLinked").is_some_and(truthy) {
        return Some(None);
    }
    f.attr("formatCode").filter(|f| f.chars().count() <= craft_wordmodel::chart::MAX_FMT).map(|f| Some(f.to_string()))
}

fn legend_pos(chart: &El) -> Option<Pos> {
    chart.child("c:legend").map(|l| match l.child("c:legendPos").and_then(|p| p.attr("val")).unwrap_or("r") {
        "l" => Pos::Left,
        "t" => Pos::Top,
        "b" => Pos::Bottom,
        _ => Pos::Right,
    })
}

/// The list separator of the chart's language, which Word puts between the parts of a label: a
/// semicolon where numbers have a decimal comma.
fn list_separator(space: &El) -> &'static str {
    let lang = space.child("c:lang").and_then(|l| l.attr("val")).unwrap_or("en-US");
    let point = ["en", "zh", "ja", "ko", "he", "ar", "fa", "th", "hi", "bn", "ta", "te", "mr", "gu", "kn", "ml", "pa", "ur", "ms", "fil", "cy", "ga", "mt"];
    let comma = ["es-MX", "es-US", "es-GT", "es-HN", "es-NI", "es-PA", "es-PE", "es-PR", "es-SV", "es-DO"];
    if point.contains(&lang.split('-').next().unwrap_or("")) || comma.contains(&lang) { ", " } else { "; " }
}

/// The chart's text size (its `c:txPr` default run size), points.
pub(super) fn text_size(space: &El) -> f32 {
    own_text_size(space).unwrap_or(CLASSIC_FONT)
}

/// That size where the file gives one.
pub(super) fn own_text_size(space: &El) -> Option<f32> {
    let size = space.child("c:txPr").and_then(|t| t.find("a:defRPr")).and_then(|d| d.attr("sz")).and_then(int)?;
    Some((size as f32 / 100.0).clamp(6.0, 24.0))
}

impl Series {
    /// One `c:ser`: its name, colours, line, values (`c:val`; for scatter and bubble charts
    /// `c:yVal`, `c:xVal` and `c:bubbleSize`), point colours and outlines from `c:dPt`, and whether
    /// it shows data labels. At most `cap` points.
    fn parse(ser: &El, scatter: bool, theme: &[Rgb], cap: usize, look: &Look) -> Series {
        let pile = more::pile(ser);
        let paint_of = |e: &El, sp: Option<&El>| Paint::of(look.lit(sp).as_ref().or(sp), theme).map(|p| p.piled(more::pile(e).or(pile).unwrap_or_default()));
        let name = ser.child("c:tx").and_then(|t| t.find("c:v")).map(|v| label(v.text().trim())).unwrap_or_default();
        let idx = ser.child("c:idx").and_then(|e| e.attr("val")).and_then(|v| v.trim().parse::<u32>().ok()).and_then(|v| usize::try_from(v).ok());
        let sp = ser.child("c:spPr");
        let ln = sp.and_then(|p| p.child("a:ln"));
        let marker = ser.child("c:marker").and_then(|m| m.child("c:spPr")).and_then(|p| fill_colour(p, theme));
        let marker_color = marker;
        let fill = sp.and_then(|p| fill_colour(p, theme));
        let color = fill.or_else(|| ln.and_then(|l| fill_colour(l, theme))).or(marker);
        let no_fill = sp.and_then(|p| p.child("a:noFill")).is_some();
        let line_w = ln.and_then(|l| l.attr("w")).and_then(|v| measure(v, 12_700.0)).map(|w| w.clamp(0.0, 20.0));
        let line = ln.is_none_or(|l| l.child("a:noFill").is_none());
        // `c:marker/c:symbol`: which symbol each point gets (`none` for no markers). Scatter
        // series show markers unless the file says not; line series only when it says so.
        let symbol = ser.child("c:marker").and_then(|m| m.child("c:symbol")).and_then(|s| s.attr("val")).filter(|s| *s != "auto").map(str::to_string);
        let auto_mark = symbol.is_none() && super::film::rolling();
        let markers = symbol.as_deref().map(|s| s != "none").or_else(|| scatter.then_some(true));
        let symbol = symbol.as_deref().map_or(Symbol::Circle, Symbol::parse);
        let marker_size = ser
            .child("c:marker")
            .and_then(|m| m.child("c:size"))
            .and_then(|s| s.attr("val"))
            .and_then(|v| v.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .map(|v| v.clamp(2.0, 72.0));
        let smooth = ser.child("c:smooth").and_then(|s| s.attr("val")).is_some_and(truthy);
        let (values, fmt) = numbers(ser.child(if scatter { "c:yVal" } else { "c:val" }), cap);
        let (mut xs, x_fmt) = if scatter { numbers(ser.child("c:xVal"), cap) } else { (Vec::new(), None) };
        if scatter && xs.is_empty() {
            xs = (1..=values.len()).map(|i| Some(i as f64)).collect();
        }
        // Only bubble series have `c:bubbleSize`. One without cached values sizes no point.
        let sizes = ser.child("c:bubbleSize").filter(|_| scatter).map(|b| numbers(Some(b), cap).0);
        let mut points = vec![PointFmt::default(); values.len()];
        // A visible line's colour (`fill_colour` is `None` for `a:noFill`).
        let outline = ln.and_then(|l| fill_colour(l, theme));
        let mut outlines = vec![outline; values.len()];
        for dpt in ser.children("c:dPt") {
            let i = dpt.child("c:idx").and_then(|e| e.attr("val")).and_then(int).and_then(|i| usize::try_from(i).ok());
            let (Some(slot), Some(own_outline)) = (i.and_then(|i| points.get_mut(i)), i.and_then(|i| outlines.get_mut(i))) else { continue };
            // A later `c:dPt` for the same point replaces only what it has, its `c:spPr` (fill and
            // line) and its `c:marker` each as a whole, as Word reads it.
            // TagCraft: how far the slice is pulled out.
            slot.explosion = dpt.child("c:explosion").and_then(|e| e.attr("val")).and_then(int).map(|v| v.clamp(0, 400) as f64).or(slot.explosion);
            if let Some(sp) = dpt.child("c:spPr") {
                slot.paint = paint_of(dpt, Some(sp));
                slot.edge = sp.child("a:ln").map(|_| Ink::given(Some(sp), theme));
                slot.fill = fill_colour(sp, theme);
                slot.no_fill = sp.child("a:noFill").is_some();
                slot.line = sp.child("a:ln").and_then(|l| fill_colour(l, theme));
                // The point's own `a:ln`, even `a:noFill`, replaces the series line (bubble
                // outlines); without one the point has the series line.
                *own_outline = sp.child("a:ln").map_or(outline, |l| fill_colour(l, theme));
            }
            if let Some(m) = dpt.child("c:marker") {
                slot.marker = m.child("c:spPr").and_then(|p| fill_colour(p, theme));
                slot.mark = MarkFmt::of(m.child("c:spPr"), theme, look);
            }
        }
        let labels = show_values(ser.child("c:dLbls"));
        let label_fmt = label_format(ser.child("c:dLbls"));
        let label_pos = label_position(ser.child("c:dLbls"));
        Series {
            name,
            idx,
            color,
            fill,
            line_w,
            line,
            no_fill,
            markers,
            auto_mark,
            symbol,
            marker_size,
            smooth,
            values,
            xs,
            sizes,
            points,
            outlines,
            fmt,
            x_fmt,
            labels,
            label_fmt,
            label_pos,
            marker_color,
            raw: Vec::new(),
            paint: paint_of(ser, sp),
            edge: Ink::given(sp, theme).map(|i| i.lit(sp, theme)),
            mark: MarkFmt::of(ser.child("c:marker").and_then(|m| m.child("c:spPr")), theme, look),
            lined: ln.is_some(),
            explosion: ser.child("c:explosion").and_then(|e| e.attr("val")).and_then(int).unwrap_or(0).clamp(0, 400) as f64,
            invert: more::inverted(ser, theme),
            opts: LabelOpts::of(ser.child("c:dLbls"), theme),
            own_labels: more::own_labels(ser.child("c:dLbls"), theme),
            cells: more::label_cells(ser, cap),
            trends: more::trends(ser, theme),
            errors: more::errors(ser, theme, cap, look),
            dash: ln.map(|l| dashes(l, line_w.unwrap_or(super::LINE_W))).unwrap_or_default(),
        }
    }
}

/// Longest number-format code honoured (the limit spreadsheet apps use); longer ones are ignored.
const MAX_FORMAT_CODE: usize = 255;

/// Category labels of a `c:cat` (string or number cache), capped. Numbers show in the cache's
/// format code (dates included); text and `General` numbers as they are stored.
pub(super) fn labels(el: Option<&El>, cap: usize, date1904: bool) -> Vec<String> {
    let Some(el) = el else { return Vec::new() };
    // TagCraft: categories in levels: the first level is the innermost.
    if let Some(lvl) = el.find("c:multiLvlStrCache").and_then(|m| m.child("c:lvl")) {
        return pts(lvl, cap).into_iter().map(|p| label(&p.unwrap_or_default())).collect();
    }
    let Some(cache) = el.find("c:strCache").or_else(|| el.find("c:numCache")).or_else(|| el.find("c:strLit")).or_else(|| el.find("c:numLit")) else {
        return Vec::new();
    };
    let number = cache.name.starts_with("c:num");
    let code =
        cache.child("c:formatCode").map(|f| f.text()).filter(|f| !f.is_empty() && f.len() <= MAX_FORMAT_CODE && !f.eq_ignore_ascii_case("General"));
    pts(cache, cap)
        .into_iter()
        .map(|p| {
            let text = p.unwrap_or_default();
            match (code.as_deref(), text.trim().parse::<f64>()) {
                (Some(code), Ok(v)) if v.is_finite() => label(&category_text(v, code, 1.0, date1904)),
                // TagCraft: a number stored with all its digits (11.623150000000001) shows as Office
                // shows it (11.62315).
                (None, Ok(v)) if v.is_finite() && number && text.trim().len() > 11 && v.abs() >= 1e-4 && v.abs() < 1e10 => {
                    let whole = v.abs().max(1.0).log10().floor() as i32;
                    let by = 10f64.powi(9 - whole);
                    label(&((v * by).round() / by).to_string())
                }
                _ => label(&text),
            }
        })
        .collect()
}

/// A number in its format code: a date or time for date codes (serial days, from 1904 when
/// `date1904`), else as [`format_value`] with tick step `step`.
pub(super) fn category_text(v: f64, code: &str, step: f64, date1904: bool) -> String {
    match excel_stamp(v, date1904) {
        Some(t) if is_date_code(code) => date_text(t, code),
        _ => format_value(v, code, step),
    }
}

/// Values of a `c:val`-style element (number cache or literal), capped; with its format code.
pub(super) fn numbers(el: Option<&El>, cap: usize) -> (Vec<Option<f64>>, Option<String>) {
    let Some(cache) = el.and_then(|e| e.find("c:numCache").or_else(|| e.find("c:numLit"))) else {
        return (Vec::new(), None);
    };
    let fmt = cache.child("c:formatCode").map(|f| f.text()).filter(|f| !f.is_empty() && f.len() <= MAX_FORMAT_CODE);
    let vals = pts(cache, cap).into_iter().map(|p| p.and_then(|t| t.trim().parse::<f64>().ok()).filter(|v| v.is_finite())).collect();
    (vals, fmt)
}

/// The `c:pt` texts of a cache by index. Indexes and counts from the file are capped.
pub(super) fn pts(cache: &El, cap: usize) -> Vec<Option<String>> {
    let declared = cache.child("c:ptCount").and_then(|c| c.attr("val")).and_then(int).unwrap_or(0).clamp(0, cap as i64) as usize;
    let mut out: Vec<Option<String>> = vec![None; declared];
    for p in cache.children("c:pt") {
        let Some(i) = p.attr("idx").and_then(int).and_then(|i| usize::try_from(i).ok()) else { continue };
        if i >= cap {
            continue;
        }
        if out.len() <= i {
            out.resize(i + 1, None);
        }
        if let Some(slot) = out.get_mut(i) {
            *slot = p.child("c:v").map(|v| v.text());
        }
    }
    out
}

pub(super) fn axis(a: Option<&El>) -> Axis {
    let Some(a) = a else { return Axis { deleted: true, labels: true, line: true, ..Default::default() } };
    let scaling = a.child("c:scaling");
    let num =
        |n: &str| scaling.and_then(|s| s.child(n)).and_then(|e| e.attr("val")).and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| v.is_finite());
    Axis {
        deleted: a.child("c:delete").and_then(|d| d.attr("val")).is_some_and(truthy),
        grid: a.child("c:majorGridlines").is_some(),
        line: a.child("c:spPr").and_then(|p| p.child("a:ln")).and_then(|l| l.child("a:noFill")).is_none(),
        mid: a.child("c:crossBetween").and_then(|c| c.attr("val")) == Some("midCat"),
        min: num("c:min"),
        max: num("c:max"),
        fmt: a
            .child("c:numFmt")
            .filter(|f| f.attr("sourceLinked") != Some("1"))
            .and_then(|f| f.attr("formatCode"))
            .filter(|f| f.chars().count() <= craft_wordmodel::chart::MAX_FMT)
            .map(str::to_string),
        title: a.child("c:title").and_then(|t| title_text(t).or_else(|| t.child("c:tx").is_none().then(|| "Axis Title".to_string()))),
        title_rot: a
            .child("c:title")
            .and_then(|t| t.find("a:bodyPr"))
            .and_then(|b| b.attr("rot"))
            .and_then(|v| v.trim().parse::<i64>().ok())
            .map(|v| (v as f64 / 60_000.0).clamp(-360.0, 360.0) as f32),
        labels: a.child("c:tickLblPos").and_then(|p| p.attr("val")) != Some("none"),
        ..Default::default()
    }
}

pub(super) fn title_text(t: &El) -> Option<String> {
    let tx = t.child("c:tx")?;
    let s = match tx.child("c:rich") {
        Some(rich) => {
            let mut s = String::new();
            rich_into(rich, &mut s);
            s
        }
        None => tx.find("c:v").map(|v| v.text()).unwrap_or_default(),
    };
    let s = label(s.trim());
    (!s.is_empty()).then_some(s)
}

/// The `a:t` runs under an element, in order.
pub(super) fn rich_into(e: &El, s: &mut String) {
    for c in e.els() {
        if c.name == "a:t" {
            s.push_str(&c.text());
        } else if c.name == "a:br" {
            s.push(' ');
        } else {
            // TagCraft: words of two paragraphs stay apart.
            if c.name == "a:p" && !s.is_empty() && !s.ends_with(' ') {
                s.push(' ');
            }
            rich_into(c, s);
        }
    }
}

/// Whether a chart of this kind and series count can vary colours by point (`c:varyColors`), as
/// Word draws it ([MS-OI29500] §21.2.2.227, and measured): area and filled radar charts never do;
/// pie and doughnut always can; the others only with a single series. Bubble charts keep their
/// series colours (not yet checked against Word).
fn varies(kind: Kind, radar_style: Option<&str>, series: usize) -> bool {
    match kind {
        Kind::Pie | Kind::Doughnut => true,
        Kind::Area | Kind::Bubble => false,
        Kind::Radar if radar_style == Some("filled") => false,
        Kind::Bar | Kind::Line | Kind::Scatter | Kind::Radar => series == 1,
    }
}

/// `c` darkened as Word shades an automatic chart colour: each channel × `f` in linear RGB.
pub(super) fn shade_linear(c: Rgb, f: f64) -> Rgb {
    let ch = |v: u8| to_srgb(to_linear(v) * f);
    Rgb(ch(c.0), ch(c.1), ch(c.2))
}

/// `c` lightened as Word tints an automatic chart colour: each channel's distance from white × `f`
/// in linear RGB.
pub(super) fn tint_linear(c: Rgb, f: f64) -> Rgb {
    let ch = |v: u8| to_srgb(1.0 - (1.0 - to_linear(v)) * f);
    Rgb(ch(c.0), ch(c.1), ch(c.2))
}

/// An sRGB channel as linear light, 0..1.
fn to_linear(v: u8) -> f64 {
    let v = f64::from(v) / 255.0;
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

/// Linear light (clamped to 0..1) as an sRGB channel.
fn to_srgb(x: f64) -> u8 {
    let x = x.clamp(0.0, 1.0);
    let v = if x <= 0.003_130_8 { x * 12.92 } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 };
    (v * 255.0).round().clamp(0.0, 255.0) as u8
}

pub(super) fn truthy(v: &str) -> bool {
    matches!(v.trim(), "1" | "true")
}
