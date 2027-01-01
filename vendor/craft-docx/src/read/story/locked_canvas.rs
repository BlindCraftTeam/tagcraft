//! A DrawingML locked canvas (`lc:lockedCanvas`, ECMA-376 Part 1 §20.3.2.1): the shapes,
//! pictures and text Word 2007 writes in a drawing in compatibility mode (wordcraft#5060). It is a group
//! shape in the DrawingML namespace (`a:sp`, `a:pic`, `a:grpSp`, `a:cxnSp`, text in `a:txSp`), so
//! it is read as the `wpg:wgp` group the reader already knows: each member renamed into its
//! WordprocessingML drawing form, and its DrawingML text into `w:txbxContent` paragraphs.

use std::cell::RefCell;

use craft_wordmodel::numbering::{Level, Numbering};
use craft_wordmodel::props::{CharProps, TextColor};
use craft_wordmodel::section::NumFormat;

use super::{El, Node, Rgb, int};

/// Groups nested deeper than this are left out, as `group_members` does.
const MAX_NEST: usize = 8;
/// DrawingML's text size when neither the run nor the list style gives one (18 pt, in
/// hundredths of a point).
const DEFAULT_SZ: i64 = 1800;

/// TagCraft: what DrawingML text needs to become Word's.
pub(super) struct Text<'a> {
    /// Resolves its colours.
    pub theme: &'a [Rgb],
    /// How large it is drawn, against the sizes the file gives.
    pub scale: f64,
    /// Where the lists its bullets and numbers make are kept.
    pub lists: &'a RefCell<Numbering>,
}

/// The locked canvas `lc` as a `wpg:wgp` group.
pub(super) fn as_group(lc: &El, cx: &Text) -> El {
    let mut group = el("wpg:wgp", Vec::new(), members(lc, cx, 0));
    if (cx.scale - 1.0).abs() > 0.01 {
        scale_room(&mut group, cx.scale, 0);
    }
    group
}

/// TagCraft: the room between text and the sides of its box, `scale` times as large as given.
fn scale_room(e: &mut El, scale: f64, depth: usize) {
    if depth > crate::xml::MAX_DEPTH {
        return;
    }
    if e.name == "wps:bodyPr" {
        for (name, usual) in [("lIns", 91_440), ("tIns", 45_720), ("rIns", 91_440), ("bIns", 45_720)] {
            let given = e.attr(name).and_then(int).unwrap_or(usual);
            e.attrs.retain(|(n, _)| n != name);
            e.attrs.extend(attrs(&[(name, &((given as f64 * scale).round() as i64).to_string())]));
        }
    }
    for k in &mut e.kids {
        if let Node::El(k) = k {
            scale_room(k, scale, depth + 1);
        }
    }
}

/// TagCraft: a SmartArt diagram's saved drawing (`dsp:spTree`), `size` points large, as such a group.
pub(super) fn diagram(tree: &El, size: (f32, f32), cx: &Text) -> El {
    let emu = |v: f32| ((f64::from(v) * 12_700.0).round() as i64).to_string();
    let (w, h) = (emu(size.0), emu(size.1));
    let zero = [("x", "0"), ("y", "0")];
    let ext = [("cx", w.as_str()), ("cy", h.as_str())];
    let parts = [("a:off", zero), ("a:ext", ext), ("a:chOff", zero), ("a:chExt", ext)];
    let xfrm = el("a:xfrm", Vec::new(), parts.iter().map(|(n, a)| Node::El(el(n, attrs(a), Vec::new()))).collect());
    let mut kids = vec![Node::El(el("wpg:grpSpPr", Vec::new(), vec![Node::El(xfrm)]))];
    kids.extend(diagram_members(tree, cx, 0));
    el("wpg:wgp", Vec::new(), kids)
}

fn diagram_members(g: &El, cx: &Text, depth: usize) -> Vec<Node> {
    let mut out = Vec::new();
    for e in g.els() {
        match e.name.as_str() {
            "dsp:sp" => out.extend(diagram_shape(e, cx)),
            "dsp:grpSp" if depth < MAX_NEST => {
                let mut kids: Vec<Node> = e.child("dsp:grpSpPr").map(|p| Node::El(renamed(p, "wpg:grpSpPr"))).into_iter().collect();
                kids.extend(diagram_members(e, cx, depth + 1));
                out.push(Node::El(el("wpg:grpSp", Vec::new(), kids)));
            }
            _ => {}
        }
    }
    out
}

