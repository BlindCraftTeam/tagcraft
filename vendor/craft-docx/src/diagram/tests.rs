use super::{Measure, Parts, drawing};
use crate::xml::{El, parse};

/// Letters half as broad as they are high.
struct Even;

impl Measure for Even {
    fn width(&self, _: Option<&str>, _: bool, words: &str) -> f64 {
        words.chars().count() as f64 * 0.5
    }

    fn line(&self, _: Option<&str>) -> f64 {
        1.2
    }
}

const SPACES: &str = r#"xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006""#;

fn point(id: &str, text: &str, size: &str) -> String {
    format!(r#"<dgm:pt modelId="{id}"><dgm:t><a:bodyPr/><a:p><a:r><a:rPr {size}/><a:t>{text}</a:t></a:r></a:p></dgm:t></dgm:pt>"#)
}

/// A diagram's data: `points`, and what each is under.
fn data(points: &str, under: &[(&str, &str)]) -> El {
    let joins: String = under
        .iter()
        .enumerate()
        .map(|(i, (from, to))| format!(r#"<dgm:cxn modelId="c{i}" srcId="{from}" destId="{to}" srcOrd="{i}" parTransId="p{i}" sibTransId="s{i}"/>"#))
        .collect();
    parse(
        format!(r#"<dgm:dataModel {SPACES}><dgm:ptLst><dgm:pt modelId="0" type="doc"/>{points}</dgm:ptLst><dgm:cxnLst>{joins}</dgm:cxnLst></dgm:dataModel>"#).as_bytes(),
    )
    .unwrap()
}

/// `words`, each in a point of its own under the document's.
fn row(words: &[&str]) -> El {
    let ids: Vec<String> = (1..=words.len()).map(|i| i.to_string()).collect();
    let points: String = ids.iter().zip(words).map(|(id, w)| point(id, w, "")).collect();
    data(&points, &ids.iter().map(|id| ("0", id.as_str())).collect::<Vec<_>>())
}

struct Drawn {
    shape: String,
    /// Its left and upper sides, width and height, points.
    at: [f64; 4],
    turn: f64,
    adjust: Vec<i64>,
    words: String,
    /// The size of its letters, points.
    size: Option<f64>,
}

/// The shapes a layout makes of `data` in a frame of 400 by 200 points.
fn laid_out(data: &El, layout: &str) -> Vec<Drawn> {
    let layout = parse(format!("<dgm:layoutDef {SPACES}>{layout}</dgm:layoutDef>").as_bytes()).unwrap();
    let made = drawing(&Parts { data, layout: &layout, style: None, colors: None }, 400.0, 200.0, &Even, &|_| None).unwrap();
    let shapes = made.find("dsp:spTree").unwrap();
    let number = |e: Option<&El>, a: &str| e.and_then(|e| e.attr(a)).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
    shapes
        .children("dsp:sp")
        .map(|s| {
            let pr = s.child("dsp:spPr").unwrap();
            let (x, g) = (pr.child("a:xfrm").unwrap(), pr.child("a:prstGeom"));
            let (off, ext) = (x.child("a:off"), x.child("a:ext"));
            let run = s.child("dsp:txBody").and_then(|b| b.find("a:r"));
            Drawn {
                shape: g.and_then(|g| g.attr("prst")).unwrap_or("").to_string(),
                at: [number(off, "x"), number(off, "y"), number(ext, "cx"), number(ext, "cy")].map(|v| v / 12_700.0),
                turn: number(Some(x), "rot") / 60_000.0,
                adjust: g
                    .and_then(|g| g.child("a:avLst"))
                    .into_iter()
                    .flat_map(|l| l.children("a:gd"))
                    .filter_map(|g| g.attr("fmla")?.strip_prefix("val ")?.parse().ok())
                    .collect(),
                words: s.child("dsp:txBody").and_then(|b| b.find("a:t")).map(|t| t.text()).unwrap_or_default(),
                size: run.and_then(|r| r.child("a:rPr")).and_then(|r| r.attr("sz")).and_then(|s| s.parse::<f64>().ok()).map(|s| s / 100.0),
            }
        })
        .collect()
}

fn near(a: [f64; 4], b: [f64; 4]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.1)
}

/// Boxes named `box` with the words of their points, whose letters shrink until they fit.
const BOX: &str = r#"<dgm:layoutNode name="box"><dgm:alg type="tx"/><dgm:shape type="rect"/><dgm:presOf axis="self" ptType="node"/><dgm:ruleLst><dgm:rule type="primFontSz" val="5" fact="NaN" max="NaN"/></dgm:ruleLst></dgm:layoutNode>"#;

/// Boxes a fifth as far apart as they are broad, in a line, with letters of one size.
fn line() -> String {
    format!(
        r#"<dgm:layoutNode name="all"><dgm:alg type="lin"/><dgm:shape/>
        <dgm:constrLst><dgm:constr type="w" for="ch" forName="box" refType="w"/><dgm:constr type="h" for="ch" forName="box" refType="w" refFor="ch" refForName="box" fact="0.5"/>
        <dgm:constr type="w" for="ch" forName="gap" refType="w" refFor="ch" refForName="box" fact="0.2"/><dgm:constr type="primFontSz" for="ch" forName="box" op="equ" val="65"/></dgm:constrLst>
        <dgm:forEach axis="ch" ptType="node">{BOX}<dgm:forEach axis="followSib" ptType="sibTrans" cnt="1"><dgm:layoutNode name="gap"><dgm:alg type="sp"/><dgm:shape/></dgm:layoutNode></dgm:forEach></dgm:forEach></dgm:layoutNode>"#
    )
}

#[test]
fn boxes_in_a_line_share_its_length_and_the_size_of_their_letters() {
    let all = laid_out(&row(&["One", "Two", "Everything"]), &line());
    // three boxes and two gaps of a fifth: 3.4 breadths in 400 points
    let broad = 400.0 / 3.4;
    for (i, b) in all.iter().enumerate() {
        assert!(near(b.at, [i as f64 * broad * 1.2, 100.0 - broad / 4.0, broad, broad / 2.0]), "{:?}", b.at);
    }
    assert_eq!(all.iter().map(|b| b.words.as_str()).collect::<Vec<_>>(), ["One", "Two", "Everything"]);
    // ten letters at half their height in 117.6 points
    let size = all[0].size.unwrap();
    assert!(size > 15.0 && size <= 23.0, "{size}");
    assert!(all.iter().all(|b| b.size == Some(size)));
}

#[test]
fn letters_sized_by_hand_stay_so_and_leave_the_others_alone() {
    let plain = laid_out(&row(&["One", "Two", "Everything"]), &line())[0].size;
    let set = r#"<dgm:pt modelId="9" type="pres"><dgm:prSet presAssocID="2" presName="box" custT="1"/><dgm:spPr/></dgm:pt>"#;
    let points = [&point("1", "One", ""), &point("2", "Two", r#"sz="900""#), &point("3", "Everything", ""), set].concat();
    let all = laid_out(&data(&points, &[("0", "1"), ("0", "2"), ("0", "3")]), &line());
    assert_eq!(all.iter().map(|b| b.size).collect::<Vec<_>>(), [plain, Some(9.0), plain]);
}

#[test]
fn a_word_too_long_for_its_box_goes_on_in_the_next_line() {
    let long = "Uncharacteristically".repeat(3);
    let size = laid_out(&row(&["One", "Two", &long]), &line())[0].size.unwrap();
    // in one line its letters would be under four points high
    assert!(size >= 8.0, "{size}");
}

#[test]
fn a_point_written_in_two_ways_is_one_box() {
    let both = format!(
        r#"<mc:AlternateContent><mc:Choice Requires="a14">{}</mc:Choice><mc:Fallback>{}</mc:Fallback></mc:AlternateContent>"#,
        point("2", "New", ""),
        point("2", "Plain", "")
    );
    let all = laid_out(&data(&[point("1", "One", ""), both].concat(), &[("0", "1"), ("0", "2")]), &line());
    assert_eq!(all.iter().map(|b| b.words.as_str()).collect::<Vec<_>>(), ["One", "Plain"]);
}

#[test]
fn rows_break_where_the_boxes_come_out_largest() {
    let layout = format!(
        r#"<dgm:layoutNode name="all"><dgm:alg type="snake"><dgm:param type="off" val="ctr"/></dgm:alg><dgm:shape/>
        <dgm:constrLst><dgm:constr type="w" for="ch" forName="box" refType="w"/><dgm:constr type="h" for="ch" forName="box" refType="w" refFor="ch" refForName="box" fact="0.5"/></dgm:constrLst>
        <dgm:forEach axis="ch" ptType="node">{BOX}</dgm:forEach></dgm:layoutNode>"#
    );
    let all = laid_out(&row(&["A", "B", "C"]), &layout);
    // two and one, the last in the middle
    let wanted = [[0.0, 0.0, 200.0, 100.0], [200.0, 0.0, 200.0, 100.0], [100.0, 100.0, 200.0, 100.0]];
    assert!(all.len() == 3 && all.iter().zip(wanted).all(|(b, w)| near(b.at, w)), "{:?}", all.iter().map(|b| b.at).collect::<Vec<_>>());
}

/// A pyramid with a fourth of its width for the text beside it.
fn pyramid(way: &str) -> Vec<Drawn> {
    let part = |name: &str, alg: &str, shape: &str, of: &str| {
        format!(r#"<dgm:layoutNode name="{name}"><dgm:alg type="{alg}"/><dgm:shape type="{shape}"/><dgm:presOf axis="{of}" ptType="node"/></dgm:layoutNode>"#)
    };
    let layout = format!(
        r#"<dgm:layoutNode name="all"><dgm:alg type="pyra"><dgm:param type="linDir" val="{way}"/><dgm:param type="pyraAcctPos" val="aft"/><dgm:param type="pyraAcctTxMar" val="step"/><dgm:param type="pyraAcctBkgdNode" val="beside"/><dgm:param type="pyraAcctTxNode" val="text"/><dgm:param type="pyraLvlNode" val="level"/></dgm:alg><dgm:shape/>
        <dgm:constrLst><dgm:constr type="pyraAcctRatio" val="0.25"/></dgm:constrLst>
        <dgm:forEach axis="ch" ptType="node"><dgm:layoutNode name="step"><dgm:alg type="composite"><dgm:param type="horzAlign" val="none"/></dgm:alg><dgm:shape/>{}{}{}</dgm:layoutNode></dgm:forEach></dgm:layoutNode>"#,
        part("beside", "sp", "nonIsoscelesTrapezoid", "des"),
        part("text", "tx", "nonIsoscelesTrapezoid", "des"),
        part("level", "sp", "trapezoid", "self"),
    );
    let points = [point("1", "Top", ""), point("2", "Low", ""), point("3", "Why", ""), point("4", "How", "")].concat();
    laid_out(&data(&points, &[("0", "1"), ("0", "2"), ("1", "3"), ("2", "4")]), &layout)
}

#[test]
fn the_sides_of_a_pyramid_are_straight_and_text_stands_beside_its_levels() {
    let all = pyramid("fromB");
    let of = |shape: &str| all.iter().filter(|b| b.shape == shape).collect::<Vec<_>>();
    let levels = of("trapezoid");
    assert!(near(levels[0].at, [75.0, 0.0, 150.0, 100.0]) && near(levels[1].at, [0.0, 100.0, 300.0, 100.0]), "{:?} {:?}", levels[0].at, levels[1].at);
    // each side goes in by 75 points in the height of a level, 100 points
    assert!(levels.iter().all(|l| l.adjust == [75_000] && l.turn == 0.0));
    let beside = of("nonIsoscelesTrapezoid");
    assert!(
        beside.iter().any(|b| near(b.at, [150.0, 0.0, 250.0, 100.0]) && b.turn == 180.0 && b.adjust == [0, 75_000]),
        "{:?}",
        beside.iter().map(|b| (b.at, b.turn, &b.adjust)).collect::<Vec<_>>()
    );
    // standing on its apex, its first level is the broad one
    let all = pyramid("fromT");
    let levels: Vec<_> = all.iter().filter(|b| b.shape == "trapezoid").collect();
    assert!(near(levels[0].at, [0.0, 0.0, 300.0, 100.0]) && near(levels[1].at, [75.0, 100.0, 150.0, 100.0]));
    assert!(levels.iter().all(|l| l.turn == 180.0));
}

#[test]
fn boxes_on_a_ring_stand_as_far_from_its_middle_and_from_each_other() {
    let layout = format!(
        r#"<dgm:layoutNode name="all"><dgm:alg type="cycle"/><dgm:shape/>
        <dgm:constrLst><dgm:constr type="w" for="ch" forName="box" refType="w"/><dgm:constr type="h" for="ch" forName="box" refType="w" refFor="ch" refForName="box"/><dgm:constr type="sibSp" refType="w" refFor="ch" refForName="box" fact="0.3"/></dgm:constrLst>
        <dgm:forEach axis="ch" ptType="node">{BOX}</dgm:forEach></dgm:layoutNode>"#
    );
    let all = laid_out(&row(&["N", "E", "S", "W"]), &layout);
    let middles: Vec<(f64, f64)> = all.iter().map(|b| (b.at[0] + b.at[2] / 2.0 - 200.0, b.at[1] + b.at[3] / 2.0 - 100.0)).collect();
    let far = middles[1].0;
    assert!(far > 50.0, "{middles:?}");
    for (m, w) in middles.iter().zip([(0.0, -far), (far, 0.0), (0.0, far), (-far, 0.0)]) {
        assert!((m.0 - w.0).abs() < 0.1 && (m.1 - w.1).abs() < 0.1, "{middles:?}");
    }
    // from the top of the frame to its foot
    assert!(all[0].at[1].abs() < 0.1 && (all[2].at[1] + all[2].at[3] - 200.0).abs() < 0.1);
}

#[test]
fn a_layout_that_names_itself_or_nothing_does_no_harm() {
    let row = row(&["One"]);
    let of = |layout: &str| {
        let layout = parse(format!("<dgm:layoutDef {SPACES}>{layout}</dgm:layoutDef>").as_bytes()).unwrap();
        drawing(&Parts { data: &row, layout: &layout, style: None, colors: None }, 400.0, 200.0, &Even, &|_| None)
            .map(|d| d.children("dsp:spTree").flat_map(|t| t.children("dsp:sp")).count())
    };
    assert_eq!(of(""), None);
    assert!(of(r#"<dgm:layoutNode name="all"><dgm:forEach name="again" axis="self"><dgm:forEach ref="again"/></dgm:forEach></dgm:layoutNode>"#).is_none_or(|n| n == 0));
    // sizes that hang on each other, or on no number
    let round = r#"<dgm:layoutNode name="all"><dgm:alg type="composite"/><dgm:constrLst><dgm:constr type="w" for="ch" forName="box" refType="h" refFor="ch" refForName="box"/><dgm:constr type="h" for="ch" forName="box" refType="w" refFor="ch" refForName="box" fact="NaN"/></dgm:constrLst>"#;
    assert!(of(&format!("{round}{BOX}</dgm:layoutNode>")).is_some());
}
