//! The boxes of a diagram as the drawing later versions of Word keep beside one (`dsp:drawing`).

use super::links::{self, Link, Links};
use super::place::{Box4, pyramid_sides};
use super::tree::{Cell, Kind, Tree};
use super::values::Values;
use super::words::{hang, paragraphs};
use super::{Laid, Parts};
use crate::xml::{El, Node};

fn el(name: &str, attrs: &[(&str, &str)], kids: Vec<El>) -> El {
    El { name: name.into(), attrs: attrs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), kids: kids.into_iter().map(Node::El).collect() }
}

fn emu(v: f64) -> String {
    ((v * 12_700.0).round() as i64).to_string()
}

fn xfrm(name: &str, b: &Box4, turned: f64, flips: [bool; 2]) -> El {
    let (x, y, w, h) = (emu(b[0]), emu(b[1]), emu(b[2].max(0.0)), emu(b[3].max(0.0)));
    let mut e = el(name, &[], vec![el("a:off", &[("x", &x), ("y", &y)], Vec::new()), el("a:ext", &[("cx", &w), ("cy", &h)], Vec::new())]);
    let turned = turned.rem_euclid(360.0);
    if turned.abs() > 1.0e-6 {
        e.attrs.push(("rot".into(), ((turned * 60_000.0).round() as i64).to_string()));
    }
    for (name, on) in [("flipH", flips[0]), ("flipV", flips[1])] {
        if on {
            e.attrs.push((name.into(), "1".into()));
        }
    }
    e
}

pub(super) struct Drawer<'a, 't, 'd> {
    tree: &'t Tree<'a>,
    v: &'d Values<'a, 't>,
    laid: &'d Laid,
    parts: &'d Parts<'d>,
    look: &'d dyn Fn(&El) -> Option<[f64; 4]>,
    /// The label of the looks of each box.
    labels: Vec<String>,
}

pub(super) fn drawing<'a>(tree: &Tree<'a>, v: &Values<'a, '_>, laid: &Laid, parts: &Parts, look: &dyn Fn(&El) -> Option<[f64; 4]>) -> El {
    let d = Drawer { tree, v, laid, parts, look, labels: (0..tree.cells.len()).map(|n| label(tree, n)).collect() };
    let links = Links { tree, v, laid };
    let mut order = Vec::new();
    in_order(tree, 0, &mut order);
    let mut shapes: Vec<(i64, El)> = Vec::new();
    for (i, n) in order.into_iter().enumerate() {
        let back = tree.cells[n].shape.and_then(|s| s.attr("zOrderOff")).and_then(|z| z.parse::<i64>().ok()).unwrap_or(0);
        if let Some(sp) = d.shape(n, &links) {
            shapes.push((i as i64 + back, sp));
        }
    }
    shapes.sort_by_key(|(at, _)| *at);
    let mut kids = vec![
        el("dsp:nvGrpSpPr", &[], vec![el("dsp:cNvPr", &[("id", "0"), ("name", "")], Vec::new()), el("dsp:cNvGrpSpPr", &[], Vec::new())]),
        el("dsp:grpSpPr", &[], Vec::new()),
    ];
    kids.extend(shapes.into_iter().map(|(_, s)| s));
    el("dsp:drawing", &[], vec![el("dsp:spTree", &[], kids)])
}

/// The box that, turned so far about its middle, fills the box `b`; for quarter turns `b` itself.
fn slanted(b: Box4, by: f64) -> Box4 {
    let (s, c) = by.to_radians().sin_cos();
    let (s, c) = (s.abs(), c.abs());
    let whole = c * c - s * s;
    if s < 1.0e-3 || c < 1.0e-3 {
        return b;
    }
    let (w, h) = if whole.abs() < 1.0e-3 {
        let side = b[2].min(b[3]) / (s + c);
        (side, side)
    } else {
        ((b[2] * c - b[3] * s) / whole, (b[3] * c - b[2] * s) / whole)
    };
    if w <= 0.0 || h <= 0.0 { b } else { [b[0] + (b[2] - w) / 2.0, b[1] + (b[3] - h) / 2.0, w, h] }
}

