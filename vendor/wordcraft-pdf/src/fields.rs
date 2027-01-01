//! TagCraft: the Word document's form fields, as the PDF writer met them on the pages. The writer
//! draws what stays on the page (a check box's square), leaves a `Form` tag where the field is
//! read, and draws what the field shows (its text, its check mark) apart, marked, for the program
//! that makes the PDF form field to move into the field's appearance.
//!
//! Each such drawing is one group inside an artifact of type Page whose bounding box is the
//! field's piece on that line. No other artifact the writer makes has that type.

use wordcraft_doc::control::{ContentControl, ControlKind};
use wordcraft_doc::legacy_form::LegacyForm;
use wordcraft_doc::para::InlineObject;
use word_shapes::controls::{Control, Kind};

/// What kind of field, and its state.
#[derive(Clone, Debug, PartialEq)]
pub enum FormKind {
    /// A check box. Its drawings on the page are its "on" look alone, or, with `off_drawn`, its
    /// "off" look and then its "on" look.
    Check { checked: bool, off_drawn: bool },
    /// One button of a question that takes one answer: the buttons of one `group` are the question's.
    /// Its drawings on the page are its "off" look and then its "on" look.
    Radio { checked: bool, group: String },
    /// A field to write in. Its drawings are the text it holds.
    Text { value: String, max_len: Option<u32>, multi_line: bool },
    /// A list to choose from, each choice as (what is shown, what is stored); `editable` when the
    /// reader may also type an answer of their own. Its drawings are the text it shows.
    Choice { options: Vec<(String, String)>, value: String, editable: bool },
}

/// How a control of Word's Control Toolbox looks and answers, beside what its kind says.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dress {
    /// The colour under its text.
    pub fill: [u8; 3],
    pub read_only: bool,
    pub password: bool,
    /// A list that always shows its choices, not one that drops down.
    pub open: bool,
}

/// One form field of the document.
#[derive(Clone, Debug, PartialEq)]
pub struct FormField {
    /// The ID of the field's `Form` tag in the structure tree, as the PDF has it.
    pub id: Vec<u8>,
    /// The field's pieces, one per line it is on: the page (counted from 0) and the piece's left,
    /// top, right and bottom edges in points from the page's top left corner.
    pub rects: Vec<(usize, [f32; 4])>,
    /// The height in points of the page its first piece is on.
    pub page_height: f32,
    pub kind: FormKind,
    /// What the document calls the field for its reader: a legacy field's status bar or help
    /// text, a content control's title. Empty when it says nothing.
    pub title: String,
    /// The words of its own paragraph that label it: before a field to write in or choose from,
    /// after a check box. Empty when the paragraph holds nothing but the field.
    pub label: String,
    /// What else names it: the text a content control shows while empty, its tag, a legacy
    /// field's bookmark name.
    pub hint: String,
    /// The field's own name in the document (a legacy field's bookmark name, a control's tag).
    pub name: String,
    /// The size in points and the colour (red, green, blue) of the text at the field.
    pub size: f32,
    pub color: [u8; 3],
    /// For a control of the Control Toolbox.
    pub dress: Option<Dress>,
}

/// A paragraph's words as a label: no objects, one space between words, no colon at the end.
fn words(text: &str) -> String {
    let plain: String = text.chars().map(|c| if c == '\u{FFFC}' { ' ' } else { c }).collect();
    plain.split_whitespace().collect::<Vec<_>>().join(" ").trim_end_matches(':').trim().to_string()
}

/// How the check boxes that share a paragraph stand to their words.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Boxes {
    /// How many check boxes the paragraph holds.
    pub count: usize,
    /// Each box stands after its words ("Yes ☐  No ☐"): nothing follows the last one.
    pub words_first: bool,
}

