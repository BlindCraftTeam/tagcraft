//! The codes of fields.

/// Adds what a field inside another's code shows to that code. A button's text starts after the name
/// it goes to; where the field is that text and nothing parts the two, Word still tells them apart.
pub fn join(code: &mut String, shown: &str) {
    let mut words = code.split_whitespace();
    let button = words.next().is_some_and(|w| ["GOTOBUTTON", "MACROBUTTON"].iter().any(|n| n.eq_ignore_ascii_case(w)));
    if button && words.next().is_some() && words.next().is_none() && !code.ends_with(char::is_whitespace) {
        code.push(' ');
    }
    code.push_str(shown);
}

/// The fields whose result is worked out again on the page they land on, whose code says what is
/// drawn, or that are filled in.
const WORKED_OUT: [&str; 13] =
    ["PAGE", "NUMPAGES", "SECTIONPAGES", "SECTION", "STYLEREF", "ASK", "SET", "EQ", "SYMBOL", "FORMTEXT", "FORMCHECKBOX", "FORMDROPDOWN", "PAGEREF"];

/// Whether what a field shows is text of its paragraph, which goes on to the next line where the
/// line is full, reaches the paragraph's tab stops and keeps the look of each of its parts
/// (`mixed`: they have more than one). A page number is worked out again, but not one that a
/// program saved with the whole line of a table of contents.
pub fn flows(code: &str, shown: &str, mixed: bool) -> bool {
    let code = code.trim_start();
    let name = code.split(|c: char| c.is_whitespace() || c == '\\').next().unwrap_or("");
    let is = |n: &str| n.eq_ignore_ascii_case(name);
    if is("PAGEREF") {
        return shown.contains('\t');
    }
    if WORKED_OUT.iter().any(|n| is(n)) {
        return false;
    }
    let breaks = |c: char| c.is_whitespace() || c == '-' || c == '/' || c >= '\u{2E80}';
    !shown.is_empty() && (mixed || shown.chars().any(breaks) || shown.chars().count() > 24)
}

/// Where the text a field shows leads: `REF` and `PAGEREF` with the switch `\h` go to their bookmark.
pub fn link(code: &str) -> Option<String> {
    let (name, rest) = code.trim_start().split_once(char::is_whitespace)?;
    if !name.eq_ignore_ascii_case("REF") && !name.eq_ignore_ascii_case("PAGEREF") {
        return None;
    }
    let rest = rest.trim_start();
    let (to, switches) = match rest.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"')?,
        None => rest.split_at(rest.find(|c: char| c.is_whitespace() || c == '\\').unwrap_or(rest.len())),
    };
    let goes = switches.split('\\').skip(1).any(|s| s.trim_end().eq_ignore_ascii_case("h") || s.get(..2).is_some_and(|s| s.eq_ignore_ascii_case("h ")));
    (goes && !to.is_empty()).then(|| format!("#{to}"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn what_a_field_shows_is_text_unless_it_is_worked_out() {
        use super::flows;
        assert!(flows("REF _Ref1 \\h", "the terms of the agreement", false));
        assert!(flows("DATE \\@ \"d\"", "الأربعاء", true));
        assert!(flows("PAGEREF _Toc1 \\h", "1.2 Aims\t2", false));
        assert!(!flows("PAGEREF _Toc1 \\h", "Error! Bookmark not defined.", false));
        assert!(!flows("STYLEREF \"Heading 1\"", "Aims and means", true));
        assert!(!flows("SEQ Figure", "3", false));
        assert!(!flows("EQ \\o(a,b)", "a b", false));
        assert!(!flows("REF x", "", true));
    }

    #[test]
    fn a_reference_leads_to_its_bookmark() {
        use super::link;
        for code in [r"REF mark\w\h", r#" REF "mark" \h"#, r"PAGEREF mark \H \* MERGEFORMAT"] {
            assert_eq!(link(code).as_deref(), Some("#mark"), "{code}");
        }
        for code in ["REF", "REF mark", r"NOTEREF mark \h", r#"REF "" \h"#, r"REF mark \hidden"] {
            assert_eq!(link(code), None, "{code}");
        }
    }

    #[test]
    fn a_buttons_text_is_apart_from_the_name_it_goes_to() {
        let of = |code: &str| {
            let mut c = code.to_string();
            super::join(&mut c, "3");
            c
        };
        assert_eq!(of("GOTOBUTTON _Toc1"), "GOTOBUTTON _Toc1 3");
        assert_eq!(of("GOTOBUTTON _Toc1 "), "GOTOBUTTON _Toc1 3");
        assert_eq!(of("MACROBUTTON Go page "), "MACROBUTTON Go page 3");
        assert_eq!(of("GOTOBUTTON"), "GOTOBUTTON3");
        assert_eq!(of("IF 2"), "IF 23");
    }
}
