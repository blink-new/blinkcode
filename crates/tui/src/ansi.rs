//! Text with colors and links in it, as a program writes it for a terminal: the person's own
//! status line. Everything else that such text can hold is dropped.

use std::sync::Arc;

use crate::{
    style::{Ink, Style, TEXT},
    text::{self, Line},
    theme::{Rgb, nearest_of_256},
};

/// The lines of `text`, at most `most` of them.
pub fn lines(source: &str, most: usize) -> Vec<Line> {
    let mut out = Vec::new();
    for source in source.trim_end().lines().take(most) {
        // Colors don't run over into the next line, so one that forgets to end them hurts nobody.
        let (mut line, mut style, mut link) = (Line::default(), TEXT, None);
        let mut rest = source;
        while let Some(at) = rest.find('\x1b') {
            line.push_link(&text::exact(&rest[..at]), style, link.clone());
            let code = &rest[at..at + text::escape_length(&rest[at..]).max(1)];
            if let Some(numbers) = code.strip_prefix("\x1b[").and_then(|code| code.strip_suffix('m')) {
                change(&mut style, numbers);
            } else if let Some(address) = code.strip_prefix("\x1b]8;") {
                link = address_of(address);
            }
            rest = &rest[at + code.len()..];
        }
        line.push_link(&text::exact(rest), style, link);
        out.push(line);
    }
    out
}

/// `id=1;https://…` and its end. Only addresses a browser opens.
fn address_of(code: &str) -> Option<Arc<str>> {
    let address = code.split_once(';')?.1.trim_end_matches(['\x07', '\x1b', '\\']);
    let is_web = address.starts_with("https://") || address.starts_with("http://");
    (is_web && !address.contains(char::is_control)).then(|| address.into())
}

/// `1;38;5;208`
fn change(style: &mut Style, numbers: &str) {
    let mut numbers = numbers.split([';', ':']).map(|number| number.parse::<u16>().unwrap_or(0));
    while let Some(number) = numbers.next() {
        match number {
            0 => *style = TEXT,
            1 => style.bold = true,
            2 | 90 => style.ink = Ink::Soft,
            3 => style.italic = true,
            4 => style.underline = true,
            9 => style.strike = true,
            22 => {
                (style.bold, style.ink) = (false, if style.ink == Ink::Soft { Ink::Text } else { style.ink })
            }
            23 => style.italic = false,
            24 => style.underline = false,
            29 => style.strike = false,
            30..=37 => style.ink = Ink::Ansi(number as u8 - 30),
            91..=97 => style.ink = Ink::Ansi(number as u8 - 90 + 8),
            39 => style.ink = Ink::Text,
            38 | 48 => {
                let mut byte = || numbers.next().map(|number| number.min(255) as u8);
                let color = match byte() {
                    Some(5) => byte(),
                    Some(2) => (|| Some(nearest_of_256(Rgb(byte()?, byte()?, byte()?))))(),
                    _ => return,
                };
                // Backgrounds are ours: one of theirs could hide the text.
                if let Some(color) = color.filter(|_| number == 38) {
                    style.ink = Ink::Ansi(color);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// F-0652: several lines with colors and links.
    #[test]
    fn colors_and_links_are_kept_and_nothing_else() {
        let source = "\x1b[1;32mmain\x1b[0m \x1b]8;;https://example.com/pull/7\x1b\\#7\x1b]8;;\x1b\\ \x1b[38;2;255;0;0mred\n\
                      \x1b]52;c;ZXZpbA==\x07plain\x1b[2J\x1b[?1049l\nthird\nfourth";
        let lines = lines(source, 3);
        let texts: Vec<_> = lines.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(texts, ["main #7 red", "plain", "third"]);
        let run = |text: &str| {
            let at = lines[0].text.find(text).unwrap();
            lines[0].runs.iter().find(|run| run.end > at).unwrap()
        };
        assert_eq!(run("main").style, Style { ink: Ink::Ansi(2), bold: true, ..TEXT });
        assert_eq!(run("#7").link.as_deref(), Some("https://example.com/pull/7"));
        assert_eq!(run("red").style.ink, Ink::Ansi(196));
        assert_eq!(lines[1].runs.iter().map(|run| run.style).collect::<Vec<_>>(), [TEXT]);
    }

    #[test]
    fn a_link_that_runs_something_is_no_link() {
        let lines = lines("\x1b]8;;javascript:alert(1)\x07click\x1b]8;;\x07", 1);
        assert!(lines[0].text == "click" && lines[0].runs.iter().all(|run| run.link.is_none()));
    }
}
