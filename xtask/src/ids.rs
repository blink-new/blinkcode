//! Ids in text: `F-0123` is a feature, `MODEL-014` an edge case, `CC-005` a source.

/// The numbers of digits an id has, by its kind.
const KINDS: [(&str, usize); 10] = [
    ("F", 4),
    ("AGENT", 3),
    ("MODEL", 3),
    ("SAFE", 3),
    ("STATE", 3),
    ("TUI", 3),
    ("CC", 3),
    ("CX", 3),
    ("OC", 3),
    ("AG", 3),
];

/// What stands before the dash of an edge case's id.
pub const EDGES: [&str; 5] = ["AGENT", "MODEL", "SAFE", "STATE", "TUI"];

/// Every id in a text, in order, with doubles. `CC-713 to CC-715` stands for three.
pub fn find(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut end_of_last = 0;
    let mut start = None;
    for (at, c) in text.char_indices().chain([(text.len(), ' ')]) {
        if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
            start.get_or_insert(at);
            continue;
        }
        let Some(from) = start.take() else { continue };
        let word = &text[from..at];
        let Some((kind, number)) = parse(word) else { continue };
        if text[end_of_last..from].trim() == "to"
            && let Some((first, low)) = found.last().and_then(|id| parse(id))
            && first == kind
        {
            found.extend((low + 1..number).map(|n| write(kind, n)));
        }
        found.push(word.to_owned());
        end_of_last = at;
    }
    found
}

/// The kind and number of a word that is meant as an id, also with a wrong count of digits.
pub fn parse(word: &str) -> Option<(&'static str, u32)> {
    let (kind, number) = word.split_once('-')?;
    let (kind, _) = KINDS.iter().find(|(name, _)| *name == kind)?;
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((kind, number.parse().ok()?))
}

/// The one right way to write an id.
pub fn write(kind: &str, number: u32) -> String {
    let digits = KINDS.iter().find(|(name, _)| *name == kind).map_or(3, |(_, digits)| *digits);
    format!("{kind}-{number:0digits$}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_found_in_a_sentence_and_nothing_else_is() {
        assert_eq!(find("/// MODEL-014, CC-1406: it stays. (F-0001)"), ["MODEL-014", "CC-1406", "F-0001"]);
        assert_eq!(find("SHA-256, UTF-8, XMODEL-014, MODEL-014x, CC-, CC_005"), Vec::<String>::new());
    }

    #[test]
    fn a_range_stands_for_all_in_it() {
        assert_eq!(find("CC-713 to CC-715, CC-723"), ["CC-713", "CC-714", "CC-715", "CC-723"]);
        assert_eq!(find("CC-001 to CX-003"), ["CC-001", "CX-003"]);
    }

    #[test]
    fn a_wrong_count_of_digits_is_still_read_as_an_id() {
        assert_eq!(find("MODEL-14"), ["MODEL-14"]);
        assert_eq!(parse("MODEL-14").map(|(kind, number)| write(kind, number)).as_deref(), Some("MODEL-014"));
    }
}
