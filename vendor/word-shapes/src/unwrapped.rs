//! A box whose text does not wrap (`wrap="none"`, VML's `mso-wrap-style:none`, a .doc's `WrapText`). The
//! document model has no place for it, so the readers write it in the box's margins, whose last few of
//! Word's units (a thousandth of a point) then say it, and the layout reads it from there.

const UNIT: u32 = 16;
const MARK: [u32; 4] = [7, 5, 11, 3];

/// `margins` (left, top, right, bottom, in Word's units) of a box that does not wrap its text.
pub fn mark(margins: [u32; 4]) -> [u32; 4] {
    std::array::from_fn(|i| margins[i] / UNIT * UNIT + MARK[i])
}

/// Whether [`mark`] wrote these margins.
pub fn is(margins: Option<[u32; 4]>) -> bool {
    margins.is_some_and(|m| m.map(|v| v % UNIT) == MARK)
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_marked_margins_say_so() {
        let word = [91_440, 45_720, 91_440, 45_720];
        assert!(super::is(Some(super::mark(word))) && super::is(Some(super::mark([0; 4]))));
        assert!(!super::is(Some(word)) && !super::is(Some([0; 4])) && !super::is(None));
    }
}