/// A diagram's shape, and its text: in the shape, or in the place of its own the file gives it.
fn diagram_shape(sp: &El, cx: &Text) -> Vec<Node> {
    let props = sp.child("dsp:spPr");
    let style = sp.child("dsp:style").map(|e| renamed(e, "wps:style"));
    let body = sp.child("dsp:txBody").filter(|b| b.children("a:p").any(|p| p.els().any(|r| r.child("a:t").is_some_and(|t| !t.text().trim().is_empty()))));
    let place = sp.child("dsp:txXfrm").filter(|_| body.is_some());
    let boxed = props.and_then(|p| p.child("a:prstGeom")).and_then(|g| g.attr("prst")).is_some_and(|p| p == "rect");
    let apart = place.filter(|t| !boxed || props.and_then(|p| p.child("a:xfrm")).is_none_or(|x| x.kids != t.kids || x.attr("rot") != t.attr("rot")));
    let mut kids: Vec<Node> = [
        sp.child("dsp:nvSpPr").and_then(|n| n.child("dsp:cNvPr")).map(|e| renamed(e, "wps:cNvPr")),
        props.map(|e| renamed(e, "wps:spPr")),
        style.clone(),
    ]
    .into_iter()
    .flatten()
    .map(Node::El)
    .collect();
    let Some(body) = body else { return vec![Node::El(el("wps:wsp", Vec::new(), kids))] };
    let Some(place) = apart else {
        kids.extend(text_box(body, cx));
        return vec![Node::El(el("wps:wsp", Vec::new(), kids))];
    };
    // A connector's text box may have a shape that draws nothing.
    let text = bare_box(Some(renamed(place, "a:xfrm")), style, Some(body), cx);
    vec![Node::El(el("wps:wsp", Vec::new(), kids)), Node::El(text)]
}

/// The members of DrawingML group `g`, in their WordprocessingML drawing form.
fn members(g: &El, cx: &Text, depth: usize) -> Vec<Node> {
    g.els()
        .filter_map(|e| match e.name.as_str() {
            "a:grpSpPr" => Some(renamed(e, "wpg:grpSpPr")),
            "a:grpSp" if depth < MAX_NEST => Some(el("wpg:grpSp", Vec::new(), members(e, cx, depth + 1))),
            "a:sp" => Some(shape(e, cx)),
            "a:cxnSp" => Some(connector(e)),
            "a:pic" => Some(picture(e)),
            "a:txSp" => Some(text_shape(e, cx)),
            _ => None,
        })
        .map(Node::El)
        .collect()
}

/// `a:sp` as `wps:wsp`: its name, properties and style, and its text as a text box's.
fn shape(sp: &El, cx: &Text) -> El {
    let nv = sp.child("a:nvSpPr");
    let mut kids: Vec<Node> = [
        nv.and_then(|n| n.child("a:cNvPr")).map(|e| renamed(e, "wps:cNvPr")),
        nv.and_then(|n| n.child("a:cNvSpPr")).map(|e| renamed(e, "wps:cNvSpPr")),
        sp.child("a:spPr").map(|e| renamed(e, "wps:spPr")),
        sp.child("a:style").map(|e| renamed(e, "wps:style")),
    ]
    .into_iter()
    .flatten()
    .map(Node::El)
    .collect();
    // The text sits in the shape's own rectangle (`a:useSpRect`); a text rectangle of its own
    // (`a:txSp/a:xfrm`) is not kept apart.
    if let Some(body) = sp.child("a:txSp").and_then(|t| t.child("a:txBody")) {
        kids.extend(text_box(body, cx));
    }
    el("wps:wsp", Vec::new(), kids)
}

/// A group's text shape (`a:txSp` as a member, text with no shape of its own) as a `wps:wsp` text
/// box without fill or outline at its own rectangle (`a:xfrm`).
fn text_shape(tx: &El, cx: &Text) -> El {
    bare_box(tx.child("a:xfrm").cloned(), None, tx.child("a:txBody"), cx)
}

/// A text box at `xfrm` that draws nothing but its text; `style` colours it.
fn bare_box(xfrm: Option<El>, style: Option<El>, body: Option<&El>, cx: &Text) -> El {
    let none = || Node::El(el("a:noFill", Vec::new(), Vec::new()));
    let geometry = el("a:prstGeom", attrs(&[("prst", "rect")]), vec![Node::El(el("a:avLst", Vec::new(), Vec::new()))]);
    let mut sp_pr: Vec<Node> = xfrm.map(Node::El).into_iter().collect();
    sp_pr.extend([Node::El(geometry), none(), Node::El(el("a:ln", Vec::new(), vec![none()])), Node::El(el("a:effectLst", Vec::new(), Vec::new()))]);
    let mut kids = vec![Node::El(el("wps:cNvSpPr", attrs(&[("txBox", "1")]), Vec::new())), Node::El(el("wps:spPr", Vec::new(), sp_pr))];
    kids.extend(style.map(Node::El));
    if let Some(body) = body {
        kids.extend(text_box(body, cx));
    }
    el("wps:wsp", Vec::new(), kids)
}