fn in_order(tree: &Tree, n: usize, out: &mut Vec<usize>) {
    out.push(n);
    let kids = &tree.cells[n].kids;
    if tree.cells[n].backwards {
        kids.iter().rev().for_each(|k| in_order(tree, *k, out));
    } else {
        kids.iter().for_each(|k| in_order(tree, *k, out));
    }
}

/// The style label of a box: as the file says, or the layout, or the usual one for what it is.
fn label(tree: &Tree, n: usize) -> String {
    let c = &tree.cells[n];
    let given = c.custom.and_then(|s| s.attr("presStyleLbl")).filter(|l| !l.is_empty());
    if let Some(l) = given.or(Some(c.label)).filter(|l| !l.is_empty()) {
        return l.to_string();
    }
    let p = &tree.data.points[c.point];
    let flat = c.params.get("dim") == Some(&"1D");
    match (c.alg, p.kind) {
        ("conn", Kind::Parent) if flat => format!("parChTrans1D{}", p.depth.clamp(1, 4)),
        ("conn", Kind::Parent) => format!("parChTrans2D{}", p.depth.clamp(1, 4)),
        ("conn", _) if flat => "sibTrans1D1".into(),
        ("conn", _) => "sibTrans2D1".into(),
        (_, Kind::Assistant) => "asst1".into(),
        (_, Kind::Sibling | Kind::Parent) => {
            if c.parent.is_some_and(|q| tree.cells[q].alg == "conn") {
                label(tree, c.parent.unwrap_or(0))
            } else {
                "sibTrans2D1".into()
            }
        }
        (_, _) => format!("node{}", p.depth.clamp(0, 4)),
    }
}

impl<'a> Drawer<'a, '_, '_> {
    fn hidden(&self, c: &Cell) -> bool {
        c.shape.and_then(|s| s.attr("hideGeom")).is_some_and(|h| matches!(h, "1" | "true"))
    }

    /// A hidden box with words that belong in the shape of another: an arrow's, or one drawn for
    /// the same point.
    fn words_of(&self, n: usize) -> Option<usize> {
        let cells = &self.tree.cells;
        let c = &cells[n];
        let wordy = |k: &usize| cells[*k].alg == "tx" && self.hidden(&cells[*k]) && !cells[*k].text.is_empty();
        if c.alg == "conn" {
            return c.kids.iter().copied().find(wordy);
        }
        if c.alg == "tx" || c.text.is_empty() || self.hidden(c) {
            return None;
        }
        cells[c.parent?].kids.iter().copied().filter(wordy).find(|k| cells[*k].text == c.text)
    }

