//! TagCraft: the 48 styles of a chart (`c:style`, ECMA-376 Part 1 §21.2.2.227): the colours its
//! parts take where the file gives them none. The styles stand in six blocks of eight; in each
//! the first is in greys, the second in all the theme's accents, the other six in shades of one.

use super::ink::{Ink, Paint};
use super::parse::{shade_linear, tint_linear};
use crate::xml::Node;
use super::{AXIS, El, GRID, LINE_W, Rgb, TEXT, film, slot};

/// The width of a theme's thinnest line, which the styles count in, when it gives none, points.
const HAIR: f32 = 0.75;

/// Greys of the first style of a block, and of the darkest block's: how much of the text's colour
/// each keeps.
const GREYS: [f64; 6] = [0.885, 0.55, 0.78, 0.925, 0.7, 0.3];
const DARK_GREYS: [f64; 6] = [0.05, 0.55, 0.78, 0.15, 0.7, 0.3];

/// The look of a chart's parts that have none of their own.
#[derive(Clone, Debug, Default)]
pub(super) struct Look {
    /// The style; `None` for Office 2016's own kinds, which have none.
    n: Option<u32>,
    theme: Vec<Rgb>,
}

impl Look {
    /// The style of a `c:chartSpace`: Office 2010's own number (101 to 148) before the older one.
    pub(super) fn of(space: &El, theme: &[Rgb]) -> Look {
        let number = |e: &El| e.attr("val").and_then(|v| v.trim().parse::<u32>().ok());
        let newer = space.children("mc:AlternateContent").flat_map(|a| a.children("mc:Choice")).find_map(|c| c.els().find(|e| e.local() == "style"));
        let older = space.child("c:style").or_else(|| space.children("mc:AlternateContent").find_map(|a| a.child("mc:Fallback")?.child("c:style")));
        let n = newer.and_then(number).and_then(|v| v.checked_sub(100)).filter(|n| (1..=48).contains(n)).or_else(|| older.and_then(number));
        // TagCraft: without one it is the second, as Word draws it.
        Look { n: n.filter(|n| (1..=48).contains(n)).or(film::rolling().then_some(2)), theme: theme.to_vec() }
    }

    fn dark(&self) -> Rgb {
        slot(&self.theme, 0)
    }

    fn light(&self) -> Rgb {
        slot(&self.theme, 1)
    }

    /// The accent of a style in shades of one; `None` in the first two of a block.
    fn accent(&self, n: u32) -> Option<Rgb> {
        ((n - 1) % 8).checked_sub(2).map(|k| slot(&self.theme, 4 + k as usize))
    }

    /// `usual` without a style, else what `of` says for its number.
    fn pick(&self, usual: Rgb, of: impl Fn(u32) -> Rgb) -> Rgb {
        self.n.map_or(usual, of)
    }

    /// An automatic line of this colour: the theme's first line style makes it a little different.
    pub(super) fn drawn(&self, color: Rgb) -> Rgb {
        self.n.and_then(|_| film::lined(&self.theme, color)).unwrap_or(color)
    }

    pub(super) fn grid(&self) -> Rgb {
        self.pick(GRID, |_| self.drawn(tint_linear(self.dark(), 0.75)))
    }

    pub(super) fn minor_grid(&self) -> Rgb {
        self.pick(super::ink::mix(GRID, Rgb::WHITE, 0.4), |n| self.drawn(tint_linear(self.dark(), if n > 40 { 0.9 } else { 0.5 })))
    }

    /// The line of an axis, where a style gives one.
    pub(super) fn axis(&self) -> Option<Ink> {
        self.n.map(|_| Ink::new(self.pick(AXIS, |_| self.grid()), self.thin(HAIR)))
    }

    /// Drop lines, high-low lines, the lines that join a series, error bars.
    pub(super) fn line(&self, usual: Rgb) -> Rgb {
        self.pick(usual, |n| self.drawn(match n {
            1..=34 => self.dark(),
            35..=40 => shade_linear(self.dark(), 0.25),
            _ => self.light(),
        }))
    }

    pub(super) fn text(&self) -> Rgb {
        self.pick(TEXT, |n| if n > 40 { self.light() } else { self.dark() })
    }

    /// Behind the whole chart.
    pub(super) fn ground(&self) -> Rgb {
        self.pick(Rgb::WHITE, |n| if n > 40 { self.dark() } else { self.light() })
    }

    /// Behind the plot, and the walls and floor of one with depth; `None` for what is behind it.
    pub(super) fn plot(&self) -> Option<Rgb> {
        let n = self.n?;
        match n {
            1..=32 => None,
            33..=40 => Some(tint_linear(self.accent(n).unwrap_or(self.dark()), 0.2)),
            _ => Some(tint_linear(self.dark(), 0.95)),
        }
    }

