//! Telling a person who looks at another window that something waits for them.

use crate::app::Attention;

/// The way this terminal shows a notice, or a bell, which every terminal knows.
pub fn notice(text: &str, how: Attention, variable: &dyn Fn(&str) -> String) -> Vec<u8> {
    let text = plain(text, 200);
    match how {
        Attention::Off => return Vec::new(),
        Attention::Bell => return b"\x07".to_vec(),
        Attention::Auto | Attention::Desktop => {}
    }
    let (program, term) = (variable("TERM_PROGRAM"), variable("TERM"));
    // A multiplexer would swallow the code, or show it.
    if !variable("TMUX").is_empty() || term.starts_with("screen") {
        return b"\x07".to_vec();
    }
    if term.contains("kitty") {
        return format!("\x1b]99;;{text}\x1b\\").into_bytes();
    }
    if ["iTerm.app", "ghostty", "WezTerm"].contains(&program.as_str()) || term.contains("ghostty") {
        return format!("\x1b]9;{text}\x1b\\").into_bytes();
    }
    if term.starts_with("rxvt") || term.starts_with("foot") {
        return format!("\x1b]777;notify;Blink Code;{text}\x1b\\").into_bytes();
    }
    if how == Attention::Desktop {
        // The oldest form of it, which most terminals know.
        return format!("\x1b]9;{text}\x1b\\").into_bytes();
    }
    b"\x07".to_vec()
}

pub fn title(text: &str) -> Vec<u8> {
    format!("\x1b]2;{}\x1b\\", plain(text, 100)).into_bytes()
}

/// Names of folders and sessions may hold anything, also codes.
fn plain(text: &str, most: usize) -> String {
    text.chars()
        .filter(|letter| !letter.is_control() && !('\u{202a}'..='\u{202e}').contains(letter))
        .take(most)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TUI-336, TUI-338
    #[test]
    fn only_a_code_the_terminal_knows_is_sent() {
        let told = |how: Attention, set: &[(&str, &str)]| {
            let bytes = notice("a\x07\x1b]52;c;x\x1b\\b", how, &|name| {
                set.iter()
                    .find(|(key, _)| *key == name)
                    .map_or(String::new(), |(_, value)| (*value).to_owned())
            });
            String::from_utf8(bytes).unwrap()
        };
        let in_terminal = |set: &[(&str, &str)]| told(Attention::Auto, set);
        assert_eq!(told(Attention::Off, &[("TERM_PROGRAM", "iTerm.app")]), "");
        assert_eq!(told(Attention::Bell, &[("TERM_PROGRAM", "iTerm.app")]), "\x07");
        assert_eq!(told(Attention::Desktop, &[]), "\x1b]9;a]52;c;x\\b\x1b\\");
        assert_eq!(in_terminal(&[("TERM_PROGRAM", "iTerm.app")]), "\x1b]9;a]52;c;x\\b\x1b\\");
        assert_eq!(in_terminal(&[("TERM_PROGRAM", "Apple_Terminal")]), "\x07");
        assert_eq!(in_terminal(&[("TERM_PROGRAM", "iTerm.app"), ("TMUX", "x")]), "\x07");
        let long = title(&"x\x07\x1b".repeat(10_000));
        assert_eq!(long.len(), 100 + 4 + 2);
    }
}
