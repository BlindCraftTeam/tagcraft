//! The shapes of Word 97-2003 (MSOSPT, [MS-ODRAW] §2.4.24) as DrawingML presets. The older adjust
//! values are places on a 21600 × 21600 grid stretched over the shape's frame, or turns in 1/65536
//! degree; the presets' are shares, in 1/100 000, of the shorter side or of the width or height, and
//! turns in 1/60 000 degree.

use crate::Preset;

/// The older grid's size.
const GRID: f64 = 21_600.0;
const HALF: f64 = GRID / 2.0;
/// The whole of a side, in the presets' values.
const WHOLE: f64 = 100_000.0;

/// A 1/65536 degree turn in 1/60 000 degree, 0 to a whole turn.
fn turn(v: f64) -> f64 {
    (v / 65_536.0).rem_euclid(360.0) * 60_000.0
}

/// Shape `spt` at `w` × `h` with the adjust values the file gives (`None`: the shape's own). `None`
/// for shapes that are no preset's: freeforms, WordArt, picture frames and numbers not defined.
pub fn old(spt: u32, w: f32, h: f32, given: &[Option<i32>]) -> Option<Preset> {
    let (w, h) = (f64::from(w).max(0.01), f64::from(h).max(0.01));
    // A share of the grid across or down as one of the shorter side.
    let (by_w, by_h) = (w / w.min(h), h / w.min(h));
    let a = |i: usize, own: f64| given.get(i).copied().flatten().map_or(own, f64::from);
    let share = |v: f64| v / GRID * WHOLE;
    let plain = |name: &'static str| Some(Preset::new(name));
    let with = |name: &'static str, adj: Vec<f64>| Some(Preset { adj, ..Preset::new(name) });
    // A callout with a line: its points from the far end to the box, across then down; the preset
    // has them from the box, down then across.
    let line_callout = |name: &'static str, own: &[f64]| {
        let points: Vec<f64> = own.iter().enumerate().map(|(i, v)| a(i, *v)).collect();
        let adj = points.as_chunks::<2>().0.iter().rev().flat_map(|[x, y]| [share(*y), share(*x)]).collect();
        with(name, adj)
    };
    const ONE: [f64; 4] = [-8280.0, 24300.0, -1800.0, 4050.0];
    const UPRIGHT: [f64; 4] = [-1800.0, 24300.0, -1800.0, 4050.0];
    const TWO: [f64; 6] = [-10080.0, 24300.0, -3600.0, 4050.0, -1800.0, 4050.0];
    const THREE: [f64; 8] = [23400.0, 24400.0, 25200.0, 21600.0, 25200.0, 4050.0, 23400.0, 4050.0];
    // A block arrow: how far in its shaft is from the side, and where its head starts.
    let shaft = |inset: f64| (HALF - inset) / HALF * WHOLE;
    match spt {
        1 => plain("rect"),
        2 => with("roundRect", vec![share(a(0, 3600.0))]),
        3 => plain("ellipse"),
        4 => plain("diamond"),
        5 => with("triangle", vec![share(a(0, 10800.0))]),
        6 => plain("rtTriangle"),
        7 => with("parallelogram", vec![share(a(0, 5400.0)) * by_w]),
        8 => Some(Preset { adj: vec![share(a(0, 5400.0)) * by_w], flip_v: true, ..Preset::new("trapezoid") }),
        9 => with("hexagon", vec![share(a(0, 5400.0)) * by_w, 115_470.0]),
        10 => with("octagon", vec![share(a(0, 6326.0))]),
        11 => with("plus", vec![share(a(0, 5400.0))]),
        12 => plain("star5"),
        13 => with("rightArrow", vec![shaft(a(1, 5400.0)), share(GRID - a(0, 16200.0)) * by_w]),
        15 => with("homePlate", vec![share(GRID - a(0, 16200.0)) * by_w]),
        16 => with("cube", vec![share(a(0, 5400.0))]),
        19 => with("arc", vec![turn(a(0, -5_898_240.0)), turn(a(1, 0.0))]),
        20 | 32 => plain("line"),
        21 => with("plaque", vec![share(a(0, 3600.0))]),
        22 => with("can", vec![share(a(0, 5400.0)) * by_h]),
        23 => with("donut", vec![share(a(0, 5400.0))]),
        33 => plain("bentConnector2"),
        34 => with("bentConnector3", vec![share(a(0, 10800.0))]),
        35 => plain("bentConnector4"),
        36 => plain("bentConnector5"),
        37 => plain("curvedConnector2"),
        38 => with("curvedConnector3", vec![share(a(0, 10800.0))]),
        39 => plain("curvedConnector4"),
        40 => plain("curvedConnector5"),
        178 => line_callout("callout1", &UPRIGHT),
        41 => line_callout("callout1", &ONE),
        42 => line_callout("callout2", &TWO),
        43 => line_callout("callout3", &THREE),
        179 => line_callout("accentCallout1", &UPRIGHT),
        44 => line_callout("accentCallout1", &ONE),
        45 => line_callout("accentCallout2", &TWO),
        46 => line_callout("accentCallout3", &THREE),
        180 => line_callout("borderCallout1", &UPRIGHT),
        47 => line_callout("borderCallout1", &ONE),
        48 => line_callout("borderCallout2", &TWO),
        49 => line_callout("borderCallout3", &THREE),
        181 => line_callout("accentBorderCallout1", &UPRIGHT),
        50 => line_callout("accentBorderCallout1", &ONE),
        51 => line_callout("accentBorderCallout2", &TWO),
        52 => line_callout("accentBorderCallout3", &THREE),
        53 => with("ribbon", vec![share(a(1, 2700.0)), share((HALF - a(0, 5400.0)) * 2.0)]),
        54 => with("ribbon2", vec![share(GRID - a(1, 18900.0)), share((HALF - a(0, 5400.0)) * 2.0)]),
        55 => with("chevron", vec![share(GRID - a(0, 16200.0)) * by_w]),
        56 => plain("pentagon"),
        57 => with("noSmoking", vec![share(a(0, 2700.0))]),
        58 => with("star8", vec![share(HALF - a(0, 2538.0))]),
        59 => with("star16", vec![share(HALF - a(0, 2700.0))]),
        60 => with("star32", vec![share(HALF - a(0, 2700.0))]),
        61 | 62 | 63 | 106 => {
            let name = match spt {
                61 => "wedgeRectCallout",
                62 => "wedgeRoundRectCallout",
                63 => "wedgeEllipseCallout",
                _ => "cloudCallout",
            };
            let mut adj = vec![share(a(0, 1350.0) - HALF), share(a(1, 25920.0) - HALF)];
            if spt == 62 {
                adj.push(16_667.0);
            }
            with(name, adj)
        }
        64 => with("wave", vec![share(a(0, 2809.0)), share(a(1, 10800.0) - HALF)]),
        65 => with("foldedCorner", vec![share(GRID - a(0, 18900.0))]),
        66 => with("leftArrow", vec![shaft(a(1, 5400.0)), share(a(0, 5400.0)) * by_w]),
        67 => with("downArrow", vec![shaft(a(1, 5400.0)), share(GRID - a(0, 16200.0)) * by_h]),
        68 => with("upArrow", vec![shaft(a(1, 5400.0)), share(a(0, 5400.0)) * by_h]),
        69 => with("leftRightArrow", vec![shaft(a(1, 5400.0)), share(a(0, 4320.0)) * by_w]),
        70 => with("upDownArrow", vec![shaft(a(0, 5400.0)), share(a(1, 4320.0)) * by_h]),
        71 => plain("irregularSeal1"),
        72 => plain("irregularSeal2"),
        73 => plain("lightningBolt"),
        74 => plain("heart"),
        76 => with("quadArrow", vec![share((HALF - a(1, 8640.0)) * 2.0), share(HALF - a(0, 6480.0)), share(a(2, 4320.0))]),
        77 => with("leftArrowCallout", callout_arrow(share, by_h, by_w, [a(1, 5400.0), a(3, 8100.0)], a(2, 3600.0), GRID - a(0, 7200.0))),
        78 => with("rightArrowCallout", callout_arrow(share, by_h, by_w, [a(1, 5400.0), a(3, 8100.0)], GRID - a(2, 18000.0), a(0, 14400.0))),
        79 => with("upArrowCallout", callout_arrow(share, by_w, by_h, [a(1, 5400.0), a(3, 8100.0)], a(2, 3600.0), GRID - a(0, 7200.0))),
        80 => with("downArrowCallout", callout_arrow(share, by_w, by_h, [a(1, 5400.0), a(3, 8100.0)], GRID - a(2, 18000.0), a(0, 14400.0))),
        81 => with("leftRightArrowCallout", callout_arrow(share, by_h, by_w, [a(1, 5400.0), a(3, 8100.0)], a(2, 2700.0), (HALF - a(0, 5400.0)) * 2.0)),
        82 => with("upDownArrowCallout", callout_arrow(share, by_w, by_h, [a(1, 5400.0), a(3, 8100.0)], a(2, 2700.0), (HALF - a(0, 5400.0)) * 2.0)),
        83 => with("quadArrowCallout", callout_arrow(share, 1.0, 1.0, [a(1, 8100.0), a(3, 9450.0)], a(2, 2700.0), (HALF - a(0, 5400.0)) * 2.0)),
        84 => with("bevel", vec![share(a(0, 2700.0))]),
        85 => with("leftBracket", vec![share(a(0, 1800.0)) * by_h]),
        86 => with("rightBracket", vec![share(a(0, 1800.0)) * by_h]),
        87 => with("leftBrace", vec![share(a(0, 1800.0)) * by_h, share(a(1, 10800.0))]),
        88 => with("rightBrace", vec![share(a(0, 1800.0)) * by_h, share(a(1, 10800.0))]),
        89 => plain("leftUpArrow"),
        90 => plain("bentUpArrow"),
        91 => plain("bentArrow"),
        92 => with("star24", vec![share(HALF - a(0, 2700.0))]),
        93 => with("stripedRightArrow", vec![shaft(a(1, 5400.0)), share(GRID - a(0, 16200.0)) * by_w]),
        94 => with("notchedRightArrow", vec![shaft(a(1, 5400.0)), share(GRID - a(0, 16200.0)) * by_w]),
        // the arch's left end; its right one mirrors it
        95 => {
            let left = turn(a(0, 11_796_480.0));
            with("blockArc", vec![left, (32_400_000.0 - left).rem_euclid(21_600_000.0), share(HALF - a(1, 5400.0))])
        }
        96 => with("smileyFace", vec![(a(0, 17520.0) - 16515.0) / 1005.0 * 4653.0]),
        97 => with("verticalScroll", vec![share(a(0, 2700.0))]),
        98 => with("horizontalScroll", vec![share(a(0, 2700.0))]),
        // half round, with a band a quarter as thick as the shape is wide
        99 | 100 => with("circularArrow", vec![25_000.0, 1_142_319.0, 20_457_681.0, 10_800_000.0, 25_000.0]),
        101 => plain("uturnArrow"),
        102 => plain("curvedRightArrow"),
        103 => plain("curvedLeftArrow"),
        104 => plain("curvedUpArrow"),
        105 => plain("curvedDownArrow"),
        107 => plain("ellipseRibbon"),
        108 => plain("ellipseRibbon2"),
        109 => plain("flowChartProcess"),
        110 => plain("flowChartDecision"),
        111 => plain("flowChartInputOutput"),
        112 => plain("flowChartPredefinedProcess"),
        113 => plain("flowChartInternalStorage"),
        114 => plain("flowChartDocument"),
        115 => plain("flowChartMultidocument"),
        116 => plain("flowChartTerminator"),
        117 => plain("flowChartPreparation"),
        118 => plain("flowChartManualInput"),
        119 => plain("flowChartManualOperation"),
        120 => plain("flowChartConnector"),
        121 => plain("flowChartPunchedCard"),
        122 => plain("flowChartPunchedTape"),
        123 => plain("flowChartSummingJunction"),
        124 => plain("flowChartOr"),
        125 => plain("flowChartCollate"),
        126 => plain("flowChartSort"),
        127 => plain("flowChartExtract"),
        128 => plain("flowChartMerge"),
        129 => plain("flowChartOfflineStorage"),
        130 => plain("flowChartOnlineStorage"),
        131 => plain("flowChartMagneticTape"),
        132 => plain("flowChartMagneticDisk"),
        133 => plain("flowChartMagneticDrum"),
        134 => plain("flowChartDisplay"),
        135 => plain("flowChartDelay"),
        176 => plain("flowChartAlternateProcess"),
        177 => plain("flowChartOffpageConnector"),
        182 => plain("leftRightUpArrow"),
        183 => with("sun", vec![share(a(0, 5400.0))]),
        184 => with("moon", vec![share(a(0, 10800.0))]),
        185 => with("bracketPair", vec![share(a(0, 3600.0))]),
        186 => with("bracePair", vec![share(a(0, 1800.0))]),
        187 => with("star4", vec![share(HALF - a(0, 8100.0))]),
        188 => with("doubleWave", vec![share(a(0, 1404.0)), share(a(1, 10800.0) - HALF)]),
        189 => with("actionButtonBlank", vec![share(a(0, 1350.0))]),
        190 => with("actionButtonHome", vec![share(a(0, 1350.0))]),
        191 => with("actionButtonHelp", vec![share(a(0, 1350.0))]),
        192 => with("actionButtonInformation", vec![share(a(0, 1350.0))]),
        193 => with("actionButtonForwardNext", vec![share(a(0, 1350.0))]),
        194 => with("actionButtonBackPrevious", vec![share(a(0, 1350.0))]),
        195 => with("actionButtonEnd", vec![share(a(0, 1350.0))]),
        196 => with("actionButtonBeginning", vec![share(a(0, 1350.0))]),
        197 => with("actionButtonReturn", vec![share(a(0, 1350.0))]),
        198 => with("actionButtonDocument", vec![share(a(0, 1350.0))]),
        199 => with("actionButtonSound", vec![share(a(0, 1350.0))]),
        200 => with("actionButtonMovie", vec![share(a(0, 1350.0))]),
        // No longer offered by any program: a thick arrow, a balloon and a seal.
        14 => plain("rightArrow"),
        17 => plain("wedgeRoundRectCallout"),
        18 => plain("star16"),
        _ => None,
    }
}

