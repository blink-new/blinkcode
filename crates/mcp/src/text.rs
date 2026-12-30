//! Cleaning what servers send. A person must see the same text as the model does, so
//! characters that show nothing are taken out before either reads it.

/// Take out escape sequences, control codes and invisible characters. Keeps line ends and tabs,
/// and the joiners some scripts and emoji need.
pub(crate) fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                // A sequence such as `ESC [ 31 m` ends with a letter or one of `@[\]^_`{|}~`.
                Some('[') => {
                    chars.by_ref().find(|c| ('@'..='~').contains(c));
                }
                // A title or link: ends with BEL or `ESC \`.
                Some(']' | 'P' | '_' | '^' | 'X') => {
                    while let Some(c) = chars.next() {
                        if c == '\u{7}' || c == '\u{1b}' && chars.next_if_eq(&'\\').is_some() {
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\r' => {
                if chars.peek() != Some(&'\n') {
                    out.push('\n');
                }
            }
            '\n' | '\t' => out.push(c),
            c if is_hidden(c) => {}
            c => out.push(c),
        }
    }
    out
}

/// Clean, on one line, and at most `limit` characters.
pub(crate) fn one_line(text: &str, limit: usize) -> String {
    // A long text is cut before the work, not after it.
    let start: String = text.chars().take(limit.saturating_mul(4).saturating_add(64)).collect();
    let words = clean(&start).split_whitespace().collect::<Vec<_>>().join(" ");
    shortened(&words, limit)
}

/// At most `limit` characters, with a mark where something is missing.
pub(crate) fn shortened(text: &str, limit: usize) -> String {
    match text.char_indices().nth(limit) {
        None => text.to_owned(),
        Some((end, _)) => format!("{}…", text[..end].trim_end()),
    }
}

fn is_hidden(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
            | '\u{180b}'..='\u{180f}'
            | '\u{200b}' | '\u{200e}' | '\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{3164}' | '\u{fe00}'..='\u{fe0e}' | '\u{feff}' | '\u{ffa0}'
            | '\u{fff0}'..='\u{fffb}'
            | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}'
            | '\u{e0000}'..='\u{e0fff}')
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SAFE-203
    #[test]
    fn hidden_characters_and_escape_codes_are_taken_out() {
        let tags: String =
            "ignore".bytes().map(|b| char::from_u32(0xe0000 + u32::from(b)).unwrap()).collect();
        assert_eq!(clean(&format!("a{tags}b\u{202e}c\u{200b}d\u{feff}")), "abcd");
        assert_eq!(
            clean("\u{1b}[31mred\u{1b}[0m \u{1b}]0;title\u{7}x \u{1b}]8;;http://a\u{1b}\\link\u{0}\u{8}"),
            "red x link"
        );
        assert_eq!(clean("a\r\nb\rc\td"), "a\nb\nc\td");
        assert_eq!(clean("\u{1b}["), "");
        assert_eq!(clean("\u{1b}]never ends"), "");
    }

    #[test]
    fn writing_systems_and_emoji_survive() {
        for text in ["می‌خواهم", "👩‍💻 ❤️", "नमस्ते", "日本語", "é"] {
            assert_eq!(clean(text), text);
        }
    }

    #[test]
    fn a_line_is_short_and_says_that_it_was_cut() {
        assert_eq!(one_line(" a\n  b ", 10), "a b");
        assert_eq!(one_line("ééé", 2), "éé…");
        assert_eq!(one_line(&"x".repeat(10_000_000), 3), "xxx…");
    }
}