    /// The bars from the first line of a chart to its last where that is higher (`up`), or lower.
    pub(super) fn updown(&self, up: bool) -> (Rgb, Option<Ink>) {
        let Some(n) = self.n else { return (if up { Rgb::WHITE } else { Rgb(0x40, 0x40, 0x40) }, Some(Ink::new(TEXT, self.thin(HAIR)))) };
        let own = self.accent(n);
        let fill = match (n, up, own) {
            (33..=40 | 42, true, _) => self.light(),
            (42, false, _) => self.dark(),
            (_, true, Some(a)) => tint_linear(a, 0.25),
            (_, false, Some(a)) => shade_linear(a, 0.25),
            (_, _, None) => {
                let first = (n - 1) % 8 == 0;
                tint_linear(self.dark(), match (first, up) {
                    (true, true) => 0.25,
                    (true, false) => 0.85,
                    (false, true) => 0.05,
                    (false, false) => 0.95,
                })
            }
        };
        let edge = match n {
            1..=16 | 33..=34 => Some(self.dark()),
            35..=40 => own.map(|a| shade_linear(a, 0.25)),
            _ => None,
        };
        (fill, edge.map(|c| Ink::new(c, self.thin(HAIR))))
    }

    /// Automatic colour `i` of `n`; `None` where the theme's accents in turn are the colours, as
    /// without a style.
    pub(super) fn colour(&self, i: usize, n: usize) -> Option<Rgb> {
        let style = self.n?;
        // One colour (or six greys), the first series darker and the last ones paler the more there
        // are of them.
        let (base, wide) = match (self.accent(style), (style - 1) % 8) {
            (Some(a), _) => (a, 1),
            (None, 0) => {
                let greys = if style == 41 { DARK_GREYS } else { GREYS };
                (tint_linear(self.dark(), greys[i % 6]), 6)
            }
            _ => return None,
        };
        let most = (n.max(i + 1) - 1) / wide;
        let far = ((i / wide) as f64 + 1.0) / (most as f64 + 2.0) * 1.4 - 0.7;
        Some(if far < 0.0 { shade_linear(base, 1.0 + far) } else { tint_linear(base, 1.0 - far) })
    }

    /// The width of a line series.
    pub(super) fn line_w(&self) -> f32 {
        self.n.map_or(LINE_W, |n| {
            self.thin(HAIR) * match n {
                1..=8 => 3.0,
                25..=32 => 7.0,
                _ => 5.0,
            }
        })
    }

    /// The outline of a filled series whose colour of this kind is `i` of `n`.
    pub(super) fn edge(&self, i: usize) -> Option<Ink> {
        let n = self.n?;
        let color = match n {
            9..=16 => self.light(),
            33 => shade_linear(self.dark(), 0.5),
            34 => shade_linear(slot(&self.theme, 4 + i % 6), 0.5),
            35..=40 => shade_linear(self.accent(n)?, 0.5),
            _ => return None,
        };
        Some(Ink::new(self.drawn(color), self.thin(HAIR)))
    }

    /// What fills a bar, area, slice or marker whose colour is `color`: its `own` paint, else the
    /// theme's fill style the chart's style names (tables 4 and 5 of the styles), unless the file
    /// gives it a `plain` colour. Charts with depth (`solid`) have the strong one in three styles only.
    pub(super) fn paint(&self, own: Option<Paint>, plain: bool, color: Rgb, solid: bool) -> Option<Paint> {
        let fill = || {
            let strong = match self.n? {
                18 | 26 | 42 => true,
                n => !solid && matches!(n, 17..=32 | 41..),
            };
            film::styled(&self.theme, color, if strong { 2 } else { 0 })
        };
        match own {
            _ if plain => own,
            Some(own) => Some(own.filled_by(fill)),
            None => fill(),
        }
    }

    /// The properties of such a part with the theme's effects the style gives it, in place of those
    /// the file says nothing of; `None` when there are none to add.
    pub(super) fn lit(&self, sp: Option<&El>) -> Option<El> {
        let k = match self.n? {
            9..=16 => 0,
            17..=24 => 1,
            25..=32 | 41.. => 2,
            _ => return None,
        };
        let says = |names: &[&str]| sp.is_some_and(|p| names.iter().any(|n| p.child(n).is_some()));
        if says(&["a:noFill"]) {
            return None;
        }
        let style = film::effect_style(self.dark(), k)?;
        let (flat, deep) = (says(&["a:effectLst", "a:effectDag"]), says(&["a:scene3d", "a:sp3d"]));
        let more: Vec<Node> = style
            .els()
            .filter(|e| match e.name.as_str() {
                "a:effectLst" => !flat && e.els().next().is_some(),
                "a:scene3d" | "a:sp3d" => !deep,
                _ => false,
            })
            .map(|e| Node::El(e.clone()))
            .collect();
        if more.is_empty() {
            return None;
        }
        let mut out = sp.cloned().unwrap_or(El { name: "c:spPr".into(), attrs: Vec::new(), kids: Vec::new() });
        out.kids.extend(more);
        Some(out)
    }

    /// The line round the walls and the floor of a chart with depth.
    pub(super) fn wall_line(&self) -> Option<Ink> {
        self.axis().filter(|_| self.n <= Some(40))
    }

    /// The width of a line the file gives none: the theme's thinnest, or `usual` without a style.
    pub(super) fn thin(&self, usual: f32) -> f32 {
        self.n.and_then(|_| film::hair()).unwrap_or(usual)
    }
}
