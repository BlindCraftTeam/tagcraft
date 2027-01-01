//! TagCraft: how high a font makes its line above and below the letters' feet, as Word for Windows has it.
//!
//! [`wordcraft_fonts::word::line_metrics`] splits the line as Word for Mac does. Windows measures by the
//! font's `usWinAscent` and `usWinDescent`, with what the `hhea` line is higher by above them: the same line,
//! but its feet stand elsewhere in Calibri, Candara, Consolas, Constantia, Palatino Linotype and Sylfaen, and a
//! line where they meet another font (a bullet in Symbol) is higher. Seen in Word's own printout of the
//! VPAT 2.5 template: three lines of 11 pt Calibri with such bullets are 0.6 pt higher in all.

use skrifa::raw::TableProvider;
use wordcraft_fonts::{FontFace, word};

/// A line's room above and below the letters' feet, and the part of the first that is only leading, in
/// units of the font.
pub(crate) fn line_metrics(face: &FontFace) -> (f64, f64, f64) {
    let (up, down) = word::line_metrics(face);
    let own = face.skrifa().and_then(|f| {
        let (os2, hhea) = (f.os2().ok()?, f.hhea().ok()?);
        let (win_up, win_down) = (f64::from(os2.us_win_ascent()), f64::from(os2.us_win_descent()));
        let line = f64::from(hhea.ascender().to_i16()) + f64::from(hhea.line_gap().to_i16().max(0)) + f64::from(hhea.descender().to_i16()).abs();
        // Only where the line is the font's own, and no lower than Windows' measures ask for.
        (win_up > 0.0 && (up + down - line).abs() < 1.0).then_some(())?;
        split(line, win_up, win_down)
    });
    own.unwrap_or((up, down, (up - face.ascent.max(1.0)).max(0.0)))
}

/// The line `line` high with Windows' measures in it.
fn split(line: f64, win_up: f64, win_down: f64) -> Option<(f64, f64, f64)> {
    let leading = line - win_up - win_down;
    (leading > -0.5).then_some((win_up + leading.max(0.0), win_down, leading.max(0.0)))
}

#[cfg(test)]
mod tests {
    use super::split;

    #[test]
    fn a_line_is_split_by_the_windows_measures_with_its_leading_on_top() {
        // Calibri: hhea 1536, -512, gap 452; Times New Roman: 1825, -443, gap 87.
        assert_eq!(split(2500.0, 1950.0, 550.0), Some((1950.0, 550.0, 0.0)));
        assert_eq!(split(2355.0, 1825.0, 443.0), Some((1912.0, 443.0, 87.0)));
        // Windows' measures ask for more than the line has: it stays as it is.
        assert_eq!(split(2000.0, 1950.0, 550.0), None);
    }
}
