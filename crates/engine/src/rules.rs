//! Finds what a person ruled: "don't push", "always use tabs". When their words no longer all
//! fit into a window, these are the ones that must.
//!
//! It takes too much rather than too little. A sentence too many costs a few tokens; a rule that
//! is gone costs a pushed branch.

/// Words that make a sentence a rule, in the languages people write to us in. Each stands alone,
/// between spaces or signs.
const WORDS: &[&str] = &[
    // English
    "don't",
    "dont",
    "don’t",
    "never",
    "always",
    "must",
    "mustn't",
    "mustn’t",
    "only",
    "avoid",
    "without",
    "forbidden",
    "shouldn't",
    "shouldn’t",
    "should",
    "can't",
    "can’t",
    "cannot",
    "stop",
    "keep",
    "ensure",
    "require",
    "required",
    "prefer",
    "instead",
    "except",
    "unless",
    "until",
    "whenever",
    "remember",
    "careful",
    "important",
    "rule",
    "rules",
    "no",
    // German
    "nie",
    "niemals",
    "nicht",
    "kein",
    "keine",
    "keinen",
    "immer",
    "nur",
    "muss",
    "müssen",
    "darf",
    "dürfen",
    "ohne",
    "verboten",
    "bitte",
    // Spanish, Portuguese, Italian
    "nunca",
    "jamás",
    "siempre",
    "sempre",
    "solo",
    "sólo",
    "sin",
    "não",
    "nao",
    "apenas",
    "somente",
    "sem",
    "deve",
    "debe",
    "debes",
    "mai",
    "non",
    "senza",
    "soltanto",
    // French
    "jamais",
    "toujours",
    "pas",
    "seulement",
    "sans",
    "doit",
    "dois",
    "interdit",
    // Russian, Ukrainian, Polish, Turkish
    "не",
    "никогда",
    "всегда",
    "только",
    "нельзя",
    "без",
    "должен",
    "должна",
    "ніколи",
    "завжди",
    "тільки",
    "nie",
    "nigdy",
    "zawsze",
    "tylko",
    "bez",
    "asla",
    "her zaman",
    "sadece",
    "yapma",
];
/// The same for languages that don't put spaces between words.
const PIECES: &[&str] = &[
    "不要",
    "别",
    "別",
    "不能",
    "不可",
    "不许",
    "不得",
    "禁止",
    "必须",
    "必須",
    "务必",
    "只能",
    "只用",
    "总是",
    "永远",
    "始终",
    "切勿",
    "请勿",
    "しないで",
    "ないで",
    "してはいけない",
    "必ず",
    "常に",
    "だけ",
    "のみ",
    "絶対",
    "하지 마",
    "하지마",
    "말고",
    "반드시",
    "항상",
    "금지",
    "절대",
    "만 사용",
    "मत",
    "हमेशा",
    "कभी",
    "لا ",
    "دائما",
    "أبدا",
    "فقط",
    "do not",
    "make sure",
    "from now on",
    "at all times",
    "no more than",
];
/// A longer sentence is a text somebody pasted.
const LONGEST: usize = 600;

/// The sentences of a text that rule something, word for word and in their order.
pub(crate) fn rules_in(text: &str) -> Vec<&str> {
    sentences(text).filter(|sentence| sentence.len() <= LONGEST && is_rule(sentence)).collect()
}

fn is_rule(sentence: &str) -> bool {
    let lower = sentence.to_lowercase();
    PIECES.iter().any(|piece| lower.contains(piece))
        || lower
            .split(|c: char| !c.is_alphanumeric() && !matches!(c, '\'' | '’'))
            .any(|word| WORDS.contains(&word))
}

/// Lines, and within a line what ends with a full stop. A dot in `a.rs` ends nothing.
fn sentences(text: &str) -> impl Iterator<Item = &str> {
    text.lines().flat_map(|line| {
        let mut rest = line;
        std::iter::from_fn(move || {
            if rest.is_empty() {
                return None;
            }
            let mut ends =
                rest.char_indices().filter(|(_, c)| matches!(c, '.' | '!' | '?' | '。' | '！' | '？'));
            let end = ends.find_map(|(at, c)| {
                let after = at + c.len_utf8();
                let next = rest[after..].chars().next();
                (!c.is_ascii() || next.is_none_or(char::is_whitespace)).then_some(after)
            });
            let (sentence, left) = rest.split_at(end.unwrap_or(rest.len()));
            rest = left;
            Some(sentence.trim())
        })
        .filter(|sentence| !sentence.is_empty())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MODEL-201
    #[test]
    fn rules_are_found_word_for_word() {
        let text =
            "Look at src/a.rs first. Don't push to main! What is a heron?\n- use tabs, never spaces\nThanks.";
        assert_eq!(rules_in(text), ["Don't push to main!", "- use tabs, never spaces"]);
        for rule in [
            "do not touch api/",
            "From now on answer in French",
            "Bitte niemals direkt nach main pushen.",
            "No toques la carpeta api, nunca.",
            "Ne touche jamais à api/.",
            "Никогда не пушь в main.",
            "不要修改 api 目录。",
            "mainには絶対にpushしないでください",
            "main에 푸시하지 마세요",
            "Only the tests in crates/engine.",
        ] {
            assert_eq!(rules_in(rule), [rule], "{rule}");
        }
        for other in ["Look at part 7 of the work.", "What is in there?", "Fix the parser.", "继续", "Go on."]
        {
            assert!(rules_in(other).is_empty(), "{other}");
        }
    }
}
