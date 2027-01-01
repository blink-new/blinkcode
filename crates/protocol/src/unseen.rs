//! Letters that nobody can see. In a command, a file name or a change they hide what somebody decides about.

use icu_properties::{CodePointSetData, props::DefaultIgnorableCodePoint};

/// Whether a letter hides something where it stands, behind `previous`. Unicode says which letters have no shape
/// (`Default_Ignorable_Code_Point`), so there is no list of ours to keep up. A few of them belong to scripts and
/// emoji, and hide nothing there. Tags do, also in the flags of England, Scotland and Wales: a whole sentence can
/// stand in them.
pub fn hides(letter: char, previous: char) -> bool {
    if !has_no_shape(letter) {
        return false;
    }
    match letter {
        // Joiners stand inside words of some scripts and between emoji, one at a time. A row of them hides bytes.
        '\u{200c}' | '\u{200d}' => previous.is_ascii() || has_no_shape(previous) && !is_variant(previous),
        // They choose how the letter before them looks, also a digit on a key.
        _ if is_variant(letter) => {
            let is_on_a_key = matches!(previous, '0'..='9' | '#' | '*');
            has_no_shape(previous) || previous.is_ascii() && !is_on_a_key
        }
        _ => true,
    }
}

fn has_no_shape(letter: char) -> bool {
    !letter.is_ascii() && CodePointSetData::new::<DefaultIgnorableCodePoint>().contains(letter)
}

fn is_variant(letter: char) -> bool {
    matches!(letter, '\u{fe00}'..='\u{fe0f}' | '\u{e0100}'..='\u{e01ef}')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hidden(text: &str) -> usize {
        text.chars()
            .zip([' '].into_iter().chain(text.chars()))
            .filter(|(at, before)| hides(*at, *before))
            .count()
    }

    #[test]
    fn what_has_no_shape_hides_unless_a_script_needs_it() {
        for letter in "\u{ad}\u{34f}\u{61c}\u{115f}\u{1160}\u{17b4}\u{180e}\u{200b}\u{200e}\u{200f}\u{202e}\u{2060}\u{2065}\u{2069}\u{206a}\u{3164}\u{feff}\u{ffa0}\u{fff0}\u{1bca0}\u{1d173}\u{e0001}\u{e0fff}".chars() {
            assert!(hides(letter, 'a') && hides(letter, '葛'), "{:04X}", letter as u32);
        }
        assert_eq!(hidden("rm a\u{200d}b\u{200c}c\u{fe0f}d\u{e0068}"), 4);
        for (text, count) in [
            ("❤\u{fe0f}\u{fe01}\u{e0101}", 2),
            // One joiner joins. A row of them, alone or between other signs, only hides something.
            ("👩\u{200d}\u{200d}💻", 1),
            ("👩\u{200d}\u{200c}\u{200d}\u{200c}💻", 3),
            ("👩\u{200d}\u{fe0f}\u{200d}\u{fe0f}💻", 2),
            ("می\u{200c}\u{200c}خواهم", 1),
            // Behind a flag a whole sentence could stand in tags, so a real one is written out as well.
            ("\u{1f3f4}\u{e0072}\u{e006d}\u{e0020}\u{e002d}\u{e0072}\u{e0066}", 6),
            ("\u{1f3f4}\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}", 6),
        ] {
            assert_eq!(hidden(text), count, "{}", text.escape_unicode());
        }
        for fine in [
            "a\tb\n",
            "👩\u{200d}💻",
            "❤\u{fe0f}\u{200d}🔥",
            "می\u{200c}خواهم",
            "葛\u{e0100}",
            "❤\u{fe0f}",
            "1\u{fe0f}\u{20e3}",
            "🇩🇪 \u{1f3f4} naïve 银行 שלום",
        ] {
            assert_eq!(hidden(fine), 0, "{fine}");
        }
    }
}
