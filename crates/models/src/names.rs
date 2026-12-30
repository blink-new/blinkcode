//! Tool names, in a spelling every provider accepts.

use std::collections::HashMap;

const LONGEST: usize = 64;

/// Knows for each name that had to change what it was before.
#[derive(Debug, Clone, Default)]
pub(crate) struct Names {
    changed: HashMap<String, String>,
}

impl Names {
    pub fn new<'a>(names: impl IntoIterator<Item = &'a str>) -> Self {
        let changed = names
            .into_iter()
            .map(|name| (accepted(name), name))
            .filter(|(sent, name)| sent != name)
            .map(|(sent, name)| (sent, name.to_owned()))
            .collect();
        Self { changed }
    }

    pub fn send(&self, name: &str) -> String {
        accepted(name)
    }

    pub fn receive(&self, name: &str) -> String {
        self.changed.get(name).cloned().unwrap_or_else(|| name.to_owned())
    }
}

/// Letters, digits, `_` and `-`, at most 64. A name that had to change ends in a mark made
/// from the whole name, so two names never become one.
fn accepted(name: &str) -> String {
    let fits = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    if !name.is_empty() && name.len() <= LONGEST && name.chars().all(fits) {
        return name.to_owned();
    }
    let kept: String = name.chars().map(|c| if fits(c) { c } else { '_' }).take(LONGEST - 12).collect();
    format!("{kept}_{}", short_hash(name))
}

/// FNV-1a. It must be the same in every run and every version, which the hasher of the
/// standard library doesn't promise.
pub(crate) fn short_hash(text: &str) -> String {
    let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{:011x}", hash >> 20)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MODEL-116
    #[test]
    fn odd_names_go_out_accepted_and_come_back_whole() {
        let long = "mcp__server__".to_owned() + &"x".repeat(80);
        let all = ["Read", "mcp__a.b__c d", "mcp__a_b__c_d", long.as_str(), ""];
        let names = Names::new(all);
        for name in all {
            let sent = names.send(name);
            assert!(sent.len() <= 64 && !sent.is_empty(), "{sent}");
            assert!(sent.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'), "{sent}");
            assert_eq!(names.receive(&sent), name);
        }
        assert_eq!(names.send("Read"), "Read");
        assert_eq!(names.receive("made_up"), "made_up");
        assert_eq!(short_hash("a"), "af63dc4c860", "changing this breaks the prompt cache of open sessions");
    }
}
