//! The one place where two texts are compared. The library makes a set of functions of its own for each way it is called,
//! and those were a megabyte of the program. Here it only ever sees numbers.

use std::{
    collections::HashMap,
    fmt::Write as _,
    time::{Duration, Instant},
};

use similar::{
    DiffOp,
    algorithms::{Capture, Compact, Replace, myers},
    group_diff_ops,
};

/// After this the rest counts as replaced. Nobody waits for the shortest answer about two files that have little in common.
const LONGEST: Duration = Duration::from_millis(500);

/// What leads from the old lines to the new ones.
pub fn lines<'a>(old: &[&'a str], new: &[&'a str]) -> Vec<DiffOp> {
    let mut known: HashMap<&'a str, u32> = HashMap::new();
    let mut numbers = |lines: &[&'a str]| -> Vec<u32> {
        let number = |line: &&'a str| {
            let next = known.len() as u32;
            *known.entry(line).or_insert(next)
        };
        lines.iter().map(number).collect()
    };
    let (old, new) = (numbers(old), numbers(new));
    let mut found = Compact::new(Replace::new(Capture::new()), &old[..], &new[..]);
    let until = Some(Instant::now() + LONGEST);
    let Ok(()) = myers::diff_deadline(&mut found, &old[..], 0..old.len(), &new[..], 0..new.len(), until);
    found.into_inner().into_inner().into_ops()
}

/// With its end, which is `\n`, `\r\n` or, in old files and in what a progress bar left, a lone `\r`.
fn split(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let end = rest
            .find(['\n', '\r'])
            .map_or(rest.len(), |at| at + 1 + usize::from(rest[at..].starts_with("\r\n")));
        let (line, more) = rest.split_at(end);
        lines.push(line);
        rest = more;
    }
    lines
}

/// The usual form of a change, with so many lines around it. Empty when both are the same.
pub fn unified(old: &str, new: &str, around: usize, names: Option<(&str, &str)>) -> String {
    let [before, after] = [old, new].map(split);
    let mut out = String::new();
    let place = |at: usize, end: usize| match end - at {
        1 => format!("{}", at + 1),
        // Nothing stands behind the line before it.
        0 => format!("{at},0"),
        count => format!("{},{count}", at + 1),
    };
    for group in group_diff_ops(lines(&before, &after), around) {
        let (Some(first), Some(last)) = (group.first(), group.last()) else { continue };
        if let Some((from, to)) = names.filter(|_| out.is_empty()) {
            let _ = writeln!(out, "--- {from}\n+++ {to}");
        }
        let [was, is] = [
            place(first.old_range().start, last.old_range().end),
            place(first.new_range().start, last.new_range().end),
        ];
        let _ = writeln!(out, "@@ -{was} +{is} @@");
        for op in &group {
            if let DiffOp::Equal { .. } = op {
                push(&mut out, ' ', &before[op.old_range()]);
            } else {
                push(&mut out, '-', &before[op.old_range()]);
                push(&mut out, '+', &after[op.new_range()]);
            }
        }
    }
    out
}

fn push(out: &mut String, sign: char, lines: &[&str]) {
    for line in lines {
        out.push(sign);
        out.push_str(line);
        if line.ends_with('\r') {
            // Each line has a row of its own, also for whoever looks only for this sign.
            out.push('\n');
        } else if !line.ends_with('\n') {
            out.push_str("\n\\ No newline at end of file\n");
        }
    }
}

#[cfg(test)]
mod tests {
    use similar::TextDiff;

    use super::*;

    /// The same words in the same places as the library's own form, over many small texts.
    #[test]
    fn it_is_the_usual_form() {
        let mut seed = 7_u64;
        let mut next = |below: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % below
        };
        for round in 0..3_000 {
            // One kind of line end each time, and all three together.
            let ends = [["\n"; 3], ["\r"; 3], ["\r\n"; 3], ["\n", "\r", "\r\n"]][round % 4];
            let mut text = |has_end: bool| -> String {
                let count = next(14);
                let line = |_| format!("line {}{}", next(6), ends[next(3) as usize]);
                let text: String = (0..count).map(line).collect();
                if has_end { text } else { text.trim_end().to_owned() }
            };
            let (old, new) = (text(round % 3 != 0), text(round % 5 != 0));
            for around in [0, 3] {
                let theirs = TextDiff::from_lines(&old, &new);
                let theirs = theirs.unified_diff().context_radius(around).header("a/x", "b/x").to_string();
                // The library leaves lines with a lone `\r` in one row.
                let theirs = theirs.replace("\r\n", "\u{1}").replace(['\r', '\u{1}'], "\r\n");
                assert_eq!(unified(&old, &new, around, Some(("a/x", "b/x"))), theirs, "{old:?}\n{new:?}");
            }
        }
        assert_eq!(unified("a\n", "a\n", 3, Some(("a", "b"))), "");
    }

    /// Whatever the time limit left undone, both texts are whole in the answer.
    #[test]
    fn nothing_is_lost_between_two_texts_without_a_common_line() {
        let text = |name: &str| (0..3_000).map(|n| format!("{name} {n}")).collect::<Vec<_>>();
        let (old, new) = (text("old"), text("new"));
        let [old, new] = [&old, &new].map(|text| text.iter().map(String::as_str).collect::<Vec<_>>());
        let ops = lines(&old, &new);
        assert_eq!(ops.iter().map(|op| op.old_range().len()).sum::<usize>(), 3_000);
        assert_eq!(ops.iter().map(|op| op.new_range().len()).sum::<usize>(), 3_000);
    }
}
