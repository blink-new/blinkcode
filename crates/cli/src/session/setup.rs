//! Remembers for each project what the person was told about the size of their own set-up, so
//! that they hear it at the first start and again when it has grown.

use std::{collections::BTreeMap, fs, path::Path};

const FILE: &str = "setup-told.json";
/// It has grown when it is larger by this share.
const GROWN_PERCENT: u64 = 20;

pub fn is_news(data: &Path, project: &Path, tokens: u64) -> bool {
    let file = data.join(FILE);
    let mut told: BTreeMap<String, u64> =
        fs::read(&file).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default();
    let before = told.get(&*project.to_string_lossy()).copied().unwrap_or_default();
    if tokens <= before + before * GROWN_PERCENT / 100 {
        return false;
    }
    told.insert(project.to_string_lossy().into_owned(), tokens);
    // A second program that writes at the same time costs one line too many, never a broken file.
    let draft = data.join(format!("{FILE}.{}", std::process::id()));
    let text = serde_json::to_vec_pretty(&told).unwrap_or_default();
    if fs::write(&draft, text).and_then(|()| fs::rename(&draft, &file)).is_err() {
        fs::remove_file(&draft).ok();
    }
    true
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "only tests use this")]
mod tests {
    use super::*;

    #[test]
    fn it_is_news_once_and_again_when_it_has_grown() {
        let data = tempfile::tempdir().unwrap();
        let (one, two) = (Path::new("/p/one"), Path::new("/p/two"));
        let told = |project, tokens| is_news(data.path(), project, tokens);
        assert!(told(one, 5_000) && !told(one, 5_000) && !told(one, 5_900) && !told(one, 100));
        assert!(told(two, 5_000) && told(one, 6_100) && !told(one, 6_100));
        assert_eq!(fs::read_dir(data.path()).unwrap().count(), 1, "no drafts are left");
        fs::write(data.path().join(FILE), "broken").unwrap();
        assert!(told(one, 6_100) && !told(one, 6_100));
    }
}