/// DrawingML text body `body` as a text box's content and body properties.
fn text_box(body: &El, cx: &Text) -> Vec<Node> {
    let content = el("w:txbxContent", Vec::new(), paragraphs(body, cx));
    let mut kids = vec![Node::El(el("wps:txbx", Vec::new(), vec![Node::El(content)]))];
    if let Some(bp) = body.child("a:bodyPr") {
        kids.push(Node::El(renamed(bp, "wps:bodyPr")));
    }
    kids
}

/// `a:cxnSp` as a `wps:wsp` line. Its glued ends name shapes by the canvas's own ids, which
/// aren't the document's, so they are left out.
fn connector(cx: &El) -> El {
    let kids = [
        cx.child("a:nvCxnSpPr").and_then(|n| n.child("a:cNvPr")).map(|e| renamed(e, "wps:cNvPr")),
        cx.child("a:spPr").map(|e| renamed(e, "wps:spPr")),
        cx.child("a:style").map(|e| renamed(e, "wps:style")),
    ];
    el("wps:wsp", Vec::new(), kids.into_iter().flatten().map(Node::El).collect())
}

/// `a:pic` as `pic:pic`.
fn picture(pic: &El) -> El {
    let nv = pic.child("a:nvPicPr").and_then(|n| n.child("a:cNvPr")).map(|e| el("pic:nvPicPr", Vec::new(), vec![Node::El(renamed(e, "pic:cNvPr"))]));
    let kids = [nv, pic.child("a:blipFill").map(|e| renamed(e, "pic:blipFill")), pic.child("a:spPr").map(|e| renamed(e, "pic:spPr"))];
    el("pic:pic", Vec::new(), kids.into_iter().flatten().map(Node::El).collect())
}

/// The paragraphs of DrawingML text body `body` as `w:p`s. DrawingML text has no space before
/// or after a paragraph and single lines unless it says so, so each says it rather than taking the
/// document's defaults.
fn paragraphs(body: &El, cx: &Text) -> Vec<Node> {
    // TagCraft: text made to fit its shape is drawn smaller, and its lines closer.
    let fit = body.child("a:bodyPr").and_then(|b| b.child("a:normAutofit"));
    let part = |n: &str| fit.and_then(|f| f.attr(n)).and_then(percent);
    let closer = part("lnSpcReduction").unwrap_or(0.0).clamp(0.0, 0.9);
    let cx = &Text { scale: cx.scale * part("fontScale").unwrap_or(1.0).clamp(0.1, 1.0), ..*cx };
    let mut open = OpenList::default();
    body.children("a:p")
        .map(|p| {
            // A paragraph's properties default to the list style's for its level (`lvl`, 0–8),
            // then to the list style's defaults (`a:defPPr`), property by property; a run's to its
            // paragraph's own (`a:pPr/a:defRPr`), then to those two's.
            let ppr_el = p.child("a:pPr");
            let level = ppr_el.and_then(|pp| pp.attr("lvl")).and_then(|v| v.trim().parse::<u8>().ok()).filter(|l| *l <= 8).unwrap_or(0);
            let list_style = body.child("a:lstStyle");
            let paragraph_styles: Vec<&El> =
                [ppr_el, list_style.and_then(|l| l.child(&format!("a:lvl{}pPr", level + 1))), list_style.and_then(|l| l.child("a:defPPr"))]
                    .into_iter()
                    .flatten()
                    .collect();
            let defaults: Vec<&El> = paragraph_styles.iter().filter_map(|pp| pp.child("a:defRPr")).collect();
            let defaults = defaults.as_slice();
            let mut ppr = spacing(p, &paragraph_styles, defaults, closer, cx);
            // TagCraft: its bullet or number looks as its first letters do.
            let first = p.els().find(|r| matches!(r.name.as_str(), "a:r" | "a:fld")).map(|r| run_props(r.child("a:rPr"), defaults, cx));
            let listed = first.as_ref().and_then(|r| list(&paragraph_styles, level, r, &mut open, cx));
            if let Some((id, at)) = listed {
                let kids = [("w:ilvl", at.to_string()), ("w:numId", id.to_string())];
                ppr.insert(0, Node::El(el("w:numPr", Vec::new(), kids.iter().map(|(n, v)| Node::El(el(n, attrs(&[("w:val", v)]), Vec::new()))).collect())));
            } else if first.is_some() {
                open = OpenList::default();
            }
            let jc = match paragraph_styles.iter().find_map(|pp| pp.attr("algn")) {
                Some("ctr") => Some("center"),
                Some("r") => Some("right"),
                Some("just") => Some("both"),
                Some("dist") => Some("distribute"),
                Some("l") => Some("left"),
                _ => None,
            };
            if let Some(jc) = jc {
                ppr.push(Node::El(el("w:jc", attrs(&[("w:val", jc)]), Vec::new())));
            }
            // The paragraph mark's own size and font (`a:endParaRPr`), which an empty one's
            // height follows.
            let mark = first.filter(|_| listed.is_some()).map(|mut r| {
                r.kids.retain(|k| !matches!(k, Node::El(e) if matches!(e.name.as_str(), "w:u" | "w:strike" | "w:dstrike" | "w:vertAlign")));
                r
            });
            ppr.push(Node::El(mark.unwrap_or_else(|| run_props(p.child("a:endParaRPr"), defaults, cx))));
            let mut kids = vec![Node::El(el("w:pPr", Vec::new(), ppr))];
            for r in p.els() {
                let text = match r.name.as_str() {
                    "a:r" | "a:fld" => Node::El(el(
                        "w:t",
                        attrs(&[("xml:space", "preserve")]),
                        vec![Node::Text(r.child("a:t").map(|t| t.text()).unwrap_or_default())],
                    )),
                    "a:br" => Node::El(el("w:br", Vec::new(), Vec::new())),
                    _ => continue,
                };
                let rpr = run_props(r.child("a:rPr"), defaults, cx);
                kids.push(Node::El(el("w:r", Vec::new(), vec![Node::El(rpr), text])));
            }
            Node::El(el("w:p", Vec::new(), kids))
        })
        .collect()
}

