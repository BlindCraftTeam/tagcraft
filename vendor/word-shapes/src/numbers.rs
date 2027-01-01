//! The room a list's number has before its text by Word 6's rule (`w:legacy` in a .docx, `fWord6` in
//! a .doc): so much from where the number starts, but never less than a space after where it ends. No
//! tab stop has a say in it. The document model has no place for the rule, so the readers write it in
//! the level's tab stop, as a number no tab stop can be, and the layout reads it from there.
//!
//! And a bullet that is a picture (`w:lvlPicBulletId`, `sprmCPbiGrf`): the level's font names the picture.

const PICTURE: &str = "tagcraft picture ";

/// The font of a level whose bullet is the document's picture `media`.
pub fn picture_font(media: &str) -> String {
    format!("{PICTURE}{media}")
}

/// The picture such a font names.
pub fn picture_of(font: &str) -> Option<&str> {
    font.strip_prefix(PICTURE)
}

/// Below any place a tab stop can have (1584 points either way).
const MARK: f32 = 40_000.0;
/// Twips a number's room is counted in, up to Word's widest page.
const TWIPS: f32 = 32_768.0;

/// The room from where the number starts and the least space after it, points, as a level's tab stop.
pub fn old_room(room: f32, space: f32) -> f32 {
    let room = (room * 20.0).round().clamp(0.0, TWIPS - 1.0);
    let space = (space * 2.0).round().clamp(0.0, 200.0);
    -(MARK + space * TWIPS + room)
}

/// What [`old_room`] wrote: the room and the least space. `None` for a real tab stop.
pub fn read_old_room(tab: f32) -> Option<(f32, f32)> {
    let kept = Some(-tab - MARK).filter(|k| *k >= 0.0 && *k < 201.0 * TWIPS)?;
    Some(((kept % TWIPS) / 20.0, (kept / TWIPS).floor() / 2.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_room_comes_back_and_a_tab_stop_is_none() {
        for (room, space) in [(18.0, 0.0), (0.0, 6.0), (1584.0, 100.0), (18.05, 2.5)] {
            let (r, s) = read_old_room(old_room(room, space)).expect("a room");
            assert!((r - room).abs() < 0.03 && (s - space).abs() < 0.01, "{room} {space}: {r} {s}");
        }
        assert_eq!([36.0, 0.0, -1584.0, f32::NAN, f32::NEG_INFINITY].map(read_old_room), [None; 5]);
    }
}
