//! TagCraft: headings and notes in the margin beside the text, made with frames that name no place down
//! the page.
//!
//! Such a frame stands where its paragraph is, and Word sets the text after it beside it. The layout
//! keeps one in the flow of the text, over that text; where the text after it leaves as much room on its
//! left as the frame is wide, it is given a place there. One that is measured from the page stands
//! right beside the text, in the page's margin too; one measured from the text, where the text's column
//! starts.

use std::sync::Arc;

use wordcraft_doc::props::TextFrame;
use wordcraft_doc::{Block, Document};

/// Gives the frames of `doc`'s text that stand beside the paragraph after them a place from it.
pub fn settle(doc: &mut Document) {
    let frame_of = |doc: &Document, at: usize| {
        let p = doc.body.get(at)?.as_para().filter(|p| p.section.is_none())?;
        doc.styles.resolve_para_in(&p.props, None).frame
    };
    let mut at = 0;
    while at < doc.body.len() {
        let Some(frame) = frame_of(doc, at).filter(|f| without_a_place_down(f)) else {
            at += 1;
            continue;
        };
        let end = (at + 1..doc.body.len()).find(|&i| frame_of(doc, i).as_ref() != Some(&frame)).unwrap_or(doc.body.len());
        // one with a distance from the page's edge or a side of its own keeps it
        let from_the_text = frame.x.abs() < 0.01 && frame.x_align.as_deref().is_none_or(|a| a == "left");
        let from_the_page = frame.h_anchor == "page";
        let place = doc.body.get(end).and_then(|b| b.as_para()).zip(frame.w).and_then(|(next, w)| {
            let section = doc.body.iter().skip(end).filter_map(|b| b.as_para()?.section.as_deref()).next().unwrap_or(&doc.last_section);
            let next = doc.styles.resolve_para_in(&next.props, None);
            let x = next.indent_left + next.indent_first.min(0.0) - w - frame.h_space;
            let least = if from_the_page { -(section.margin_left + section.gutter) } else { 0.0 };
            let one_column = section.columns.count < 2 || !from_the_page;
            (next.frame.is_none() && !next.bidi && one_column && x >= least - 1.0).then_some(if from_the_page { x } else { 0.0 })
        });
        if let Some(x) = place.filter(|_| from_the_text) {
            let placed = TextFrame { h_anchor: "text".into(), v_anchor: "text".into(), x_align: None, x, ..frame };
            for block in doc.body.get_mut(at..end).unwrap_or_default() {
                if let Block::Para(p) = Arc::make_mut(block) {
                    p.props.frame = Some(placed.clone());
                    p.touch();
                }
            }
        }
        at = end;
    }
}

fn without_a_place_down(f: &TextFrame) -> bool {
    f.v_anchor != "text" && f.y.abs() < 0.01 && f.y_align.is_none() && !matches!(crate::boxes::frame_wrap(f).0, "notBeside" | "none")
}