/// A DrawingML run's properties (`a:rPr`, each falling back on the first of `defaults`, the
/// `a:defRPr`s in order, that gives it) as `w:rPr`: font, size, bold, italic, underline,
/// strikethrough, caps, baseline and colour.
fn run_props(rpr: Option<&El>, defaults: &[&El], cx: &Text) -> El {
    let get = |n: &str| rpr.and_then(|r| r.attr(n)).or_else(|| defaults.iter().find_map(|d| d.attr(n)));
    let child = |n: &str| rpr.and_then(|r| r.child(n)).or_else(|| defaults.iter().find_map(|d| d.child(n)));
    // On, off (kept, so the document's style doesn't turn it back on), or not given.
    let toggle = |n: &str| match get(n) {
        Some("1" | "true") => Some(true),
        Some("0" | "false") => Some(false),
        _ => None,
    };
    let mut kids = Vec::new();
    let mut push = |name: &str, a: &[(&str, &str)]| kids.push(Node::El(el(name, attrs(a), Vec::new())));
    // Theme fonts (`+mn-lt`) are left to the document's.
    let face = |n: &str| child(n).and_then(|f| f.attr("typeface")).filter(|t| !t.is_empty() && !t.starts_with('+'));
    let mut fonts = Vec::new();
    if let Some(f) = face("a:latin") {
        fonts.extend([("w:ascii", f), ("w:hAnsi", f)]);
    }
    if let Some(f) = face("a:ea") {
        fonts.push(("w:eastAsia", f));
    }
    if let Some(f) = face("a:cs") {
        fonts.push(("w:cs", f));
    }
    if !fonts.is_empty() {
        push("w:rFonts", &fonts);
    }
    for (drawingml, word) in [("b", "w:b"), ("i", "w:i")] {
        match toggle(drawingml) {
            Some(true) => push(word, &[]),
            Some(false) => push(word, &[("w:val", "0")]),
            None => {}
        }
    }
    match get("cap") {
        Some("all") => push("w:caps", &[]),
        Some("small") => push("w:smallCaps", &[]),
        _ => {}
    }
    match get("strike") {
        Some("sngStrike") => push("w:strike", &[]),
        Some("dblStrike") => push("w:dstrike", &[]),
        _ => {}
    }
    match get("u") {
        None | Some("none") => {}
        Some("dbl") => push("w:u", &[("w:val", "double")]),
        Some(_) => push("w:u", &[("w:val", "single")]),
    }
    match get("baseline").and_then(|v| v.trim().parse::<i64>().ok()) {
        Some(b) if b > 0 => push("w:vertAlign", &[("w:val", "superscript")]),
        Some(b) if b < 0 => push("w:vertAlign", &[("w:val", "subscript")]),
        _ => {}
    }
    if let Some(rgb) = child("a:solidFill").and_then(|f| crate::read::drawing_color::color(f, cx.theme)) {
        push("w:color", &[("w:val", &rgb.hex())]);
    }
    // Hundredths of a point into half-points, within Word's 1–1638 pt.
    let sz = get("sz").and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(DEFAULT_SZ).clamp(100, 163_800);
    let sz = ((sz as f64 * cx.scale / 50.0).round() as i64).max(2);
    let sz = sz.to_string();
    push("w:sz", &[("w:val", &sz)]);
    push("w:szCs", &[("w:val", &sz)]);
    // WordArt's outline, shadow, glow and reflection, as Word 2010 writes them in `w:rPr`.
    kids.extend(text_effects(child("a:ln"), child("a:effectLst"), cx.theme).into_iter().map(Node::El));
    el("w:rPr", Vec::new(), kids)
}

