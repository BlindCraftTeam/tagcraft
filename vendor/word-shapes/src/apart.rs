//! A picture or shape that may not lie over another (`allowOverlap="0"`, VML's `o:allowoverlap="f"`, a .doc's
//! `fAllowOverlap`). The document model has no place for it, so the readers write it in the number of the page a
//! drawing is anchored to, which only OpenDocument files use and the layout does not look at.

/// The page number that says so.
pub const APART: u32 = u32::MAX;

/// The page number of a drawing that may (`overlap`) or may not lie over another.
pub fn page(overlap: bool) -> u32 {
    if overlap { 0 } else { APART }
}

/// How far down a thing `w` wide and `h` high at `x`, `y` goes to lie clear of all of `others` (left, top, right,
/// bottom), or `None` when it would then end below `foot`.
pub fn clear_of(others: &[[f32; 4]], [x, y, w, h]: [f32; 4], foot: f32) -> Option<f32> {
    let mut top = y;
    for _ in 0..=others.len() {
        let over = |o: &&[f32; 4]| x + w > o[0] + 0.01 && x < o[2] - 0.01 && top + h > o[1] + 0.01 && top < o[3] - 0.01;
        match others.iter().filter(over).map(|o| o[3]).reduce(f32::max) {
            Some(below) => top = below,
            None => return (top == y || top + h <= foot + 0.01).then_some(top),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::clear_of;

    #[test]
    fn it_goes_below_each_it_would_lie_on() {
        let others = [[0.0, 0.0, 50.0, 50.0], [0.0, 60.0, 50.0, 90.0]];
        assert_eq!(clear_of(&others, [10.0, 10.0, 20.0, 20.0], 200.0), Some(90.0));
        assert_eq!(clear_of(&others, [10.0, 10.0, 20.0, 10.0], 200.0), Some(50.0));
        assert_eq!(clear_of(&others, [60.0, 10.0, 20.0, 20.0], 200.0), Some(10.0));
        assert_eq!(clear_of(&others, [10.0, 10.0, 20.0, 20.0], 100.0), None);
    }
}