/// The words that label a field in its own paragraph: for a check box the words after it (else
/// before it), for any other field the words before it (else after it), as far as the next
/// field. `lead` is what the paragraph says before its first field; where several check boxes
/// share a paragraph it is the question they answer, and goes before each one's own words
/// ("Vertebrate animals: Yes"). There a box's own words end where a tab or a wider gap starts
/// something else ("☐ Yes  ☐ No    If yes, see the notes"), and boxes that stand after their
/// words take the words before them.
pub(crate) fn label(kind: &FormKind, before: &str, after: &str, lead: &str, boxes: Boxes) -> String {
    /// How long a label may be before only its last (or first) sentence is kept.
    const LONG: usize = 100;
    /// How long the question may be that check boxes answer. Without it "Yes" and "No" say
    /// nothing, so it may be longer than a label.
    const QUESTION: usize = 200;
    let last_sentence = |t: String| -> String {
        if t.chars().count() <= LONG {
            return t;
        }
        let cut = t.rmatch_indices(['.', '?', '!', ';']).map(|(i, _)| i + 1).find(|i| t.get(*i..).is_some_and(|rest| rest.starts_with(' ') && !rest.trim().is_empty()));
        let tail = cut.and_then(|i| t.get(i..)).map(|s| s.trim().to_string()).unwrap_or(t);
        let from = tail.char_indices().rev().nth(LONG).map_or(0, |(i, _)| i);
        match tail.get(from..) {
            Some(rest) if from > 0 => rest.split_once(' ').map_or(rest, |(_, r)| r).to_string(),
            _ => tail,
        }
    };
    let first_sentence = |t: String| -> String {
        if t.chars().count() <= LONG {
            return t;
        }
        let end = t.match_indices(['.', '?', '!', ';']).map(|(i, _)| i + 1).next().unwrap_or(t.len());
        let head: String = t.get(..end).unwrap_or(&t).chars().take(LONG).collect();
        head.trim().to_string()
    };
    // The first of the pieces a tab or a gap of two or more spaces parts, and the last.
    let gaps = |t: &str| -> Vec<String> {
        let mut pieces = vec![String::new()];
        let mut spaces = 0usize;
        for c in t.chars() {
            // an object (a bookmark around the box) parts words as a tab does
            if c == '\t' || c == '\u{FFFC}' || (c.is_whitespace() && spaces >= 1) {
                if pieces.last().is_some_and(|p| !p.trim().is_empty()) {
                    pieces.push(String::new());
                }
                spaces += 1;
                continue;
            }
            spaces = if c.is_whitespace() { spaces + 1 } else { 0 };
            if let Some(p) = pieces.last_mut() {
                p.push(c);
            }
        }
        pieces.retain(|p| !p.trim().is_empty());
        pieces
    };
    let ticked = matches!(kind, FormKind::Check { .. } | FormKind::Radio { .. });
    let several = boxes.count > 1 && ticked;
    let (before, after) = match several {
        true => (gaps(before).pop().unwrap_or_default(), gaps(after).into_iter().next().unwrap_or_default()),
        false => (before.to_string(), after.to_string()),
    };
    let (before, after, lead) = (last_sentence(words(&before)), first_sentence(words(&after)), words(lead));
    match kind {
        _ if ticked => {
            let own = if after.is_empty() || (several && boxes.words_first && !before.is_empty()) { before } else { after };
            // the question the boxes answer, unless what stands first is a box's own words
            let asked = several && !boxes.words_first && !lead.is_empty() && lead.chars().count() <= QUESTION && own != lead && !own.is_empty();
            match asked {
                // a question ends itself
                true if lead.ends_with(['?', '.', '!']) => format!("{lead} {own}"),
                true => format!("{lead}: {own}"),
                false => own,
            }
        }
        _ if before.is_empty() => after,
        _ => before,
    }
}

/// Whether text has nothing to show: empty, or only spaces of any width (Word fills an empty
/// text field with five en spaces).
pub(crate) fn blank(text: &str) -> bool {
    text.chars().all(|c| c.is_whitespace() || c == '\u{FFFC}')
}

/// A legacy form field as a PDF form field, with what its `w:ffData` calls it.
pub(crate) fn legacy(o: &InlineObject) -> Option<(FormKind, String, String)> {
    let InlineObject::Field { result, form, .. } = o else { return None };
    let said = [said(form, "w:statusText"), said(form, "w:helpText")].into_iter().flatten().find(|t| !t.trim().is_empty()).unwrap_or_default();
    let (kind, name) = match o.legacy_form()? {
        LegacyForm::CheckBox { name, checked, .. } => (FormKind::Check { checked, off_drawn: false }, name),
        LegacyForm::Text { name, max_len } => {
            let value = if blank(result) { String::new() } else { result.clone() };
            (FormKind::Text { value, max_len, multi_line: false }, name)
        }
        LegacyForm::DropDown { name, entries, selected } => {
            let value = entries.get(selected).cloned().unwrap_or_default();
            (FormKind::Choice { options: entries.into_iter().map(|e| (e.clone(), e)).collect(), value, editable: false }, name)
        }
    };
    Some((kind, said, name))
}