/// TagCraft: a DrawingML percentage: 1000ths of a percent, or a number with its sign.
fn percent(v: &str) -> Option<f64> {
    let v = v.trim();
    let part = match v.strip_suffix('%') {
        Some(v) => v.trim().parse::<f64>().ok()? / 100.0,
        None => v.parse::<f64>().ok()? / 100_000.0,
    };
    part.is_finite().then_some(part)
}

/// TagCraft: how paragraph `p` stands: its list (`w:numPr`), the space round it and between its lines
/// (`closer` by that much), and its indents. What it leaves out is `styles`', the nearest first.
fn spacing(p: &El, styles: &[&El], defaults: &[&El], closer: f64, cx: &Text) -> Vec<Node> {
    let runs = p.els().filter(|r| matches!(r.name.as_str(), "a:r" | "a:fld")).filter_map(|r| r.child("a:rPr"));
    let sizes = runs.chain(p.child("a:endParaRPr")).chain(defaults.iter().copied()).filter_map(|r| r.attr("sz")).filter_map(int);
    // Percentages of space are of a line of its letters.
    let line = sizes.max().unwrap_or(DEFAULT_SZ).clamp(100, 163_800) as f64 / 100.0 * cx.scale * 1.2;
    let given = |n: &str| styles.iter().find_map(|s| s.child(n));
    let points = |e: &El| e.child("a:spcPts").and_then(|v| v.attr("val")).and_then(int).map(|v| (v as f64 / 100.0).clamp(0.0, 1584.0) * cx.scale);
    let part = |e: &El| e.child("a:spcPct").and_then(|v| v.attr("val")).and_then(percent).map(|v| v.clamp(0.0, 132.0));
    let twips = |v: f64| ((v * 20.0).round() as i64).to_string();
    let room = |n: &str| twips(given(n).and_then(|e| points(e).or_else(|| part(e).map(|v| v * line))).unwrap_or(0.0));
    let (before, after) = (room("a:spcBef"), room("a:spcAft"));
    let (apart, rule) = match given("a:lnSpc").map(|e| (points(e), part(e))) {
        Some((Some(pt), _)) => (twips(pt), "exact"),
        Some((None, Some(v))) => (((v - closer).max(0.1) * 240.0).round().to_string(), "auto"),
        _ => (((1.0 - closer) * 240.0).round().to_string(), "auto"),
    };
    let (left, first) = indents(styles, cx);
    let mut out = Vec::new();
    out.push(Node::El(el("w:spacing", attrs(&[("w:before", &before), ("w:after", &after), ("w:line", &apart), ("w:lineRule", rule)]), Vec::new())));
    if (left, first) != (0.0, 0.0) {
        let (start, by) = (twips(left), twips(first.abs()));
        out.push(Node::El(el("w:ind", attrs(&[("w:left", &start), (if first < 0.0 { "w:hanging" } else { "w:firstLine" }, &by)]), Vec::new())));
    }
    out
}

/// TagCraft: a paragraph's left and first line indents, in points.
fn indents(styles: &[&El], cx: &Text) -> (f64, f64) {
    let measure = |n: &str| styles.iter().find_map(|s| s.attr(n)).and_then(int).map_or(0.0, |v| (v as f64 / 12_700.0).clamp(-1584.0, 1584.0) * cx.scale);
    (measure("marL"), measure("indent"))
}

/// TagCraft: the list a text's last paragraphs were in.
#[derive(Default)]
struct OpenList {
    /// Its number and its definition's, once it has one.
    ids: Option<(u32, u32)>,
    /// The paragraph level its first level stands for: a diagram's bullets often start at the second.
    top: u8,
    /// Its levels, as far as paragraphs have given them.
    levels: Vec<Option<Level>>,
}

