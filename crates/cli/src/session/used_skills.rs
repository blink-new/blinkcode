//! Which skills were used last. The list for the model has their descriptions.

use std::{collections::BTreeMap, fs, io::Write, path::Path, time::UNIX_EPOCH};

const FILE: &str = "skills-used.json";
const MOST: usize = 50;

/// The one that was used last comes first.
pub fn last(data: &Path) -> Vec<String> {
    let mut used: Vec<_> = read(data).into_iter().collect();
    used.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
    used.into_iter().map(|(name, _)| name).collect()
}

/// Two programs at once may lose one of two entries, which costs a description in a list. The same
/// goes for a disk that is full.
pub fn add(data: &Path, name: &str) {
    let mut used = read(data);
    let now = UNIX_EPOCH.elapsed().map_or(0, |now| now.as_millis() as u64);
    used.insert(name.to_owned(), now);
    while used.len() > MOST {
        let Some(oldest) = used.iter().min_by_key(|(_, at)| **at).map(|(name, _)| name.clone()) else {
            break;
        };
        used.remove(&oldest);
    }
    let write = || {
        let mut new = tempfile::NamedTempFile::new_in(data)?;
        new.write_all(serde_json::to_string(&used)?.as_bytes())?;
        new.persist(data.join(FILE)).map_err(|error| error.error)
    };
    write().ok();
}

fn read(data: &Path) -> BTreeMap<String, u64> {
    let text = fs::read_to_string(data.join(FILE)).unwrap_or_default();
    serde_json::from_str(&text).unwrap_or_default()
}