/// The control of the Control Toolbox a picture shows.
pub(crate) fn control_of(o: &InlineObject) -> Option<Control> {
    let InlineObject::Image { ole: Some(data), .. } = o else { return None };
    Control::kept(data.refs.iter().map(|r| (r.id.as_str(), r.target.as_str())))
}

/// A control of the Control Toolbox as a PDF form field, with what names it for its reader. A list
/// the file gives no choices for (macros fill it when Word opens it) is a field to write in.
pub(crate) fn toolbox(c: &Control) -> (FormKind, String, Dress) {
    let kind = match c.kind {
        Kind::Check => FormKind::Check { checked: c.checked, off_drawn: true },
        Kind::Radio => FormKind::Radio { checked: c.checked, group: c.group.clone() },
        Kind::List if !c.choices.is_empty() => FormKind::Choice { options: c.choices.clone(), value: c.value.clone(), editable: c.editable },
        _ => FormKind::Text { value: c.value.replace("\r\n", "\n").replace('\r', "\n"), max_len: c.max_len, multi_line: c.multi_line },
    };
    let title = c.caption.trim().to_string();
    (kind, title, Dress { fill: c.back, read_only: c.read_only, password: c.password, open: c.kind == Kind::List && !c.drops })
}

/// The text a legacy field's `w:ffData` gives in element `name` (its `w:val`), unless it names an
/// AutoText entry instead of holding the text itself.
fn said(ff_data: &str, name: &str) -> Option<String> {
    let at = ff_data.find(&format!("<{name} "))?;
    let tag = ff_data.get(at..)?;
    let tag = tag.get(..tag.find('>')?)?;
    if attr(tag, "w:type").is_some_and(|t| t == "autoText") {
        return None;
    }
    attr(tag, "w:val")
}

/// An attribute of one XML start tag, its entities resolved.
fn attr(tag: &str, name: &str) -> Option<String> {
    let at = tag.find(&format!("{name}="))? + name.len() + 1;
    let quote = tag.get(at..)?.chars().next().filter(|q| *q == '"' || *q == '\'')?;
    let rest = tag.get(at + 1..)?;
    let raw = rest.get(..rest.find(quote)?)?;
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let Some(end) = rest[amp..].find(';').map(|e| amp + e) else { break };
        let entity = &rest[amp + 1..end];
        let ch = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => entity
                .strip_prefix("#x")
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| entity.strip_prefix('#').and_then(|n| n.parse().ok()))
                .and_then(char::from_u32),
        };
        match ch {
            Some(c) => out.push(c),
            None => out.push_str(&rest[amp..=end]),
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    Some(out)
}

