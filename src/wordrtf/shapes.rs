//! Shapes of a rich text file, whose settings have the names of Office's own drawing format, written
//! as the older shapes of a .docx (VML), which that format became.

use super::story::Story;
use super::tables::{Line, escaped};
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Shape {
    /// The setting being read.
    pub name: String,
    pub set: BTreeMap<String, String>,
    /// Its text, as paragraphs.
    pub text: Option<String>,
    /// Left, top, right and bottom in twentieths of a point.
    pub at: [i32; 4],
    pub across: &'static str,
    pub down: &'static str,
    pub wrap: i32,
    pub sides: i32,
    pub behind: bool,
    pub z: i32,
    pub group: bool,
    /// The points of a drawing of Word 6.
    pub points: Vec<(i32, i32)>,
    pub members: Vec<Shape>,
    /// Pictures it shows: the name of the setting and the picture's number.
    pub pictures: BTreeMap<String, String>,
}

/// The line an element `w:bdr` written here says.
pub fn line_of(xml: &str) -> Line {
    let of = |name: &str| xml.split(&format!(r#"w:{name}=""#)).nth(1).and_then(|v| v.split('"').next()).unwrap_or("");
    let kind = super::words::LINES.iter().find(|(_, k)| *k == of("val")).map_or("", |(_, k)| k);
    let num = |name: &str| of(name).parse::<f32>().unwrap_or(0.0);
    Line { kind, width: (num("sz") * 2.5) as i32, space: (num("space") * 20.0) as i32, ..Line::default() }
}

impl Shape {
    /// Makes the points of a drawing of Word 6 what later ones say.
    fn settle(&mut self) {
        let p = std::mem::take(&mut self.points);
        if self.num("shapeType") == Some(20) {
            if let [a, b, ..] = p[..] {
                for (name, on) in [("fFlipH", a.0 > b.0), ("fFlipV", a.1 > b.1)] {
                    self.set.insert(name.into(), u8::from(on).to_string());
                }
            }
        } else if p.len() > 1 {
            let (x, y) = (p.iter().map(|p| p.0), p.iter().map(|p| p.1));
            for (name, v) in [("geoLeft", x.clone().min()), ("geoTop", y.clone().min()), ("geoRight", x.max()), ("geoBottom", y.max())] {
                self.set.insert(name.into(), v.unwrap_or(0).to_string());
            }
            // They count from the drawing's own corner, which need not be the first of them.
            let of = |s: &Shape, n: &str| s.num(n).unwrap_or(0) as i32;
            let [l, t, r, b] = ["geoLeft", "geoTop", "geoRight", "geoBottom"].map(|n| of(self, n));
            self.at = [self.at[0] + l, self.at[1] + t, self.at[0] + r, self.at[1] + b];
            let all: String = p.iter().map(|(x, y)| format!(";({x},{y})")).collect();
            self.set.insert("pVerticies".into(), format!("8;{}{all}", p.len()));
            self.set.insert("shapeType".into(), "0".into());
        }
    }

    fn num(&self, name: &str) -> Option<i64> {
        self.set.get(name)?.trim().parse().ok()
    }

    fn on(&self, name: &str, usual: bool) -> bool {
        self.num(name).map_or(usual, |v| v != 0)
    }

    fn color(&self, name: &str) -> Option<String> {
        let v = self.num(name).filter(|v| (0..=0xFF_FFFF).contains(v))?;
        Some(format!("#{:02x}{:02x}{:02x}", v & 255, v >> 8 & 255, v >> 16 & 255))
    }

    /// A number of 65536ths as a fraction.
    fn part(&self, name: &str) -> Option<f64> {
        Some(self.num(name)? as f64 / 65_536.0)
    }

    fn points(&self, name: &str) -> Option<f64> {
        Some(self.num(name)? as f64 / 12_700.0)
    }

    /// The numbers of a list (`8;4;(0,0);…`), without its size and that of each entry.
    fn list(&self, name: &str) -> Vec<i64> {
        let Some(v) = self.set.get(name) else { return Vec::new() };
        let numbers = v.split(|c: char| !c.is_ascii_digit() && c != '-').filter(|n| !n.is_empty()).filter_map(|n| n.parse().ok());
        numbers.skip(2).take(100_000).collect()
    }

    /// The path of a shape someone drew, in VML's words.
    fn path(&self) -> Option<String> {
        let points = self.list("pVerticies");
        let mut at = points.as_chunks::<2>().0.iter();
        if at.len() == 0 {
            return None;
        }
        let steps = self.list("pSegmentInfo");
        let mut x = String::new();
        let mut take = |x: &mut String, letter: char, n: usize| {
            for k in 0..n {
                let Some([a, b]) = at.next() else { return };
                if k == 0 {
                    x.push(letter);
                } else {
                    x.push(',');
                }
                x.push_str(&format!("{a},{b}"));
            }
        };
        if steps.is_empty() {
            // Its kind of path: 0 lines, 1 lines closed, 2 curves, 3 curves closed.
            let kind = self.num("shapePath").unwrap_or(1);
            take(&mut x, 'm', 1);
            take(&mut x, if kind >= 2 { 'c' } else { 'l' }, points.len());
            if kind == 1 || kind == 3 {
                x.push('x');
            }
            return Some(x + "e");
        }
        for s in steps {
            let n = (s & 0x1FFF) as usize;
            match s >> 13 & 7 {
                0 => take(&mut x, 'l', n.max(1)),
                1 => take(&mut x, 'c', n.max(1) * 3),
                2 => take(&mut x, 'm', 1),
                3 => x.push('x'),
                4 => x.push('e'),
                5 => match s >> 8 & 0x1F {
                    0xA => x.push_str("nf"),
                    0xB => x.push_str("ns"),
                    _ => {}
                },
                _ => {}
            }
        }
        Some(x)
    }

    /// The line around a picture in the text, in DrawingML's words: only where it says it has one.
    pub fn frame(&self) -> String {
        if !self.on("fLine", false) {
            return String::new();
        }
        let color = self.color("lineColor").unwrap_or("#000000".into());
        format!(r#"<a:ln w="{}"><a:solidFill><a:srgbClr val="{}"/></a:solidFill></a:ln>"#, self.num("lineWidth").unwrap_or(9525).clamp(0, 20_116_800), &color[1..])
    }

    /// Whether anything can be shown of it.
    pub fn xml(&self, member: bool) -> String {
        let group = self.group;
        let kind = self.num("shapeType").unwrap_or(if group { 0 } else { 1 });
        let [l, t, r, b] = match member {
            true => ["relLeft", "relTop", "relRight", "relBottom"].map(|n| self.num(n).unwrap_or(0) as f64),
            false => self.at.map(|v| f64::from(v) / 20.0),
        };
        let unit = if member { "" } else { "pt" };
        let mut style = String::from("position:absolute;");
        let (x, y) = if member { ("left", "top") } else { ("margin-left", "margin-top") };
        style.push_str(&format!("{x}:{l}{unit};{y}:{t}{unit};width:{}{unit};height:{}{unit}", (r - l).abs(), (b - t).abs()));
        if self.on("fPseudoInline", false) && !member {
            style = format!("width:{}pt;height:{}pt", (r - l).abs(), (b - t).abs());
        } else if !member {
            let across = match self.num("posrelh") {
                Some(0) => "margin",
                Some(1) => "page",
                Some(2) => "text",
                Some(3) => "char",
                _ => self.across,
            };
            let down = match self.num("posrelv") {
                Some(0) => "margin",
                Some(1) => "page",
                Some(2) => "text",
                Some(3) => "line",
                _ => self.down,
            };
            style.push_str(&format!(";mso-position-horizontal-relative:{across};mso-position-vertical-relative:{down}"));
            for (name, tag, names) in [("posh", "horizontal", ["left", "center", "right", "inside", "outside"]), ("posv", "vertical", ["top", "center", "bottom", "inside", "outside"])] {
                if let Some(n) = self.num(name).and_then(|n| names.get(usize::try_from(n - 1).ok()?)) {
                    style.push_str(&format!(";mso-position-{tag}:{n}"));
                }
            }
            for (name, tag, usual) in [("dxWrapDistLeft", "left", 9.0), ("dxWrapDistRight", "right", 9.0), ("dyWrapDistTop", "top", 0.0), ("dyWrapDistBottom", "bottom", 0.0)] {
                style.push_str(&format!(";mso-wrap-distance-{tag}:{}pt", self.points(name).unwrap_or(usual)));
            }
            let behind = self.on("fBehindDocument", self.behind);
            let z = i64::from(self.z).clamp(0, 0x1E00_0000 - 1);
            style.push_str(&format!(";z-index:{}", if behind { z - 0x1E00_0000 } else { z }));
        }
        if let Some(turn) = self.part("rotation").or_else(|| self.part("relRotation")).filter(|v| *v != 0.0) {
            style.push_str(&format!(";rotation:{turn}"));
        }
        let flips = ["fFlipH", "fFlipV", "fRelFlipH", "fRelFlipV"].map(|n| self.on(n, false));
        let flip = match (flips[0] || flips[2], flips[1] || flips[3]) {
            (true, true) => ";flip:x y",
            (true, _) => ";flip:x",
            (_, true) => ";flip:y",
            _ => "",
        };
        style.push_str(flip);
        if self.on("fHidden", false) {
            style.push_str(";visibility:hidden");
        }
        let alt = self.set.get("wzDescription").filter(|a| !a.trim().is_empty()).map(|a| format!(r#" alt="{}""#, escaped(a))).unwrap_or_default();
        let cell = if self.on("fLayoutInCell", true) { "" } else { r#" o:allowincell="f""# };
        let apart = if self.on("fAllowOverlap", true) { "" } else { r#" o:allowoverlap="f""# };
        let cell = format!("{cell}{apart}");
        let wrap = match self.wrap {
            1 => "topAndBottom",
            2 => "square",
            4 => "tight",
            5 => "through",
            _ => "none",
        };
        let side = ["both", "left", "right", "largest"].get(self.sides as usize).unwrap_or(&"both");
        let wrap = if member { String::new() } else { format!(r#"<w10:wrap type="{wrap}" side="{side}"/>"#) };
        if group {
            let of = |a: &str, usual: f64| self.num(a).map_or(usual, |v| v as f64);
            let (gl, gt) = (of("groupLeft", 0.0), of("groupTop", 0.0));
            let (gr, gb) = (of("groupRight", (r - l).abs() * 20.0), of("groupBottom", (b - t).abs() * 20.0));
            let inner: String = self.members.iter().map(|m| m.xml(true)).collect();
            return format!(r#"<v:group style="{style}" coordorigin="{gl},{gt}" coordsize="{},{}"{alt}{cell}>{inner}{wrap}</v:group>"#, gr - gl, gb - gt);
        }
        let mut inner = String::new();
        let filled = self.on("fFilled", kind != 75 && kind != 20 && kind != 32);
        let lined = self.on("fLine", kind != 75);
        let mut attrs = format!(r#" filled="{}" stroked="{}""#, if filled { "t" } else { "f" }, if lined { "t" } else { "f" });
        attrs.push_str(&format!(r#" fillcolor="{}""#, self.color("fillColor").unwrap_or("#ffffff".into())));
        attrs.push_str(&format!(r#" strokecolor="{}" strokeweight="{}pt""#, self.color("lineColor").unwrap_or("#000000".into()), self.points("lineWidth").unwrap_or(0.75)));
        let adjust: Vec<String> = (1..=8).map(|n| self.num(&format!("adjust{}Value", if n == 1 { String::new() } else { n.to_string() })).or_else(|| if n == 1 { self.num("adjustValue") } else { None }).map_or(String::new(), |v| v.to_string())).collect();
        let adjust = adjust.join(",");
        if !adjust.trim_matches(',').is_empty() {
            attrs.push_str(&format!(r#" adj="{}""#, adjust.trim_end_matches(',')));
        }
        if let Some(pib) = self.pictures.get("pib") {
            let crop: String = [("cropFromLeft", "cropleft"), ("cropFromTop", "croptop"), ("cropFromRight", "cropright"), ("cropFromBottom", "cropbottom")]
                .iter()
                .filter_map(|(n, a)| Some(format!(r#" {a}="{}f""#, self.num(n)?)))
                .collect();
            let light: String = [("pictureContrast", "gain"), ("pictureBrightness", "blacklevel")].iter().filter_map(|(n, a)| Some(format!(r#" {a}="{}f""#, self.num(n)?))).collect();
            inner.push_str(&format!(r#"<v:imagedata r:id="{pib}"{crop}{light}/>"#));
        }
        let fill = match self.num("fillType").unwrap_or(0) {
            1 => "pattern",
            2 => "tile",
            3 => "frame",
            4 | 7 | 8 => "gradient",
            5 | 6 => "gradientRadial",
            _ => "solid",
        };
        let mut f = format!(r#"<v:fill type="{fill}""#);
        if let Some(o) = self.part("fillOpacity") {
            f.push_str(&format!(r#" opacity="{o}""#));
        }
        if let Some(c) = self.color("fillBackColor") {
            f.push_str(&format!(r#" color2="{c}""#));
        }
        if let Some(o) = self.part("fillBackOpacity") {
            f.push_str(&format!(r#" o:opacity2="{o}""#));
        }
        if let Some(a) = self.part("fillAngle") {
            f.push_str(&format!(r#" angle="{a}""#));
        }
        if let Some(v) = self.num("fillFocus") {
            f.push_str(&format!(r#" focus="{v}%""#));
        }
        if fill == "gradientRadial" {
            let [l, t, r, b] = ["fillToLeft", "fillToTop", "fillToRight", "fillToBottom"].map(|n| self.part(n).unwrap_or(0.0));
            f.push_str(&format!(r#" focusposition="{l},{t}" focussize="{},{}""#, (r - l).max(0.0), (b - t).max(0.0)));
        }
        let shades = self.list("fillShadeColors");
        if !shades.is_empty() {
            let stops: Vec<String> = shades.as_chunks::<2>().0.iter().map(|[c, at]| format!("{at}f #{:02x}{:02x}{:02x}", c & 255, c >> 8 & 255, c >> 16 & 255)).collect();
            f.push_str(&format!(r#" colors="{}""#, stops.join(";")));
        }
        if let Some(blip) = self.pictures.get("fillBlip") {
            f.push_str(&format!(r#" r:id="{blip}""#));
        }
        inner.push_str(&(f + "/>"));
        let mut s = String::from("<v:stroke");
        if let Some(o) = self.part("lineOpacity") {
            s.push_str(&format!(r#" opacity="{o}""#));
        }
        let dashes = ["solid", "shortdash", "shortdot", "shortdashdot", "shortdashdotdot", "dot", "dash", "longdash", "dashdot", "longdashdot", "longdashdotdot"];
        let named = |name: &str, names: &[&'static str]| self.num(name).and_then(|n| names.get(usize::try_from(n).ok()?).copied());
        for (name, attr, names) in [
            ("lineDashing", "dashstyle", &dashes[..]),
            ("lineStyle", "linestyle", &["single", "thinThin", "thickThin", "thinThick", "thickBetweenThin"]),
            ("lineStartArrowhead", "startarrow", &["none", "block", "classic", "diamond", "oval", "open"]),
            ("lineEndArrowhead", "endarrow", &["none", "block", "classic", "diamond", "oval", "open"]),
            ("lineStartArrowWidth", "startarrowwidth", &["narrow", "medium", "wide"]),
            ("lineEndArrowWidth", "endarrowwidth", &["narrow", "medium", "wide"]),
            ("lineStartArrowLength", "startarrowlength", &["short", "medium", "long"]),
            ("lineEndArrowLength", "endarrowlength", &["short", "medium", "long"]),
            ("lineJoinStyle", "joinstyle", &["bevel", "miter", "round"]),
            ("lineEndCapStyle", "endcap", &["round", "square", "flat"]),
        ] {
            if let Some(v) = named(name, names) {
                s.push_str(&format!(r#" {attr}="{v}""#));
            }
        }
        inner.push_str(&(s + "/>"));
        if self.on("fShadow", false) {
            let off = |n: &str| self.points(n).unwrap_or(2.0);
            let soft = self.part("shadowOpacity").map(|o| format!(r#" opacity="{o}""#)).unwrap_or_default();
            inner.push_str(&format!(r#"<v:shadow on="t" color="{}"{soft} offset="{}pt,{}pt"/>"#, self.color("shadowColor").unwrap_or("#808080".into()), off("shadowOffsetX"), off("shadowOffsetY")));
        }
        if let Some(text) = self.set.get("gtextUNICODE").filter(|t| !t.is_empty()) {
            let font = self.set.get("gtextFont").map(|f| format!("font-family:'{}'", f.replace('\'', ""))).unwrap_or_default();
            let bold = if self.on("gtextFBold", false) { ";font-weight:bold" } else { "" };
            let slant = if self.on("gtextFItalic", false) { ";font-style:italic" } else { "" };
            inner.push_str(&format!(r#"<v:textpath on="t" style="{}" string="{}"/>"#, escaped(&format!("{font}{bold}{slant}")), escaped(text)));
        }
        if let Some(text) = &self.text {
            let inset: Vec<String> = [("dxTextLeft", 7.2), ("dyTextTop", 3.6), ("dxTextRight", 7.2), ("dyTextBottom", 3.6)].iter().map(|(n, usual)| format!("{}pt", self.points(n).unwrap_or(*usual))).collect();
            let mut st = String::new();
            if self.on("fFitShapeToText", false) {
                st.push_str("mso-fit-shape-to-text:t;");
            }
            match self.num("txflTextFlow") {
                Some(1 | 3 | 5) => st.push_str("layout-flow:vertical;"),
                Some(2) => st.push_str("layout-flow:vertical;mso-layout-flow-alt:bottom-to-top;"),
                _ => {}
            }
            if let Some(a) = named("anchorText", &["top", "middle", "bottom"]) {
                style.push_str(&format!(";v-text-anchor:{a}"));
            }
            inner.push_str(&format!(r#"<v:textbox style="{st}" inset="{}"><w:txbxContent>{text}</w:txbxContent></v:textbox>"#, inset.join(",")));
        }
        inner.push_str(&wrap);
        // Shapes of someone's own making say their points; the others are known by their number.
        if let Some(path) = self.path().filter(|_| kind == 0 || self.set.contains_key("pVerticies")) {
            let of = |a: &str, usual: i64| self.num(a).unwrap_or(usual);
            let (gl, gt) = (of("geoLeft", 0), of("geoTop", 0));
            attrs.push_str(&format!(r#" path="{path}" coordorigin="{gl},{gt}" coordsize="{},{}""#, of("geoRight", 21_600) - gl, of("geoBottom", 21_600) - gt));
        }
        match kind {
            1 | 202 if !self.set.contains_key("pVerticies") => format!(r##"<v:{0} style="{style}"{attrs}{alt}{cell}>{inner}</v:{0}>"##, if kind == 1 { "rect" } else { "shape" }).replacen("<v:shape ", r##"<v:shape type="#_x0000_t202" o:spt="202" "##, 1),
            _ => format!(r##"<v:shape type="#_x0000_t{kind}" o:spt="{kind}" style="{style}"{attrs}{alt}{cell}>{inner}</v:shape>"##),
        }
    }
}

impl super::Reader<'_> {
    /// Puts a shape that has been read where it belongs: in the shape it is part of, on the page
    /// behind everything, or in the text.
    pub(super) fn end_shape(&mut self, mut shape: Shape) {
        shape.settle();
        if self.s.dest == super::Dest::Background {
            if let Some(c) = shape.color("fillColor").filter(|_| shape.on("fFilled", true)) {
                self.background = Some((c, shape.xml(false)));
            }
            return;
        }
        if let Some(up) = self.shapes.last_mut().filter(|s| s.group) {
            up.members.push(shape);
            return;
        }
        let empty = shape.at[0] == shape.at[2] && shape.at[1] == shape.at[3];
        if empty && shape.text.is_none() {
            return;
        }
        let xml = shape.xml(false);
        if let Some(story) = self.stories.last_mut() {
            Story::put(story, &format!("<w:pict>{xml}</w:pict>"), &self.s.letters, &self.s.para, &self.t);
        }
    }
}
