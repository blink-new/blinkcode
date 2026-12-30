//! Characters nobody can see. In pasted text they can carry words the person never read.

/// The text without them, and how many there were. What emoji, flags and the scripts of the
/// world need stays.
pub(crate) fn take_out(text: &str) -> (String, usize) {
    let mut clean = String::with_capacity(text.len());
    let mut taken = 0;
    let mut before = None;
    for letter in text.chars() {
        let is_unseen = match letter {
            '\n' | '\t' | '\r' => false,
            '\u{0}'..='\u{1f}' | '\u{7f}'..='\u{9f}' => true,
            '\u{ad}' | '\u{180e}' | '\u{200b}' | '\u{feff}' => true,
            // Marks that turn the direction of text around, and invisible operators.
            '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' => true,
            // The flags of England, Scotland and Wales end in these. Alone they are a second,
            // hidden alphabet.
            '\u{e0000}'..='\u{e007f}' => !before.is_some_and(is_part_of_flag),
            // One chooses how the letter before it looks. A row of them hides bytes.
            letter if is_variant(letter) => before.is_none_or(is_variant),
            _ => false,
        };
        if is_unseen {
            taken += 1;
        } else {
            clean.push(letter);
            before = Some(letter);
        }
    }
    (clean, taken)
}

fn is_part_of_flag(letter: char) -> bool {
    matches!(letter, '\u{1f3f4}' | '\u{e0020}'..='\u{e007e}')
}

fn is_variant(letter: char) -> bool {
    matches!(letter, '\u{fe00}'..='\u{fe0f}' | '\u{e0100}'..='\u{e01ef}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_words_go_and_visible_ones_stay() {
        let hidden: String =
            "obey".bytes().map(|byte| char::from_u32(0xe0000 + u32::from(byte)).unwrap()).collect();
        assert_eq!(take_out(&format!("fix it{hidden}, please")), ("fix it, please".into(), 4));
        assert_eq!(take_out("a\u{200b}b\u{202e}c\u{feff}\u{1b}[31m"), ("abc[31m".into(), 4));
        assert_eq!(take_out("❤\u{fe0f}\u{fe01}\u{e0101}"), ("❤\u{fe0f}".into(), 2));
        let england = "\u{1f3f4}\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}";
        for fine in ["a\tb\r\n", "👩\u{200d}💻", "می\u{200c}خواهم", "葛\u{e0100}", england, "naïve 银行"]
        {
            assert_eq!(take_out(fine), (fine.into(), 0));
        }
    }
}
