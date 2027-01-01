//! TagCraft: bold, italic and the like asked for by both a paragraph's style and a run's own character
//! style cancel out, as Word draws them (ECMA-376 Part 1, 17.7.3): Strong in a bold heading is not bold.
//! The model lets the character style's win, so such runs say it of themselves.

use craft_wordmodel::Paragraph;
use craft_wordmodel::props::CharProps;
use craft_wordmodel::styles::StyleSheet;

type Look = (fn(&CharProps) -> Option<bool>, fn(&mut CharProps));

const LOOKS: [Look; 12] = [
    (|c| c.bold, |c| c.bold = Some(false)),
    (|c| c.bold_cs, |c| c.bold_cs = Some(false)),
    (|c| c.italic, |c| c.italic = Some(false)),
    (|c| c.italic_cs, |c| c.italic_cs = Some(false)),
    (|c| c.caps, |c| c.caps = Some(false)),
    (|c| c.small_caps, |c| c.small_caps = Some(false)),
    (|c| c.strike, |c| c.strike = Some(false)),
    (|c| c.outline, |c| c.outline = Some(false)),
    (|c| c.shadow, |c| c.shadow = Some(false)),
    (|c| c.emboss, |c| c.emboss = Some(false)),
    (|c| c.engrave, |c| c.engrave = Some(false)),
    (|c| c.hidden, |c| c.hidden = Some(false)),
];

/// Turn off, in each run of `para`, the looks its character style and the paragraph's style both turn on.
/// What the document's defaults turn on stays on, and what the run says itself stands.
pub fn cancel(styles: &StyleSheet, para: &mut Paragraph) {
    if para.mark.style.is_none() && para.runs.iter().all(|r| r.props.style.is_none()) {
        return;
    }
    let on = |id: &str, look: &Look| styles.chain(id).iter().rev().find_map(|s| look.0(&s.chr)) == Some(true);
    let under = para.props.style.as_deref().unwrap_or("Normal");
    let both: Vec<&Look> = LOOKS.iter().filter(|l| l.0(&styles.default_chr) != Some(true) && on(under, l)).collect();
    if both.is_empty() {
        return;
    }
    // The paragraph's mark too: its list number has its look.
    for props in para.runs.iter_mut().map(|r| &mut r.props).chain([&mut para.mark]) {
        let Some(own) = props.style.clone() else { continue };
        for look in &both {
            if look.0(props).is_none() && on(&own, look) {
                look.1(props);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use craft_wordmodel::styles::{Style, StyleKind};

    #[test]
    fn a_look_both_styles_ask_for_is_off() {
        let mut sheet = StyleSheet::empty();
        let style = |id: &str, kind, bold, italic| Style {
            id: id.into(),
            kind,
            chr: CharProps { bold, italic, ..CharProps::default() },
            ..Style::default()
        };
        sheet.styles.push(style("Heading1", StyleKind::Paragraph, Some(true), None));
        sheet.styles.push(style("Strong", StyleKind::Character, Some(true), Some(true)));
        let strong = CharProps { style: Some("Strong".into()), ..CharProps::default() };
        let mut p = Paragraph::with_text("word", strong.clone());
        cancel(&sheet, &mut p);
        assert_eq!(p.runs[0].props.bold, None, "bold alone stays the character style's");
        p.props.style = Some("Heading1".into());
        cancel(&sheet, &mut p);
        assert_eq!((p.runs[0].props.bold, p.runs[0].props.italic), (Some(false), None));
        let mut own = Paragraph::with_text("word", CharProps { bold: Some(true), ..strong });
        own.props.style = Some("Heading1".into());
        cancel(&sheet, &mut own);
        assert_eq!(own.runs[0].props.bold, Some(true), "what the run says stands");
    }
}
