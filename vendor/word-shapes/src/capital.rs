//! Dropped capitals: Word keeps the large first letters in a paragraph of their own, in a frame
//! beside the paragraph they start. They are read as that paragraph's first letters.

use craft_wordmodel::para::Paragraph;
use craft_wordmodel::resolve::MAX_DROP_CAP_DISTANCE;

/// The most bytes of text dropped as one.
pub const MOST: usize = 16;

/// Whether `prev` holds the dropped letters `next` starts with: letters that are in their frame still, not
/// in front of a paragraph already.
pub fn starts(prev: &Paragraph, next: &Paragraph) -> bool {
    prev.props.drop_cap.is_some() && prev.props.frame.is_some() && prev.section.is_none() && !prev.text.is_empty() && prev.text.len() <= MOST && next.props.drop_cap.is_none()
}

/// `next` with the dropped letters of `letters` in front of its text.
pub fn joined(mut letters: Paragraph, next: Paragraph) -> Paragraph {
    let mut props = next.props.clone();
    props.drop_cap = letters.props.drop_cap;
    props.drop_cap_margin = letters.props.drop_cap_margin;
    let of_frame = letters.props.frame.as_ref().map(|f| f.h_space).filter(|d| *d > 0.0).map(|d| d.min(MAX_DROP_CAP_DISTANCE));
    props.drop_cap_distance = letters.props.drop_cap_distance.or(of_frame);
    // A letter in a font of its own: the drop cap's font, the letter itself in the text's.
    let cap_font = letters.runs.first().and_then(|r| r.props.font.clone());
    let text_font = next.runs.first().and_then(|r| r.props.font.clone());
    if cap_font.is_some() && cap_font != text_font {
        for r in letters.runs.iter_mut().filter(|r| r.props.font == cap_font) {
            r.props.font = text_font.clone();
        }
        props.drop_cap_font = cap_font;
    }
    letters.append(next);
    letters.props = props;
    letters
}
