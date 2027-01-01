//! What the person was told once, and doesn't need to hear at every start.

use std::{collections::BTreeMap, fs, io::Write, path::Path};

/// Skills that bring a hook which can answer a question for the person.
pub const HOOKS: &str = "told-skill-hooks.json";
/// Settings that protect and work another way here than the file says.
pub const SETTINGS: &str = "told-settings.json";
/// Nobody has more of one kind, and a file that grows for ever is no memory.
const MOST: usize = 500;

/// True when this file was never named in this version. From then on it is.
pub fn is_news(data: &Path, kind: &str, file: &Path, version: &str) -> bool {
    let file = file.to_string_lossy();
    let text = fs::read_to_string(data.join(kind)).unwrap_or_default();
    let mut told: BTreeMap<String, String> = serde_json::from_str(&text).unwrap_or_default();
    if told.get(&*file).is_some_and(|known| known == version) {
        return false;
    }
    if told.len() >= MOST {
        told.clear();
    }
    told.insert(file.into_owned(), version.to_owned());
    let write = || {
        // At the very first start nothing of ours is there yet.
        fs::create_dir_all(data)?;
        let mut new = tempfile::NamedTempFile::new_in(data)?;
        new.write_all(serde_json::to_string(&told)?.as_bytes())?;
        new.persist(data.join(kind)).map_err(|error| error.error)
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
        let is_news = |skill: &str, version| is_news(data.path(), HOOKS, Path::new(skill), version);
        assert_eq!([is_news("a", "1"), is_news("a", "1"), is_news("b", "1")], [true, false, true]);
        assert_eq!([is_news("a", "2"), is_news("a", "2"), is_news("b", "1")], [true, false, false]);
        fs::write(data.path().join(HOOKS), "broken").unwrap();
        assert!(is_news("a", "2") && !is_news("a", "2"));
        assert!(super::is_news(data.path(), SETTINGS, Path::new("a"), "2"), "each kind for itself");
        let first = || super::is_news(&data.path().join("not/there/yet"), SETTINGS, Path::new("a"), "1");
        assert_eq!([first(), first()], [true, false], "the very first start remembers it, too");
    }
}