/// A content control inside a paragraph as a PDF form field, `content` being the text it holds.
/// A check box and a list to choose from always are one. A control for text or a date is one
/// while it is empty (it shows its placeholder): once filled in, what it holds is the document's
/// text, and stays text. A control bound to a document property (a cover page's title) is the
/// document's text too.
pub(crate) fn control(c: &ContentControl, content: &str) -> Option<FormKind> {
    if c.block || !c.form_xml.is_empty() {
        return None;
    }
    let held = if c.showing_placeholder || blank(content) { String::new() } else { content.to_string() };
    let choices = |items: &[wordcraft_doc::control::ListItem]| -> Vec<(String, String)> {
        items.iter().map(|i| (if i.display.is_empty() { i.value().to_string() } else { i.display.clone() }, i.value().to_string())).collect()
    };
    let bound = c.extra.iter().any(|x| x.contains("dataBinding"));
    match &c.kind {
        ControlKind::CheckBox { checked, .. } => Some(FormKind::Check { checked: *checked, off_drawn: true }),
        ControlKind::DropDown { items, .. } => Some(FormKind::Choice { options: choices(items), value: held, editable: false }),
        ControlKind::ComboBox { items, .. } => Some(FormKind::Choice { options: choices(items), value: held, editable: true }),
        ControlKind::Text { multi_line } if held.is_empty() && !bound => Some(FormKind::Text { value: String::new(), max_len: None, multi_line: *multi_line }),
        ControlKind::Date { .. } | ControlKind::RichText if held.is_empty() && !bound => {
            Some(FormKind::Text { value: String::new(), max_len: None, multi_line: false })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_legacy_fields_status_text_is_read_with_its_entities() {
        let ff = r#"<w:ffData><w:name w:val="Text1"/><w:enabled/><w:helpText w:type="text" w:val="Help"/><w:statusText w:type="text" w:val="Name &amp; &quot;title&quot; &#233;"/><w:textInput/></w:ffData>"#;
        assert_eq!(said(ff, "w:statusText").as_deref(), Some("Name & \"title\" é"));
        assert_eq!(said(ff, "w:helpText").as_deref(), Some("Help"));
        let auto = r#"<w:ffData><w:statusText w:type="autoText" w:val="Entry"/></w:ffData>"#;
        assert_eq!(said(auto, "w:statusText"), None);
    }

    #[test]
    fn a_field_is_labelled_by_the_words_of_its_paragraph() {
        let text = FormKind::Text { value: String::new(), max_len: None, multi_line: false };
        let tick = FormKind::Check { checked: false, off_drawn: false };
        let (none, one, two) = (Boxes::default(), Boxes { count: 1, words_first: false }, Boxes { count: 2, words_first: false });
        assert_eq!(label(&text, "Name:\t", " (in full)", "Name:", none), "Name");
        assert_eq!(label(&text, "", " is the one I like.", "", none), "is the one I like.");
        assert_eq!(label(&tick, "", " Newsletter   ", "", two), "Newsletter");
        assert_eq!(label(&tick, " No  ", " Yes", "5. VERTEBRATE ANIMALS ", two), "5. VERTEBRATE ANIMALS: Yes");
        assert_eq!(label(&tick, "5. VERTEBRATE ANIMALS ", " No ", "5. VERTEBRATE ANIMALS ", two), "5. VERTEBRATE ANIMALS: No");
        assert_eq!(label(&tick, "I have read the rules ", "", "I have read the rules ", one), "I have read the rules");
        let long = format!("{} Then sign here:", "The applicant states that all of this is true and complete. ".repeat(3));
        assert_eq!(label(&text, &long, "", &long, none), "Then sign here");
    }

    #[test]
    fn check_boxes_that_share_a_paragraph_each_take_their_own_words() {
        let tick = FormKind::Check { checked: false, off_drawn: false };
        let two = Boxes { count: 2, words_first: false };
        // a box's words end where a gap or a tab starts something else
        assert_eq!(label(&tick, " ", "  Yes  ", " ", two), "Yes");
        assert_eq!(label(&tick, "  Yes  ", " No   If yes, see the notes on insurance", " ", two), "No");
        assert_eq!(label(&tick, "  Yes  ", " No\tIf yes, see the notes", " ", two), "No");
        assert_eq!(label(&tick, " ", "\u{FFFC}  Yes  \u{FFFC}", " ", two), "Yes");
        // a single space parts words, not answers; one box alone keeps its whole sentence
        assert_eq!(label(&tick, "", " Not applicable", "Teaching is arranged", two), "Teaching is arranged: Not applicable");
        assert_eq!(label(&tick, "", " I agree.  I will check again before I leave.", "", Boxes { count: 1, words_first: false }), "I agree. I will check again before I leave.");
        // the question of the paragraph before, given as the lead
        assert_eq!(label(&tick, " ", "  Yes  ", "Does the trip need insurance?", two), "Does the trip need insurance? Yes");
        // boxes that stand after their words
        let after_words = Boxes { count: 2, words_first: true };
        assert_eq!(label(&tick, "Yes ", "   No ", "Yes ", after_words), "Yes");
        assert_eq!(label(&tick, "   No ", "", "Yes ", after_words), "No");
    }

    #[test]
    fn a_filled_in_text_control_stays_text_and_an_empty_one_is_a_field() {
        let mut c = ContentControl::new(ControlKind::Text { multi_line: false });
        assert_eq!(control(&c, "Ada Lovelace"), None);
        c.showing_placeholder = true;
        assert_eq!(control(&c, "Click here to enter text."), Some(FormKind::Text { value: String::new(), max_len: None, multi_line: false }));
        c.extra.push("<w:dataBinding w:xpath=\"/x\"/>".into());
        assert_eq!(control(&c, "Click here to enter text."), None);
    }
}
