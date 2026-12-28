//! The layout that `bytes` and `str` share: where centered text starts, and
//! the columns that tabs expand to.

use std::iter;

/// How many of `lacks` fill items come before the value, as `CPython`'s
/// `pad` places them: an odd fill goes first where the width is odd.
pub(crate) fn centered(lacks: usize, width: usize) -> usize {
    lacks / 2 + (lacks & width & 1)
}

/// The items of `items`, with each tab replaced by spaces up to the next
/// multiple of `size` in its line, or removed where the size is not positive.
/// A line break in `breaks` starts a new line.
pub(crate) fn expand_tabs<T: Copy + PartialEq>(
    items: impl IntoIterator<Item = T>,
    size: usize,
    [tab, space]: [T; 2],
    breaks: [T; 2],
) -> impl Iterator<Item = T> {
    let mut items = items.into_iter();
    let mut column = 0;
    let mut spaces = 0;
    iter::from_fn(move || {
        loop {
            if spaces > 0 {
                spaces -= 1;
                return Some(space);
            }
            let item = items.next()?;
            if item != tab {
                column = if breaks.contains(&item) {
                    0
                } else {
                    column + 1
                };
                return Some(item);
            }
            if size > 0 {
                spaces = size - column % size;
                column += spaces;
            }
        }
    })
}