/// WordArt's shapes, 136 on, as DrawingML's text warps.
const WARPS: [&str; 40] = [
    "textPlain",
    "textStop",
    "textTriangle",
    "textTriangleInverted",
    "textChevron",
    "textChevronInverted",
    "textRingInside",
    "textRingOutside",
    "textArchUp",
    "textArchDown",
    "textCircle",
    "textButton",
    "textArchUpPour",
    "textArchDownPour",
    "textCirclePour",
    "textButtonPour",
    "textCurveUp",
    "textCurveDown",
    "textCascadeUp",
    "textCascadeDown",
    "textWave1",
    "textWave2",
    "textDoubleWave1",
    "textWave4",
    "textInflate",
    "textDeflate",
    "textInflateBottom",
    "textDeflateBottom",
    "textInflateTop",
    "textDeflateTop",
    "textDeflateInflate",
    "textDeflateInflateDeflate",
    "textFadeRight",
    "textFadeLeft",
    "textFadeUp",
    "textFadeDown",
    "textSlantUp",
    "textSlantDown",
    "textCanUp",
    "textCanDown",
];

/// The text warp an older WordArt shape bends its letters by.
pub fn warp(spt: u32) -> Option<&'static str> {
    WARPS.get(spt.checked_sub(136)? as usize).copied()
}