/// TagCraft: how an `a:buAutoNum` numbers: the kind of its numbers, what stands round them (`%1`
/// is the number), and the first.
pub(in crate::read) fn auto_number(mark: &El) -> (NumFormat, &'static str, u32) {
    let kind = mark.attr("type").unwrap_or("arabicPeriod");
    let format = match kind {
        k if k.starts_with("alphaLc") => NumFormat::LowerLetter,
        k if k.starts_with("alphaUc") => NumFormat::UpperLetter,
        k if k.starts_with("romanLc") => NumFormat::LowerRoman,
        k if k.starts_with("romanUc") => NumFormat::UpperRoman,
        _ => NumFormat::Decimal,
    };
    let text = match kind {
        k if k.ends_with("ParenBoth") => "(%1)",
        k if k.ends_with("ParenR") => "%1)",
        k if k.ends_with("Period") => "%1.",
        _ => "%1",
    };
    (format, text, mark.attr("startAt").and_then(int).map_or(1, |v| v.clamp(1, 32_767) as u32))
}

/// TagCraft: the document list and its level for a paragraph of level `depth` with the bullet or number
/// that `styles` give, its first letters being `run`'s. `None` for a paragraph with neither.
fn list(styles: &[&El], depth: u8, run: &El, open: &mut OpenList, cx: &Text) -> Option<(u32, u8)> {
    let (left, first) = indents(styles, cx);
    let given = |names: &[&str]| styles.iter().find_map(|s| s.els().find(|e| names.contains(&e.name.as_str())));
    let mark = given(&["a:buNone", "a:buChar", "a:buAutoNum", "a:buBlip"])?;
    let (format, text, start) = match mark.name.as_str() {
        "a:buChar" => (NumFormat::Bullet, mark.attr("char")?.chars().take(4).collect::<String>(), 1),
        // A picture for a bullet: a dot.
        "a:buBlip" => (NumFormat::Bullet, "\u{2022}".to_string(), 1),
        "a:buAutoNum" => {
            let (format, text, start) = auto_number(mark);
            (format, text.to_string(), start)
        }
        _ => return None,
    };
    let letters = run.child("w:sz").and_then(|s| s.attr("w:val")).and_then(|v| v.parse::<f64>().ok()).unwrap_or(2.0) / 2.0;
    let size = given(&["a:buSzTx", "a:buSzPct", "a:buSzPts"]).and_then(|s| match s.name.as_str() {
        "a:buSzPct" => Some(percent(s.attr("val")?)?.clamp(0.25, 4.0) * letters),
        "a:buSzPts" => Some(int(s.attr("val")?)? as f64 / 100.0 * cx.scale),
        _ => None,
    });
    let chr = CharProps {
        font: given(&["a:buFont"]).and_then(|f| f.attr("typeface")).filter(|f| !f.is_empty() && !f.starts_with('+')).map(|f| f.chars().take(100).collect()),
        color: given(&["a:buClr"]).and_then(|c| crate::read::drawing_color::color(c, cx.theme)).map(TextColor::Rgb),
        size: size.map(|s| s.clamp(1.0, 1638.0) as f32),
        ..CharProps::default()
    };
    let level = Level { start, format, text, indent: left as f32, hanging: -first as f32, chr, ..Level::default() };
    let mut lists = cx.lists.borrow_mut();
    // One list as long as its levels look the same.
    let at = depth.checked_sub(open.top).filter(|_| open.ids.is_some());
    let fits = at.filter(|&at| open.levels.get(usize::from(at)).and_then(Option::as_ref).is_none_or(|l| *l == level));
    let (id, at) = match (open.ids, fits) {
        (Some((id, definition)), Some(at)) => {
            let known = &mut lists.abstracts.iter_mut().find(|a| a.id == definition)?.levels;
            let n = usize::from(at);
            if known.len() <= n {
                known.resize(n + 1, Level::default());
                open.levels.resize(n + 1, None);
            }
            *known.get_mut(n)? = level.clone();
            (id, at)
        }
        _ => {
            let id = lists.try_add_levels(Some(DIAGRAM_LIST.into()), vec![level.clone()]).ok()?;
            *open = OpenList { ids: Some((id, lists.num(id)?.abstract_id)), top: depth, levels: vec![None] };
            (id, 0)
        }
    };
    *open.levels.get_mut(usize::from(at))? = Some(level);
    Some((id, at))
}

/// The name of the lists made for a drawing's own bullets.
const DIAGRAM_LIST: &str = "tagcraft:drawing";