    fn shape(&self, n: usize, links: &Links) -> Option<El> {
        let c = &self.tree.cells[n];
        let kind = c.shape.and_then(|s| s.attr("type")).unwrap_or("");
        let cells = &self.tree.cells;
        let wordy = !c.text.is_empty() && c.alg == "tx";
        if self.hidden(c) {
            // its words may stand in another's shape
            let taken = cells.iter().enumerate().any(|(k, _)| k != n && self.words_of(k) == Some(n));
            if taken || !wordy {
                return None;
            }
        }
        if kind.is_empty() && !wordy {
            return None;
        }
        let turned = c.custom.and_then(|s| s.attr("custAng")).and_then(|a| a.parse::<f64>().ok()).map_or(0.0, |a| a / 60_000.0);
        let own = c.look;
        let mut pr = Vec::new();
        let mut room = None;
        if c.alg == "conn" {
            match links.link(n)? {
                link @ Link::Shape(..) => {
                    room = links::arrow_words(&link);
                    let Link::Shape(name, adjust, b, angle) = link else { return None };
                    if b[2] < 0.05 || b[3] < 0.05 {
                        return None;
                    }
                    let gds: Vec<El> = adjust.iter().map(|(k, v)| el("a:gd", &[("name", k), ("fmla", &format!("val {v}"))], Vec::new())).collect();
                    pr.push(xfrm("a:xfrm", &b, angle, [false; 2]));
                    pr.push(el("a:prstGeom", &[("prst", name)], vec![el("a:avLst", &[], gds)]));
                }
                Link::Own(name, b, angle) => {
                    pr.push(xfrm("a:xfrm", &b, angle, [false; 2]));
                    pr.push(el("a:prstGeom", &[("prst", &name)], vec![el("a:avLst", &[], Vec::new())]));
                }
                Link::Line(points, curved, heads) => pr.extend(self.line(&points, curved, heads)),
            }
        } else {
            let mut b = self.laid.at[n];
            if b[2] < 0.01 && b[3] < 0.01 {
                return None;
            }
            let shape = c.shape?;
            let quarter = links::quarter(shape);
            let by = shape.attr("rot").and_then(|r| r.parse::<f64>().ok()).unwrap_or(0.0);
            let room_in = links::text_room(self.tree, n, b[2], b[3]);
            let inner = [b[0] + room_in[0], b[1] + room_in[1], b[2] - room_in[0] - room_in[2], b[3] - room_in[1] - room_in[3]];
            if quarter != 0 {
                let (x, y) = (b[0] + b[2] / 2.0, b[1] + b[3] / 2.0);
                b = [x - b[3] / 2.0, y - b[2] / 2.0, b[3], b[2]];
            }
            b = slanted(b, by);
            let (name, mut adjust) = links::preset(shape);
            let mut by = by;
            if let Some((turn, sides)) = pyramid_sides(self.v, &self.laid.at, n) {
                (by, adjust) = (turn, sides);
            }
            let flag = |a: &str| c.custom.and_then(|s| s.attr(a)).is_some_and(|f| matches!(f, "1" | "true"));
            pr.push(xfrm("a:xfrm", &b, by + turned, [flag("custFlipHor"), flag("custFlipVert")]));
            let drawn = own.and_then(|o| o.els().find(|g| matches!(g.name.as_str(), "a:prstGeom" | "a:custGeom")));
            pr.push(drawn.cloned().unwrap_or_else(|| {
                let gds = adjust.iter().map(|(k, v)| el("a:gd", &[("name", k), ("fmla", &format!("val {v}"))], Vec::new())).collect();
                el("a:prstGeom", &[("prst", if name.is_empty() || name == "none" { "rect" } else { &name })], vec![el("a:avLst", &[], gds)])
            }));
            room = Some((inner, turned));
        }
        let bare = self.hidden(c) || kind.is_empty() || kind == "none";
        if bare {
            pr.extend([el("a:noFill", &[], Vec::new()), el("a:ln", &[], vec![el("a:noFill", &[], Vec::new())]), el("a:effectLst", &[], Vec::new())]);
        } else if let Some(own) = own {
            pr.extend(own.els().filter(|k| !matches!(k.name.as_str(), "a:xfrm" | "a:prstGeom" | "a:custGeom")).cloned());
        }
        let style = self.styled(n);
        if !bare {
            pr.extend(self.relief(n, &pr));
        }
        // the schema's order
        let rank = |e: &El| {
            [
                "a:xfrm",
                "a:custGeom",
                "a:prstGeom",
                "a:noFill",
                "a:solidFill",
                "a:gradFill",
                "a:blipFill",
                "a:pattFill",
                "a:grpFill",
                "a:ln",
                "a:effectLst",
                "a:effectDag",
                "a:scene3d",
                "a:sp3d",
            ]
            .iter()
            .position(|k| *k == e.name)
            .unwrap_or(99)
        };
        pr.sort_by_key(rank);
        let id = self.tree.data.points[c.point].id;
        let mut kids =
            vec![el("dsp:nvSpPr", &[], vec![el("dsp:cNvPr", &[("id", "0"), ("name", "")], Vec::new()), el("dsp:cNvSpPr", &[], Vec::new())]), el("dsp:spPr", &[], pr)];
        kids.extend(style);
        let words = if wordy { Some(n) } else { self.words_of(n) };
        if let (Some(k), Some((own, angle))) = (words, room) {
            let place = if k == n || c.alg == "conn" {
                (own, angle)
            } else {
                let b = self.laid.at[k];
                let [l, t, r, d] = links::text_room(self.tree, k, b[2], b[3]);
                ([b[0] + l, b[1] + t, b[2] - l - r, b[3] - t - d], angle)
            };
            let lying = f64::from(links::words_turned(self.tree, k)) * 90.0;
            let place = if lying == 0.0 {
                place
            } else {
                let b = place.0;
                ([b[0] + (b[2] - b[3]) / 2.0, b[1] + (b[3] - b[2]) / 2.0, b[3], b[2]], place.1 + lying)
            };
            if let Some(body) = self.body(k) {
                kids.push(body);
                kids.push(xfrm("dsp:txXfrm", &place.0, place.1, [false; 2]));
            }
        }
        Some(el("dsp:sp", &[("modelId", id), ("presName", c.name)], kids))
    }

