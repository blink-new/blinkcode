//! How much of something is used: the same bar and the same number on every page.

use super::signs::GAP;
use crate::{
    style::{ACCENT, BAD, FAINT, TEXT, WARN},
    text::Line,
};

/// The widest a bar gets. A longer one says nothing more.
const WIDEST: usize = 56;
/// From this share on little is left.
pub const NEARLY: f64 = 0.85;
const FULL: &str = "█";
const EMPTY: &str = "░";

/// Whole percents. A little is never none, and nearly all is never all.
pub fn percent(share: f64) -> String {
    let number = if share.is_finite() { share * 100.0 } else { 0.0 };
    // What comes out of a division can lie a hair above a whole number.
    let whole = (number - 1e-6).ceil().max(0.0);
    format!("{}%", if number < 100.0 { whole.min(99.0) } else { whole })
}

/// `███░░░░░   38% full` in at most `width` columns. Without a word only the bar.
pub fn bar(share: f64, word: &str, width: usize) -> Line {
    let share = if share.is_finite() { share.clamp(0.0, 1.0) } else { 0.0 };
    let words = if word.is_empty() { String::new() } else { format!("{GAP}{} {word}", percent(share)) };
    // The words of all bars on a page begin in one column.
    let room = width.saturating_sub(GAP.len() + "100% used".len()).min(WIDEST);
    // Something is never drawn as nothing, nor nearly all as all.
    let mut filled = (share * room as f64).round() as usize;
    if share > 0.0 && share < 1.0 {
        filled = filled.clamp(1, room.saturating_sub(1).max(1)).min(room);
    }
    let style = match share {
        1.0.. => BAD,
        NEARLY.. => WARN,
        _ => ACCENT,
    };
    let mut line = Line::new(&FULL.repeat(filled), style);
    line.push(&EMPTY.repeat(room - filled), FAINT);
    line.push(&words, if share >= NEARLY { style.bold() } else { TEXT.bold() });
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_little_is_never_none_and_nearly_all_is_never_all() {
        for (share, said) in [
            (0.0, "0%"),
            (0.0001, "1%"),
            (0.095, "10%"),
            (0.38, "38%"),
            (570.0 / 1_500.0, "38%"),
            (0.999, "99%"),
            (1.0, "100%"),
            (f64::NAN, "0%"),
        ] {
            assert_eq!(percent(share), said, "{share}");
        }
        for width in 0..90 {
            for share in [0.0, 0.001, 0.5, 0.999, 1.0] {
                let text = bar(share, "used", width).text;
                assert_eq!(text.contains(FULL), share > 0.0 && width > 12, "{width} {share}: {text}");
                assert_eq!(
                    text.contains(EMPTY),
                    share < 1.0 && width > 13 || share == 0.0 && width > 12,
                    "{text}"
                );
            }
        }
    }
}