/// A DrawingML run's text outline (`a:ln`) and effects (`a:effectLst`: outer shadow, glow,
/// reflection) as the `w14:` run properties ([MS-DOCX] §2.6.1) the run reader takes for WordArt.
/// Colours are resolved here, theme and modifiers included, into a `w14:srgbClr` with its
/// transparency. Lengths (EMUs), angles and percentages carry over as they are.
fn text_effects(ln: Option<&El>, fx: Option<&El>, theme: &[Rgb]) -> Vec<El> {
    let color = |e: &El| -> Option<Node> {
        let (rgb, transparency) = crate::read::drawing_color::color_alpha(e, theme, None)?;
        let alpha = ((transparency.clamp(0.0, 100.0) * 1000.0).round() as i64).to_string();
        let kids = if transparency > 0.0 { vec![Node::El(el("w14:alpha", attrs(&[("w14:val", &alpha)]), Vec::new()))] } else { Vec::new() };
        Some(Node::El(el("w14:srgbClr", attrs(&[("w14:val", &rgb.hex())]), kids)))
    };
    // The attributes `names` of `e`, under the `w14:` prefix.
    let copied = |e: &El, names: &[&str]| -> Vec<(String, String)> {
        names.iter().filter_map(|n| e.attr(n).map(|v| (format!("w14:{n}"), v.to_string()))).collect()
    };
    let mut out = Vec::new();
    if let Some(ln) = ln
        && ln.child("a:solidFill").and_then(color).or_else(|| ln.child("a:gradFill").map(|g| Node::El(g.clone()))).is_some()
    {
        // TagCraft: with its fade, dashes and corners.
        out.push(as_word(ln, "w14:textOutline", &|e| color(e)));
    }
    for e in fx.into_iter().flat_map(|f| f.els()) {
        match e.name.as_str() {
            "a:outerShdw" => out.push(el("w14:shadow", copied(e, &["blurRad", "dist", "dir"]), color(e).into_iter().collect())),
            "a:glow" => out.push(el("w14:glow", copied(e, &["rad"]), color(e).into_iter().collect())),
            "a:reflection" => out.push(el("w14:reflection", copied(e, &["blurRad", "stA", "endPos", "dist"]), Vec::new())),
            _ => {}
        }
    }
    out
}

/// TagCraft: DrawingML's `e` as Word's `name`, whose parts have the same names there; `color` gives the
/// colour in one that holds a colour.
fn as_word(e: &El, name: &str, color: &dyn Fn(&El) -> Option<Node>) -> El {
    let given = e.attrs.iter().map(|(k, v)| (format!("w14:{k}"), v.clone())).collect();
    let kids = match e.name.as_str() {
        "a:solidFill" | "a:gs" => color(e).into_iter().collect(),
        _ => e.els().filter_map(|k| Some(Node::El(as_word(k, &format!("w14:{}", k.name.strip_prefix("a:")?), color)))).collect(),
    };
    el(name, given, kids)
}

fn el(name: &str, attrs: Vec<(String, String)>, kids: Vec<Node>) -> El {
    El { name: name.to_string(), attrs, kids }
}

