//! What a browser does when the keyboard moves the focus, from
//! `crates/proxyboy-app/src/widgets/reveal.rs`: the scroll container around the focused
//! element scrolls just far enough to show it (`scrollIntoView({ block: 'nearest' })`).
//! The element machinery of the app has no counterpart; what lists and rule rows need
//! is the arithmetic, in rows.

/// The offset (first visible row) that shows `row` in a viewport of `visible` rows with
/// the least movement, given the current `offset`. A row above scrolls up to it, a row
/// below scrolls down until it is the last visible one.
pub fn nearest(offset: usize, visible: usize, row: usize) -> usize {
    if visible == 0 {
        return offset;
    }
    if row < offset {
        row
    } else if row >= offset + visible {
        row + 1 - visible
    } else {
        offset
    }
}

/// The same for rows of `height` lines each in a viewport of `lines`: the offset is in
/// rows, as a list keeps it.
pub fn nearest_tall(offset: usize, lines: usize, row: usize, height: usize) -> usize {
    let visible = lines.checked_div(height).unwrap_or(0);
    nearest(offset, visible.max(1), row)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_scrolls_only_as_far_as_it_takes() {
        // In view: stays.
        assert_eq!(nearest(5, 10, 7), 5);
        assert_eq!(nearest(5, 10, 14), 5);
        // Below: it becomes the last visible row.
        assert_eq!(nearest(5, 10, 15), 6);
        assert_eq!(nearest(0, 10, 25), 16);
        // Above: it becomes the first.
        assert_eq!(nearest(5, 10, 2), 2);
        // Nothing visible: nothing moves.
        assert_eq!(nearest(5, 0, 2), 5);
    }

    #[test]
    fn tall_rows_count_whole_rows() {
        // 10 lines, rows of 3: three rows fit.
        assert_eq!(nearest_tall(0, 10, 2, 3), 0);
        assert_eq!(nearest_tall(0, 10, 3, 3), 1);
        assert_eq!(nearest_tall(4, 10, 1, 3), 1);
        // Rows taller than the viewport: one at a time.
        assert_eq!(nearest_tall(0, 2, 4, 3), 4);
    }
}
