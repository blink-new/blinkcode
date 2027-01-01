//! How much of something is used: the same bar and the same number on every page.

use super::signs::GAP;
use crate::{
    style::{ACCENT, BAD, FAINT, Paper, TEXT, WARN},
    text::Line,
};

/// The widest a bar gets. A longer one says nothing more.
const WIDEST: usize = 56;
/// From this share on little is left.
pub const NEARLY: f64 = 0.85;
const FULL: &str = "█";
const EMPTY: &str = "░";
/// One to seven eighths of a cell.
const PARTS: [&str; 7] = ["▏", "▎", "▍", "▌", "▋", "▊", "▉"];

/// Whole percents. A little is never none, and nearly all is never all.
pub fn percent(share: f64) -> String {
    let number = if share.is_finite() { share * 100.0 } else { 0.0 };
    // What comes out of a division can lie a hair above a whole number.
    let whole = (number - 1e-6).ceil().max(0.0);
    format!("{}%", if number < 100.0 { whole.min(99.0) } else { whole })
}

/// The same for the parts of one whole: together they are 100%. The largest remainders are rounded up, and a little
/// is never none.
pub fn percents(shares: &[f64]) -> Vec<String> {
    // As above, a hair can be missing to a whole number.
    let numbers: Vec<f64> = shares.iter().map(|share| share.max(0.0) * 100.0 + 1e-6).collect();
    let mut whole: Vec<u64> = numbers.iter().map(|number| number.floor() as u64).collect();
    let rest = |at: &usize| numbers[*at].fract();
    let mut order: Vec<usize> = (0..shares.len()).collect();
    order.sort_by(|one, other| rest(other).total_cmp(&rest(one)));
    let all = (shares.iter().sum::<f64>() * 100.0).round() as u64;
    let missing = all.saturating_sub(whole.iter().sum()) as usize;
    order.iter().take(missing).for_each(|at| whole[*at] += 1);
    let largest = (0..shares.len()).max_by(|one, other| shares[*one].total_cmp(&shares[*other]));
    for at in 0..shares.len() {
        if let (true, 0, Some(largest)) = (shares[at] > 0.0, whole[at], largest) {
            whole[at] = 1;
            whole[largest] = whole[largest].saturating_sub(1);
        }
    }
    whole.iter().map(|whole| format!("{whole}%")).collect()
}

/// The same in words, where there is room for them: of a little more than nothing nobody has to think that it is one.
pub fn in_words(share: f64) -> String {
    if share > 0.0 && share < 0.01 { "under 1%".to_owned() } else { percent(share) }
}

/// `███░░░░░   38% full` in at most `width` columns. Without a word only the bar.
pub fn bar(share: f64, word: &str, width: usize) -> Line {
    let share = if share.is_finite() { share.clamp(0.0, 1.0) } else { 0.0 };
    let words = if word.is_empty() { String::new() } else { format!("{GAP}{} {word}", in_words(share)) };
    // The words of all bars on a page begin in one column.
    let room = width.saturating_sub(GAP.len() + "under 1% used".len()).min(WIDEST);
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
    // What fills no whole cell begins with a part of one.
    let eighths = (share * room as f64 * 8.0).ceil() as usize;
    let first = if filled == 1 && eighths < 8 { PARTS.get(eighths.saturating_sub(1)) } else { None };
    let mut line = match first {
        // The rest of that cell looks like those behind it.
        Some(part) => Line::new(part, style.on(Paper::Panel)),
        None => Line::new(&FULL.repeat(filled), style),
    };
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
        // Of a fortieth of one percent nobody has to think that it is a whole one.
        let little = bar(91.0 / 214_494.0, "used", 60).text;
        assert!(little.starts_with("▏░") && little.ends_with("   under 1% used"), "{little}");
        for (shares, said) in [
            (&[0.974, 0.026][..], &["97%", "3%"][..]),
            (&[0.999, 0.001], &["99%", "1%"]),
            (&[0.5, 0.5], &["50%", "50%"]),
            (&[1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0], &["34%", "33%", "33%"]),
            (&[1.0, 0.0], &["100%", "0%"]),
            (&[1.0], &["100%"]),
            (&[], &[]),
        ] {
            assert_eq!(percents(shares), said, "{shares:?}");
        }
        for width in 0..90 {
            for share in [0.0, 0.001, 0.5, 0.999, 1.0] {
                let text = bar(share, "used", width).text;
                let has_begun = text.starts_with(|sign: char| ('▉'..='▏').contains(&sign) || sign == '█');
                assert_eq!(has_begun, share > 0.0 && width > 16, "{width} {share}: {text}");
                assert_eq!(
                    text.contains(EMPTY),
                    share < 1.0 && width > 17 || share == 0.0 && width > 16,
                    "{text}"
                );
            }
        }
    }
}
