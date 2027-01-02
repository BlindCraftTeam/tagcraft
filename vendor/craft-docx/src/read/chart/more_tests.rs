//! TagCraft: tests of the chart types and parts of charts added to the reader.

use craft_wordmodel::THEME_COLORS;

use super::*;

const NS: &str = r#"xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:cx="http://schemas.microsoft.com/office/drawing/2014/chartex" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main""#;
const AXES: &str = r#"<c:catAx><c:axId val="1"/><c:axPos val="b"/></c:catAx><c:valAx><c:axId val="2"/><c:axPos val="l"/><c:majorGridlines/></c:valAx>"#;
const IDS: &str = r#"<c:axId val="1"/><c:axId val="2"/>"#;

fn draw_in(plot: &str, view: &str, more: &str) -> Vec<GraphicItem> {
    let x = format!(r#"<c:chartSpace {NS}><c:chart>{view}<c:plotArea>{plot}</c:plotArea>{more}</c:chart></c:chartSpace>"#);
    chart_items(&crate::xml::parse(x.as_bytes()).unwrap(), &THEME_COLORS, 400.0, 260.0)
}

fn draw(plot: &str) -> Vec<GraphicItem> {
    draw_in(plot, "", "")
}

fn ser(i: usize, name: &str, vals: &[f64], more: &str) -> String {
    let points = |v: &mut dyn Iterator<Item = String>| v.enumerate().map(|(k, v)| format!(r#"<c:pt idx="{k}"><c:v>{v}</c:v></c:pt>"#)).collect::<String>();
    let cats = points(&mut (0..vals.len()).map(|k| format!("C{k}")));
    let nums = points(&mut vals.iter().map(f64::to_string));
    let n = vals.len();
    format!(
        r#"<c:ser><c:idx val="{i}"/><c:order val="{i}"/><c:tx><c:v>{name}</c:v></c:tx>{more}<c:cat><c:strLit><c:ptCount val="{n}"/>{cats}</c:strLit></c:cat><c:val><c:numLit><c:ptCount val="{n}"/>{nums}</c:numLit></c:val></c:ser>"#
    )
}

fn texts(items: &[GraphicItem]) -> Vec<&str> {
    items.iter().filter_map(|i| if let GraphicItem::Text { text, .. } = i { Some(text.as_str()) } else { None }).collect()
}

fn fills(items: &[GraphicItem], color: Rgb) -> usize {
    items.iter().filter(|i| matches!(i, GraphicItem::Path { fill: Some(c), .. } if *c == color)).count()
}

/// Every point of every item is a number, on or about the page.
fn sane(items: &[GraphicItem]) {
    for i in items {
        if let GraphicItem::Path { segs, .. } = i {
            for s in segs {
                let (x, y) = match *s {
                    PathSeg::Move(x, y) | PathSeg::Line(x, y) | PathSeg::Cubic(.., x, y) => (x, y),
                    PathSeg::Close => continue,
                };
                assert!(x.is_finite() && y.is_finite() && x.abs() < 1e5 && y.abs() < 1e5, "{i:?}");
            }
        }
    }
}

const PAINT: &str = r#"<c:spPr><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></c:spPr>"#;
const RED: Rgb = Rgb(255, 0, 0);

#[test]
fn columns_with_depth_show_a_front_a_top_and_a_side() {
    for shape in ["box", "cylinder", "cone", "pyramid", "coneToMax", "pyramidToMax"] {
        for grouping in ["clustered", "stacked", "percentStacked", "standard"] {
            for dir in ["col", "bar"] {
                let plot = format!(
                    r#"<c:bar3DChart><c:barDir val="{dir}"/><c:grouping val="{grouping}"/>{}{}<c:shape val="{shape}"/>{IDS}</c:bar3DChart>{AXES}"#,
                    ser(0, "A", &[3.0, 5.0], PAINT),
                    ser(1, "B", &[2.0, -1.0], "")
                );
                let items = draw(&plot);
                sane(&items);
                let red = items.iter().filter(|i| matches!(i, GraphicItem::Path { fill: Some(Rgb(r, 0, 0)), .. } if *r > 0)).count();
                assert!(red >= 2, "{shape} {grouping} {dir}: {red}");
                if shape == "box" {
                    // Two points, three sides each, the front in the colour itself.
                    assert_eq!((red, fills(&items, RED)), (6, 2), "{grouping} {dir}");
                }
            }
        }
    }
}

#[test]
fn lines_areas_and_pies_with_depth_are_drawn() {
    let (a, b) = (ser(0, "A", &[3.0, 5.0, 4.0], PAINT), ser(1, "B", &[2.0, 1.0, 2.0], ""));
    for kind in ["line3DChart", "area3DChart"] {
        let items = draw(&format!(r#"<c:{kind}><c:grouping val="standard"/>{a}{b}{IDS}<c:axId val="3"/></c:{kind}>{AXES}<c:serAx><c:axId val="3"/></c:serAx>"#));
        sane(&items);
        assert!(texts(&items).contains(&"B"), "the series axis names the series: {kind}");
        assert!(items.len() > 12, "{kind}");
    }
    let items = draw_in(&format!(r#"<c:pie3DChart><c:varyColors val="1"/>{}</c:pie3DChart>"#, ser(0, "A", &[3.0, 5.0, 4.0], "")), r#"<c:view3D><c:rotX val="30"/><c:rotY val="40"/></c:view3D>"#, "");
    sane(&items);
    assert_eq!((4..7).map(|k| fills(&items, THEME_COLORS[k])).collect::<Vec<_>>(), [1, 1, 1], "one top for each slice");
}

#[test]
fn surfaces_are_coloured_by_bands_that_the_legend_names() {
    let rows: String = (0..4).map(|j| ser(j, &format!("S{j}"), &[0.0, 10.0, 20.0, 30.0], "")).collect();
    for kind in ["surfaceChart", "surface3DChart"] {
        for wire in [0, 1] {
            let plot = format!(r#"<c:{kind}><c:wireframe val="{wire}"/>{rows}{IDS}<c:axId val="3"/></c:{kind}>{AXES}<c:serAx><c:axId val="3"/></c:serAx>"#);
            let items = draw_in(&plot, "", r#"<c:legend><c:legendPos val="r"/></c:legend>"#);
            sane(&items);
            let bands = texts(&items).iter().filter(|t| t.contains('-')).count();
            assert!(bands >= 3, "{kind} {wire}: {:?}", texts(&items));
            assert!(items.len() > 20);
        }
    }
}

#[test]
fn a_pie_of_pie_puts_the_last_third_apart() {
    let pie = |more: &str| {
        let points = ser(0, "A", &[40.0, 30.0, 15.0, 8.0, 4.0, 3.0], "");
        draw(&format!(r#"<c:ofPieChart><c:ofPieType val="bar"/><c:varyColors val="1"/>{points}<c:dLbls><c:showCatName val="1"/><c:showVal val="1"/></c:dLbls>{more}<c:serLines/></c:ofPieChart>"#))
    };
    let other = |items: &[GraphicItem]| texts(items).iter().find(|t| t.starts_with("Other")).map(ToString::to_string);
    assert_eq!(other(&pie("")).as_deref(), Some("Other, 7"));
    assert_eq!(other(&pie(r#"<c:splitType val="percent"/><c:splitPos val="10"/>"#)).as_deref(), Some("Other, 15"));
    assert_eq!(other(&pie(r#"<c:splitType val="val"/><c:splitPos val="35"/>"#)).as_deref(), Some("Other, 60"));
    let cust = r#"<c:splitType val="cust"/><c:custSplit><c:secondPiePt val="0"/><c:secondPiePt val="5"/></c:custSplit>"#;
    assert_eq!(other(&pie(cust)).as_deref(), Some("Other, 43"));
}

#[test]
fn a_pulled_slice_moves_away_from_the_middle() {
    let reach = |more: &str| {
        let items = draw(&format!(r#"<c:pieChart><c:varyColors val="1"/>{}</c:pieChart>"#, ser(0, "A", &[1.0, 1.0], more)));
        let left = |i: &GraphicItem| {
            let GraphicItem::Path { segs, fill: Some(c), .. } = i else { return None };
            (*c == THEME_COLORS[4]).then(|| segs.iter().filter_map(|s| if let PathSeg::Move(x, _) = s { Some(*x) } else { None }).fold(f32::INFINITY, f32::min))
        };
        items.iter().filter_map(left).fold(f32::INFINITY, f32::min)
    };
    assert!(reach(r#"<c:dPt><c:idx val="0"/><c:explosion val="30"/></c:dPt>"#) > reach("") + 5.0);
}

#[test]
fn columns_and_a_line_each_have_their_own_axis() {
    let plot = format!(
        r#"<c:barChart><c:barDir val="col"/><c:grouping val="clustered"/>{}{IDS}</c:barChart><c:lineChart><c:grouping val="standard"/>{}<c:axId val="4"/><c:axId val="5"/></c:lineChart>{AXES}<c:catAx><c:axId val="4"/><c:delete val="1"/></c:catAx><c:valAx><c:axId val="5"/><c:axPos val="r"/><c:crosses val="max"/></c:valAx>"#,
        ser(0, "Sales", &[1000.0, 3000.0], PAINT),
        ser(1, "Share", &[0.1, 0.4], "")
    );
    let items = draw_in(&plot, "", "<c:legend/>");
    let t = texts(&items);
    assert_eq!(fills(&items, RED), 2);
    for w in ["3000", "0.4", "Sales", "Share"] {
        assert!(t.contains(&w), "{w}: {t:?}");
    }
}

#[test]
fn stock_charts_draw_ranges_and_boxes() {
    let quote = |k: usize, v: &[f64]| ser(k, ["Open", "High", "Low", "Close"][k], v, "");
    let all = [[4.0, 6.0], [9.0, 8.0], [2.0, 3.0], [7.0, 5.0]].iter().enumerate().map(|(k, v)| quote(k, v)).collect::<String>();
    let items = draw(&format!(
        r#"<c:stockChart>{all}<c:hiLowLines/><c:upDownBars><c:gapWidth val="150"/><c:upBars><c:spPr><a:solidFill><a:srgbClr val="00FF00"/></a:solidFill></c:spPr></c:upBars><c:downBars>{PAINT}</c:downBars></c:upDownBars>{IDS}</c:stockChart>{AXES}"#
    ));
    assert_eq!((fills(&items, Rgb(0, 255, 0)), fills(&items, RED)), (1, 1), "one rose, one fell");
}

#[test]
fn trendlines_error_bars_and_log_axes() {
    let trend = r#"<c:trendline><c:trendlineType val="linear"/><c:dispRSqr val="1"/><c:dispEq val="1"/></c:trendline>"#;
    let line = |more: &str, ax: &str| draw(&format!(r#"<c:lineChart><c:grouping val="standard"/>{}{IDS}</c:lineChart>{ax}"#, ser(0, "A", &[1.0, 10.0, 100.0], more)));
    let items = line(trend, AXES);
    let t = texts(&items);
    assert!(t.iter().any(|t| t.starts_with("y = ")) && t.iter().any(|t| t.starts_with("R² = ")), "{t:?}");
    let bars = r#"<c:errBars><c:errBarType val="both"/><c:errValType val="fixedVal"/><c:val val="5"/></c:errBars>"#;
    assert!(line(bars, AXES).len() >= line("", AXES).len() + 3);
    let log = AXES.replace(r#"<c:axId val="2"/>"#, r#"<c:axId val="2"/><c:scaling><c:logBase val="10"/></c:scaling>"#);
    let items = line("", &log);
    let t = texts(&items);
    assert!(t.contains(&"10") && t.contains(&"100") && !t.contains(&"50"), "{t:?}");
}

/// A `cx:chartSpace` with one data block for each of `data` and `series` as given.
fn newer(data: &[(&[&[&str]], &[f64])], series: &str) -> Vec<GraphicItem> {
    let points = |v: Vec<String>| format!(r#"<cx:lvl ptCount="{}">{}</cx:lvl>"#, v.len(), v.iter().enumerate().map(|(i, s)| format!(r#"<cx:pt idx="{i}">{s}</cx:pt>"#)).collect::<String>());
    let one = |(k, (levels, v)): (usize, &(&[&[&str]], &[f64]))| {
        let cats: String = levels.iter().map(|l| points(l.iter().map(ToString::to_string).collect())).collect();
        let nums = points(v.iter().map(f64::to_string).collect());
        format!(r#"<cx:data id="{k}"><cx:strDim type="cat">{cats}</cx:strDim><cx:numDim type="val">{nums}</cx:numDim></cx:data>"#)
    };
    let data: String = data.iter().enumerate().map(one).collect();
    let axes = r#"<cx:axis id="0"><cx:catScaling/><cx:tickLabels/></cx:axis><cx:axis id="1"><cx:valScaling/><cx:tickLabels/></cx:axis><cx:axis id="2"><cx:valScaling/><cx:units unit="percentage"/><cx:tickLabels/></cx:axis>"#;
    let x = format!(r#"<cx:chartSpace {NS}><cx:chartData>{data}</cx:chartData><cx:chart><cx:plotArea><cx:plotAreaRegion>{series}</cx:plotAreaRegion>{axes}</cx:plotArea></cx:chart></cx:chartSpace>"#);
    let items = chartex_items(Some(&crate::xml::parse(x.as_bytes()).unwrap()), &THEME_COLORS, 400.0, 260.0);
    sane(&items);
    items
}

const LABELS: &str = r#"<cx:dataLabels><cx:visibility categoryName="1" value="0"/></cx:dataLabels>"#;

#[test]
fn a_waterfall_steps_from_total_to_total() {
    let items = newer(
        &[(&[&["Start", "Up", "Down", "End"]], &[10.0, 5.0, -3.0, 12.0])],
        r#"<cx:series layoutId="waterfall"><cx:dataId val="0"/><cx:layoutPr><cx:subtotals><cx:idx val="0"/><cx:idx val="3"/></cx:subtotals></cx:layoutPr></cx:series>"#,
    );
    assert_eq!((4..7).map(|k| fills(&items, THEME_COLORS[k])).collect::<Vec<_>>(), [1, 1, 2]);
}

#[test]
fn treemaps_and_sunbursts_name_every_branch_and_leaf() {
    let levels: &[&[&str]] = &[&["Apple", "Pear", "Kale"], &["Fruit", "Fruit", "Greens"]];
    for kind in ["treemap", "sunburst"] {
        let items = newer(&[(levels, &[5.0, 4.0, 3.0])], &format!(r#"<cx:series layoutId="{kind}">{LABELS}<cx:dataId val="0"/></cx:series>"#));
        let t = texts(&items);
        for w in ["Apple", "Pear", "Kale", "Fruit", "Greens"] {
            assert!(t.contains(&w), "{kind} {w}: {t:?}");
        }
    }
}

#[test]
fn a_histogram_counts_and_a_pareto_chart_sorts() {
    let series = |binning: &str| format!(r#"<cx:series layoutId="clusteredColumn"><cx:dataLabels><cx:visibility value="1"/></cx:dataLabels><cx:dataId val="0"/><cx:layoutPr>{binning}</cx:layoutPr></cx:series>"#);
    let items = newer(&[(&[], &[1.0, 2.0, 3.0, 4.0, 5.0, 9.0])], &series(r#"<cx:binning intervalClosed="r" overflow="5"><cx:binSize val="2"/></cx:binning>"#));
    let t = texts(&items);
    for w in ["[1, 3]", "(3, 5]", "> 5"] {
        assert!(t.contains(&w), "{w}: {t:?}");
    }
    let pareto = series("<cx:aggregation/>") + r#"<cx:series layoutId="paretoLine" ownerIdx="0"/>"#;
    let items = newer(&[(&[&["Late", "Lost", "Late"]], &[2.0, 5.0, 4.0])], &pareto);
    let t = texts(&items);
    let at = |w: &str| t.iter().position(|x| *x == w).unwrap_or_else(|| panic!("{w}: {t:?}"));
    assert!(at("Late") < at("Lost") && at("100%") != at("6"));
}

#[test]
fn boxes_funnels_and_maps_are_drawn() {
    let items = newer(&[(&[&["A"; 9]], &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 40.0])], r#"<cx:series layoutId="boxWhisker"><cx:dataId val="0"/></cx:series>"#);
    let dots = items.iter().filter(|i| matches!(i, GraphicItem::Shape { kind: ShapeKind::Ellipse, .. })).count();
    assert_eq!((dots, fills(&items, THEME_COLORS[4])), (1, 1), "one outlier and one box");
    let items = newer(&[(&[&["In", "Out"]], &[8.0, 4.0])], r#"<cx:series layoutId="funnel"><cx:dataId val="0"/></cx:series>"#);
    assert_eq!(fills(&items, THEME_COLORS[4]), 2);
    // A map of towns names them, and says that it isn't drawn as a map.
    let items = newer(&[(&[&["Kettering", "Moab"]], &[11.0, 3.0])], r#"<cx:series layoutId="regionMap"><cx:dataId val="0"/></cx:series>"#);
    let t = texts(&items);
    assert!(t.contains(&"Kettering") && t.contains(&"11") && t.iter().any(|t| t.starts_with("Map shown as a list")), "{t:?}");
}

/// Three countries packed as Office packs them, its stream left open at the end: Wren, ten degrees
/// wide, with Kestrel in a hole in it, and Finch beside it.
const PACKED: &str = r#"<cx:geoCache provider="x"><cx:binary>5FZRb9MwEP4rlp9Aquo4CxWqlk5sgIRAMKZKPCLLdZ0wx85sZ0n49SRuoEm6hnTKEIinu9N9ubvvvtjy+UWRCHDPtImVDCGee/BidU6LJRWMaFAlpVnSIoSRtekSIUMjlhAzT2KqlVFbO6cqQWq7jSlDG03yWHLkezhANCLasgK6apypD4oSWzX5nDFd3jCTCWsGcg+mAFWZtDWEu3G/aCYhYNLGtlyXKQvhVRsAUb/KQUcgKmOzTfWpN8cQCCV5O97V/kgSNqobOmiHTmN4Avm3saTRk7HHB/TH9PuT/N8zYzUTk20g6G0g6C9gXMPTVnA892vU18SSN67j6OyR5MDgTerdJoTM2++tLnD0DDRgwIix1Q8EQc4aRyptI+cZle28nxWvlSh5S4gmBunO1jXrAllyrWJpTQhfQpBSclPdK1Xgz17xMiixlywuuf/i/sw52Rn+Xjszni88/k2JS36nb5P87op/LXJn/dtAVLYlUGcQqtJSxzyyvXD1jD4HvucvwLriBj5lVsSSGVdjD+qGe8Xr7XWCsUJNoSIeULFzlBv05DLijoxBW0Y826t4XM7/SCx/QKzetdPgJ5fLH5Tr3ztYQ9nO7ekor9XjQAeY36o+/OBAw01PucHRI6Z/YoZ4Oor4L6H40KthGob+aIYjQM3Zca/61Q8AAAD//w==</cx:binary></cx:geoCache>"#;
/// Finch alone, not packed.
const OPEN: &str = r#"<cx:geoCache provider="x"><cx:clear><cx:geoDataEntityQueryResults><cx:geoDataEntityQueryResult><cx:geoDataEntityQuery entityType="CountryRegion" entityId="e1"/><cx:geoData entityName="Finch" entityId="e1" east="20" west="10" north="10" south="0"><cx:geoPolygons><cx:geoPolygon polygonId="1" numPoints="4" pcaRings="1,gy4y10m6Bgy4y10m6Bg25v30m6Bgu31z0m6B"/></cx:geoPolygons></cx:geoData></cx:geoDataEntityQueryResult></cx:geoDataEntityQueryResults></cx:clear></cx:geoCache>"#;

fn map_of(cache: &str, names: &[&str], values: &[f64], more: &str) -> Vec<GraphicItem> {
    let series = format!(r#"<cx:series layoutId="regionMap"><cx:tx><cx:txData><cx:v>Seen</cx:v></cx:txData></cx:tx><cx:valueColors><cx:minColor><a:srgbClr val="0000FF"/></cx:minColor><cx:maxColor><a:srgbClr val="FF0000"/></cx:maxColor></cx:valueColors><cx:dataId val="0"/><cx:layoutPr>{more}<cx:geography attribution="By whom">{cache}</cx:geography></cx:layoutPr></cx:series>"#);
    newer(&[(&[names], values)], &series)
}

/// The box round the one shape filled with `color`, and how many outlines it has.
fn filled(items: &[GraphicItem], color: Rgb) -> Option<([f32; 4], usize)> {
    let mut of = items.iter().filter(|i| matches!(i, GraphicItem::Path { fill: Some(c), .. } if *c == color));
    let (Some(i @ GraphicItem::Path { segs, .. }), None) = (of.next(), of.next()) else { return None };
    Some((reach(i), segs.iter().filter(|s| matches!(s, PathSeg::Move(..))).count()))
}

#[test]
fn a_map_is_drawn_from_the_outlines_the_file_has() {
    let items = map_of(PACKED, &["wren", "Finch"], &[1.0, 9.0], r#"<cx:regionLabelLayout val="showAll"/>"#);
    let (wren, finch) = (filled(&items, Rgb(0, 0, 255)).unwrap(), filled(&items, RED).unwrap());
    assert_eq!((wren.1, finch.1), (2, 1), "a hole is an outline of its own");
    // Side by side, each about square, as wide as the other.
    let wide = |r: [f32; 4]| (r[2] - r[0], r[3] - r[1]);
    let ((w, h), (w2, _)) = (wide(wren.0), wide(finch.0));
    assert!((w - w2).abs() < 0.1 && (w - h).abs() < w * 0.02 && (wren.0[2] - finch.0[0]).abs() < 0.1 && w > 100.0, "{wren:?} {finch:?}");
    // Kestrel has no value.
    assert!(filled(&items, Rgb(217, 217, 217)).is_some());
    let t = texts(&items);
    for s in ["wren", "Finch", "By whom", "(c) 2026 Test Outlines"] {
        assert!(t.contains(&s), "{s}: {t:?}");
    }
    assert!(!t.contains(&"Kestrel") && !t.iter().any(|t| t.starts_with("Map shown")), "{t:?}");
}

#[test]
fn a_map_without_outlines_in_the_file_is_drawn_with_our_own() {
    let of = |more: &str| map_of("", &["Ohio", "Texas", "Atlantis"], &[1.0, 9.0, 5.0], more);
    let items = of("");
    let (ohio, texas) = (filled(&items, Rgb(0, 0, 255)).unwrap().0, filled(&items, RED).unwrap().0);
    assert!(ohio[0] > texas[0] && ohio[3] < texas[1] && texas[2] - texas[0] > 30.0, "{ohio:?} {texas:?}");
    let items = of(r#"<cx:regionLabelLayout val="showAll"/>"#);
    let t = texts(&items);
    for s in ["Texas", "Made with Natural Earth", "Not on the map: Atlantis 5"] {
        assert!(t.contains(&s), "{s}: {t:?}");
    }
    assert!(!t.contains(&"By whom"), "the outlines are not whose the file says");
}

#[test]
fn a_name_wider_than_its_region_can_still_be_read() {
    let show = r#"<cx:regionLabelLayout val="showAll"/>"#;
    let of = |name: &str| map_of(&OPEN.replace("Finch", name), &[name], &[9.0], show);
    // A name of many words goes on lines and needs nothing behind it.
    let many = "Finch ".repeat(30);
    let items = of(many.trim());
    assert!(texts(&items).len() > texts(&of("Finch")).len());
    assert_eq!(fills(&items, RED), fills(&of("Finch"), RED));
    // One long word reaches past the region, on the region's colour.
    assert_eq!(fills(&of(&"Finch".repeat(30)), RED), fills(&of("Finch"), RED) + 1);
}

/// Office has the outline of a whole continent beside those of its countries, and writes the kinds
/// of regions with a small letter.
#[test]
fn a_continent_lies_under_its_countries() {
    let whole = r#"<cx:geoDataEntityQueryResult><cx:geoDataEntityQuery entityType="continent" entityId="c"/><cx:geoData entityName="Birds" entityId="c"><cx:geoPolygons><cx:geoPolygon polygonId="9" numPoints="4" pcaRings="1,gy4y10m6Bgy4y10m6Bg25v30m6Bgu31z0m6B"/></cx:geoPolygons></cx:geoData></cx:geoDataEntityQueryResult></cx:geoDataEntityQueryResults>"#;
    let cache = OPEN.replace("CountryRegion", "countryRegion").replace("</cx:geoDataEntityQueryResults>", whole);
    let items = map_of(&cache, &["Finch"], &[9.0], "");
    let at = |c: Rgb| items.iter().position(|i| matches!(i, GraphicItem::Path { fill: Some(f), .. } if *f == c)).unwrap();
    assert!(at(Rgb(217, 217, 217)) < at(RED));
}

#[test]
fn titles_and_legends_stand_where_the_file_has_them() {
    let at = |title: &str, legend: &str| {
        let more = format!(r#"<cx:legend {legend}/>"#);
        let space = format!(r#"<cx:chartSpace xmlns:cx="http://schemas.microsoft.com/office/drawing/2014/chartex" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><cx:chartData><cx:data id="0"><cx:strDim type="cat"><cx:lvl ptCount="2"><cx:pt idx="0">In</cx:pt><cx:pt idx="1">Out</cx:pt></cx:lvl></cx:strDim><cx:numDim type="val"><cx:lvl ptCount="2"><cx:pt idx="0">3</cx:pt><cx:pt idx="1">-1</cx:pt></cx:lvl></cx:numDim></cx:data></cx:chartData><cx:chart><cx:title {title}><cx:tx><cx:txData><cx:v>Birds</cx:v></cx:txData></cx:tx></cx:title><cx:plotArea><cx:plotAreaRegion><cx:series layoutId="waterfall"><cx:dataId val="0"/></cx:series></cx:plotAreaRegion></cx:plotArea>{more}</cx:chart></cx:chartSpace>"#);
        let el = crate::xml::parse(space.as_bytes()).unwrap();
        let items = super::newer::items(&el, &THEME_COLORS, 400.0, 300.0).unwrap();
        let place = |w: &str| items.iter().find_map(|i| match i {
            GraphicItem::Text { rect: [x, y, wide, tall], text, .. } if text == w => Some([*x, *y, x + wide, y + tall]),
            _ => None,
        }).unwrap();
        (place("Birds"), place("Increase"))
    };
    let (title, key) = at(r#"pos="t" align="min""#, r#"pos="r" align="min""#);
    let (title2, key2) = at(r#"pos="b" align="max""#, r#"pos="r" align="max""#);
    assert!(title[0] < 20.0 && title[1] < 20.0 && key[1] < 60.0, "{title:?} {key:?}");
    assert!(title2[2] > 380.0 && title2[3] > 280.0 && key2[1] > 150.0, "{title2:?} {key2:?}");
}

#[test]
fn outlines_that_are_not_packed_are_read_and_broken_ones_leave_the_list() {
    assert!(filled(&map_of(OPEN, &["Finch"], &[9.0], ""), RED).is_some());
    let cut = PACKED.replace("</cx:binary>", "").replace("</cx:geoCache>", "");
    let broken = [r#"<cx:geoCache provider="x"><cx:binary>AAAA</cx:binary></cx:geoCache>"#.to_string(), r#"<cx:geoCache provider="x"><cx:binary>!</cx:binary></cx:geoCache>"#.to_string(), String::new()];
    for b in &broken {
        let items = map_of(b, &["Finch"], &[9.0], "");
        assert!(texts(&items).iter().any(|t| t.starts_with("Map shown as a list")), "{b}");
    }
    // Half of what was packed never breaks the drawing.
    for part in 1..8 {
        let n = cut.len() * part / 8;
        sane(&map_of(&format!("{}</cx:binary></cx:geoCache>", &cut[..n.max(50)]), &["Finch"], &[9.0], ""));
    }
}

#[test]
fn hostile_numbers_never_break_the_newer_drawings() {
    let odd = ["-1e308", "1e308", "0", "NaN", "-5", "1e-300", "99999999999", ""];
    for v in odd {
        let view = format!(r#"<c:view3D><c:rotX val="{v}"/><c:rotY val="{v}"/><c:hPercent val="{v}"/><c:depthPercent val="{v}"/><c:perspective val="{v}"/></c:view3D>"#);
        let a = ser(0, "A", &[1e308, -1e308, 0.0], "").replacen("<c:v>0</c:v>", &format!("<c:v>{v}</c:v>"), 1);
        let b = ser(1, "B", &[1e-300, 2.0, 0.0], "");
        let extra = format!(r#"<c:gapWidth val="{v}"/><c:gapDepth val="{v}"/><c:splitPos val="{v}"/><c:secondPieSize val="{v}"/><c:splitType val="percent"/>"#);
        for kind in ["bar3DChart", "line3DChart", "area3DChart", "pie3DChart", "surface3DChart", "surfaceChart", "ofPieChart", "stockChart"] {
            sane(&draw_in(&format!("<c:{kind}>{a}{b}{extra}{IDS}</c:{kind}>{AXES}"), &view, "<c:legend/>"));
        }
        for kind in ["waterfall", "funnel", "treemap", "sunburst", "boxWhisker", "clusteredColumn", "regionMap"] {
            let pr = format!(r#"<cx:layoutPr><cx:binning underflow="{v}" overflow="{v}"><cx:binSize val="{v}"/></cx:binning></cx:layoutPr>"#);
            newer(&[(&[&["A", "B", ""]], &[1e308, -1e308, 3.0])], &format!(r#"<cx:series layoutId="{kind}"><cx:dataId val="0"/>{pr}</cx:series>"#));
        }
    }
}

#[test]
fn up_down_bars_of_stacked_lines_reach_from_the_first_line_to_the_last() {
    let lines = ser(0, "A", &[4.0], "") + &ser(1, "B", &[2.0], "") + &ser(2, "C", &[2.0], "");
    let up = r#"<c:upDownBars><c:upBars><c:spPr><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></c:spPr></c:upBars><c:downBars/></c:upDownBars>"#;
    let items = draw(&format!(r#"<c:lineChart><c:grouping val="percentStacked"/>{lines}{up}{IDS}</c:lineChart>{AXES}"#));
    // From a half to the whole: up, though the last line's own value is the smaller.
    assert_eq!(fills(&items, RED), 1);
}

#[test]
fn small_units_and_a_data_table_show_on_a_chart_with_depth() {
    let axes = AXES.replace(r#"<c:majorGridlines/>"#, r#"<c:majorGridlines/><c:dispUnits><c:builtInUnit val="billions"/><c:dispUnitsLbl/></c:dispUnits>"#);
    let items = draw(&format!(r#"<c:bar3DChart><c:grouping val="clustered"/>{}{IDS}</c:bar3DChart>{axes}<c:dTable><c:showOutline val="1"/></c:dTable>"#, ser(0, "Pay", &[3.0, 5.0], "")));
    let t = texts(&items);
    for w in ["2E-09", "Billions", "Pay", "3", "5"] {
        assert!(t.contains(&w), "{w}: {t:?}");
    }
}

#[test]
fn a_number_as_a_category_shows_ten_digits_at_most() {
    let el = format!(r#"<c:cat {NS}><c:numRef><c:numCache><c:ptCount val="2"/><c:pt idx="0"><c:v>11.623150000000001</c:v></c:pt><c:pt idx="1"><c:v>9.26</c:v></c:pt></c:numCache></c:numRef></c:cat>"#);
    assert_eq!(parse::labels(Some(&crate::xml::parse(el.as_bytes()).unwrap()), 10, false), ["11.62315", "9.26"]);
}

#[test]
fn only_a_chart_type_nobody_knows_has_words_in_its_place() {
    let title = r#"<c:title><c:tx><c:rich><a:p><a:r><a:t>Skills</a:t></a:r></a:p></c:rich></c:tx></c:title>"#;
    let one = ser(0, "A", &[1.0, 2.0], "");
    let items = draw_in(&format!("<c:fancyChart>{one}</c:fancyChart>"), title, "");
    assert_eq!(texts(&items), ["Skills", "Chart (not supported yet)"]);
    let every = ["bar", "bar3D", "line", "line3D", "area", "area3D", "pie", "pie3D", "ofPie", "doughnut", "radar", "scatter", "bubble", "stock", "surface", "surface3D"];
    for kind in every {
        let all: String = (0..4).map(|j| ser(j, &format!("S{j}"), &[3.0, 5.0, 4.0], "").replace("c:cat>", "c:xVal>")).collect();
        let all = if matches!(kind, "scatter" | "bubble") { all.replace("c:val>", "c:yVal>") } else { all.replace("c:xVal>", "c:cat>") };
        let items = draw_in(&format!("<c:{kind}Chart>{all}{IDS}</c:{kind}Chart>{AXES}"), title, "");
        assert!(!texts(&items).iter().any(|t| t.contains("not supported")), "{kind}: {:?}", texts(&items));
        assert!(items.len() > 3, "{kind}");
    }
}

/// A chart drawn as the reader draws one, with a picture `p`, and with `over` laid over it.
fn shot(x: &str, over: Option<&str>) -> (Vec<GraphicItem>, Vec<Vec<u8>>) {
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(8, 4, image::Rgb([1, 2, 3])).write_to(&mut png, image::ImageFormat::Png).unwrap();
    let pictures: Pictures = [("p".to_string(), std::sync::Arc::new(png.into_inner()))].into();
    let shapes = over.map(|o| (std::sync::Arc::new(crate::xml::parse(o.as_bytes()).unwrap()), pictures.clone()));
    let grad = r#"<a:x xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:x>"#;
    let fills = vec![crate::xml::parse(grad.as_bytes()).unwrap().child("a:solidFill").unwrap().clone()];
    let space = crate::xml::parse(x.as_bytes()).unwrap();
    let (items, films) = shoot((400.0, 260.0), Stock { font: "Calibri".into(), heading: "Cambria".into(), pictures, fills, shapes, ..Stock::default() }, || chart_items(&space, &THEME_COLORS, 400.0, 260.0));
    sane(&items);
    for i in &items {
        if let GraphicItem::Image { media, .. } = i {
            assert!((0..films.len()).any(|k| *media == film_name(k)), "{media} is one of the films");
        }
    }
    (items, films)
}

fn space(pre: &str, plot: &str, more: &str, post: &str) -> String {
    format!(r#"<c:chartSpace {NS} xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">{pre}<c:chart><c:plotArea>{plot}</c:plotArea>{more}</c:chart>{post}</c:chartSpace>"#)
}

fn bars(more: &str) -> String {
    format!(r#"<c:barChart><c:barDir val="col"/><c:grouping val="clustered"/>{}{IDS}</c:barChart>{AXES}"#, ser(0, "A", &[3.0, 5.0], more))
}

const LEGEND: &str = r#"<c:legend><c:legendPos val="r"/></c:legend>"#;

#[test]
fn what_items_cannot_hold_goes_on_films_and_only_that() {
    let paint = |fill: &str| format!("<c:spPr>{fill}</c:spPr>");
    let red = |alpha: &str| format!(r#"<a:solidFill><a:srgbClr val="FF0000">{alpha}</a:srgbClr></a:solidFill>"#);
    let films = |more: &str| shot(&space("", &bars(more), "", ""), None).1.len();
    assert_eq!(films(&paint(&red(""))), 0, "a plain bar needs no film");
    assert!(films(&paint(&red(r#"<a:alpha val="40000"/>"#))) > 0, "see-through");
    let picture = paint(r#"<a:blipFill><a:blip r:embed="p"/><a:stretch><a:fillRect/></a:stretch></a:blipFill>"#);
    assert!(films(&picture) > 0, "a picture");
    for how in ["stack", "stackScale"] {
        assert!(films(&format!(r#"{picture}<c:pictureOptions><c:pictureFormat val="{how}"/><c:pictureStackUnit val="0.5"/></c:pictureOptions>"#)) > 0);
    }
    let shadow = r#"<a:effectLst><a:outerShdw blurRad="50800" dist="38100" dir="2700000"><a:srgbClr val="000000"/></a:outerShdw></a:effectLst>"#;
    assert!(films(&paint(&format!("{}{shadow}", red("")))) > 0, "a shadow");
    // A picture that isn't there leaves the bar in a colour.
    let (items, none) = shot(&space("", &bars(&picture.replace("\"p\"", "\"q\"")), "", ""), None);
    assert!(none.is_empty() && items.len() > 5);
    // Without a reel nothing is lost: the bars are there, solid.
    assert_eq!(fills(&draw(&bars(&paint(&red(r#"<a:alpha val="40000"/>"#)))), RED), 2);
}

#[test]
fn each_style_has_its_own_colours_until_the_file_gives_some() {
    let first = |n: u32, more: &str| {
        let x = space(&format!(r#"<c:style val="{n}"/>"#), &bars(more), "", "");
        chart_items(&crate::xml::parse(x.as_bytes()).unwrap(), &THEME_COLORS, 400.0, 260.0)
    };
    // The second is Word's usual one; the third to the eighth are shades of one accent each.
    assert!(fills(&first(2, ""), THEME_COLORS[4]) > 0);
    let used: std::collections::HashSet<_> = (1..=48)
        .map(|n| {
            let items = first(n, "");
            sane(&items);
            let bar = items.iter().find_map(|i| if let GraphicItem::Path { fill: Some(c), .. } = i { Some(*c) } else { None });
            bar.expect("a bar has a colour")
        })
        .collect();
    assert!(used.len() >= 8, "{used:?}");
    for n in [1, 3, 20, 42, 48] {
        assert_eq!(fills(&first(n, PAINT), RED), 2, "style {n}");
    }
    let ground = |n| if let GraphicItem::Shape { fill, .. } = &first(n, "")[0] { *fill } else { None };
    assert_eq!((ground(2), ground(42)), (Some(Rgb::WHITE), Some(THEME_COLORS[0])), "the last eight are on dark 1");
}

#[test]
fn a_line_has_a_line_and_its_marker_for_a_key() {
    let of = |marker: &str| {
        let plot = format!(r#"<c:lineChart><c:grouping val="standard"/><c:varyColors val="0"/>{}{IDS}</c:lineChart>{AXES}"#, ser(0, "A", &[3.0, 5.0], marker));
        let items = shot(&space("", &plot, LEGEND, ""), None).0;
        let x = items.iter().find_map(|i| if let GraphicItem::Text { rect, text, .. } = i { (text == "A").then_some(rect[0]) } else { None }).unwrap_or_else(|| panic!("the legend names it: {items:?}"));
        let keys = |f: &dyn Fn(&GraphicItem) -> bool| items.iter().filter(|i| f(i)).count();
        let near = |r: &[f32; 4]| r[0] < x && r[0] > x - 40.0 && r[2] < 12.0;
        let lines = keys(&|i| matches!(i, GraphicItem::Path { segs, fill: None, .. } if matches!(segs[..], [PathSeg::Move(a, b), PathSeg::Line(c, d)] if b == d && a > x - 40.0 && c < x && c - a > 12.0)));
        (lines, keys(&|i| matches!(i, GraphicItem::Shape { rect, .. } if near(rect))))
    };
    assert_eq!(of(r#"<c:marker><c:symbol val="circle"/><c:size val="7"/></c:marker>"#), (1, 1));
    assert_eq!(of(r#"<c:marker><c:symbol val="none"/></c:marker>"#), (1, 0));
}

#[test]
fn labels_on_an_upright_axis_turn_as_the_file_says() {
    let turned = r#"<c:axPos val="l"/><c:txPr><a:bodyPr rot="-2700000"/><a:p/></c:txPr>"#;
    let plot = bars("").replace(r#"<c:axPos val="l"/>"#, turned);
    for plot in [plot.clone(), plot.replace("barChart", "bar3DChart")] {
        let items = draw(&plot);
        let turns: Vec<f32> = items.iter().filter_map(|i| if let GraphicItem::Text { text, angle, .. } = i { text.parse::<f32>().is_ok().then_some(*angle) } else { None }).collect();
        assert!(turns.len() > 3 && turns.iter().all(|t| (*t + 45.0).abs() < 0.1), "{turns:?}");
    }
}

#[test]
fn charts_with_depth_share_their_room_with_others() {
    let blue = PAINT.replace("FF0000", "0000FF");
    let bar = format!(r#"<c:bar3DChart><c:barDir val="col"/><c:grouping val="clustered"/>{}{IDS}</c:bar3DChart>"#, ser(0, "A", &[3.0, 5.0, 2.0], PAINT));
    for other in ["lineChart", "line3DChart", "areaChart", "area3DChart", "barChart"] {
        let more = if other.starts_with("line") { r#"<c:spPr><a:ln w="28575"><a:solidFill><a:srgbClr val="0000FF"/></a:solidFill></a:ln></c:spPr>"# } else { &blue };
        let two = format!(r#"<c:{other}><c:grouping val="standard"/>{}{IDS}</c:{other}>"#, ser(1, "B", &[4.0, 1.0, 3.0], more));
        let items = draw(&format!("{bar}{two}{AXES}"));
        sane(&items);
        let bluish = items.iter().filter(|i| matches!(i, GraphicItem::Path { fill: Some(Rgb(0, 0, b)), .. } if *b > 0)).count();
        assert!(fills(&items, RED) >= 3 && bluish >= 2, "{other}: {bluish}");
        assert_eq!(texts(&items).iter().filter(|t| **t == "C1").count(), 1, "one set of labels: {other}");
    }
    let rows: String = (0..3).map(|j| ser(j, &format!("S{j}"), &[1.0, 2.0, 3.0], "")).collect();
    let items = draw(&format!("<c:surface3DChart>{rows}{IDS}</c:surface3DChart>{bar}{AXES}"));
    sane(&items);
    assert!(fills(&items, RED) >= 3 && items.len() > 30);
}

const CDR: &str = r#"xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:d="http://schemas.openxmlformats.org/drawingml/2006/chartDrawing""#;

/// What is drawn for the shape `inner` laid over a chart from a quarter across and down to half.
fn over(inner: &str) -> (Vec<GraphicItem>, Vec<Vec<u8>>) {
    let part = format!(
        r#"<c:userShapes {CDR}><d:relSizeAnchor><d:from><d:x>0.25</d:x><d:y>0.25</d:y></d:from><d:to><d:x>0.5</d:x><d:y>0.5</d:y></d:to>{inner}</d:relSizeAnchor></c:userShapes>"#
    );
    let x = space("", &bars(""), "", "");
    let plain = shot(&x, None).0.len();
    let (mut items, films) = shot(&x, Some(&part));
    (items.split_off(plain), films)
}

fn reach(i: &GraphicItem) -> [f32; 4] {
    let GraphicItem::Path { segs, .. } = i else { panic!("{i:?}") };
    let pts = segs.iter().filter_map(|s| if let PathSeg::Move(x, y) | PathSeg::Line(x, y) = *s { Some((x, y)) } else { None });
    pts.fold([f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY], |b, p| [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)])
}

fn close(a: [f32; 4], b: [f32; 4]) {
    assert!(a.iter().zip(&b).all(|(a, b)| (a - b).abs() < 0.1), "{a:?} {b:?}");
}

#[test]
fn a_shape_over_a_chart_is_where_its_anchor_is_with_its_words_in_it() {
    let red = r#"<a:solidFill><a:srgbClr val="FF0000"/></a:solidFill>"#;
    let words = r#"<d:txBody><a:bodyPr anchor="b"/><a:p><a:pPr algn="r"/><a:r><a:rPr sz="1000" b="1"/><a:t>Peak year</a:t></a:r></a:p><a:p><a:r><a:t>a second line that is far too long for one</a:t></a:r></a:p></d:txBody>"#;
    let (items, _) = over(&format!(r#"<d:sp><d:spPr><a:prstGeom prst="rect"/>{red}</d:spPr>{words}</d:sp>"#));
    close(reach(&items[0]), [100.0, 65.0, 200.0, 130.0]);
    let said = texts(&items);
    assert_eq!((said[0], said.len() > 2), ("Peak year", true), "{said:?}");
    assert_eq!(said[1..].concat(), "a second line that is far too long for one");
    for i in &items {
        if let GraphicItem::Text { rect: [x, y, w, h], .. } = i {
            assert!(*x >= 106.0 && x + w <= 194.5 && *y >= 64.0 && y + h <= 130.0, "{i:?}");
        }
    }
    // Turned about a quarter the anchor is of the shape lying down: it still covers that place.
    let (items, _) = over(&format!(r#"<d:sp><d:spPr><a:xfrm rot="5400000"/><a:prstGeom prst="rect"/>{red}</d:spPr></d:sp>"#));
    close(reach(&items[0]), [100.0, 65.0, 200.0, 130.0]);
    // No fill, no line, no words: nothing.
    assert!(over(r#"<d:sp><d:spPr><a:prstGeom prst="rect"/><a:noFill/></d:spPr></d:sp>"#).0.is_empty());
}

#[test]
fn a_shape_over_a_chart_takes_its_style_and_a_group_places_its_own() {
    let style = r#"<d:style><a:lnRef idx="2"><a:srgbClr val="0000FF"/></a:lnRef><a:fillRef idx="1"><a:srgbClr val="FF0000"/></a:fillRef></d:style>"#;
    let one = |x: u32, rot: u32| format!(r#"<d:sp><d:spPr><a:xfrm rot="{rot}"><a:off x="{x}" y="0"/><a:ext cx="100" cy="100"/></a:xfrm><a:prstGeom prst="rect"/></d:spPr>{style}</d:sp>"#);
    let group = format!(
        r#"<d:grpSp><d:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="9" cy="9"/><a:chOff x="0" y="0"/><a:chExt cx="200" cy="100"/></a:xfrm></d:grpSpPr>{}{}</d:grpSp>"#,
        one(0, 0),
        one(100, 5_400_000)
    );
    let (items, _) = over(&group);
    assert_eq!((items.len(), fills(&items, RED)), (4, 2), "a fill and an outline each: {items:?}");
    close(reach(&items[0]), [100.0, 65.0, 150.0, 130.0]);
    close(reach(&items[2]), [150.0, 65.0, 200.0, 130.0]);
    assert!(items.iter().any(|i| matches!(i, GraphicItem::Path { stroke: Some(Rgb(0, 0, 255)), .. })));
}

#[test]
fn pictures_and_lines_over_a_chart_are_drawn() {
    let pic = |rot: u32| over(&format!(r#"<d:pic><d:blipFill><a:blip r:embed="p"/><a:stretch><a:fillRect/></a:stretch></d:blipFill><d:spPr><a:xfrm rot="{rot}"/><a:prstGeom prst="rect"/></d:spPr></d:pic>"#));
    for rot in [0, 1_800_000] {
        let (items, films) = pic(rot);
        assert!(matches!(&items[..], [GraphicItem::Image { .. }]) && films.len() == 1, "{rot}: {items:?}");
    }
    let line = r#"<d:cxnSp><d:spPr><a:prstGeom prst="line"/><a:ln w="12700"><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill><a:tailEnd type="triangle"/></a:ln></d:spPr></d:cxnSp>"#;
    let (items, _) = over(line);
    assert_eq!(items.len(), 2, "the line and its head");
    close(reach(&items[0]), [100.0, 65.0, 200.0, 130.0]);
    let head = reach(&items[1]);
    assert!((head[2] - 200.0).abs() < 0.1 && (head[3] - 130.0).abs() < 0.1, "{head:?}");
}

#[test]
fn hostile_shapes_over_a_chart_end() {
    let deep = (0..60).fold(String::from("<d:sp><d:spPr/></d:sp>"), |s, _| format!("<d:grpSp><d:grpSpPr/>{s}</d:grpSp>"));
    over(&deep);
    let huge = r#"<a:xfrm rot="99999999999999"><a:off x="-9223372036854775808" y="1e308"/><a:ext cx="9223372036854775807" cy="NaN"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="-5"/></a:xfrm>"#;
    let sp = format!(r#"<d:sp><d:spPr>{huge}<a:prstGeom prst="nothing"/></d:spPr><d:txBody><a:bodyPr lIns="9e99" rot="-1"/><a:p><a:pPr marL="9e99" lvl="-3"/><a:r><a:rPr sz="-5"/><a:t>x</a:t></a:r></a:p></d:txBody></d:sp>"#);
    over(&format!("<d:grpSp><d:grpSpPr>{huge}</d:grpSpPr>{sp}</d:grpSp>{sp}"));
    let many = format!("<d:grpSp><d:grpSpPr/>{}</d:grpSp>", r#"<d:sp><d:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="9" cy="9"/></a:xfrm><a:prstGeom prst="rect"/><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></d:spPr></d:sp>"#.repeat(5000));
    let drawn = over(&many).0.len();
    assert!((1000..=2000).contains(&drawn), "{drawn}");
}

/// The words over a chart, each with the left and the top of its place.
fn placed(items: &[GraphicItem]) -> Vec<(&str, f32, f32)> {
    items.iter().filter_map(|i| if let GraphicItem::Text { text, rect, .. } = i { Some((text.as_str(), rect[0], rect[1])) } else { None }).collect()
}

#[test]
fn words_over_a_chart_are_numbered_go_to_their_tab_stops_and_stand_in_columns() {
    let p = |ppr: &str, t: &str| format!("<a:p>{ppr}<a:r><a:rPr sz=\"800\"/><a:t>{t}</a:t></a:r></a:p>");
    let words = |body: &str, inner: &str| over(&format!(r#"<d:sp><d:spPr><a:prstGeom prst="rect"/></d:spPr><d:txBody>{body}{inner}</d:txBody></d:sp>"#)).0;
    let auto = r#"<a:pPr marL="127000" indent="-127000"><a:buAutoNum type="alphaLcParenR" startAt="2"/></a:pPr>"#;
    let items = words("<a:bodyPr/>", &[p(auto, "One"), p(auto, "Two"), p("", "Plain"), p(auto, "Again")].concat());
    let said = placed(&items).iter().map(|t| t.0.trim()).collect::<Vec<_>>().join(" ");
    assert_eq!(said, "b) One c) Two Plain b) Again");
    // half an inch, and from there to the next of the stops every inch
    let tabs = r#"<a:pPr><a:tabLst><a:tab pos="457200" algn="l"/></a:tabLst></a:pPr>"#;
    let items = words(r#"<a:bodyPr lIns="0" wrap="none"/>"#, &p(tabs, "A\tB\tC"));
    let at: Vec<f32> = placed(&items).iter().map(|t| t.1).collect();
    assert!((at[1] - at[0] - 36.0).abs() < 0.1 && (at[2] - at[0] - 72.0).abs() < 0.1, "{at:?}");
    // four letters in each column of a box 65 points high
    let items = words(r#"<a:bodyPr vert="wordArtVert" tIns="0" bIns="0"/>"#, &p(r#"<a:pPr><a:lnSpc><a:spcPct val="100000"/></a:lnSpc></a:pPr>"#, "ABCDEFGHIJ"));
    let at = placed(&items);
    assert_eq!(at.iter().map(|t| t.0).collect::<String>(), "ABCDEFGHIJ");
    assert!(at[1].1 == at[0].1 && at[1].2 > at[0].2 + 7.0, "{at:?}");
    assert!(at[9].1 > at[0].1 && at[9].2 < at[1].2 + 60.0, "{at:?}");
}

#[test]
fn a_fade_covers_a_round_column_and_a_whole_slab() {
    let grad = r#"<c:spPr><a:gradFill><a:gsLst><a:gs pos="0"><a:srgbClr val="FF0000"/></a:gs><a:gs pos="100000"><a:srgbClr val="0000FF"/></a:gs></a:gsLst><a:lin ang="0"/></a:gradFill></c:spPr>"#;
    let view = r#"<c:view3D><c:rotX val="15"/><c:rotY val="20"/><c:rAngAx val="1"/></c:view3D>"#;
    let colours = |plot: &str| -> std::collections::HashSet<(u8, u8, u8)> {
        let items = draw_in(plot, view, "");
        sane(&items);
        items.iter().filter_map(|i| if let GraphicItem::Path { fill: Some(c), .. } = i { Some((c.0, c.1, c.2)) } else { None }).filter(|c| c.1 == 0 && c.0 > 20 && c.2 > 20).collect()
    };
    let column = format!(r#"<c:bar3DChart><c:barDir val="col"/><c:grouping val="clustered"/>{}<c:shape val="cylinder"/>{IDS}</c:bar3DChart>{AXES}"#, ser(0, "A", &[3.0], grad));
    assert!(colours(&column).len() > 10, "{:?}", colours(&column));
    let slab = format!(r#"<c:area3DChart><c:grouping val="standard"/>{}{IDS}</c:area3DChart>{AXES}"#, ser(0, "A", &[3.0, 4.0, 2.0], grad));
    assert!(colours(&slab).len() > 10, "{:?}", colours(&slab));
}

#[test]
fn a_line_leads_to_a_label_that_was_moved_and_a_legend_keeps_all_its_names() {
    let labels = |on: u8| {
        let ext = format!(r#"<c:extLst><c:ext><c15:showLeaderLines val="{on}"/><c15:leaderLines><c:spPr><a:ln w="9525"><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></a:ln></c:spPr></c15:leaderLines></c:ext></c:extLst>"#);
        let moved = r#"<c:dLbl><c:idx val="1"/><c:layout><c:manualLayout><c:x val="0.1"/><c:y val="0.2"/></c:manualLayout></c:layout><c:showVal val="1"/></c:dLbl>"#;
        let plot = format!(r#"<c:lineChart>{}{IDS}</c:lineChart>{AXES}"#, ser(0, "A", &[3.0, 4.0, 2.0], &format!(r#"<c:dLbls>{moved}<c:showVal val="1"/>{ext}</c:dLbls>"#)));
        let x = format!(r#"<c:chartSpace {NS} xmlns:c15="http://schemas.microsoft.com/office/drawing/2012/chart"><c:chart><c:plotArea>{plot}</c:plotArea></c:chart></c:chartSpace>"#);
        let items = chart_items(&crate::xml::parse(x.as_bytes()).unwrap(), &THEME_COLORS, 400.0, 260.0);
        items.iter().filter(|i| matches!(i, GraphicItem::Path { stroke: Some(c), .. } if *c == RED)).count()
    };
    assert_eq!((labels(1), labels(0)), (1, 0));
    // one row of two names in a box a little too narrow for these letters
    let two = [ser(0, "Projected Revenue", &[3.0], ""), ser(1, "Estimated Costs", &[4.0], "")].concat();
    let plot = format!(r#"<c:barChart><c:barDir val="col"/>{two}{IDS}</c:barChart>{AXES}"#);
    let legend = r#"<c:legend><c:legendPos val="b"/><c:layout><c:manualLayout><c:xMode val="edge"/><c:yMode val="edge"/><c:x val="0.2"/><c:y val="0.92"/><c:w val="0.42"/><c:h val="0.06"/></c:manualLayout></c:layout></c:legend>"#;
    let items = draw_in(&plot, "", legend);
    let said = texts(&items);
    assert!(said.contains(&"Projected Revenue") && said.contains(&"Estimated Costs"), "{said:?}");
}

#[test]
fn solid_bars_slabs_and_pies_have_shadows_raised_edges_and_pictures() {
    let red = r#"<a:solidFill><a:srgbClr val="FF0000"/></a:solidFill>"#;
    let shadow = r#"<a:effectLst><a:outerShdw blurRad="50800" dist="38100" dir="2700000"><a:srgbClr val="000000"/></a:outerShdw></a:effectLst>"#;
    let inner = r#"<a:effectLst><a:innerShdw blurRad="50800" dist="38100"><a:srgbClr val="000000"/></a:innerShdw></a:effectLst>"#;
    let raised = r#"<a:sp3d><a:bevelT w="63500" h="63500"/></a:sp3d>"#;
    let picture = r#"<a:blipFill><a:blip r:embed="p"/><a:stretch><a:fillRect/></a:stretch></a:blipFill>"#;
    let own = |paint: &str| ser(0, "A", &[3.0, 5.0, 4.0], &format!("<c:spPr>{paint}</c:spPr>"));
    let plots: [&dyn Fn(&str) -> String; 5] = [
        &|p| format!(r#"<c:bar3DChart><c:barDir val="col"/><c:grouping val="clustered"/>{}<c:shape val="box"/>{IDS}</c:bar3DChart>{AXES}"#, own(p)),
        &|p| format!(r#"<c:bar3DChart><c:barDir val="col"/><c:grouping val="clustered"/>{}<c:shape val="cylinder"/>{IDS}</c:bar3DChart>{AXES}"#, own(p)),
        &|p| format!(r#"<c:area3DChart><c:grouping val="standard"/>{}{IDS}</c:area3DChart>{AXES}"#, own(p)),
        &|p| format!("<c:pie3DChart>{}</c:pie3DChart>", own(p)),
        &|p| format!(r#"<c:barChart><c:barDir val="col"/><c:grouping val="clustered"/>{}{IDS}</c:barChart>{AXES}"#, own(p)),
    ];
    for (k, plot) in plots.iter().enumerate() {
        let films = |paint: &str| shot(&space("", &plot(paint), "", ""), None).1.iter().map(Vec::len).sum::<usize>();
        assert_eq!(films(red), 0, "{k}: a plain one needs no film");
        let paints = [format!("{red}{shadow}"), format!("{red}{inner}"), format!("{red}{raised}"), picture.to_string()];
        for paint in paints.iter().take(if k == 3 { 3 } else { 4 }) {
            assert!(films(paint) > 1000, "{k}: {paint}");
        }
        // Flat edges raise nothing.
        assert_eq!(films(&format!("{red}<a:sp3d/>")), 0, "{k}");
    }
    let hull = super::film::hull(vec![(0.0, 0.0), (2.0, 0.0), (1.0, 1.0), (2.0, 2.0), (0.0, 2.0), (1.0, 0.0)]);
    assert_eq!(hull, [(0.0, 0.0), (2.0, 0.0), (2.0, 2.0), (0.0, 2.0)]);
}

#[test]
fn a_titles_shadow_outline_and_fade_are_drawn_and_its_words_said_once() {
    let title = |r: &str| format!(r#"<c:title><c:tx><c:rich><a:p><a:r><a:rPr sz="1800">{r}</a:rPr><a:t>Lunch</a:t></a:r></a:p></c:rich></c:tx></c:title>"#);
    let red = r#"<a:solidFill><a:srgbClr val="FF0000"/></a:solidFill>"#;
    let films = |r: &str| shot(&space("", &bars(""), &title(r), ""), None).1;
    assert!(films(red).is_empty(), "plain letters need no film");
    let shadow = r#"<a:effectLst><a:outerShdw blurRad="38100" dist="38100"><a:srgbClr val="000000"/></a:outerShdw></a:effectLst>"#;
    let fade = r#"<a:gradFill><a:gsLst><a:gs pos="0"><a:srgbClr val="FF0000"/></a:gs><a:gs pos="100000"><a:srgbClr val="0000FF"/></a:gs></a:gsLst><a:lin ang="5400000"/></a:gradFill>"#;
    let word: Vec<u8> = "Lunch".encode_utf16().flat_map(u16::to_le_bytes).collect();
    for art in [format!("{red}{shadow}"), format!(r#"<a:ln w="9525">{red}</a:ln>{red}"#), fade.to_string()] {
        let all = films(&art).concat();
        assert_eq!(all.windows(word.len()).filter(|w| *w == word).count(), 1, "{art}");
    }
}

#[test]
fn a_style_gives_bars_and_markers_the_themes_fills_effects_and_lines() {
    let of = |x: &str| crate::xml::parse(format!(r#"<a:x xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">{x}</a:x>"#).as_bytes()).unwrap().els().cloned().collect::<Vec<_>>();
    let plain = r#"<a:solidFill><a:schemeClr val="phClr"/></a:solidFill>"#;
    let fade = r#"<a:gradFill><a:gsLst><a:gs pos="0"><a:schemeClr val="phClr"/></a:gs><a:gs pos="100000"><a:schemeClr val="phClr"><a:shade val="50000"/></a:schemeClr></a:gs></a:gsLst><a:lin ang="5400000"/></a:gradFill>"#;
    let shadow = r#"<a:effectStyle><a:effectLst><a:outerShdw blurRad="40000" dist="20000" dir="5400000"><a:schemeClr val="phClr"><a:alpha val="38000"/></a:schemeClr></a:outerShdw></a:effectLst></a:effectStyle>"#;
    let (fills, effects) = (of(&format!("{plain}{plain}{fade}")), of(&format!("<a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle>{shadow}")));
    let films = |n: u32, plot: &str| {
        let x = space(&format!(r#"<c:style val="{n}"/>"#), plot, "", "");
        let space = crate::xml::parse(x.as_bytes()).unwrap();
        let stock = Stock { font: "Calibri".into(), fills: fills.clone(), effects: effects.clone(), hair: Some(0.5), ..Stock::default() };
        shoot((400.0, 260.0), stock, || chart_items(&space, &THEME_COLORS, 400.0, 260.0)).1.len()
    };
    let red = r#"<a:solidFill><a:srgbClr val="FF0000"/></a:solidFill>"#;
    // Only the strongest effect of this theme shows: styles 25 to 32 and 41 to 48 have it.
    for (n, cast) in [(2, false), (10, false), (18, false), (26, true), (34, false), (42, true)] {
        assert_eq!(films(n, &bars("")) > 0, cast, "{n}");
        assert_eq!(films(n, &bars(&format!("<c:spPr>{red}</c:spPr>"))) > 0, cast, "{n}: a colour of its own");
        assert_eq!(films(n, &bars(&format!("<c:spPr>{red}<a:effectLst/></c:spPr>"))), 0, "{n}: no effects, says the file");
        let line = format!(r#"<c:lineChart>{}<c:marker val="1"/>{IDS}</c:lineChart>{AXES}"#, ser(0, "A", &[3.0, 5.0], r#"<c:marker><c:symbol val="diamond"/></c:marker>"#));
        assert_eq!(films(n, &line) > 0, cast, "{n}: markers");
    }
}

/// A pie (400 x 260 points) of `vals` with labels that show the category `name`, and `more` of them.
fn labelled_pie(name: &str, vals: &[f64], more: &str) -> Vec<GraphicItem> {
    let ser = ser(0, "A", vals, &format!(r#"<c:dLbls>{more}<c:showCatName val="1"/><c:showLeaderLines val="1"/></c:dLbls>"#)).replace("<c:v>C", &format!("<c:v>{name}"));
    draw(&format!(r#"<c:pieChart><c:varyColors val="1"/>{ser}</c:pieChart>"#))
}

fn words(items: &[GraphicItem]) -> Vec<([f32; 4], &str, f32)> {
    items.iter().filter_map(|i| if let GraphicItem::Text { rect, text, size, .. } = i { Some((*rect, text.as_str(), *size)) } else { None }).collect()
}

#[test]
fn a_pies_labels_are_at_most_a_fifth_of_the_chart_wide() {
    let long = labelled_pie("a label of many words in all ", &[1.0, 1.0], r#"<c:dLblPos val="outEnd"/>"#);
    assert!(words(&long).len() >= 4, "{:?}", texts(&long));
    assert!(words(&long).iter().all(|(r, _, size)| r[2] <= 80.0 && *size == 10.0), "{:?}", words(&long));
    // A word wider than that is broken; one line stays one line where the file asks for it.
    let wide = labelled_pie("incomprehensibilities", &[1.0], r#"<c:dLblPos val="ctr"/>"#);
    assert_eq!(texts(&wide).concat(), "incomprehensibilities0");
    assert_eq!(texts(&wide).len(), 2);
    let one = labelled_pie("incomprehensibilities", &[1.0], r#"<c:txPr><a:bodyPr wrap="none"/></c:txPr><c:dLblPos val="ctr"/>"#);
    assert_eq!(texts(&one), ["incomprehensibilities0"]);
}

#[test]
fn a_pies_labels_never_cover_each_other() {
    let vals = [50.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0];
    let items = labelled_pie("Slice number ", &vals, r#"<c:dLblPos val="bestFit"/>"#);
    let w = words(&items);
    for (k, (a, ..)) in w.iter().enumerate() {
        assert!(a[0] >= 0.0 && a[1] >= 0.0 && a[0] + a[2] <= 400.0 && a[1] + a[3] <= 260.0, "{a:?}");
        for (b, ..) in &w[k + 1..] {
            assert!(a[0] + 2.0 >= b[0] + b[2] || b[0] + 2.0 >= a[0] + a[2] || a[1] + 1.0 >= b[1] + b[3] || b[1] + 1.0 >= a[1] + a[3], "{a:?} {b:?}");
        }
    }
}

#[test]
fn a_moved_label_gets_a_line_only_when_it_is_off_the_pie() {
    let lines = |x: f32, y: f32| {
        let moved = format!(r#"<c:dLbl><c:idx val="0"/><c:layout><c:manualLayout><c:x val="{x}"/><c:y val="{y}"/></c:manualLayout></c:layout><c:dLblPos val="bestFit"/><c:showCatName val="1"/></c:dLbl>"#);
        labelled_pie("C", &[1.0, 1.0], &moved).iter().filter(|i| matches!(i, GraphicItem::Path { fill: None, segs, .. } if (2..=3).contains(&segs.len()))).count()
    };
    assert_eq!((lines(0.15, 0.0), lines(-0.1, 0.0)), (1, 0));
}

#[test]
fn the_parts_of_a_label_are_apart_as_word_has_them() {
    let pie = |lang: &str, more: &str| {
        let labels = format!(r#"<c:dLbls><c:dLblPos val="ctr"/><c:showCatName val="1"/>{more}</c:dLbls>"#);
        let x = format!(r#"<c:chartSpace {NS}><c:lang val="{lang}"/><c:chart><c:plotArea><c:pieChart>{}</c:pieChart></c:plotArea></c:chart></c:chartSpace>"#, ser(0, "A", &[3.0], &labels));
        let items = chart_items(&crate::xml::parse(x.as_bytes()).unwrap(), &THEME_COLORS, 400.0, 260.0);
        texts(&items).join("|")
    };
    let (value, share) = (r#"<c:showVal val="1"/>"#, r#"<c:showPercent val="1"/>"#);
    assert_eq!([pie("en-US", value), pie("hu-HU", value), pie("en-US", share)], ["C0, 3", "C0; 3", "C0|100%"]);
}

#[test]
fn names_under_an_axis_turn_when_they_have_no_room() {
    use super::ink::Face;
    let face = Face { size: 10.0, color: RED, bold: false, font: None, italic: false, under: false, strike: false, alpha: 1.0, art: None };
    let line = face.line();
    let names = |s: &str| vec![s.to_string(); 3];
    let turn = |s: &str, band: f32| super::canvas::turn_to_fit(&names(s), band, &face);
    assert_eq!(turn("Short", 80.0), None);
    assert_eq!(turn("a few words in lines", 50.0), None, "they break first");
    assert_eq!(turn("Incomprehensibilities", 30.0), Some(-45.0));
    assert_eq!(turn("Incomprehensibilities", line * 1.2), Some(-90.0), "too narrow to lean");
}

#[test]
fn number_codes_are_followed_in_every_section() {
    use super::format::format_value;
    let f = |v: f64, code: &str| format_value(v, code, 0.0);
    // A section each for positive, negative and zero, or for what the code asks.
    assert_eq!((f(0.0, r#"[<>0]General;"kt""#), f(2.5, r#"[<>0]General;"kt""#), f(-5.0, r#"[<>0]General;"kt""#)), ("kt".into(), "2.5".into(), "-5".into()));
    assert_eq!((f(0.0, r#"0;-0;"none""#), f(-3.0, "0;(0);0"), f(-5.0, "[>=1000]0;0.0")), ("none".into(), "(3)".into(), "-5.0".into()));
    assert_eq!(f(0.0, "0;-0;;@"), "");
    // Thousands, digits that show only when they count.
    assert_eq!((f(1_234_000.0, r#"#,##0,"K""#), f(0.5, "0.##"), f(0.0, "#,##0"), f(0.25, "#.00")), ("1,234K".into(), "0.5".into(), "0".into(), ".25".into()));
    assert_eq!(f(3.0, "General"), "3");
}

#[test]
fn a_date_code_names_months_in_the_language_it_asks_for() {
    use super::format::{date_text, excel_stamp};
    let day = excel_stamp(42005.0, false).unwrap();
    assert_eq!(date_text(day, r"[$-40E]yyyy\ mmmm;@"), "2015 január");
    assert_eq!(date_text(day, "[$-409]mmm yyyy"), "Jan 2015");
    assert_eq!(date_text(day, "[$-415]d mmmm"), "1 stycznia");
    assert_eq!(date_text(day, "mmmm"), "January");
}

#[test]
fn a_value_axis_has_the_steps_word_gives_it() {
    use super::plot::nice_scale;
    // Measured in pictures of Word and Excel: the data's ends, and the axis they gave.
    for (lo, hi, want) in [(1400.0, 1927.0, (0.0, 2500.0, 500.0)), (430.0, 1280.0, (0.0, 1400.0, 200.0)), (10.0, 90.0, (0.0, 100.0, 10.0)), (2.0, 2.0, (0.0, 2.5, 0.5)), (-3.5, 3.5, (-4.0, 4.0, 1.0)), (2.0, 5.0, (0.0, 6.0, 1.0)), (12.0, 32.0, (0.0, 35.0, 5.0))] {
        let s = nice_scale(lo, hi, true, None, None);
        assert!((s.lo - want.0).abs() < 1e-9 && (s.hi - want.1).abs() < 1e-9 && (s.step - want.2).abs() < 1e-9, "{lo}..{hi}: {s:?}");
    }
}

#[test]
fn days_on_an_axis_are_labelled_by_the_month_when_there_are_many() {
    let points = |f: &dyn Fn(usize) -> String| (0..365).map(|k| format!(r#"<c:pt idx="{k}"><c:v>{}</c:v></c:pt>"#, f(k))).collect::<String>();
    let (days, vals) = (points(&|k| (43466 + k).to_string()), points(&|k| (k % 7).to_string()));
    let plot = format!(
        r#"<c:barChart><c:barDir val="col"/><c:ser><c:cat><c:numLit><c:formatCode>m/d/yyyy</c:formatCode><c:ptCount val="365"/>{days}</c:numLit></c:cat><c:val><c:numLit><c:ptCount val="365"/>{vals}</c:numLit></c:val></c:ser>{IDS}</c:barChart><c:dateAx><c:axId val="1"/><c:axPos val="b"/></c:dateAx><c:valAx><c:axId val="2"/><c:axPos val="l"/></c:valAx>"#
    );
    let items = draw(&plot);
    let dates: Vec<&str> = texts(&items).into_iter().filter(|t| t.contains("/2019")).collect();
    assert_eq!((dates.len(), dates[0], dates[1], dates[11]), (12, "1/1/2019", "2/1/2019", "12/1/2019"));
    assert!(items.iter().any(|i| matches!(i, GraphicItem::Text { text, angle, .. } if text == "3/1/2019" && *angle == -45.0)));
}

#[test]
fn a_chart_with_depth_ends_at_its_highest_value() {
    let plot = |kind: &str, max: f64| format!(r#"<c:{kind}><c:barDir val="col"/>{}{IDS}</c:{kind}>{AXES}"#, ser(0, "S", &[200.0, max], ""));
    assert!(texts(&draw(&plot("bar3DChart", 400.0))).iter().all(|t| *t != "450"));
    assert!(texts(&draw(&plot("barChart", 400.0))).contains(&"450"));
}

/// The chart of `plot` (400 x 260 points) as the program draws it, with a theme.
fn themed(plot: &str, more: &str) -> Vec<GraphicItem> {
    let line = crate::xml::parse(r#"<a:ln w="9525"><a:solidFill><a:schemeClr val="phClr"><a:shade val="95000"/><a:satMod val="105000"/></a:schemeClr></a:solidFill></a:ln>"#.as_bytes()).ok();
    let x = crate::xml::parse(format!(r#"<c:chartSpace {NS}><c:chart><c:plotArea>{plot}</c:plotArea>{more}</c:chart></c:chartSpace>"#).as_bytes()).unwrap();
    shoot((400.0, 260.0), Stock { font: "Calibri".into(), line, ..Stock::default() }, || chart_items(&x, &THEME_COLORS, 400.0, 260.0)).0
}

#[test]
fn a_chart_that_names_no_style_has_the_second_with_its_border_and_lines() {
    let items = themed(&format!(r#"<c:barChart><c:barDir val="col"/>{}{IDS}</c:barChart>{AXES}"#, ser(0, "A", &[3.0, 5.0], "")), "");
    let grey = |i: &&GraphicItem| matches!(i, GraphicItem::Shape { stroke: Some(c), .. } | GraphicItem::Path { stroke: Some(c), .. } if c.0 == c.1 && (0x84..=0x8A).contains(&c.0));
    // The border of the whole chart, the grid and the axes.
    assert!(items.iter().filter(grey).count() >= 4, "{items:?}");
    assert!(items.iter().any(|i| matches!(i, GraphicItem::Text { color: Rgb(0, 0, 0), .. })));
}

#[test]
fn shares_of_a_pie_add_up_to_a_hundred() {
    let pie = |vals: &[f64]| -> Vec<String> {
        let ser = ser(0, "A", vals, r#"<c:dLbls><c:showPercent val="1"/></c:dLbls>"#);
        texts(&draw(&format!(r#"<c:pieChart>{ser}</c:pieChart>"#))).iter().filter(|t| t.ends_with('%')).map(|t| t.to_string()).collect()
    };
    // Both as Word writes them.
    assert_eq!(pie(&[8.2, 3.2, 1.4, 1.2]), ["59%", "23%", "10%", "8%"]);
    assert_eq!(pie(&[6.23, 18.46, 7.32, 25.72, 42.27]), ["6%", "19%", "7%", "26%", "42%"]);
}

#[test]
fn a_title_without_words_says_what_it_is() {
    let axes = AXES.replace(r#"<c:majorGridlines/>"#, r#"<c:majorGridlines/><c:title><c:overlay val="0"/></c:title>"#);
    let items = draw(&format!(r#"<c:barChart><c:barDir val="col"/>{}{IDS}</c:barChart>{axes}"#, ser(0, "A", &[3.0, 5.0], "")));
    assert!(items.iter().any(|i| matches!(i, GraphicItem::Text { text, bold: true, .. } if text == "Axis Title")), "{:?}", texts(&items));
}

#[test]
fn a_long_name_beside_the_plot_goes_on_in_more_lines() {
    let sers = ser(0, "A name that is far too long for one line", &[3.0, 5.0], "") + &ser(1, "B", &[2.0, 4.0], "");
    let plot = format!(r#"<c:barChart><c:barDir val="col"/>{sers}{IDS}</c:barChart>{AXES}"#);
    let items = draw_in(&plot, "", r#"<c:legend><c:legendPos val="r"/></c:legend>"#);
    let t = texts(&items);
    assert!(!t.iter().any(|t| t.contains('…')), "{t:?}");
    assert!(t.join(" ").contains("A name that is far too long for one line"), "{t:?}");
}

#[test]
fn markers_the_file_does_not_name_differ_by_series() {
    let sers: String = (0..3).map(|i| ser(i, "S", &[1.0 + i as f64, 2.0], "")).collect();
    let marks = |marker: &str| {
        let items = themed(&format!(r#"<c:lineChart>{sers}{marker}{IDS}</c:lineChart>{AXES}"#), "");
        let square = items.iter().any(|i| matches!(i, GraphicItem::Shape { kind: ShapeKind::Rectangle, rect, .. } if rect[2] < 10.0 && rect[2] == rect[3]));
        let points = |n: usize| items.iter().filter(|i| matches!(i, GraphicItem::Path { fill: Some(_), segs, .. } if segs.len() == n)).count();
        (points(5), square, points(4))
    };
    // A diamond, a square and a triangle for each of the two points.
    assert_eq!(marks(r#"<c:marker val="1"/>"#), (2, true, 2));
    assert_eq!(marks(""), (0, false, 0));
}

#[test]
fn a_low_surface_has_few_bands_and_its_legend_the_same() {
    let sers: String = (0..3).map(|i| ser(i, "S", &[1.0, 5.0, 3.0], "")).collect();
    let plot = format!(r#"<c:surface3DChart>{sers}{IDS}<c:axId val="3"/></c:surface3DChart>{AXES}<c:serAx><c:axId val="3"/></c:serAx>"#);
    let bands = |h: f32| {
        let x = format!(r#"<c:chartSpace {NS}><c:chart><c:plotArea>{plot}</c:plotArea><c:legend><c:legendPos val="b"/></c:legend></c:chart></c:chartSpace>"#);
        let items = chart_items(&crate::xml::parse(x.as_bytes()).unwrap(), &THEME_COLORS, 300.0, h);
        texts(&items).iter().filter(|t| t.contains('-')).count()
    };
    assert!(bands(110.0) < bands(500.0), "{} {}", bands(110.0), bands(500.0));
}

#[test]
fn the_axis_of_a_chart_seen_from_behind_stands_on_the_right_and_its_rows_on_the_left() {
    let sers: String = (0..3).map(|i| ser(i, &format!("Row {i}"), &[1.0, 5.0, 3.0], "")).collect();
    let axes = AXES.replace(r#"<c:axPos val="l"/>"#, r#"<c:axPos val="r"/>"#);
    let plot = format!(r#"<c:surface3DChart>{sers}{IDS}<c:axId val="3"/></c:surface3DChart>{axes}<c:serAx><c:axId val="3"/></c:serAx>"#);
    let items = draw_in(&plot, r#"<c:view3D><c:rotX val="20"/><c:rotY val="170"/><c:rAngAx val="0"/></c:view3D>"#, "");
    let (mut ticks, mut rows) = (0, 0);
    for i in &items {
        if let GraphicItem::Text { rect, text, .. } = i {
            if text.parse::<f64>().is_ok() {
                ticks += 1;
                assert!(rect[0] > 200.0, "{i:?}");
            } else if text.starts_with("Row") {
                rows += 1;
                assert!(rect[0] >= 0.0 && rect[0] + rect[2] < 200.0, "{i:?}");
            }
        }
    }
    assert!(ticks > 2 && rows > 1, "{ticks} {rows}");
}