/// A box with an arrow: `[head, shaft]` are how far in the head and the shaft are from the sides,
/// `long` how long the head is and `body` how long the box.
fn callout_arrow(share: impl Fn(f64) -> f64, across: f64, along: f64, [head, shaft]: [f64; 2], long: f64, body: f64) -> Vec<f64> {
    vec![share((HALF - shaft) * 2.0) * across, share(HALF - head) * across, share(long) * along, share(body)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_shapes_are_the_presets_they_became() {
        // at their own adjust values and as wide as they are high, the two are the same
        for (spt, own) in [(2, vec![16_667.0]), (7, vec![25_000.0]), (10, vec![29_287.0]), (13, vec![50_000.0, 25_000.0]), (22, vec![25_000.0]), (55, vec![25_000.0]), (96, vec![4653.0]), (187, vec![12_500.0])] {
            let o = old(spt, 100.0, 100.0, &[]).unwrap();
            assert!(o.adj.len() == own.len() && o.adj.iter().zip(&own).all(|(a, b)| (a - b).abs() < 1.0), "{spt}: {:?} {own:?}", o.adj);
        }
        // a callout's point, from the shape's middle
        assert_eq!(old(61, 50.0, 80.0, &[Some(32_400), Some(0)]).unwrap().adj, [100_000.0, -50_000.0]);
        // a head a quarter of the way along an arrow four times as long as high is as long as the arrow is high
        assert_eq!(old(13, 400.0, 100.0, &[None, Some(2700)]).unwrap().adj, [75_000.0, 100_000.0]);
        assert_eq!(old(95, 10.0, 10.0, &[]).unwrap().adj, [10_800_000.0, 0.0, 25_000.0]);
        assert!(warp(136) == Some("textPlain") && warp(175) == Some("textCanDown") && warp(135).is_none() && warp(176).is_none());
        assert!(old(0, 10.0, 10.0, &[]).is_none() && old(136, 10.0, 10.0, &[]).is_none() && old(203, 10.0, 10.0, &[]).is_none());
    }

    #[test]
    fn every_older_shape_has_an_outline_or_a_kind() {
        for spt in 0..=250 {
            for values in [vec![], vec![Some(i32::MIN); 10], vec![Some(i32::MAX); 10], vec![Some(0); 10]] {
                if let Some(o) = old(spt, 90.0, 30.0, &values) {
                    assert!(crate::has_kind(&o.name) || o.is_outline() && !o.faces(90.0, 30.0).is_empty(), "{spt} {}", o.name);
                }
            }
        }
    }
}