    /// A line through points as a shape of its own.
    fn line(&self, points: &[(f64, f64)], curved: bool, heads: [bool; 2]) -> Vec<El> {
        let (x0, y0) = points.iter().fold((f64::MAX, f64::MAX), |(x, y), p| (x.min(p.0), y.min(p.1)));
        let (x1, y1) = points.iter().fold((f64::MIN, f64::MIN), |(x, y), p| (x.max(p.0), y.max(p.1)));
        let (w, h) = (x1 - x0, y1 - y0);
        let at = |p: &(f64, f64)| el("a:pt", &[("x", &emu(p.0 - x0)), ("y", &emu(p.1 - y0))], Vec::new());
        let mut path = vec![el("a:moveTo", &[], vec![at(&points[0])])];
        if curved && points.len() == 4 {
            path.push(el("a:cubicBezTo", &[], points[1..].iter().map(at).collect()));
        } else {
            path.extend(points[1..].iter().map(|p| el("a:lnTo", &[], vec![at(p)])));
        }
        let path = el("a:path", &[("w", &emu(w)), ("h", &emu(h)), ("fill", "none")], path);
        let mut out =
            vec![xfrm("a:xfrm", &[x0, y0, w, h], 0.0, [false; 2]), el("a:custGeom", &[], vec![el("a:avLst", &[], Vec::new()), el("a:pathLst", &[], vec![path])])];
        let ends: Vec<El> = [("a:headEnd", heads[0]), ("a:tailEnd", heads[1])].iter().filter(|h| h.1).map(|(n, _)| el(n, &[("type", "arrow")], Vec::new())).collect();
        if !ends.is_empty() {
            out.push(el("a:ln", &[], ends));
        }
        out
    }

    // ---- looks ----

