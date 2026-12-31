//! Which skills the person knows to bring a hook that can answer a question for them.

use std::{collections::BTreeMap, fs, io::Write, path::Path};

const FILE: &str = "told-skill-hooks.json";
/// More skills with such a hook has nobody, and a file that grows for ever is no memory.
const MOST: usize = 500;

/// True when this version of the skill was never named. From then on it is.
pub fn is_news(data: &Path, skill: &str, version: &str) -> bool {
    let text = fs::read_to_string(data.join(FILE)).unwrap_or_default();
    let mut told: BTreeMap<String, String> = serde_json::from_str(&text).unwrap_or_default();
    if told.get(skill).is_some_and(|known| known == version) {
        return false;
    }
    if told.len() >= MOST {
        told.clear();
    }
    told.insert(skill.to_owned(), version.to_owned());
    let write = || {
        let mut new = tempfile::NamedTempFile::new_in(data)?;
        new.write_all(serde_json::to_string(&told)?.as_bytes())?;
        new.persist(data.join(FILE)).map_err(|error| error.error)
    };
    // On a full disk it is said once more, which hurts nobody.
    write().ok();
    true
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use super::*;

    #[test]
    fn a_skill_is_news_once_and_again_when_it_changed() {
        let data = tempfile::tempdir().unwrap();
        let is_news = |skill, version| is_news(data.path(), skill, version);
        assert_eq!([is_news("a", "1"), is_news("a", "1"), is_news("b", "1")], [true, false, true]);
        assert_eq!([is_news("a", "2"), is_news("a", "2"), is_news("b", "1")], [true, false, false]);
        fs::write(data.path().join(FILE), "broken").unwrap();
        assert!(is_news("a", "2") && !is_news("a", "2"));
    }
}