fn attrs(a: &[(&str, &str)]) -> Vec<(String, String)> {
    a.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

/// `e` under another name, with its attributes and children.
fn renamed(e: &El, name: &str) -> El {
    El { name: name.to_string(), ..e.clone() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use craft_wordmodel::THEME_COLORS;

    fn made(scale: f64, sp: &str) -> (El, Numbering) {
        let ns = r#"xmlns:dsp="http://schemas.microsoft.com/office/drawing/2008/diagram" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main""#;
        let tree = crate::xml::parse(format!("<dsp:spTree {ns}>{sp}</dsp:spTree>").as_bytes()).unwrap();
        let lists = RefCell::new(Numbering::default());
        let group = diagram(&tree, (100.0, 50.0), &Text { theme: &THEME_COLORS, scale, lists: &lists });
        (group, lists.into_inner())
    }

    const BOX: &str = r#"<a:off x="0" y="0"/><a:ext cx="1270000" cy="635000"/>"#;

    #[test]
    fn a_diagrams_bullets_and_numbers_are_lists_and_its_text_keeps_its_spacing() {
        let p = |mark: &str| format!(r#"<a:p><a:pPr lvl="1" marL="127000" indent="-63500"><a:lnSpc><a:spcPct val="90000"/></a:lnSpc><a:spcAft><a:spcPts val="600"/></a:spcAft>{mark}</a:pPr><a:r><a:rPr sz="2000"/><a:t>x</a:t></a:r></a:p>"#);
        let (dot, number) = (p(r#"<a:buChar char="&#8226;"/>"#), p(r#"<a:buAutoNum type="alphaLcParenBoth" startAt="3"/>"#));
        let (group, lists) = made(
            0.5,
            &format!(
                r#"<dsp:sp><dsp:spPr><a:xfrm>{BOX}</a:xfrm><a:prstGeom prst="rect"/></dsp:spPr><dsp:txBody><a:bodyPr><a:normAutofit lnSpcReduction="10000"/></a:bodyPr>{dot}{dot}{number}<a:p/></dsp:txBody><dsp:txXfrm>{BOX}</dsp:txXfrm></dsp:sp>"#
            ),
        );
        assert_eq!(group.children("wps:wsp").count(), 1, "text in the shape's own box stays in it");
        assert_eq!(lists.nums.len(), 2, "the bullets are one list");
        let level = &lists.abstracts[1].levels[0];
        assert_eq!((level.format, level.text.as_str(), level.start, level.indent, level.hanging), (NumFormat::LowerLetter, "(%1)", 3, 5.0, 2.5));
        let text = group.find("w:txbxContent").unwrap();
        let first = text.child("w:p").and_then(|p| p.child("w:pPr")).unwrap();
        let of = |n: &str, a: &str| first.child(n).and_then(|e| e.attr(a)).map(str::to_string);
        // 6 points after and 20 point letters, at half their size; lines 90 percent apart less 10
        assert_eq!([of("w:spacing", "w:after"), of("w:spacing", "w:line"), of("w:ind", "w:left"), of("w:ind", "w:hanging")].map(Option::unwrap), ["60", "192", "100", "50"]);
        assert_eq!(text.find("w:sz").and_then(|s| s.attr("w:val")).map(str::to_string).as_deref(), Some("20"));
        assert!(text.children("w:p").last().unwrap().find("w:numPr").is_none(), "an empty paragraph shows no bullet");
    }

    #[test]
    fn a_diagrams_numbers_count_on_and_its_inner_bullets_are_a_level_of_the_same_list() {
        let p = |level: u8, mark: &str| format!(r#"<a:p><a:pPr lvl="{level}">{mark}</a:pPr><a:r><a:rPr sz="2000" u="sng"><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></a:rPr><a:t>x</a:t></a:r></a:p>"#);
        let (number, dot) = (p(1, r#"<a:buAutoNum type="arabicPeriod"/>"#), p(2, r#"<a:buSzPct val="50000"/><a:buChar char="-"/>"#));
        let plain = p(1, "<a:buNone/>");
        let (group, lists) = made(1.0, &format!(r#"<dsp:sp><dsp:spPr><a:xfrm>{BOX}</a:xfrm></dsp:spPr><dsp:txBody><a:bodyPr/>{number}{dot}{number}{plain}{number}</dsp:txBody></dsp:sp>"#));
        let text = group.find("w:txbxContent").unwrap();
        let of = |p: &El, n: &str| p.find(n).and_then(|e| e.attr("w:val")).map(str::to_string);
        let at: Vec<_> = text.children("w:p").map(|p| of(p, "w:numId").zip(of(p, "w:ilvl"))).collect();
        let pair = |a: &str, b: &str| Some((a.to_string(), b.to_string()));
        assert_eq!(at, [pair("1", "0"), pair("1", "1"), pair("1", "0"), None, pair("2", "0")]);
        assert_eq!(lists.abstracts[0].levels[1].chr.size, Some(10.0), "half as large as its letters");
        let mark = text.child("w:p").and_then(|p| p.child("w:pPr")).and_then(|p| p.child("w:rPr")).unwrap();
        assert_eq!(mark.child("w:color").and_then(|c| c.attr("w:val")), Some("FF0000"), "a number has its letters' colour");
        assert!(mark.child("w:u").is_none(), "and not their underline");
    }

    #[test]
    fn text_with_a_place_of_its_own_is_a_box_there() {
        let (group, _) = made(
            1.0,
            &format!(
                r#"<dsp:sp><dsp:spPr><a:xfrm>{BOX}</a:xfrm><a:prstGeom prst="chevron"/></dsp:spPr><dsp:txBody><a:bodyPr/><a:p><a:r><a:t>Step</a:t></a:r></a:p></dsp:txBody><dsp:txXfrm rot="60000"><a:off x="5" y="6"/><a:ext cx="7" cy="8"/></dsp:txXfrm></dsp:sp>"#
            ),
        );
        let [shape, text] = group.children("wps:wsp").collect::<Vec<_>>()[..] else { panic!("two") };
        assert!(shape.find("w:t").is_none());
        let place = text.child("wps:spPr").and_then(|p| p.child("a:xfrm")).unwrap();
        assert_eq!((place.attr("rot"), place.child("a:off").and_then(|o| o.attr("x"))), (Some("60000"), Some("5")));
        assert_eq!(text.find("w:t").map(|t| t.text()).as_deref(), Some("Step"));
    }
}