    /// What a part of the looks says for the label of a box, or for one like it.
    fn labelled<'e>(&self, part: Option<&'e El>, n: usize) -> Option<&'e El> {
        let of = |name: &str| part?.children("dgm:styleLbl").find(|l| l.attr("name") == Some(name));
        let name = self.labels[n].as_str();
        let plain = name.trim_end_matches(|c: char| c.is_ascii_digit());
        of(name).or_else(|| of(&format!("{plain}1"))).or_else(|| of("node1"))
    }

    /// Which of the boxes of its label a box is, and how many there are.
    fn place(&self, n: usize) -> (usize, usize) {
        let given = |a: &str| self.tree.cells[n].custom.and_then(|s| s.attr(a)).and_then(|v| v.parse::<usize>().ok());
        if let (Some(at), Some(of)) = (given("presStyleIdx"), given("presStyleCnt"))
            && of > 0
        {
            return (at.min(of - 1), of);
        }
        let like: Vec<usize> = (0..self.labels.len())
            .filter(|k| self.labels[*k] == self.labels[n] && self.tree.cells[*k].shape.and_then(|s| s.attr("type")).is_some_and(|t| !t.is_empty()))
            .collect();
        (like.iter().position(|k| *k == n).unwrap_or(0), like.len().max(1))
    }

    /// The colour of a box from one of the lists of its label.
    fn color(&self, n: usize, list: &str) -> Option<El> {
        let list = self.labelled(self.parts.colors, n)?.child(list)?;
        let all: Vec<&El> = list.els().collect();
        let (at, of) = self.place(n);
        let last = all.len().checked_sub(1)?;
        if last == 0 {
            return Some(all[0].clone());
        }
        let t = match list.attr("meth").unwrap_or("span") {
            "repeat" => return Some(all[at % all.len()].clone()),
            "cycle" => {
                // there and back again
                let round = at as f64 / of as f64 * 2.0 * last as f64;
                if round > last as f64 { 2.0 * last as f64 - round } else { round }
            }
            _ => {
                if of > 1 {
                    at as f64 / (of - 1) as f64 * last as f64
                } else {
                    0.0
                }
            }
        };
        let (k, part) = ((t.floor() as usize).min(last), t.fract());
        if part < 1.0e-6 || k == last {
            return Some(all[k].clone());
        }
        let (a, b) = ((self.look)(all[k])?, (self.look)(all[k + 1])?);
        let (ha, hb) = (to_hsl(a), to_hsl(b));
        let mixed = [0, 1, 2].map(|i| ha[i] + (hb[i] - ha[i]) * part);
        let alpha = a[3] + (b[3] - a[3]) * part;
        let hex = to_rgb(mixed).map(|v| format!("{:02X}", (v * 255.0).round().clamp(0.0, 255.0) as u8)).concat();
        Some(el(
            "a:srgbClr",
            &[("val", &hex)],
            if alpha < 0.999 { vec![el("a:alpha", &[("val", &((alpha * 100_000.0).round() as i64).to_string())], Vec::new())] } else { Vec::new() },
        ))
    }

    /// The style of a box: what it takes from the theme, in the colours of its label.
    fn styled(&self, n: usize) -> Option<El> {
        let own = self.tree.cells[n].custom.and_then(|s| s.child("dgm:style"));
        let style = own.or_else(|| self.labelled(self.parts.style, n)?.child("dgm:style"))?;
        let refs = [("a:lnRef", "dgm:linClrLst"), ("a:fillRef", "dgm:fillClrLst"), ("a:effectRef", "dgm:effectClrLst"), ("a:fontRef", "dgm:txFillClrLst")];
        let kids = refs
            .iter()
            .filter_map(|(name, list)| {
                let mut e = style.child(name)?.clone();
                let plain = e.els().next().is_none_or(|c| c.name == "a:scrgbClr");
                if let Some(c) = self.color(n, list).filter(|_| plain || *name == "a:fontRef") {
                    e.kids = vec![Node::El(c)];
                }
                Some(e)
            })
            .collect();
        Some(el("dsp:style", &[], kids))
    }

    /// The light on a box and its edges raised.
    fn relief(&self, n: usize, have: &[El]) -> Vec<El> {
        let Some(l) = self.labelled(self.parts.style, n) else { return Vec::new() };
        [("dgm:scene3d", "a:scene3d"), ("dgm:sp3d", "a:sp3d")]
            .iter()
            .filter(|(_, to)| !have.iter().any(|h| h.name == *to))
            .filter_map(|(from, to)| {
                let mut e = l.child(from)?.clone();
                e.name = (*to).into();
                Some(e)
            })
            .collect()
    }

    // ---- words ----

    fn body(&self, n: usize) -> Option<El> {
        let paras = paragraphs(self.tree, n);
        if paras.iter().all(|p| p.runs.is_empty()) {
            return None;
        }
        let c = &self.tree.cells[n];
        let param = |name: &str| c.params.get(name).copied();
        let back = self.tree.var(n, "dir") == Some("rev");
        let listed = paras.iter().any(|p| p.level > 0);
        let align = if listed {
            param(if back { "shpTxRTLAlignCh" } else { "shpTxLTRAlignCh" }).unwrap_or(if back { "r" } else { "l" })
        } else {
            param(if back { "parTxRTLAlign" } else { "parTxLTRAlign" }).unwrap_or("ctr")
        };
        let anchor = if listed { param("txAnchorVertCh").unwrap_or("t") } else { param("txAnchorVert").unwrap_or("mid") };
        let middle = param(if listed { "txAnchorHorzCh" } else { "txAnchorHorz" }) == Some("ctr") && align != "ctr";
        let margin = |t: &'static str| emu(self.v.get(n, t).max(0.0));
        let (l, t, r, b) = (margin("lMarg"), margin("tMarg"), margin("rMarg"), margin("bMarg"));
        let pr = el(
            "a:bodyPr",
            &[
                ("spcFirstLastPara", "0"),
                ("vert", "horz"),
                ("wrap", "square"),
                ("lIns", &l),
                ("tIns", &t),
                ("rIns", &r),
                ("bIns", &b),
                ("numCol", "1"),
                ("spcCol", "1270"),
                (
                    "anchor",
                    match anchor {
                        "t" => "t",
                        "b" => "b",
                        _ => "ctr",
                    },
                ),
                ("anchorCtr", if middle { "1" } else { "0" }),
            ],
            vec![el("a:noAutofit", &[], Vec::new())],
        );
        let (first, then) = super::letters(self.tree, self.v, n);
        let mut kids = vec![pr, el("a:lstStyle", &[], Vec::new())];
        for p in &paras {
            let size = if p.first { first } else { then };
            let own = p.el.child("a:pPr");
            let mut attrs: Vec<(String, String)> =
                own.map(|o| o.attrs.iter().filter(|(k, _)| matches!(k.as_str(), "algn" | "rtl")).cloned().collect()).unwrap_or_default();
            let mut set = |k: &str, v: String| attrs.push((k.into(), v));
            let inward = if p.bullet { hang(size) } else { 0.0 };
            set("marL", emu(inward * p.level.max(1) as f64));
            set("indent", emu(-inward));
            set("lvl", p.level.min(8).to_string());
            if own.and_then(|o| o.attr("algn")).is_none() {
                set("algn", align.into());
            }
            let percent = |name: &str, v: &str| el(name, &[], vec![el("a:spcPct", &[("val", v)], Vec::new())]);
            let mut ppr = Vec::new();
            for (name, usual) in [("a:lnSpc", "90000"), ("a:spcBef", "0"), ("a:spcAft", if p.level == 0 { "35000" } else { "15000" })] {
                ppr.push(own.and_then(|o| o.child(name)).cloned().unwrap_or_else(|| percent(name, usual)));
            }
            let given: Vec<El> = own.map(|o| o.els().filter(|k| k.name.starts_with("a:bu")).cloned().collect()).unwrap_or_default();
            let says = given.iter().any(|k| matches!(k.name.as_str(), "a:buNone" | "a:buChar" | "a:buAutoNum" | "a:buBlip"));
            ppr.extend(given);
            if !says {
                ppr.push(if p.bullet { el("a:buChar", &[("char", "•")], Vec::new()) } else { el("a:buNone", &[], Vec::new()) });
            }
            let sized = |r: Option<&El>, name: &str| {
                let mut e = r.cloned().unwrap_or_else(|| el(name, &[], Vec::new()));
                e.name = name.into();
                if !p.by_hand || e.attr("sz").is_none() {
                    e.attrs.retain(|(k, _)| k != "sz");
                    e.attrs.push(("sz".into(), ((size * 100.0).round() as i64).to_string()));
                }
                e
            };
            let mut out = vec![El { name: "a:pPr".into(), attrs, kids: ppr.into_iter().map(Node::El).collect() }];
            for r in &p.runs {
                let mut e = r.el.clone();
                let rpr = sized(r.el.child("a:rPr"), "a:rPr");
                e.kids.retain(|k| !matches!(k, Node::El(k) if k.name == "a:rPr"));
                e.kids.insert(0, Node::El(rpr));
                out.push(e);
            }
            out.push(sized(p.el.child("a:endParaRPr"), "a:endParaRPr"));
            kids.push(el("a:p", &[], out));
        }
        Some(el("dsp:txBody", &[], kids))
    }
}

fn to_hsl([r, g, b, _]: [f64; 4]) -> [f64; 3] {
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let (l, d) = ((most + least) / 2.0, most - least);
    if d < 1.0e-9 {
        return [0.0, 0.0, l];
    }
    let s = if l > 0.5 { d / (2.0 - most - least) } else { d / (most + least) };
    let h = if most == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if most == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    [h / 6.0, s, l]
}

fn to_rgb([h, s, l]: [f64; 3]) -> [f64; 3] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let h = h.rem_euclid(1.0) * 6.0;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let [r, g, b] = match h as u8 {
        0 => [c, x, 0.0],
        1 => [x, c, 0.0],
        2 => [0.0, c, x],
        3 => [0.0, x, c],
        4 => [x, 0.0, c],
        _ => [c, 0.0, x],
    };
    let m = l - c / 2.0;
    [r + m, g + m, b + m]
}
