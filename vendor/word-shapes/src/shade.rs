//! A shade a paragraph, a run of letters or a table cell turns off. The model's shade is a colour or
//! nothing, and nothing lets the style's colour through: Word's "no colour" is one of its own, which
//! the layout takes away once the styles are resolved.

use craft_wordmodel::props::Rgb;

/// Stands for "no colour". [`said`] keeps a file's own colours clear of it.
pub const OFF: Rgb = Rgb(0xFE, 0x01, 0xFD);

/// The shade a file says: its colour, or [`OFF`] where it says there is none.
pub fn said(color: Option<Rgb>) -> Option<Rgb> {
    Some(match color {
        Some(OFF) => Rgb(0xFE, 0x01, 0xFE),
        Some(c) => c,
        None => OFF,
    })
}

/// Whether a shade is one to paint, once the styles are resolved.
pub fn shown(r: u8, g: u8, b: u8) -> bool {
    Rgb(r, g, b) != OFF
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_colour_hides_the_styles() {
        let style = Some(Rgb(255, 0, 0));
        let painted = |c: Option<Rgb>| c.or(style).filter(|c| shown(c.0, c.1, c.2));
        assert_eq!(painted(said(None)), None);
        assert_eq!(painted(None), style);
        assert_eq!(painted(said(Some(Rgb(1, 2, 3)))), Some(Rgb(1, 2, 3)));
        assert!(painted(said(Some(OFF))).is_some());
    }
}
