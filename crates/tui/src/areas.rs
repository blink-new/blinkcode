//! What a click means, written down by whoever draws it, so that what is drawn and what can be
//! clicked can't drift apart.

use std::ops::Range;

/// Something on the screen that a click does something to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hit {
    /// Answer number `n` of the question that is open.
    Choice(usize),
    /// Question number `n` of a form. The one behind the last is the page with all answers.
    Tab(usize),
}

/// Cells of one row, counted from the corner of whatever it belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Area {
    pub row: usize,
    pub cols: Range<usize>,
    pub hit: Hit,
}
