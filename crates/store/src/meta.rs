//! What a person can change about a session, in a small file of its own. That way a rename
//! works while another program writes the session, and survives the loss of the index.

use std::{io::Read, path::PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{
    Result, StoreError, fsio,
    session::{Lock, Paths},
};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Meta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub archived: bool,
    /// When it was deleted. The files stay for 30 days.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleted_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub made_folders: Vec<MadeFolder>,
    /// Written by a newer version, and kept.
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

/// A folder that the agent made in this session. Another one of the same name differs in the numbers.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MadeFolder {
    pub path: PathBuf,
    pub device: u64,
    pub number: u64,
    /// In nanoseconds since 1970.
    pub born: u64,
}

/// A damaged file counts as an empty one: the session is more important than its name.
pub(crate) fn read(paths: &Paths) -> Meta {
    let read = || {
        let file = fsio::open_ours(&paths.meta(), fsio::private_file().read(true)).ok()?;
        let mut text = Vec::new();
        file.take(1 << 20).read_to_end(&mut text).ok()?;
        serde_json::from_slice(&text).ok()
    };
    read().unwrap_or_default()
}

pub(crate) fn change(paths: &Paths, change: impl FnOnce(&mut Meta)) -> Result<Meta> {
    let _alone = Lock::wait(&paths.dir().join(".meta.lock"))?;
    let mut meta = read(paths);
    change(&mut meta);
    let path = paths.meta();
    let text = serde_json::to_vec(&meta).map_err(|e| StoreError::io(&path)(e.into()))?;
    fsio::replace(&path, &text).map_err(StoreError::io(&path))?;
    Ok(meta)
}

/// A name in one line, without anything that could steer a terminal, of up to 200 characters.
pub(crate) fn one_line(text: &str) -> String {
    let mut out = String::new();
    let mut count = 0;
    for c in text.chars() {
        let c = if c.is_whitespace() { ' ' } else { c };
        let hidden = c.is_control()
            || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
        if hidden || (c == ' ' && (out.is_empty() || out.ends_with(' '))) {
            continue;
        }
        if count == 200 {
            break;
        }
        out.push(c);
        count += 1;
    }
    out.truncate(out.trim_end().len());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// STATE-099, STATE-100, STATE-170: a name can't move the cursor or hide its end.
    #[test]
    fn a_name_is_one_harmless_line() {
        assert_eq!(one_line("  fix\n\tthe \x1b]2;hacked\x07 bug  "), "fix the ]2;hacked bug");
        assert_eq!(one_line("safe\u{202e} txt.exe"), "safe txt.exe");
        assert_eq!(one_line(&"é".repeat(500)).chars().count(), 200);
        assert_eq!(one_line(" \n "), "");
    }
}
